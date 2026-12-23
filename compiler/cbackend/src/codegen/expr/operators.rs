//! Operators, literals, null tests, and move-out spellings.

use clc_front::backend::ast::{BinaryOp, ScalarType, UnaryOp};
use clc_front::backend::ir::{self, Value, ValueKind};
use clc_front::backend::types::{is_signed_scalar, scalar_bits, Ty, TyKind};

use super::super::ctree::expr::CExpr;
use super::super::ctree::print::bridge_text;
use super::super::render::{binary_text, unsigned_c, unsigned_scalar};
use super::super::types::{c_type, is_struct_view, scalar_of, zero_view_helper};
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

    /// Renders a dotted name: an enum member, a function value, or a field path.
    pub(super) fn path(&self, segments: &[String]) -> String {
        let Some(first) = segments.first() else {
            return "0".to_owned();
        };
        // A local in scope never gets here as a dotted name: the lowering has
        // turned it into a place. A local of that name elsewhere in the
        // function is not in scope, so it must not shadow the declaration.
        match self.value_name(&segments.join(".")) {
            // An enum member is its folded value, parenthesized so a negative
            // value stays one operand. The literal has the same C type and
            // stays an integer constant expression, so it serves a case label,
            // an array extent, and a static initializer alike.
            ir::ValueName::Enum { value: Some(value), .. } => return format!("({value})"),
            // A member the emitted enum does not hold (two modules declaring
            // enums of one name, which the program's types do not tell apart)
            // is written as a reserved name that nothing in the unit declares,
            // so the C build always fails instead of reading a plausible wrong
            // value, a same-named local, or a header macro.
            ir::ValueName::Enum { name, value: None } => {
                return format!("__cl_undeclared_{name}_{}", segments[1..].join("."));
            }
            // There is no `&`, so a function's name is its value: the emitted
            // symbol decays to the C function pointer the declared `func(...)`
            // signature expects.
            ir::ValueName::Function(id) => return self.function_symbol(id).as_str().to_owned(),
            // Either the first segment is the binding, or the leading ones are
            // its module; the read renders the one mangled symbol.
            ir::ValueName::Global { id, fields } => {
                let symbol = self.global_symbol(id);
                return if fields.is_empty() {
                    symbol.as_str().to_owned()
                } else {
                    format!("{symbol}.{}", super::super::member_path(fields.iter().map(String::as_str)))
                };
            }
            ir::ValueName::Unresolved => {}
        }
        // Nothing declares the name, so it is written as it stands: a hook's
        // generated trampoline, or a spelling the C build then rejects.
        let base = super::super::sanitize_identifier(first);
        if segments.len() == 1 {
            base
        } else {
            format!("{base}.{}", super::super::member_path(segments[1..].iter().map(String::as_str)))
        }
    }

    /// Renders a unary operator, wrapping signed negation through unsigned.
    pub(super) fn unary(&self, op: UnaryOp, operand: &Value, whole: &Value) -> String {
        let operand_c = self.value_text(operand);
        match op {
            UnaryOp::Not => format!("!({operand_c})"),
            UnaryOp::BitNot => {
                let ty = self.substitute(&whole.ty);
                let ty = if scalar_of(&ty).is_none() {
                    self.resolved_value_ty(operand)
                } else {
                    ty
                };
                match scalar_of(&ty) {
                    Some(scalar)
                        if !is_signed_scalar(scalar)
                            && !matches!(scalar, ScalarType::Bool) =>
                    {
                        format!(
                            "({})(~({})({operand_c}))",
                            c_type(&ty, self.types),
                            unsigned_c(scalar)
                        )
                    }
                    _ => format!("~({operand_c})"),
                }
            }
            UnaryOp::Neg => {
                let ty = self.substitute(&whole.ty);
                let ty = if scalar_of(&ty).is_none() {
                    self.resolved_value_ty(operand)
                } else {
                    ty
                };
                match scalar_of(&ty) {
                    Some(scalar) if is_signed_scalar(scalar) => {
                        let unsigned = unsigned_scalar(scalar);
                        format!("({})(-({}){operand_c})", c_type(&ty, self.types), unsigned_c(unsigned))
                    }
                    Some(scalar) => format!(
                        "({})(-({})({operand_c}))",
                        c_type(&ty, self.types),
                        unsigned_c(scalar)
                    ),
                    _ => format!("-({operand_c})"),
                }
            }
            UnaryOp::AddressOf => format!("&({operand_c})"),
            UnaryOp::Deref => format!("*({operand_c})"),
            UnaryOp::PreIncrement => format!("++({operand_c})"),
            UnaryOp::PreDecrement => format!("--({operand_c})"),
            UnaryOp::PostIncrement => format!("({operand_c})++"),
            UnaryOp::PostDecrement => format!("({operand_c})--"),
        }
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

    /// Renders the null literal for a value of `ty`.
    ///
    /// A pointer-like type spells null as `NULL` (or the profile's zero), but a
    /// view is an emitted pointer-and-length struct, so its empty state is the
    /// zero struct; `NULL` would not type-check against it. On the profiles
    /// whose null literal is the integer constant, a pointer destination takes
    /// its own pointer cast: a conditional whose arms are both the bare
    /// constant types as `int`, and the store to the pointer fails the
    /// compiler's `-Werror=int-conversion`.
    pub(in crate::codegen) fn null_value(&self, ty: &Ty) -> String {
        let ty = self.substitute(ty);
        if let Some(helper) = zero_view_helper(&ty) {
            // A view's empty state is its zero value; the helper is emitted
            // with the view typedefs so no compound literal is needed.
            format!("{helper}()")
        } else if self.null_literal() == "0"
            && matches!(ty.kind, TyKind::CString | TyKind::Raw(_))
        {
            format!("({})0", c_type(&ty, self.types))
        } else {
            self.null_literal().to_owned()
        }
    }

    /// Renders one conditional arm, giving a null arm the result's empty value.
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
    pub(in crate::codegen) fn conditional_arm(&self, value: &Value, result: &Ty) -> String {
        // A null-shaped arm carries no computed value: the arm takes the
        // result's own empty value exactly as the null literal does.
        if matches!(value.kind, ValueKind::Null) || self.carries_null_shape(value) {
            return self.null_value(result);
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
            return format!(
                "({} ? {} : {})",
                bridge_text(&self.conditional_value(condition)),
                self.conditional_arm(then_value, &nested),
                self.conditional_arm(else_value, &nested)
            );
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
        let text = bridge_text(&self.conditional_value(value));
        let text = self.widen_text_view(text, &value_ty, result);
        // A text view's pointer member arm at a raw result spells the
        // sanctioned cast, exactly as a store does.
        if self.raw_text_view_pointer(value, result) {
            return format!("(u8 *)({text})");
        }
        text
    }

    /// Renders a null test on a struct-typed view, when the pair is one.
    ///
    /// A view is an emitted pointer-and-length struct, so C cannot compare it
    /// with a null pointer directly; the test reads its `ptr` member instead.
    /// Returns `None` when the comparison is not a view-to-null equality test.
    pub(super) fn view_null_test(&self, op: BinaryOp, left: &Value, right: &Value) -> Option<String> {
        if !matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            return None;
        }
        let token = if matches!(op, BinaryOp::Eq) { "==" } else { "!=" };
        let view = match (&left.kind, &right.kind) {
            // Two null literals carry no view value whose member could be
            // read, so they keep the plain pointer comparison.
            (ValueKind::Null, ValueKind::Null) => {
                return Some(format!(
                    "({} {token} {})",
                    self.null_literal(),
                    self.null_literal()
                ));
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
                let null_text = self.value_text(null_side);
                let view_text = self.value_text(view);
                return Some(format!("({null_text} {token} ({view_text}).ptr)"));
            }
        };
        let ty = self.substitute(&view.ty);
        if !is_struct_view(&ty) {
            return None;
        }
        let text = self.value_text(view);
        Some(format!("(({text}).ptr {token} {})", self.null_literal()))
    }

    /// Renders a binary operator with the wrapping and masking strategy.
    pub(super) fn binary(&self, op: BinaryOp, left: &Value, right: &Value, whole: &Value) -> String {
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
            let left_c = self.value_text(left);
            return format!("((void)({left_c}), ({})0)", c_type(&ty, self.types));
        }
        if let Some(test) = self.view_null_test(op, left, right) {
            return test;
        }
        let left_c = self.value_text(left);
        let right_c = self.value_text(right);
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
        if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
            if let Some(scalar) = scalar_of(&ty) {
                let mask = scalar_bits(scalar).saturating_sub(1);
                let count = format!("({right_c} & {mask})");
                // A signed left shift into the sign bit is undefined, so `<<`
                // runs on an unsigned operand and is cast back. A signed `>>`
                // stays signed: the specification defines it as arithmetic, and
                // masking the count already keeps the shift well-defined.
                if matches!(op, BinaryOp::Shl) && is_signed_scalar(scalar) {
                    let unsigned = unsigned_c(unsigned_scalar(scalar));
                    return format!("({})(({}){left_c} << {count})", c_type(&ty, self.types), unsigned);
                }
                let operator = if matches!(op, BinaryOp::Shl) { "<<" } else { ">>" };
                // A narrow shift keeps the left operand's type, so the result
                // wraps at that width. A C shift promotes a `u8`/`u16` left
                // operand to `int`; the outer cast restores the declared width.
                // A 32-bit shift already runs at its declared width.
                if matches!(op, BinaryOp::Shl)
                    && scalar_bits(scalar) < 32
                    && !matches!(scalar, clc_front::backend::ast::ScalarType::Bool)
                {
                    return format!(
                        "({})({left_c} {operator} {count})",
                        c_type(&ty, self.types)
                    );
                }
                return format!("({left_c} {operator} {count})");
            }
        }
        if matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul) {
            if let Some(scalar) = scalar_of(&ty) {
                let operator = match op {
                    BinaryOp::Add => "+",
                    BinaryOp::Sub => "-",
                    BinaryOp::Mul => "*",
                    _ => unreachable!(),
                };
                if is_signed_scalar(scalar) {
                    // A signed narrow result also runs through `unsigned int`.
                    // The same-width `u8`/`u16` spelling would promote to
                    // `int`, and `i16 * i16` can overflow that (for example
                    // `(-24297) * (-13051)`). `unsigned int` is defined for
                    // every 8/16-bit product; the outer signed cast restores
                    // the declared type. A 32-bit result keeps its existing
                    // `u32` spelling.
                    if scalar_bits(scalar) < 32 {
                        return format!(
                            "({})((unsigned int){left_c} {operator} (unsigned int){right_c})",
                            c_type(&ty, self.types)
                        );
                    }
                    let unsigned = unsigned_c(unsigned_scalar(scalar));
                    return format!(
                        "({})(({}){left_c} {operator} ({}){right_c})",
                        c_type(&ty, self.types),
                        unsigned,
                        unsigned
                    );
                }
                // An unsigned narrow result also needs the declared-width
                // wrap: `u8 + u8` promotes to `int`, and `u16 * u16` overflows
                // `int`. Compute in `unsigned int` (defined for every 16-bit
                // product) and cast back to the result type. A 32-bit result
                // already runs in `unsigned int` and keeps its spelling.
                if scalar_bits(scalar) < 32
                    && !matches!(scalar, clc_front::backend::ast::ScalarType::Bool)
                {
                    return format!(
                        "({})((unsigned int){left_c} {operator} (unsigned int){right_c})",
                        c_type(&ty, self.types)
                    );
                }
            }
        }
        binary_text(op, left_c, right_c)
    }
}
