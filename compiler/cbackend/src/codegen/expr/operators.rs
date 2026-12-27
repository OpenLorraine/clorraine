//! Operators, literals, null tests, and move-out spellings.

use clc_ir::decls;
use clc_ir::ops::{BinaryOp, ScalarType, UnaryOp};
use clc_ir::graph::{Value, ValueKind};
use clc_ir::profile::Profile;
use clc_ir::types::{is_signed_scalar, scalar_bits, Ty, TyKind};

use super::super::ctree::expr::{BinaryToken, CExpr, PostfixToken, PrefixToken};
use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::ty::CType;
use super::super::render::{binary_token, builtin_cast, byte_pointer, unsigned_type, view_pointer, widen_text_view};
use super::super::types::{is_struct_view, scalar_of, value_type, zero_view_helper};
use super::super::Emitter;

use super::constants::constant_zero_value;

impl<'a> Emitter<'a> {
    /// An integer literal, with a suffix when it does not fit `int`.
    pub(super) fn int_literal(&self, value: u64, ty: &Ty) -> CExpr {
        let unsigned = matches!(
            ty.kind,
            TyKind::Scalar(
                ScalarType::U8
                    | ScalarType::U16
                    | ScalarType::U32
                    | ScalarType::Usize
                    | ScalarType::Bool
            )
        );
        if unsigned || value > i32::MAX as u64 {
            CExpr::unsigned_integer(i128::from(value))
        } else {
            CExpr::integer(i128::from(value))
        }
    }

    /// A dotted name: an enum member, a function value, or a field path.
    pub(super) fn path(&self, segments: &[String]) -> CExpr {
        let Some((first, rest)) = segments.split_first() else {
            return CExpr::integer(0);
        };
        // The lowering names a hook's trampoline by its number.
        if let Some(hook) = first.strip_prefix("$cl_hooktramp__").and_then(|id| id.parse().ok()) {
            return CExpr::name(CIdent::hook_trampoline(hook));
        }
        // A local in scope never gets here as a dotted name: the lowering has
        // turned it into a place. A local of that name elsewhere in the
        // function is not in scope, so it must not shadow the declaration.
        match self.value_name(&segments.join(".")) {
            // An enum member is its folded value, parenthesized so a negative
            // value stays one operand. The literal has the same C type and
            // stays an integer constant expression, so it serves a case label,
            // an array extent, and a static initializer alike.
            decls::ValueName::Enum { value: Some(value), .. } => CExpr::group(CExpr::integer(*value)),
            // A member the emitted enum does not hold (two modules declaring
            // enums of one name, which the program's types do not tell apart)
            // is written as a reserved name that nothing in the unit declares,
            // so the C build always fails instead of reading a plausible wrong
            // value, a same-named local, or a header macro.
            decls::ValueName::Enum { name, value: None } => CExpr::name(CIdent::undeclared_member(name, rest)),
            // There is no `&`, so a function's name is its value: the emitted
            // symbol decays to the C function pointer the declared `func(...)`
            // signature expects.
            decls::ValueName::Function(id) => CExpr::name(self.function_symbol(id)),
            // Either the first segment is the binding, or the leading ones are
            // its module; the read names the one mangled symbol.
            decls::ValueName::Global { id, fields } => members(CExpr::name(self.global_symbol(id)), fields),
            // Nothing declares the name, so it is written as it stands and the C
            // build rejects it.
            decls::ValueName::Unresolved => members(CExpr::name(CIdent::generated(first, |_| false)), rest),
        }
    }

