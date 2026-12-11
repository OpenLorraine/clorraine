//! Declaration checking for structs, enums, and module-level bindings.
//!
//! These checks are mostly one-shot: a declaration is validated where it is
//! read, not while a body is walked. Struct fields reject a view — a `str` or a
//! slice — and require at least one field; an enum needs an integer backing type
//! and constant member values; a module-level `const` initializer must fold while
//! a module-level `let` may be computed at run time. The same pass validates the
//! constant-shaped parts of every type, such as array extents and the type
//! arguments of a generic struct.

use crate::ast::{EnumDecl, Expr, ExprKind, IntrinsicArg, ScalarType, StructDecl, TemplatePiece, Type, TypeKind};
use crate::borrow::is_nullable_capable;
use crate::load::DeclKind;
use crate::span::Span;
use crate::types::facts::cycles::CycleKind;
use crate::types::{int_fits, integer_scalar, resolve_ty_with, Ty, TyKind};

use super::Checker;

impl Checker<'_, '_> {
    /// Checks a struct declaration.
    ///
    /// A struct must declare at least one field and no field may be a view: a
    /// `str` or a slice borrows storage owned elsewhere, so a struct that stored
    /// one could outlive it. `static str` is a literal, `cstring` is an FFI
    /// pointer, and a fixed array is owned, so all three stay allowed. A generic
    /// struct may be exported so another module can instantiate it; only a
    /// generic function is rejected under `E10302`. A `volatile` field is
    /// accepted here; the overlay ban is enforced where a value is built.
    pub(super) fn check_struct(&mut self, decl: &StructDecl) {
        if decl.fields.is_empty() {
            self.error(
                "E10206",
                format!("struct '{}' declares no fields", decl.name),
                "add a field; C99 has no empty structs",
                decl.span,
            );
        }
        self.check_struct_size(decl);
        self.set_type_params(decl.type_params.iter().map(|p| p.name.clone()).collect());
        for field in &decl.fields {
            let ty = self.resolve_type(&field.ty);
            self.check_nullable_type(&ty, field.name_span);
            if matches!(ty.kind, TyKind::Str) || ty.is_slice() {
                self.error(
                    "E10205",
                    format!("view-typed field '{}' is not allowed", field.name),
                    "store an owner, or `static str` for literals",
                    field.name_span,
                );
            }
        }
        self.check_by_value_recursion(decl);
        self.set_type_params(Vec::new());
    }

    /// Reports a struct that contains itself by value, or whose by-value
    /// instances grow without bound.
    ///
    /// A by-value cycle has no finite size. It is reported once, at its first
    /// struct in source order: `E10228` with the path of one cycle when it
    /// comes back to the same type, `E10305` when its type arguments grow at
    /// every turn. A struct outside every cycle whose field builds an instance
    /// past the instance bounds within the growth window reports `E10305` at
    /// that field's type. A duplicate declaration the table does not keep is
    /// not checked.
    fn check_by_value_recursion(&mut self, decl: &StructDecl) {
        if !self.table.keeps_struct_declared_at(&decl.name, decl.name_span) {
            return;
        }
        if let Some(report) = self.cycles.report_at(&decl.name) {
            match &report.kind {
                CycleKind::ContainsItself(path) => {
                    let path: Vec<String> = path.iter().map(|hop| format!("'{hop}'")).collect();
                    self.error(
                        "E10228",
                        format!("struct '{}' contains itself by value through {}", decl.name, path.join(", ")),
                        "store the link behind a raw pointer or a Box<T>? field",
                        decl.name_span,
                    );
                }
                CycleKind::Grows => self.error(
                    "E10305",
                    format!("instantiation of '{}' is recursive beyond the limit", decl.name),
                    "break the recursion with a `raw` pointer",
                    decl.name_span,
                ),
            }
            return;
        }
        if self.cycles.contains(&decl.name) {
            return;
        }
        if let Some(position) = self.growth.field_past_bounds(self.table, &decl.name) {
            if let Some(field) = decl.fields.get(position) {
                self.error(
                    "E10305",
                    format!("instantiation of '{}' is recursive beyond the limit", decl.name),
                    "break the generic recursion",
                    field.ty.span,
                );
            }
        }
    }

