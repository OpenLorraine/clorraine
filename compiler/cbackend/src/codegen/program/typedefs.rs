//! Top-level collisions, slice typedefs and slice type collection.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ir::{self, Statement, Terminator, Value, ValueKind};
use clc_front::backend::types::Ty;

use super::super::ctree::ident::{CIdent, CTypeName, Helper};
use super::super::ctree::item::CItem;
use super::super::ctree::ty::CDeclarator;
use super::super::types::{collect_slice_types, declared_type, innermost_is_struct, type_key};
use super::super::Emitter;
use super::prelude::{view_typedef, zero_view};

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
            let mut matches: Vec<&ir::FunctionDecl> = self
                .declarations
                .functions
                .values()
                .filter(|decl| decl.id.name == name)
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
                        colliding.id.module
                    ),
                    colliding.name_span,
                )
                .with_help("rename one declaration; generic instances share one symbol"),
            );
        }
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
            let pointer = CDeclarator::named(declared_type(&Ty::raw(element.clone()), self.types), CIdent::runtime("ptr"));
            self.item(&view_typedef(CIdent::type_tag(&CTypeName::slice(key)), pointer));
        }
        for (key, _) in keys {
            self.item(&zero_view(CIdent::helper(Helper::ZeroSlice(key)), CTypeName::slice(key)));
        }
        self.item(&CItem::blank());
    }

    /// True when a slice's row-element pointer needs the struct definition.
    ///
    /// The array form of the pointer declarator names the element by value, so
    /// the element must be complete; a plain pointer element is fine with the
    /// forward declaration.
    pub(super) fn slice_row_needs_definition(&self, element: &Ty) -> bool {
        element.is_fixed_array() && innermost_is_struct(element)
    }

    /// The distinct slice element types the program uses, ordered by key.
    pub(in crate::codegen) fn slice_element_types(&self) -> Vec<(String, Ty)> {
        let mut found: BTreeMap<String, Ty> = BTreeMap::new();
        for decl in self.declarations.functions.values() {
            for param in &decl.params {
                collect_slice_types(&param.ty, &mut found);
            }
            collect_slice_types(&decl.returns, &mut found);
        }
        for global in self.declarations.globals.values() {
            collect_slice_types(&global.ty, &mut found);
        }
        // An initializer that builds a view is the only evidence of its
        // element type, which appears in no signature.
        for element in self.declarations.initializer_slices.values().flatten() {
            found.entry(type_key(element)).or_insert_with(|| element.clone());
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
            let Some(decl) = self.origin_function(body.origin()) else {
                continue;
            };
            let subst = body.substitution();
            for param in &decl.params {
                collect_slice_types(&super::super::substitute_in(&param.ty, subst), &mut found);
            }
            collect_slice_types(&super::super::substitute_in(&decl.returns, subst), &mut found);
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
    /// operands, planned check operands, call arguments and receivers, and the values a
    /// terminator reads — so an argument's typedef exists wherever the value
    /// lands. `subst` carries an instance's substitutions for a generic body
    /// and is empty for a plain one.
    pub(super) fn collect_body_slice_types(
        &self,
        function: &ir::Function,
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
                    // A run-time store index (and its check operands) lives in the
                    // pointer operand, so a written type argument there needs
                    // its typedef exactly like the stored value's would.
                    Statement::StorePointer { pointer, value } => {
                        self.collect_value_slice_types(pointer, subst, found);
                        self.collect_value_slice_types(value, subst, found);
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
                if matches!(kind, ir::RawViewKind::Slice) {
                    collect_slice_types(&super::super::substitute_in(element, subst), found);
                }
                self.collect_value_slice_types(pointer, subst, found);
                self.collect_value_slice_types(length, subst, found);
            }
            ValueKind::Call { args, receiver, .. } => {
                for arg in args {
                    self.collect_value_slice_types(arg, subst, found);
                }
                if let Some(receiver) = receiver {
                    self.collect_value_slice_types(receiver, subst, found);
                }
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
            _ => {}
        }
    }
}