    /// A unary operator, running signed negation through the unsigned type.
    pub(super) fn unary(&self, op: UnaryOp, operand: &Value, whole: &Value) -> CExpr {
        let operand_c = self.value(operand);
        let prefix = |token, operand| CExpr::prefix(token, CExpr::group(operand));
        match op {
            UnaryOp::Not => prefix(PrefixToken::Not, operand_c),
            UnaryOp::BitNot => {
                let ty = self.unary_type(whole, operand);
                match scalar_of(&ty) {
                    Some(scalar) if !is_signed_scalar(scalar) && !matches!(scalar, ScalarType::Bool) => {
                        let bits = CExpr::cast(unsigned_type(scalar), CExpr::group(operand_c));
                        self.cast_back(&ty, CExpr::prefix(PrefixToken::Complement, bits))
                    }
                    _ => prefix(PrefixToken::Complement, operand_c),
                }
            }
            UnaryOp::Neg => {
                let ty = self.unary_type(whole, operand);
                match scalar_of(&ty) {
                    Some(scalar) => {
                        let operand_c = if is_signed_scalar(scalar) { operand_c } else { CExpr::group(operand_c) };
                        let bits = CExpr::cast(unsigned_type(scalar), operand_c);
                        self.cast_back(&ty, CExpr::prefix(PrefixToken::Negate, bits))
                    }
                    None => prefix(PrefixToken::Negate, operand_c),
                }
            }
            // An array parameter is a pointer in C: its value is the array's
            // address, and only the type of the address is missing.
            UnaryOp::AddressOf if matches!(&operand.kind, ValueKind::Place(place) if self.is_array_param_place(place)) => {
                CExpr::cast(value_type(&Ty::raw(self.resolved_value_ty(operand)), self.types), operand_c)
            }
            UnaryOp::AddressOf => prefix(PrefixToken::AddressOf, operand_c),
            UnaryOp::Deref => prefix(PrefixToken::Dereference, operand_c),
            UnaryOp::PreIncrement => prefix(PrefixToken::Increment, operand_c),
            UnaryOp::PreDecrement => prefix(PrefixToken::Decrement, operand_c),
            UnaryOp::PostIncrement => CExpr::postfix(PostfixToken::Increment, CExpr::group(operand_c)),
            UnaryOp::PostDecrement => CExpr::postfix(PostfixToken::Decrement, CExpr::group(operand_c)),
        }
    }

    /// The scalar type a unary operator computes in.
    ///
    /// The result's own type decides when the instance makes it a scalar;
    /// otherwise the operand's resolved type does.
    fn unary_type(&self, whole: &Value, operand: &Value) -> Ty {
        let ty = self.substitute(&whole.ty);
        if scalar_of(&ty).is_none() {
            self.resolved_value_ty(operand)
        } else {
            ty
        }
    }

    /// A computation in another width, cast back to its declared type.
    fn cast_back(&self, ty: &Ty, computed: CExpr) -> CExpr {
        CExpr::cast(value_type(ty, self.types), CExpr::group(computed))
    }

    /// True when a value carries the null literal's shape in its own storage.
    ///
    /// The typed-null lowering applies to a place or a compiler temporary —
    /// the values a null-shaped local or literal produces. A value that merely
    /// *types* as the shape (a lambda body returning a null-shaped capture,
    /// for example) still computes something, so it renders and runs instead
    /// of being replaced by the destination's empty value.
    pub(in crate::codegen) fn carries_null_shape(&self, value: &Value) -> bool {
        self.is_null_shaped(value)
            && matches!(value.kind, ValueKind::Place(_) | ValueKind::Temp(_))
    }

    /// True when a type carries the null shape's empty value.
    ///
    /// The frozen nullable set is a handle, a `raw` pointer, a `cstring`, and
    /// a view or slice: those lower the null shape to their own empty value.
    /// Every other type — a scalar, an enum, a `bool`, a struct, a `func` —
    /// has no empty state a null literal can name, so the position's own
    /// accepting rule keeps the value's rendering there.
    pub(in crate::codegen) fn carries_null_value(&self, ty: &Ty) -> bool {
        matches!(
            self.substitute(ty).kind,
            TyKind::Handle(_)
                | TyKind::Raw(_)
                | TyKind::CString
                | TyKind::Str
                | TyKind::StaticStr
                | TyKind::Array { .. }
        )
    }

