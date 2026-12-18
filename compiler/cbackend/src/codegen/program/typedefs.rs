//! Top-level collisions, typedefs, slice typedefs and slice type collection.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ast::{
    Expr, ExprKind, IntrinsicArg, Item,
    TemplatePiece,
};
use clc_front::backend::ir::{
    Origin, Statement, Terminator, Value, ValueKind, TemplatePart,
};
use clc_front::backend::profile::Profile;
use clc_front::backend::types::{resolve_ty_folded, Ty};

use super::super::types::{
    collect_slice_types, declarator, innermost_is_struct, pointer_to_array_declarator,
};
use super::super::{Emitter, FuncInfo};

impl<'a> Emitter<'a> {
    /// Reports a same-named generic function declared in more than one module.
    ///
    /// A generic instance is named `cl_<name>__<typekey>` without a module
    /// qualifier, so two modules that declare a generic of the same name would
    /// bind one emitted symbol and silently miscompile. The collision is not
    /// guessed away: it is reported as a duplicate declaration, which stops the
    /// build before any C is written. A name declared once is unaffected.
    pub(in crate::codegen) fn report_generic_collisions(&mut self) {
        let mut names: BTreeSet<String> = BTreeSet::new();
        for (_, name, _) in self.instance_bodies() {
            names.insert(name.to_owned());
        }
        for name in names {
            let mut matches: Vec<&FuncInfo<'a>> = self
                .functions
                .values()
                .filter(|info| info.decl.name == name)
                .collect();
            if matches.len() < 2 {
                continue;
            }
            // The function table is ordered by module name, so the second entry
            // is the later module; reporting on it is deterministic.
            let colliding = matches.remove(1);
            self.reports.push(
                clc_front::backend::diag::Diagnostic::error(
                    "E11101",
                    format!(
                        "duplicate declaration of '{name}' in module '{}'",
                        colliding.module
                    ),
                    colliding.decl.name_span,
                )
                .with_help("rename one declaration; generic instances share one symbol"),
            );
        }
    }

    /// Writes the comment header. No timestamp or host path appears.
    pub(in crate::codegen) fn emit_header(&mut self) {
        self.push("/* clorraine generated C - do not edit */");
        self.push("");
    }

    /// Writes the fixed-width typedefs and the built-in view structs.
    ///
    /// The Clorraine fixed-width scalars are always declared because no target
    /// header provides them. The AmigaOS ABI typedefs (`BPTR`, `LONG`, and the
    /// rest) are declared for the host and freestanding profiles: the
    /// hosted-amiga shim includes `exec/types.h`, which already declares them,
    /// and re-declaring a typedef with a different underlying type is an error
    /// under `-std=c99`. The freestanding shim includes no header, so the
    /// emitted prototypes need these typedefs.
    pub(in crate::codegen) fn emit_typedefs(&mut self) {
        self.push("typedef signed char i8;");
        self.push("typedef short i16;");
        self.push("typedef int i32;");
        self.push("typedef unsigned char u8;");
        self.push("typedef unsigned short u16;");
        self.push("typedef unsigned int u32;");
        self.push("typedef unsigned int usize;");
        self.push("typedef int isize;");
        self.push("");
        if matches!(self.profile, Profile::Freestanding) {
            // The no-libc stance includes no header, so the boolean type the
            // emitted signatures spell is defined here: one byte, matching
            // the compiler's `bool`.
            self.push("typedef unsigned char bool;");
            self.push("");
        }
        if matches!(self.profile, Profile::Host | Profile::Freestanding) {
            self.push("typedef void *BPTR;");
            self.push("typedef void *APTR;");
            self.push("typedef char *STRPTR;");
            self.push("typedef signed char BYTE;");
            self.push("typedef short WORD;");
            self.push("typedef int LONG;");
            self.push("typedef unsigned char UBYTE;");
            self.push("typedef unsigned short UWORD;");
            self.push("typedef unsigned int ULONG;");
            self.push("typedef int BOOL;");
            self.push("");
        }
        self.push("typedef void *ClString;");
        self.push("");
        self.push("typedef struct { const u8 *ptr; usize len; } ClStr;");
        self.push("static inline ClStr cl_str(const char *text)");
        self.push("{");
        self.push("    ClStr value;");
        self.push("    value.ptr = (const u8 *)text;");
        self.push("    value.len = (usize)strlen(text);");
        self.push("    return value;");
        self.push("}");
        self.push("");
        // The implicit `String`-to-`str` widening views an owned string's
        // bytes through the shim accessors. The emitter declares both here so
        // the helper is self-contained: a program can format a `String` with
        // the compiler-known `text` without importing the text module, and a
        // duplicate compatible prototype is legal C when it does import it.
        self.push("APTR cl_string_ptr(ClString);");
        self.push("ULONG cl_string_len(ClString);");
        self.push("static inline ClStr cl_string_view(ClString string)");
        self.push("{");
        self.push("    ClStr view;");
        self.push("    view.ptr = (const u8 *)cl_string_ptr(string);");
        self.push("    view.len = (usize)cl_string_len(string);");
        self.push("    return view;");
        self.push("}");
        self.push("");
        // A view's empty state is returned by a helper rather than a compound
        // literal, which the C99-subset contract forbids.
        self.push("static inline ClStr cl_zero_ClStr(void)");
        self.push("{");
        self.push("    ClStr value = {0};");
        self.push("    return value;");
        self.push("}");
        self.push("");
        self.emit_handle_typedefs();
    }