    /// Reports `E11202` at a struct declaration that is larger than any
    /// profile can hold.
    ///
    /// A struct that is too large only because a field's own type is too large
    /// is left to that field: the field's written array or instance, or the
    /// struct declaration it names, carries the one report.
    fn check_struct_size(&mut self, decl: &StructDecl) {
        // A duplicate name keeps one declaration in the table; another
        // declaration of the name is not the one measured.
        if !decl.type_params.is_empty() || !self.table.keeps_struct_declared_at(&decl.name, decl.name_span) {
            return;
        }
        let ty = Ty::struct_(decl.name.clone());
        let Some(size) = self.table.too_large(&ty) else {
            return;
        };
        let fields = self.table.struct_fields(&decl.name).unwrap_or(&[]);
        if fields.iter().any(|(_, field)| self.table.too_large(field).is_some()) {
            return;
        }
        self.report_too_large(&ty, size, decl.name_span);
    }

    /// Reports `E11202` once at each array or generic instance written in
    /// `ty` that is too large on its own; returns true when `resolved`, the
    /// same type resolved, is too large.
    ///
    /// A node is too large on its own when none of its parts is: an array
    /// whose element is too large, an instance with a too-large argument, and
    /// an instance of a declaration with a field too large whatever the
    /// arguments are left to that part, which carries the report. A named
    /// struct is never reported where it is used, because its declaration
    /// carries the report. A pointee, a box element, and a function signature
    /// are checked as written types of their own; they do not make the
    /// pointer, box, or function too large.
    pub(super) fn check_written_size(&mut self, ty: &Type, resolved: &Ty) -> bool {
        let mut part_too_large = false;
        match (&ty.kind, &resolved.kind) {
            (TypeKind::Array { element, .. }, TyKind::Array { element: inner, .. }) => {
                part_too_large = self.check_written_size(element, inner);
            }
            (TypeKind::Raw(inner), TyKind::Raw(pointee)) => {
                self.check_written_size(inner, pointee);
            }
            (TypeKind::Function { params, returns }, TyKind::Func(signature)) => {
                for (param, resolved) in params.iter().zip(&signature.params) {
                    self.check_written_size(&param.ty, &resolved.ty);
                }
                self.check_written_size(returns, &signature.returns);
            }
            (TypeKind::Named { args, .. }, TyKind::Struct(name, resolved_args)) => {
                for (arg, resolved) in args.iter().zip(resolved_args) {
                    part_too_large |= self.check_written_size(arg, resolved);
                }
                let declared = self.table.struct_fields(name).unwrap_or(&[]);
                part_too_large |= declared.iter().any(|(_, field)| self.table.too_large(field).is_some());
            }
            (TypeKind::Named { args, .. }, TyKind::Box(element)) => {
                if let [arg] = args.as_slice() {
                    self.check_written_size(arg, element);
                }
            }
            _ => {}
        }
        let Some(size) = self.table.too_large(resolved) else {
            return false;
        };
        let written = match &resolved.kind {
            TyKind::Array { .. } => !resolved.is_slice(),
            TyKind::Struct(_, args) => !args.is_empty(),
            _ => false,
        };
        if written && !part_too_large && !self.size_reports.contains(&ty.span) {
            self.size_reports.push(ty.span);
            self.report_too_large(resolved, size, ty.span);
        }
        true
    }

    /// Reports `E11202` once at an array or struct literal whose type is too
    /// large on its own, wherever the literal stands; a literal whose type
    /// mentions a type parameter is recorded for the per-instance audit.
    ///
    /// The literal builds a value of that type even when no binding or field
    /// writes the type, so the type is judged where it is built. A literal
    /// whose type is exactly the `expected` type of its context
    /// (`let x: u32[536870912] = [; 0];`) takes it from a written type, which
    /// carries the report.
    pub(super) fn check_literal_size(&mut self, ty: &Ty, expected: Option<&Ty>, span: Span) {
        if expected == Some(ty) {
            return;
        }
        if crate::types::contains_param(ty) {
            self.record_opaque_size(ty, span, false);
            return;
        }
        let Some(size) = too_large_on_its_own(self.table, ty) else {
            return;
        };
        if !self.size_reports.contains(&span) {
            self.size_reports.push(span);
            self.report_too_large(ty, size, span);
        }
    }