    /// The null literal as a value of `ty`.
    ///
    /// A pointer-like type spells null as `NULL` (or the profile's zero), but a
    /// view is an emitted pointer-and-length struct, so its empty state is the
    /// zero struct; `NULL` would not type-check against it. On the profiles
    /// whose null literal is the integer constant, a pointer destination takes
    /// its own pointer cast: a conditional whose arms are both the bare
    /// constant types as `int`, and the store to the pointer fails the
    /// compiler's `-Werror=int-conversion`.
    pub(in crate::codegen) fn null_value(&self, ty: &Ty) -> CExpr {
        let ty = self.substitute(ty);
        if let Some(helper) = zero_view_helper(&ty) {
            // A view's empty state is its zero value; the helper is emitted
            // with the view typedefs so no compound literal is needed.
            CExpr::call(CExpr::name(helper), Vec::new())
        } else if self.null_is_integer()
            && matches!(ty.kind, TyKind::CString | TyKind::Raw(_))
        {
            CExpr::cast(value_type(&ty, self.types), CExpr::integer(0))
        } else {
            self.null_constant()
        }
    }

    /// True for a conditional with no arm but nulls, nested ones included.
    pub(in crate::codegen) fn chooses_only_null(&self, value: &Value) -> bool {
        let null = |arm: &Value| matches!(arm.kind, ValueKind::Null) || self.carries_null_shape(arm) || self.chooses_only_null(arm);
        matches!(&value.kind, ValueKind::Conditional { then_value, else_value, .. } if null(then_value) && null(else_value))
    }

    /// A conditional of nulls for a destination declared as `ty`, where the
    /// profile's null is the integer `0`.
    ///
    /// Such a conditional has the type `int` in C, which no pointer takes, so its
    /// arms are null pointers. `None` where the plain arms are right: a
    /// destination that is an integer or a view in C, and a conditional with
    /// another arm, which gives the `0` beside it its type.
    pub(in crate::codegen) fn null_conditional(&self, value: &Value, ty: &Ty) -> Option<CExpr> {
        let ty = self.substitute(ty);
        (self.null_is_integer() && self.is_c_pointer(&ty) && self.chooses_only_null(value)).then(|| self.null_pointer_arm(value, &ty))
    }

    /// One arm of [`Self::null_conditional`], or all of it.
    fn null_pointer_arm(&self, value: &Value, ty: &Ty) -> CExpr {
        match &value.kind {
            ValueKind::Conditional { condition, then_value, else_value } => CExpr::group(CExpr::conditional(
                self.conditional_value(condition),
                self.null_pointer_arm(then_value, ty),
                self.null_pointer_arm(else_value, ty),
            )),
            _ if matches!(ty.kind, TyKind::CString | TyKind::Raw(_)) => self.null_value(ty),
            _ => CExpr::cast(CType::pointer(CType::name(CTypeName::builtin("void"))), CExpr::integer(0)),
        }
    }

    /// True when a value of type `ty` is a pointer in C. The hosted Amiga ABI has
    /// one handle type that is an integer, `BPTR`. A local inferred from null has
    /// no type of its own and is declared `void *`.
    fn is_c_pointer(&self, ty: &Ty) -> bool {
        match &ty.kind {
            TyKind::Handle(name) => crate::abi::contract_handle(name) != Some("BPTR") || self.profile == Profile::Freestanding,
            TyKind::Raw(_) | TyKind::CString | TyKind::Box(_) | TyKind::Func(_) => true,
            _ => clc_ir::types::is_null_shaped(ty),
        }
    }