    /// Writes one `ClSlice_<key>` typedef per slice element type used.
    ///
    /// The element pointer is mutable so a store through a writable view
    /// compiles. A read-only view is protected by the ownership checks, not by
    /// C `const`, because the same typedef is shared by both lend kinds. The
    /// pointer carries the row extents for a multi-extent element
    /// (`T (*ptr)[M]`), so an indexed access yields a whole row.
    pub(in crate::codegen) fn emit_slice_typedefs(&mut self) {
        let keys = self.slice_element_types();
        let early: Vec<(String, Ty)> = keys
            .into_iter()
            .filter(|(_, element)| !self.slice_row_needs_definition(element))
            .collect();
        self.emit_slice_typedef_group(&early);
    }

    /// Writes the slice typedefs whose row element needs a complete struct.
    ///
    /// A row-element slice spells `ClP (*ptr)[2]`, an array of the element, so
    /// the element type must be complete when the typedef is written. These
    /// typedefs are emitted after the struct definitions; the pointer-element
    /// ones only point at their element and keep their place before them.
    pub(in crate::codegen) fn emit_row_slice_typedefs(&mut self) {
        let keys = self.slice_element_types();
        let late: Vec<(String, Ty)> = keys
            .into_iter()
            .filter(|(_, element)| self.slice_row_needs_definition(element))
            .collect();
        self.emit_slice_typedef_group(&late);
    }

    /// Writes one slice-typedef group: the typedefs, then their zero helpers.
    pub(super) fn emit_slice_typedef_group(&mut self, keys: &[(String, Ty)]) {
        if keys.is_empty() {
            return;
        }
        for (key, element) in keys {
            let pointer = declarator(&Ty::raw(element.clone()), "ptr", self.types);
            self.push(&format!(
                "typedef struct {{ {pointer}; usize len; }} ClSlice_{key};"
            ));
        }
        for (key, _) in keys {
            self.push(&format!(
                "static inline ClSlice_{key} cl_zero_ClSlice_{key}(void)"
            ));
            self.push("{");
            self.push(&format!("    ClSlice_{key} value = {{0}};"));
            self.push("    return value;");
            self.push("}");
        }
        self.push("");
    }

    /// True when a slice's row-element pointer needs the struct definition.
    ///
    /// The array form of the pointer declarator names the element by value, so
    /// the element must be complete; a plain pointer element is fine with the
    /// forward declaration.
    pub(super) fn slice_row_needs_definition(&self, element: &Ty) -> bool {
        pointer_to_array_declarator(element, "ptr", self.types).is_some()
            && innermost_is_struct(element)
    }