    /// Records a literal (`written` false) or a written type (`written` true)
    /// in a generic function whose type mentions a type parameter, so each
    /// instance measures it; outside a function nothing is recorded.
    pub(super) fn record_opaque_size(&mut self, ty: &Ty, span: Span, written: bool) {
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.opaque_sizes.push(super::OpaqueSize {
            function,
            span,
            ty: ty.clone(),
            written,
            profile: self.profile.name(),
        });
    }

    /// Reports `E11202` for `ty` with its size.
    fn report_too_large(&mut self, ty: &Ty, size: usize, span: Span) {
        self.error(
            "E11202",
            format!(
                "type '{}' is too large for profile '{}' ({size} bytes)",
                ty.display(),
                self.profile.name()
            ),
            "split the data or allocate it at run time",
            span,
        );
    }

    /// Checks an enum declaration.
    ///
    /// The backing type must be an integer, and each explicit member value
    /// must be a constant expression that fits the backing type.
    pub(super) fn check_enum(&mut self, decl: &EnumDecl) {
        let backing = self.resolve_type(&decl.backing);
        self.check_nullable_type(&backing, decl.backing.span);
        if !backing.is_unknown() && !backing.is_param() && !backing.is_integer() {
            self.error(
                "E10211",
                "enum backing type must be an integer type",
                "use `i8`-`u32`, `usize`, or `isize`",
                decl.backing.span,
            );
        }
        for member in &decl.members {
            let Some(value) = &member.value else {
                continue;
            };
            if self.reject_constant_enum_path(value) {
                continue;
            }
            self.require_constant(value, integer_scalar(&backing));
            // An explicit value is checked here independently of later
            // members: a later non-integer member must not hide an earlier
            // out-of-range value. The enum member policy is the target ABI,
            // so the extent folder supplies the same `sizeof` layout the
            // emitted value and the walk use.
            if let TyKind::Scalar(scalar) = backing.kind {
                if let Some(folded) = self.extent_folder.integer_in(value, &backing) {
                    if !int_fits(folded, scalar) {
                        self.error(
                            "E10202",
                            format!("literal does not fit '{}'", backing.display()),
                            "use a wider type or a hex/binary form",
                            value.span,
                        );
                    }
                }
            }
        }
        // Every auto-incremented member must also fit the backing type. The
        // shared walk computes the sequence once; explicit members were
        // checked above, so only the implicit values are checked here.
        if let Some(values) = self.folder.enum_member_values(&decl.name) {
            if let TyKind::Scalar(scalar) = backing.kind {
                for (member, (_, value)) in decl.members.iter().zip(values.iter()) {
                    if member.value.is_some() {
                        continue;
                    }
                    if !int_fits(*value, scalar) {
                        self.error(
                            "E10202",
                            format!("literal does not fit '{}'", backing.display()),
                            "use a wider type or a hex/binary form",
                            member.name_span,
                        );
                    }
                }
            }
        }
    }

    /// Checks a module-level `let` or `const`.
    ///
    /// `constant` is true for a `const`, whose initializer is a constant
    /// context; a `let` initializer is computed at run time and is not.
    /// `name_span` is where a nullable declared type reports, matching the
    /// ownership stage's declaration check.
    pub(super) fn check_global(
        &mut self,
        declared: &Type,
        value: &Expr,
        constant: bool,
        name_span: Span,
    ) {
        let ty = self.resolve_type(declared);
        self.check_nullable_type(&ty, name_span);
        self.check_overlay_value(&ty, declared.span);
        // A module `const` initializer is the one constant context; a
        // module-level `let` is a runtime position.
        let saved_const_context = self.in_const_context;
        self.in_const_context = constant;
        if constant {
            self.require_constant(value, integer_scalar(&ty));
        }
        self.check_into_slot(value, &ty);
        self.in_const_context = saved_const_context;
    }

