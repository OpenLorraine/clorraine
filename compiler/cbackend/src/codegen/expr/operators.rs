//! Operators, literals, null tests, and move-out spellings.

use clc_front::backend::ast::{BinaryOp, ScalarType, UnaryOp};
use clc_front::backend::ir::{Place, Value, ValueKind};
use clc_front::backend::types::{is_signed_scalar, scalar_bits, Ty, TyKind};

use super::super::render::{binary_token, unsigned_c, unsigned_scalar};
use super::super::types::{c_type, is_struct_view, scalar_of, zero_view_helper};
use super::super::Emitter;

use super::constants::{array_param_zero_expr, constant_zero_value};

impl<'a> Emitter<'a> {
    /// Renders an integer literal with a suffix when it does not fit `int`.
    pub(super) fn int_literal(&self, value: u64, ty: &Ty) -> String {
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
            format!("{value}u")
        } else {
            format!("{value}")
        }
    }

    /// Renders a dotted name: an enum member, a function value, or a field path.
    pub(super) fn path(&self, segments: &[String]) -> String {
        let Some(first) = segments.first() else {
            return "0".to_owned();
        };
        let rest = segments[1..].join(".");
        // An enum member is its folded value, parenthesized so a negative
        // value stays one operand. The literal has the same C type and stays
        // an integer constant expression, so it serves a case label, an array
        // extent, and a static initializer alike.
        if let Some(info) = self.enums.get(first) {
            // A member the emitted enum does not hold (two modules declaring
            // enums of one name, which the emitter does not tell apart) is
            // written as a reserved name that nothing in the unit declares, so
            // the C build always fails instead of reading a plausible wrong
            // value, a same-named local, or a header macro.
            return match info.values.iter().find(|(member, _)| *member == rest) {
                Some((_, value)) => format!("({value})"),
                None => format!("__cl_undeclared_{first}_{rest}"),
            };
        }
        // A single-segment name that resolves to a function is a function
        // value: a bare identifier names the function (there is no `&`), so it
        // lowers to the emitted symbol, which decays to the C function pointer
        // the declared `func(...)` signature expects. A generic template is not
        // a value on its own, so an uninstantiated name keeps its spelling.
        if rest.is_empty() {
            if let Some(info) = self.resolve_function(first) {
                if info.decl.type_params.is_empty() {
                    return self.function_symbol(&info.module, &info.decl.name);
                }
            }
        }
        // A module-qualified function value names the module's emitted symbol,
        // exactly as the bare identifier does. The resolver has already typed
        // the value; the last segment is the declaration and the leading
        // segments are the module. A lexical binding of the head still shadows
        // the path, exactly as it does for a global binding.
        if !self.local_names.contains_key(first) && segments.len() >= 2 {
            if let Some(info) = self.resolve_function(&segments.join(".")) {
                if info.decl.type_params.is_empty() {
                    return self.function_symbol(&info.module, &info.decl.name);
                }
            }
        }
        // A name that is not a local names a module-level binding: the head
        // is the binding with its fields, or the leading segments are the
        // declaring module and the last segment is the binding. Either way
        // the read renders the mangled symbol, so a struct global's field
        // and a qualified binding resolve the same identity a bare imported
        // name does.
        if !self.local_names.contains_key(first) {
            if let Some((id, fields)) = self.global_binding_path(segments) {
                let symbol = self.global_symbol(&id.module, &id.name);
                return if fields.is_empty() {
                    symbol
                } else {
                    format!("{symbol}.{fields}")
                };
            }
        }
        let base = self
            .local_names
            .get(first)
            .cloned()
            .unwrap_or_else(|| super::super::sanitize_identifier(first));
        if rest.is_empty() {
            base
        } else {
            format!("{base}.{}", super::super::member_path(segments[1..].iter().map(String::as_str)))
        }
    }

    /// The module-level func-typed binding a call's callee name denotes.
    ///
    /// A callee spelled with its declaring module (`m2.pick`) names the
    /// binding exactly, so two same-named globals stay apart. A bare name is
    /// resolved the way a read is: the current module wins, and otherwise the
    /// name must be unique among the loaded modules, because taking one of
    /// several same-named bindings would silently reach the wrong one. A
    /// function the caller's module declares or one of its imports binds is
    /// the callee instead, and a module-level value that merely shares the
    /// name never shadows it.
    pub(in crate::codegen) fn func_global_binding(
        &self,
        callee: &str,
    ) -> Option<(clc_front::backend::ir::GlobalId, Ty)> {
        // A function the caller's module declares or one of its imports binds
        // is the callee: the call reaches the function's own symbol, and a
        // module-level value that merely shares the name never shadows it. A
        // function of that name elsewhere is not in scope, so it must not
        // displace the binding the caller's module or its import names.
        if self.function_in_scope(callee) {
            return None;
        }
        if let Some((module, name)) = callee.rsplit_once('.') {
            return self
                .globals
                .iter()
                .find(|(id, info)| {
                    id.module == module
                        && id.name == name
                        && matches!(self.substitute(&info.ty).kind, TyKind::Func(_))
                })
                .map(|(id, info)| (id.clone(), self.substitute(&info.ty)));
        }
        let same_module = self.globals.iter().find(|(id, info)| {
            id.name == callee
                && id.module == self.current_module
                && matches!(self.substitute(&info.ty).kind, TyKind::Func(_))
        });
        if let Some((id, info)) = same_module {
            return Some((id.clone(), self.substitute(&info.ty)));
        }
        let mut candidates = self.globals.iter().filter(|(id, info)| {
            id.name == callee && matches!(self.substitute(&info.ty).kind, TyKind::Func(_))
        });
        let (id, info) = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        Some((id.clone(), self.substitute(&info.ty)))
    }

    /// The module-level binding a dotted name names, with its field path
    /// already spelled as C members.
    ///
    /// A name whose head is a module-level binding names that binding with
    /// its fields (`h.call`); otherwise the leading segments spell the
    /// declaring module and the binding follows them (`spec.cri.globalcallee.g`,
    /// or a name the lowering already qualified with its module:
    /// `spec.cri.globalcallee.h.call`). A simple head prefers the current
    /// module, exactly as the name resolver does, and it is taken from another
    /// module only when exactly one module declares it; several same-named
    /// bindings with no module spelled leave the name unresolved rather than
    /// silently reading one of them.
    pub(super) fn global_binding_path(
        &self,
        segments: &[String],
    ) -> Option<(clc_front::backend::ir::GlobalId, String)> {
        let (first, rest) = segments.split_first()?;
        // The leading segments may spell the declaring module with the binding
        // after them, so a qualified name resolves the exact binding and the
        // segments after it are its fields. The longest module prefix wins,
        // and it wins over a value head of the same spelling (Ch 10 MOD-13).
        for split in (1..segments.len()).rev() {
            let module = segments[..split].join(".");
            let name = &segments[split];
            if let Some((id, _)) = self
                .globals
                .iter()
                .find(|(id, _)| id.module == module && &id.name == name)
            {
                return Some((
                    id.clone(),
                    super::super::member_path(segments[split + 1..].iter().map(String::as_str)),
                ));
            }
        }
        let head = |id: &clc_front::backend::ir::GlobalId| &id.name == first;
        if let Some((id, _)) = self
            .globals
            .iter()
            .find(|(id, _)| head(id) && id.module == self.current_module)
        {
            return Some((id.clone(), super::super::member_path(rest.iter().map(String::as_str))));
        }
        let mut candidates = self.globals.iter().filter(|(id, _)| head(id));
        let head_match = match candidates.next() {
            Some(found) => candidates.next().is_none().then_some(found),
            None => None,
        };
        if let Some((id, _)) = head_match {
            return Some((id.clone(), super::super::member_path(rest.iter().map(String::as_str))));
        }
        None
    }

    /// Renders a unary operator, wrapping signed negation through unsigned.
    pub(super) fn unary(&self, op: UnaryOp, operand: &Value, whole: &Value) -> String {
        let operand_c = self.value(operand);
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
        if self.is_prefilled_materialization(value) {
            return self.value(value);
        }
        // An arm whose effects run where it is evaluated keeps its guard
        // expression inside the arm, so the skipped path never runs it.
        if matches!(value.kind, ValueKind::DiscardThen { .. }) {
            return self.guarded_value(value);
        }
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
                self.guarded_value(condition),
                self.conditional_arm(then_value, &nested),
                self.conditional_arm(else_value, &nested)
            );
        }
        // A nullable owned arm keeps its nullness through the widening: the
        // guard reads the arm's place twice and selects the result's empty
        // view for a null handle. A fresh arm binds to a temporary before the
        // conditional's store instead, so only a place-rooted arm spells it.
        // The arm has no statement position for its operand guards, so they
        // ride inline, once, ahead of the test. The arm's type resolves
        // through the instance substitution, so a generic member read reaches
        // the nullness decision and the widening with its concrete type.
        let value_ty = self.resolved_value_ty(value);
        if let Some(guarded) = self.guarded_view_widening_inline(value, &value_ty, result) {
            return guarded;
        }
        let text = self.guarded_value(value);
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
                let null_text = self.value(null_side);
                let view_text = self.value(view);
                return Some(format!("({null_text} {token} ({view_text}).ptr)"));
            }
        };
        let ty = self.substitute(&view.ty);
        if !is_struct_view(&ty) {
            return None;
        }
        let text = self.value(view);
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
            // The dividend still evaluates first: a call in it must run once
            // before the fault. The comma expression keeps that order and
            // never spells the division the strict build rejects.
            // The divisor still evaluates after the dividend; its own guard
            // (an out-of-range float cast, for example) must run first so the
            // reported fault is E11212, not E11210.
            return format!(
                "((void)({}), (void)({}), cl_trap(\"E11210\", \"integer division by zero\"), 0)",
                self.value(left),
                self.guarded_value(right)
            );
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
        format!("({left_c} {} {right_c})", binary_token(op))
    }

    /// The move-out of a place as a comma-expression operand.
    ///
    /// A deferred `take` move-out must run inside the expression that
    /// evaluates a guarded operand, so the place is emptied with the same
    /// spelling `Statement::MoveOut` uses: a handle becomes `(place = NULL)`,
    /// every other type `(cl_zero(&place), 0)`. A fixed-array parameter walks
    /// its deepest elements, because `cl_zero` would take `sizeof` of the
    /// adjusted pointer.
    pub(in crate::codegen) fn move_zero_expr(&self, place: &Place) -> String {
        let c_name = self.place(place);
        // A place recorded in a generic body can carry the opaque type — a
        // deferred take's carrier, for example — so the emptying resolves it
        // through the place's own base and projections.
        let ty = self.resolved_place_ty(place);
        if self.is_array_param_place(place) {
            if let TyKind::Array { element, extents } = &ty.kind {
                let dims: Vec<usize> = extents.iter().filter_map(|extent| *extent).collect();
                let parts = array_param_zero_expr(&c_name, element, &dims);
                return format!("({})", parts.join(", "));
            }
        }
        self.move_zero_text_expr(&c_name, &ty)
    }

    /// The move-out of an already-rendered C lvalue as a comma operand.
    ///
    /// A deferred conditional store empties its chosen arm inside the store
    /// expression, where the source is already rendered and cannot be turned
    /// back into a place. The spelling matches [`Self::move_zero_expr`].
    pub(in crate::codegen) fn move_zero_text_expr(&self, c_name: &str, ty: &Ty) -> String {
        match &ty.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString => {
                format!("({c_name} = {})", self.null_literal())
            }
            // A call operand has a side effect, so a plain comma operand
            // carries it without an unused-value warning for either side.
            _ => format!("(cl_zero(&{c_name}))"),
        }
    }
}