    /// The distinct slice element types the program uses, ordered by key.
    pub(in crate::codegen) fn slice_element_types(&self) -> Vec<(String, Ty)> {
        let mut found: BTreeMap<String, Ty> = BTreeMap::new();
        for module in self.modules.modules().values() {
            for item in &module.items {
                match item {
                    Item::Func(decl) => {
                        let params: Vec<String> =
                            decl.type_params.iter().map(|p| p.name.clone()).collect();
                        for param in &decl.params {
                            let ty = resolve_ty_folded(
                                &param.ty,
                                &params,
                                self.types.table,
                                module,
                                self.modules,
                            );
                            collect_slice_types(&ty, &mut found);
                        }
                        let ty = resolve_ty_folded(
                            &decl.returns,
                            &params,
                            self.types.table,
                            module,
                            self.modules,
                        );
                        collect_slice_types(&ty, &mut found);
                    }
                    Item::GlobalLet(decl) => {
                        let ty = resolve_ty_folded(
                            &decl.ty,
                            &[],
                            self.types.table,
                            module,
                            self.modules,
                        );
                        collect_slice_types(&ty, &mut found);
                        self.collect_init_slice_types(&decl.value, &mut found);
                    }
                    Item::GlobalConst(decl) => {
                        let ty = resolve_ty_folded(
                            &decl.ty,
                            &[],
                            self.types.table,
                            module,
                            self.modules,
                        );
                        collect_slice_types(&ty, &mut found);
                        self.collect_init_slice_types(&decl.value, &mut found);
                    }
                    _ => {}
                }
            }
        }
        // A struct field can spell a slice inside a function-pointer type
        // that no signature or body names, so collect every emitted struct's
        // fields too, generic instances with their arguments substituted.
        for unit in self.struct_units() {
            for (_, ty, _) in &unit.fields {
                collect_slice_types(ty, &mut found);
            }
        }
        // A body can hold a slice local whose element type appears in no
        // signature, so collect from every lowered body too. A generic body's
        // element type is still a parameter here and is skipped; it becomes
        // concrete only where the body is instantiated, below.
        for function in self.ownership.functions() {
            for local in &function.locals {
                collect_slice_types(&local.ty, &mut found);
            }
            for temp in &function.temps {
                collect_slice_types(temp, &mut found);
            }
            // A written type argument such as `sizeof(i32[])` appears in no
            // local or signature, so the body's own values are the only
            // evidence of its element type. A generic body's argument is still
            // a parameter here and is skipped; the instance walk below
            // substitutes it.
            self.collect_body_slice_types(function, &BTreeMap::new(), &mut found);
        }
        // A generic body's slice types become concrete only where it is
        // instantiated, so collect the substituted parameter and return types
        // of every prepared instance, plus the substituted locals and
        // temporaries of its lowered body.
        for (body, _, _) in self.instance_bodies() {
            let Origin::Instance { module, name, .. } = body.origin() else {
                continue;
            };
            let Some(info) = self.functions.get(&(module.clone(), name.clone())) else {
                continue;
            };
            let subst = body.substitution();
            let params: Vec<String> = info
                .decl
                .type_params
                .iter()
                .map(|param| param.name.clone())
                .collect();
            for param in &info.decl.params {
                let ty = self.resolve_in_module(&info.module, &param.ty, &params);
                collect_slice_types(&super::super::substitute_in(&ty, subst), &mut found);
            }
            let ret = self.resolve_in_module(&info.module, &info.decl.returns, &params);
            collect_slice_types(&super::super::substitute_in(&ret, subst), &mut found);
            let graph = &self.ownership.functions()[body.function()];
            for local in &graph.locals {
                collect_slice_types(&super::super::substitute_in(&local.ty, subst), &mut found);
            }
            for temp in &graph.temps {
                collect_slice_types(&super::super::substitute_in(temp, subst), &mut found);
            }
            self.collect_body_slice_types(graph, subst, &mut found);
        }
        // A lifted lambda whose types mention an enclosing parameter is
        // emitted once per recorded specialization, so the specialization's
        // substitution decides the slice types its body spells.
        for emission in self.lifted_emissions() {
            if emission.body.key().is_none() {
                continue;
            }
            let subst = emission.body.substitution();
            for local in &emission.function.locals {
                collect_slice_types(&super::super::substitute_in(&local.ty, subst), &mut found);
            }
            for temp in &emission.function.temps {
                collect_slice_types(&super::super::substitute_in(temp, subst), &mut found);
            }
            self.collect_body_slice_types(emission.function, subst, &mut found);
        }
        found.into_iter().collect()
    }