    /// Reports the constant folder's diagnostic (`E10224`, `E10223`, `E10202`,
    /// or the staged `E90006` for `embed`) when an expression is not foldable at
    /// the width of its constant context.
    ///
    /// A part that is not constant can already have reported at the same
    /// place: an inner extent of a `sizeof` operand is checked as a type,
    /// then again as the part that keeps the whole expression from folding.
    /// The same report at the same place is kept once.
    pub(super) fn require_constant(&mut self, expr: &Expr, context: Option<ScalarType>) {
        let mark = self.diagnostics.items().len();
        self.folder.require_at(expr, context, self.diagnostics);
        self.diagnostics.dedupe_from(mark);
    }

    /// Checks enum paths in fold-only expressions before trusting their
    /// values. The folder can recognize a member at the last segment even
    /// when the path already passed one.
    fn reject_constant_enum_path(&mut self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Qualified(name) => {
                !self.constant_path_resolves(&name.segments, false)
                    && self.reject_enum_continuation(&name.segments, name.span).is_some()
            }
            ExprKind::Member { base, name } => {
                if self.reject_constant_enum_path(base) {
                    return true;
                }
                let ExprKind::Qualified(path) = &super::ops::unwrap_unsafe(base).kind else {
                    return false;
                };
                if self.constant_path_resolves(&path.segments, false) {
                    return false;
                }
                let mut segments = path.segments.clone();
                segments.push(name.clone());
                self.reject_enum_continuation(&segments, expr.span).is_some()
            }
            ExprKind::Unsafe(operand) | ExprKind::Unary { operand, .. } => {
                self.reject_constant_enum_path(operand)
            }
            ExprKind::Binary { left, right, .. }
            | ExprKind::Assign { target: left, value: right, .. }
            | ExprKind::Index { base: left, index: right } => {
                self.reject_constant_enum_path(left) || self.reject_constant_enum_path(right)
            }
            ExprKind::Conditional { condition, then_value, else_value } => {
                self.reject_constant_enum_path(condition)
                    || self.reject_constant_enum_path(then_value)
                    || self.reject_constant_enum_path(else_value)
            }
            ExprKind::Call { callee, type_args, args } => {
                self.reject_constant_enum_receiver(callee)
                    || type_args.iter().any(|ty| self.reject_constant_type_enum_path(ty))
                    || args.iter().any(|arg| self.reject_constant_enum_path(&arg.value))
            }
            ExprKind::Cast { ty, value } | ExprKind::RawCast { ty, value } => {
                self.reject_constant_type_enum_path(ty) || self.reject_constant_enum_path(value)
            }
            ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
                IntrinsicArg::Expr(value) => self.reject_constant_enum_path(value),
                IntrinsicArg::Type(ty) => self.reject_constant_type_enum_path(ty),
            }),
            ExprKind::ArrayLiteral { elements, fill } => elements
                .iter()
                .chain(fill.as_deref())
                .any(|element| self.reject_constant_enum_path(element)),
            ExprKind::StructLiteral { type_args, fields, .. } => {
                type_args.iter().any(|ty| self.reject_constant_type_enum_path(ty))
                    || fields.iter().any(|field| self.reject_constant_enum_path(&field.value))
            }
            ExprKind::Template(pieces) => pieces.iter().any(|piece| {
                matches!(piece, TemplatePiece::Placeholder(value) if self.reject_constant_enum_path(value))
            }),
            // A lambda body names bindings in its own scope, and the folder
            // does not evaluate it.
            ExprKind::Lambda { .. } | ExprKind::Name(_) | ExprKind::Int(..) | ExprKind::Float(_)
            | ExprKind::Char(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Null
            | ExprKind::Error => false,
        }
    }

    /// True when ordinary qualified lookup has a declaration to judge
    /// before the enum path. Global bindings use visibility; a qualified
    /// function reaches its signature directly. A call-only declaration
    /// takes precedence as a callee only when the call checker handles it.
    fn constant_path_resolves(&self, segments: &[String], called: bool) -> bool {
        if self.module_path_binding(segments).is_some() {
            return true;
        }
        let Some((name, module)) = segments.split_last() else {
            return false;
        };
        if module.is_empty() {
            return false;
        }
        let module = module.join(".");
        if self.table.function(&module, name).is_some() {
            return true;
        }
        match self.qualified_decl_kind(&module, name) {
            Some(DeclKind::Ffi) => !called || self.qualified_ffi_signature(&module, name).is_some(),
            Some(DeclKind::Intrinsic) => {
                !called || matches!(name.as_str(), "len" | "slice" | "rawSlice" | "rawStr" | "boxAlloc")
            }
            Some(DeclKind::Struct | DeclKind::Enum | DeclKind::Handle) => {
                called || module == self.module.name || self.loaded.module_exports(&module, name)
            }
            _ => false,
        }
    }

    /// Checks the receiver in a folded argument without treating the called
    /// name as another segment of the receiver's value path.
    fn reject_constant_enum_receiver(&mut self, callee: &Expr) -> bool {
        match &callee.kind {
            ExprKind::Qualified(path) => {
                let Some((_, receiver)) = path.segments.split_last() else {
                    return false;
                };
                !self.constant_path_resolves(&path.segments, true)
                    && self.module_path_binding(receiver).is_none()
                    && self.reject_enum_continuation(receiver, path.span).is_some()
            }
            ExprKind::Member { base, .. } => self.reject_constant_enum_path(base),
            _ => self.reject_constant_enum_path(callee),
        }
    }

    /// Walks the constant extents inside a type measured by the folder,
    /// without retyping the measured expression or changing its fold policy.
    fn reject_constant_type_enum_path(&mut self, ty: &Type) -> bool {
        match &ty.kind {
            TypeKind::Array { element, extents } => {
                self.reject_constant_type_enum_path(element)
                    || extents.iter().filter_map(|extent| extent.size.as_ref())
                        .any(|size| self.reject_constant_enum_path(size))
            }
            TypeKind::Raw(inner) => self.reject_constant_type_enum_path(inner),
            TypeKind::Named { args, .. } => {
                args.iter().any(|argument| self.reject_constant_type_enum_path(argument))
            }
            TypeKind::Function { params, returns } => {
                params.iter().any(|param| self.reject_constant_type_enum_path(&param.ty))
                    || self.reject_constant_type_enum_path(returns)
            }
            _ => false,
        }
    }

    /// Validates the constant-shaped parts of a type.
    ///
    /// An array extent must fold at `usize` width and be greater than zero,
    /// only the outermost extent of a multi-dimensional type may be omitted,
    /// and a generic struct's type argument count must match its declaration.
    ///
    /// Returns false when an extent is present but not constant; the caller
    /// then treats the whole type as opaque so the reported `E10224` does not
    /// cascade into array-literal or bounds errors.
    pub(super) fn validate_type(&mut self, ty: &Type) -> bool {
        self.validate_type_at(ty, false)
    }

    /// Reports `E10011` when a declared type carries `?` but cannot be empty.
    ///
    /// The declaration sites report here as well as in the ownership stage:
    /// the ownership stage runs only on a program whose type pass is clean, so
    /// a nested type-argument report would otherwise hide the declaration
    /// reports of the same program. The span is the declaration's own name
    /// span, so the site matches the ownership check exactly.
    pub(super) fn check_nullable_type(&mut self, ty: &Ty, span: Span) {
        self.check_nullable_type_shallow(ty, span);
        // A declared type can carry a function signature, a fixed-array
        // element, a raw pointee, or a struct argument. Every nested node
        // faces the same rule, so `func(i32?)` and `Box<i32?>` report too.
        match &ty.kind {
            TyKind::Array { element, .. } | TyKind::Raw(element) => {
                self.check_nullable_type(element, span);
            }
            TyKind::Func(signature) => {
                for param in &signature.params {
                    self.check_nullable_type(&param.ty, span);
                }
                self.check_nullable_type(&signature.returns, span);
            }
            _ => {}
        }
    }

    /// Reports one nullable node without walking its children.
    ///
    /// The type-argument walk visits every node itself, so it uses this form to
    /// keep one report per offending node.
    fn check_nullable_type_shallow(&mut self, ty: &Ty, span: Span) {
        if !ty.nullable || is_nullable_capable(ty) {
            return;
        }
        let base = Ty {
            kind: ty.kind.clone(),
            nullable: false,
        };
        self.error(
            "E10011",
            format!("nullable type is not allowed on '{}'", base.display()),
            "`?` applies to handles, `raw`, `cstring`, and views",
            span,
        );
    }

    /// Validates a type written in a type-argument position.
    ///
    /// A type argument may name a nullable scalar or any other non-capable
    /// type, and no declaration check sees it there: the declaration checks
    /// own a parameter, return, binding, global, or field as a whole. Every
    /// node inside the argument subtree is therefore checked against the
    /// nullability rule, and each offending node reports once at its own span.
    /// A nullable handle, `raw`, `cstring`, or view stays legal.
    pub(super) fn validate_type_argument(&mut self, ty: &Type) -> bool {
        self.validate_type_at(ty, true)
    }

    /// The shared type validation, marked with the position it sits at.
    ///
    /// `argument` marks a node inside a type argument; only there the
    /// nullability rule is applied, so a declared binding or field keeps the
    /// single report its own check produces.
    fn validate_type_at(&mut self, ty: &Type, argument: bool) -> bool {
        let mut valid = true;
        if argument {
            // Classifying a nullable node needs its resolved shape: a handle,
            // `raw`, `cstring`, or view can be empty, a scalar, `bool`, enum,
            // or fixed array cannot.
            let resolved = {
                let table = self.table;
                let type_params = &self.type_params;
                let folder = &mut self.extent_folder;
                resolve_ty_with(ty, type_params, table, &mut |expr| {
                    folder.integer_at(expr, Some(ScalarType::Usize))
                })
            };
            self.check_nullable_type_shallow(&resolved, ty.span);
        }
        match &ty.kind {
            TypeKind::Array { element, extents } => {
                if !self.validate_type_at(element, argument) {
                    valid = false;
                }
                for (index, extent) in extents.iter().enumerate() {
                    match &extent.size {
                        Some(size) => {
                            if self.reject_constant_enum_path(size) {
                                valid = false;
                                continue;
                            }
                            let folded = self.folder.integer_at(size, Some(ScalarType::Usize));
                            match folded {
                                Some(_) if self.table.extent_unfolded(size) => {
                                    // The table left this field's or
                                    // global's extent unfolded because it
                                    // depends on itself; a fold here measures
                                    // around that cycle, so trusting it would
                                    // give the field a length the table does
                                    // not have.
                                    crate::consts::report_not_constant(size.span, self.diagnostics);
                                    valid = false;
                                }
                                Some(value) => {
                                    if value <= 0 {
                                        self.error(
                                            "E10226",
                                            "array extent must be greater than zero",
                                            "use a positive extent",
                                            extent.span,
                                        );
                                    }
                                }
                                None => {
                                    self.require_constant(size, Some(ScalarType::Usize));
                                    valid = false;
                                }
                            }
                        }
                        None if index > 0 => {
                            self.error(
                                "E10220",
                                "only the outermost extent may be omitted",
                                "write every inner extent",
                                extent.span,
                            );
                        }
                        None => {}
                    }
                }
            }
            TypeKind::Raw(inner) => {
                if !self.validate_type_at(inner, argument) {
                    valid = false;
                }
            }
            TypeKind::Function { params, returns } => {
                for param in params {
                    if !self.validate_type_at(&param.ty, argument) {
                        valid = false;
                    }
                }
                if !self.validate_type_at(returns, argument) {
                    valid = false;
                }
            }
            TypeKind::Named { name, args } => {
                for arg in args {
                    if !self.validate_type_at(arg, true) {
                        valid = false;
                    }
                }
                if let Some(last) = name.segments.last() {
                    if self.is_box_name(last) && self.builtin_box_active() && args.len() != 1 {
                        self.error(
                            "E10300",
                            format!(
                                "wrong number of type arguments for 'Box': expected 1, found {}",
                                args.len()
                            ),
                            "list one type argument",
                            ty.span,
                        );
                    }
                    if self.is_box_name(last) && self.builtin_box_active() && args.len() == 1 {
                        self.check_box_element(&args[0], ty.span);
                    }
                    if let Some(params) = self.table.struct_type_params(last) {
                        if self.is_box_name(last) && self.builtin_box_active() {
                            // The built-in meaning wins inside the library;
                            // a same-named user struct's parameter count does
                            // not apply to the library's own `Box<T>`.
                        } else if args.len() != params.len() {
                            self.error(
                                "E10300",
                                format!(
                                    "wrong number of type arguments for '{last}': expected {}, found {}",
                                    params.len(),
                                    args.len()
                                ),
                                "list all type arguments",
                                ty.span,
                            );
                        }
                    }
                }
            }
            TypeKind::Void
            | TypeKind::Scalar(_)
            | TypeKind::Str
            | TypeKind::CString
            | TypeKind::StaticStr
            | TypeKind::Error => {}
        }
        valid
    }

    /// Checks one `Box<T>` element for the shapes a box cannot own.
    ///
    /// A box owns its storage for an unbounded time, so a non-static view
    /// (`str`, `cstring`, a slice, a container of such views) could outlive its
    /// origin; an overlay describes memory the program does not own; a closure
    /// is ephemeral. `static str` stays allowed, matching the struct-field rule.
    /// The shared checker also follows struct fields after instance
    /// substitution, so a concrete `Box<str>` born from `Holder<str>` is caught.
    fn check_box_element(&mut self, arg: &Type, span: Span) {
        let resolved = {
            let table = self.table;
            let type_params = &self.type_params;
            let folder = &mut self.extent_folder;
            let module = self.module;
            crate::types::resolve_ty_with_alias(
                arg,
                type_params,
                table,
                &mut |expr| folder.integer_at(expr, Some(ScalarType::Usize)),
                &mut |name| module.import(name).map(|binding| binding.original.clone()),
                module.embedded && module.name == "std.mem",
            )
        };
        if let Some((code, message)) =
            crate::types::box_rule_violation(self.table, &Ty::boxed(resolved))
        {
            let help = match code {
                "E10227" => "box an owner, or use `static str` for literals",
                "E10207" => "access it through a `raw` pointer inside `unsafe`",
                _ => "use a storable type",
            };
            self.error(code, message, help, span);
        }
    }
}