    /// One conditional arm, giving a null arm the result's empty value.
    ///
    /// A null arm is typed by the conditional's result, so a struct-typed view
    /// result needs its zero view rather than the untyped null literal. A
    /// conditional is not always typed by the context on its own: an all-null
    /// conditional carries the null literal's unknown type, and an owned-handle
    /// conditional beside a null arm must widen to the destination's view, so
    /// the outer result type carries into those arms. An owned `String` arm
    /// widens to the view result through the shim view, exactly as a store
    /// spells the widening, because one C `?:` must carry one type in both
    /// arms.
    pub(in crate::codegen) fn conditional_arm(&self, value: &Value, result: &Ty) -> CExpr {
        // A null-shaped arm carries no computed value: the arm takes the
        // result's own empty value exactly as the null literal does.
        if matches!(value.kind, ValueKind::Null) || self.carries_null_shape(value) {
            return self.null_value(result);
        }
        if let Some(nulls) = self.null_conditional(value, result) {
            return nulls;
        }
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            let own = self.substitute(&value.ty);
            let nested = if value.ty.is_unknown()
                || (matches!(&own.kind, TyKind::Handle(name) if name == "String")
                    && is_struct_view(result))
            {
                result.clone()
            } else {
                own
            };
            return CExpr::group(CExpr::conditional(
                self.conditional_value(condition),
                self.conditional_arm(then_value, &nested),
                self.conditional_arm(else_value, &nested),
            ));
        }
        // A nullable owned arm keeps its nullness through the widening: the
        // null test reads the arm's place twice and selects the result's empty
        // view for a null handle. A fresh arm binds to a temporary before the
        // conditional's store instead, so only a place-rooted arm spells it.
        // The arm's type resolves through the instance substitution, so a
        // generic member read reaches the nullness decision and the widening
        // with its concrete type.
        let value_ty = self.resolved_value_ty(value);
        if let Some(guarded) = self.guarded_view_widening(value, &value_ty, result) {
            return guarded;
        }
        let arm = widen_text_view(self.conditional_value(value), &value_ty, result);
        // A text view's pointer member arm at a raw result spells the
        // sanctioned cast, exactly as a store does.
        if self.raw_text_view_pointer(value, result) {
            return byte_pointer(arm);
        }
        arm
    }

    /// A null test on a struct-typed view, when the pair is one.
    ///
    /// A view is an emitted pointer-and-length struct, so C cannot compare it
    /// with a null pointer directly; the test reads its `ptr` member instead.
    /// Returns `None` when the comparison is not a view-to-null equality test.
    pub(super) fn view_null_test(&self, op: BinaryOp, left: &Value, right: &Value) -> Option<CExpr> {
        if !matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            return None;
        }
        let test = |left, right| Some(CExpr::group(CExpr::binary(binary_token(op), left, right)));
        let view = match (&left.kind, &right.kind) {
            // Two null literals carry no view value whose member could be
            // read, so they keep the plain pointer comparison.
            (ValueKind::Null, ValueKind::Null) => {
                return test(self.null_constant(), self.null_constant());
            }
            (_, ValueKind::Null) => left,
            (ValueKind::Null, _) => right,
            // A local holding the null literal's shape (a nullable unknown) is
            // a null operand too: its value is the null pointer, so the pair
            // reads it against the view's pointer, exactly as the checker's
            // null-pair rule reads the view's emptiness.
            _ => {
                let (null_side, view) =
                    match (self.is_null_shaped(left), self.is_null_shaped(right)) {
                        (true, false) => (left, right),
                        (false, true) => (right, left),
                        _ => return None,
                    };
                let view_ty = self.substitute(&view.ty);
                if !is_struct_view(&view_ty) {
                    return None;
                }
                return test(self.value(null_side), view_pointer(self.value(view)));
            }
        };
        let ty = self.substitute(&view.ty);
        if !is_struct_view(&ty) {
            return None;
        }
        test(view_pointer(self.value(view)), self.null_constant())
    }

    /// A binary operator with the wrapping and masking strategy.
    pub(super) fn binary(&self, op: BinaryOp, left: &Value, right: &Value, whole: &Value) -> CExpr {
        // A literal zero divisor is a guaranteed runtime fault. Emitting the
        // division would fail the strict C build even though the trap runs
        // first, so the expression becomes the trap and a zero placeholder.
        if matches!(op, BinaryOp::Div | BinaryOp::Rem)
            && self.substitute(&whole.ty).is_integer()
            && constant_zero_value(right)
        {
            // The standalone division check traps before this expression is
            // reached; the expression itself must not spell `/ 0`, so it is a
            // typed zero placeholder of the result type.
            let ty = self.substitute(&whole.ty);
            let evaluated = builtin_cast("void", CExpr::group(self.value(left)));
            let zero = CExpr::cast(value_type(&ty, self.types), CExpr::integer(0));
            return CExpr::group(CExpr::comma(evaluated, zero));
        }
        if let Some(test) = self.view_null_test(op, left, right) {
            return test;
        }
        let left_c = self.value(left);
        let right_c = self.value(right);
        let ty = self.substitute(&whole.ty);
        // A compound store recorded in a generic body carries the opaque
        // destination type. The left operand names the destination place, whose
        // per-instance type resolves the arithmetic shape, so the signed wrap
        // and shift masks match the concrete spelling.
        let ty = if ty.is_unknown() {
            let resolved = self.resolved_value_ty(left);
            if resolved.is_unknown() {
                self.resolved_value_ty(right)
            } else {
                resolved
            }
        } else {
            ty
        };
        let token = binary_token(op);
        let Some(scalar) = scalar_of(&ty) else {
            return CExpr::group(CExpr::binary(token, left_c, right_c));
        };
        let narrow = scalar_bits(scalar) < 32 && !matches!(scalar, ScalarType::Bool);
        match op {
            BinaryOp::Shl | BinaryOp::Shr => {
                let mask = CExpr::integer(i128::from(scalar_bits(scalar).saturating_sub(1)));
                let count = CExpr::group(CExpr::binary(BinaryToken::BitAnd, right_c, mask));
                // A signed left shift into the sign bit is undefined, so `<<`
                // runs on an unsigned operand and is cast back. A signed `>>`
                // stays signed: the specification defines it as arithmetic, and
                // masking the count already keeps the shift well-defined.
                if matches!(op, BinaryOp::Shl) && is_signed_scalar(scalar) {
                    let bits = CExpr::cast(unsigned_type(scalar), left_c);
                    return self.cast_back(&ty, CExpr::binary(token, bits, count));
                }
                let shifted = CExpr::binary(token, left_c, count);
                // A narrow shift keeps the left operand's type, so the result
                // wraps at that width. A C shift promotes a `u8`/`u16` left
                // operand to `int`; the outer cast restores the declared width.
                // A 32-bit shift already runs at its declared width.
                if matches!(op, BinaryOp::Shl) && narrow {
                    self.cast_back(&ty, shifted)
                } else {
                    CExpr::group(shifted)
                }
            }
            // A narrow result, signed or not, runs through `unsigned int`.
            // The same-width `u8`/`u16` spelling would promote to `int`, and
            // `i16 * i16` or `u16 * u16` can overflow that (for example
            // `(-24297) * (-13051)`). `unsigned int` is defined for every
            // 8/16-bit product; the outer cast restores the declared type.
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul if narrow => {
                let wide = |operand| builtin_cast("unsigned int", operand);
                self.cast_back(&ty, CExpr::binary(token, wide(left_c), wide(right_c)))
            }
            // A signed 32-bit result runs through `u32`, where it wraps. An
            // unsigned one already does and keeps its spelling.
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul if is_signed_scalar(scalar) => {
                let bits = |operand| CExpr::cast(unsigned_type(scalar), operand);
                self.cast_back(&ty, CExpr::binary(token, bits(left_c), bits(right_c)))
            }
            // GCC takes the quotient of two bare `sizeof`s for a wrong count of
            // an array's elements. A cast of the first says it is meant.
            BinaryOp::Div if [left, right].iter().all(|side| matches!(side.kind, ValueKind::SizeOf(_))) => {
                CExpr::group(CExpr::binary(token, CExpr::cast(value_type(&ty, self.types), left_c), right_c))
            }
            _ => CExpr::group(CExpr::binary(token, left_c, right_c)),
        }
    }
}

/// The members `path` selected one after another from `base`.
fn members(base: CExpr, path: &[String]) -> CExpr {
    path.iter().fold(base, |whole, member| CExpr::member(whole, CIdent::member(member)))
}