    /// Records the slice element types a body's written type arguments need.
    ///
    /// The walk visits every value position a block can hold — statement
    /// operands, guard checks, call arguments and receivers, and the values a
    /// terminator reads — so an argument's typedef exists wherever the value
    /// lands. `subst` carries an instance's substitutions for a generic body
    /// and is empty for a plain one.
    pub(super) fn collect_body_slice_types(
        &self,
        function: &clc_front::backend::ir::Function,
        subst: &BTreeMap<String, Ty>,
        found: &mut BTreeMap<String, Ty>,
    ) {
        for block in &function.blocks {
            for instr in &block.statements {
                match &instr.statement {
                    Statement::Assign { value, .. }
                    | Statement::Adopt { value, .. }
                    | Statement::Discard { value } => {
                        self.collect_value_slice_types(value, subst, found);
                    }
                    // A run-time store index (and its guards) lives in the
                    // pointer operand, so a written type argument there needs
                    // its typedef exactly like the stored value's would.
                    Statement::StorePointer { pointer, value } => {
                        self.collect_value_slice_types(pointer, subst, found);
                        self.collect_value_slice_types(value, subst, found);
                    }
                    Statement::Guards { checks } => {
                        for check in checks {
                            self.collect_value_slice_types(check, subst, found);
                        }
                    }
                    Statement::Check { operands, .. } => {
                        for operand in operands.values() {
                            self.collect_value_slice_types(operand, subst, found);
                        }
                    }
                    Statement::Call { args, receiver, .. } => {
                        for arg in args {
                            self.collect_value_slice_types(arg, subst, found);
                        }
                        if let Some(receiver) = receiver {
                            self.collect_value_slice_types(receiver, subst, found);
                        }
                    }
                    // The remaining statements hold places, scopes, or
                    // registrations and read no value; a value move-out reads
                    // the source's type, which contributes its own typedef.
                    Statement::MoveOutValue { value } => {
                        self.collect_value_slice_types(value, subst, found);
                    }
                    Statement::Move { .. }
                    | Statement::MoveOut { .. }
                    | Statement::Borrow { .. }
                    | Statement::Drop { .. }
                    | Statement::ReleaseTemp(_)
                    | Statement::Defer { .. }
                    | Statement::ScopeEnd { .. }
                    | Statement::ScopeExit { .. }
                    | Statement::Nop => {}
                }
            }
            match &block.terminator {
                Terminator::Branch { condition, .. } => {
                    self.collect_value_slice_types(condition, subst, found);
                }
                Terminator::Switch { value, arms, .. } => {
                    self.collect_value_slice_types(value, subst, found);
                    for (label, _) in arms {
                        self.collect_value_slice_types(label, subst, found);
                    }
                }
                Terminator::Return { value, .. } => {
                    if let Some(value) = value {
                        self.collect_value_slice_types(value, subst, found);
                    }
                }
                // No other terminator reads a value.
                Terminator::Goto(_) | Terminator::Unreachable => {}
            }
        }
    }