/// The size of `ty` when it is too large for the profile on its own: an
/// array whose row fits, or a generic instance whose type arguments and
/// declared fields all fit.
///
/// A type whose row, type argument, or declared field is already too large
/// leaves the report to the part that builds or declares it (an inner
/// literal, a written argument, or the declaration), and a non-generic struct
/// is reported at its declaration, so each cause is reported once. Any other
/// type has no size report of its own here.
pub(crate) fn too_large_on_its_own(table: &crate::types::TypeTable, ty: &Ty) -> Option<usize> {
    let size = table.too_large(ty)?;
    let part_too_large = match &ty.kind {
        TyKind::Array { element, extents } if !ty.is_slice() => {
            let row = match extents.as_slice() {
                [_, rest @ ..] if !rest.is_empty() => Ty {
                    kind: TyKind::Array {
                        element: element.clone(),
                        extents: rest.to_vec(),
                    },
                    nullable: false,
                },
                _ => (**element).clone(),
            };
            table.too_large(&row).is_some()
        }
        TyKind::Struct(name, args) if !args.is_empty() => {
            let declared = table.struct_fields(name).unwrap_or(&[]);
            args.iter().any(|arg| table.too_large(arg).is_some())
                || declared.iter().any(|(_, field)| table.too_large(field).is_some())
        }
        _ => true,
    };
    (!part_too_large).then_some(size)
}