    /// Walks one IR value for written slice type arguments.
    ///
    /// A `sizeof`'s `type_arg` is the one position a written type reaches the
    /// body IR, so the walk descends every sub-value to find it; the
    /// substitution applies exactly as it does to locals and temporaries.
    pub(super) fn collect_value_slice_types(
        &self,
        value: &Value,
        subst: &BTreeMap<String, Ty>,
        found: &mut BTreeMap<String, Ty>,
    ) {
        // A value's own type is evidence too: an inline `slice(...)` result is
        // built as a compound literal of its view type, so the typedef must
        // exist even though no written type argument names it.
        collect_slice_types(&super::super::substitute_in(&value.ty, subst), found);
        match &value.kind {
            ValueKind::SizeOf(ty) | ValueKind::OffsetOf { ty, .. } => {
                collect_slice_types(&super::super::substitute_in(ty, subst), found);
            }
            ValueKind::Len { value: inner, .. } => {
                self.collect_value_slice_types(inner, subst, found);
            }
            ValueKind::SliceView {
                source,
                lo,
                hi,
                element,
                ..
            } => {
                collect_slice_types(&super::super::substitute_in(element, subst), found);
                self.collect_value_slice_types(source, subst, found);
                self.collect_value_slice_types(lo, subst, found);
                self.collect_value_slice_types(hi, subst, found);
            }
            ValueKind::RawView {
                kind,
                element,
                pointer,
                length,
            } => {
                if matches!(kind, clc_front::backend::ir::RawViewKind::Slice) {
                    collect_slice_types(&super::super::substitute_in(element, subst), found);
                }
                self.collect_value_slice_types(pointer, subst, found);
                self.collect_value_slice_types(length, subst, found);
            }
            ValueKind::Intrinsic { args, type_arg, .. } => {
                if let Some(ty) = type_arg {
                    collect_slice_types(&super::super::substitute_in(ty, subst), found);
                }
                for arg in args {
                    self.collect_value_slice_types(arg, subst, found);
                }
            }
            ValueKind::Call { args, receiver, .. } => {
                for arg in args {
                    self.collect_value_slice_types(arg, subst, found);
                }
                if let Some(receiver) = receiver {
                    self.collect_value_slice_types(receiver, subst, found);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.collect_value_slice_types(callable, subst, found);
                for arg in args {
                    self.collect_value_slice_types(arg, subst, found);
                }
            }
            ValueKind::Text { value: inner, .. } => {
                self.collect_value_slice_types(inner, subst, found);
            }
            ValueKind::Member { base, .. } => self.collect_value_slice_types(base, subst, found),
            ValueKind::Index { base, index } => {
                self.collect_value_slice_types(base, subst, found);
                self.collect_value_slice_types(index, subst, found);
            }
            ValueKind::Unary { operand, .. } => {
                self.collect_value_slice_types(operand, subst, found);
            }
            ValueKind::Binary { left, right, .. } => {
                self.collect_value_slice_types(left, subst, found);
                self.collect_value_slice_types(right, subst, found);
            }
            ValueKind::Cast { value, .. } => self.collect_value_slice_types(value, subst, found),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_value_slice_types(condition, subst, found);
                self.collect_value_slice_types(then_value, subst, found);
                self.collect_value_slice_types(else_value, subst, found);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.collect_value_slice_types(field, subst, found);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_value_slice_types(element, subst, found);
                }
                if let Some(fill) = fill {
                    self.collect_value_slice_types(fill, subst, found);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.collect_value_slice_types(inner, subst, found);
                    }
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.collect_value_slice_types(capture, subst, found);
                }
            }
            ValueKind::Materialize { value, .. } => {
                self.collect_value_slice_types(value, subst, found);
            }
            _ => {}
        }
    }

    /// Records the slice element types a module initializer spells.
    ///
    /// An initializer's own expression types appear in no signature, so an
    /// initializer that builds a view is the only evidence of its element
    /// type; the typedef must exist before the init function that uses it.
    /// A lambda body is lowered as its own function, so its slice types come
    /// from the body collection instead.
    pub(super) fn collect_init_slice_types(&self, expr: &Expr, found: &mut BTreeMap<String, Ty>) {
        if let Some(ty) = self.expr_type(expr) {
            collect_slice_types(&ty, found);
        }
        match &expr.kind {
            ExprKind::Call { callee, args, .. } => {
                self.collect_init_slice_types(callee, found);
                for arg in args {
                    self.collect_init_slice_types(&arg.value, found);
                }
            }
            ExprKind::Index { base, index } => {
                self.collect_init_slice_types(base, found);
                self.collect_init_slice_types(index, found);
            }
            ExprKind::Member { base, .. } => self.collect_init_slice_types(base, found),
            ExprKind::Unary { operand, .. } => self.collect_init_slice_types(operand, found),
            ExprKind::Binary { left, right, .. } => {
                self.collect_init_slice_types(left, found);
                self.collect_init_slice_types(right, found);
            }
            ExprKind::Assign { target, value, .. } => {
                self.collect_init_slice_types(target, found);
                self.collect_init_slice_types(value, found);
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_init_slice_types(condition, found);
                self.collect_init_slice_types(then_value, found);
                self.collect_init_slice_types(else_value, found);
            }
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.collect_init_slice_types(value, found);
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.collect_init_slice_types(&field.value, found);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.collect_init_slice_types(element, found);
                }
                if let Some(fill) = fill {
                    self.collect_init_slice_types(fill, found);
                }
            }
            ExprKind::Unsafe(inner) => self.collect_init_slice_types(inner, found),
            ExprKind::IntrinsicCall { args, .. } => {
                for arg in args {
                    match arg {
                        IntrinsicArg::Expr(inner) => self.collect_init_slice_types(inner, found),
                        IntrinsicArg::Type(written) => {
                            // A written type argument such as `i32[]` needs its
                            // slice typedef exactly like a value position does.
                            let ty = self.resolve_written(written);
                            collect_slice_types(&ty, found);
                        }
                    }
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let TemplatePiece::Placeholder(inner) = piece {
                        self.collect_init_slice_types(inner, found);
                    }
                }
            }
            _ => {}
        }
    }

}
