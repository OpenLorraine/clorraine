//! Struct conditional and literal stores.


use clc_front::backend::ir::{Operation, Place, Target, Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::super::ctree::expr::CExpr;
use super::super::ctree::ident::CIdent;
use super::super::types::{declarator, is_struct_view};
use super::super::Emitter;
use super::{ArrayTarget};
impl<'a> Emitter<'a> {
    /// True when a literal writes its fields in a non-declaration order.
    ///
    /// Only the written fields are compared: an omitted field has no
    /// evaluation, so its position in the declaration does not matter.
    fn struct_literal_order_differs(
        &self,
        name: &str,
        fields: &[(String, Value)],
    ) -> bool {
        let Some(declared) = self.declarations.structs.get(name) else {
            return false;
        };
        let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
        let declared_written: Vec<&str> = declared
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .filter(|field| written.contains(field))
            .collect();
        written != declared_written
    }

    /// True when a conditional of structs needs per-arm store forms.
    ///
    /// A C `?:` on two struct values copies bytes, which cannot initialize a
    /// fixed-array field. The value must be stored per arm instead, with any
    /// arm that is a struct literal storing its fields. An owned struct takes
    /// the owned branch store, so this predicate is only consulted for a
    /// duplicable struct.
    pub(in crate::codegen) fn conditional_struct_needs_stores(
        &self,
        ty: &Ty,
        then_value: &Value,
        else_value: &Value,
    ) -> bool {
        if !matches!(&ty.kind, TyKind::Struct(..)) {
            return false;
        }
        [then_value, else_value].into_iter().any(|arm| match &arm.kind {
            ValueKind::StructLit { name, fields } => {
                self.struct_literal_needs_stores(name, fields)
            }
            // A conditional arm is stored by the same per-arm rule, so a
            // nested literal that needs stores makes the outer store a
            // per-arm store too.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.conditional_struct_needs_stores(ty, then_value, else_value),
            _ => false,
        })
    }

    /// Emits a duplicable struct conditional through one branch per arm.
    ///
    /// The condition runs once. An arm that is a struct literal whose fields
    /// need stores is built in a fresh local and moved in; every other arm is
    /// a plain struct assignment, which C allows for a type with no ownership.
    pub(in crate::codegen) fn emit_struct_conditional_assign(
        &mut self,
        target_c: &CExpr,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        let condition_c = self.value(condition);
        self.push(&format!("    if ({condition_c}) {{"));
        // Each arm's work is recorded under its arm, at the conditional's own
        // operand site.
        self.emit_struct_value_store_arm(target_c, ty, then_value);
        self.push("    } else {");
        self.emit_struct_value_store_arm(target_c, ty, else_value);
        self.push("    }");
    }

    /// Stores one arm of a duplicable struct conditional into the target.
    ///
    /// A struct literal that needs stores is built in a fresh local first, so
    /// a field that reads the target still sees the old value. Every other arm
    /// is a plain struct assignment.
    pub(in crate::codegen) fn emit_struct_value_store_arm(&mut self, target_c: &CExpr, ty: &Ty, arm: &Value) {
        self.emit_struct_value_store_arm_inner(target_c, ty, arm);
    }

    /// One arm behind [`Self::emit_struct_value_store_arm`].
    fn emit_struct_value_store_arm_inner(&mut self, target_c: &CExpr, ty: &Ty, arm: &Value) {
        // A nested conditional selects its own arm; emit the same branch and
        // per-arm store recursively, so a call-filled fixed-array field keeps
        // its hidden destination on the evaluated path.
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_struct_conditional_assign(target_c, ty, condition, then_value, else_value);
            return;
        }
        if let ValueKind::StructLit { name, fields } = &arm.kind {
            if self.struct_literal_needs_stores(name, fields) {
                let local = self.unique_local("__cl_arm");
                self.push("        {");
                self.push(&format!(
                    "            {} = {};",
                    declarator(ty, &local, self.types),
                    self.empty_state(ty)
                ));
                self.emit_struct_literal_fields(&CExpr::named(&local), ty, fields);
                self.push(&format!("            {target_c} = {local};"));
                self.push("        }");
                return;
            }
        }
        let arm_c = self.store_value(arm, ty);
        self.push(&format!("        {target_c} = {arm_c};"));
    }

    /// True when a literal holds a fixed-array field with no C initializer form.
    ///
    /// A C aggregate initializer cannot name the result of a call that writes
    /// through the fixed-array hidden out-parameter, and a fixed-array
    /// conditional needs one store per path. A literal with such a field takes
    /// the per-field store form, exactly as the direct store spelling does. A
    /// nested literal renders inside the same initializer, so its own fields
    /// are searched too.
    /// True when a struct literal must be built with per-field stores.
    pub(in crate::codegen) fn value_needs_struct_stores(&self, value: &Value) -> bool {
        if let ValueKind::StructLit { name, fields } = &value.kind {
            self.struct_literal_needs_stores(name, fields)
        } else {
            false
        }
    }

    pub(in crate::codegen) fn fixed_array_field_needs_stores(&self, fields: &[(String, Value)]) -> bool {
        fields.iter().any(|(_, field)| {
            let field_ty = self.substitute(&field.ty);
            if field_ty.is_fixed_array()
                && matches!(
                    field.kind,
                    ValueKind::Call { .. }
                        | ValueKind::Conditional { .. }
                )
            {
                return true;
            }
            if let ValueKind::StructLit { fields, .. } = &field.kind {
                return self.fixed_array_field_needs_stores(fields);
            }
            // An array-literal element that carries a call-filled field takes
            // the same statement-form store route: the brace list would call
            // the function without its hidden fixed-array destination.
            if let ValueKind::ArrayLit { elements, fill } = &field.kind {
                return elements
                    .iter()
                    .any(|element| self.array_element_needs_stores(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.array_element_needs_stores(fill));
            }
            false
        })
    }

    /// True when an array element carries a literal whose fields need stores.
    ///
    /// The element is judged as a literal at its own position, so a nested
    /// literal and each arm of an element conditional are searched the same
    /// way.
    pub(in crate::codegen) fn array_element_needs_stores(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { fields, .. } => self.fixed_array_field_needs_stores(fields),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.array_element_needs_stores(then_value)
                    || self.array_element_needs_stores(else_value)
            }
            _ => false,
        }
    }

    /// True when a struct literal needs the per-field store form.
    ///
    /// A C aggregate initializer cannot name a fixed-array field, and it
    /// cannot move an owned conditional's chosen arm; a nested literal that
    /// itself needs stores has no initializer form either. Any of those makes
    /// the whole literal store every field through statements, in source
    /// order, which a C initializer cannot mix with without reordering
    /// side-effecting fields.
    ///
    /// C99 6.7.8p23 leaves initializer-list evaluation order unspecified. The
    /// supported-toolchain contract is that GCC and vbcc evaluate the list in
    /// the written (declaration) order; a source order that differs is forced
    /// through this store form instead, so the language's source-order rule
    /// does not depend on the C order. The same-order case is pinned by
    /// `st22_same_order_aggregate_evaluates_in_order` (`12`) and the
    /// differing-order case by `st23_differing_order_aggregate_uses_stores`
    /// (`21`) in `template_placeholder_residuals_ii_spec_test`.
    pub(in crate::codegen) fn struct_literal_needs_stores(
        &self,
        name: &str,
        fields: &[(String, Value)],
    ) -> bool {
        // A C aggregate initializer evaluates its entries in declaration
        // order. A source order that differs would run side-effecting fields
        // out of order, so the literal takes the per-field store form.
        if self.struct_literal_order_differs(name, fields) {
            return true;
        }
        fields.iter().any(|(_, field)| {
            let field_ty = self.substitute(&field.ty);
            // The plan moves an owned conditional field through its arm plan
            // and empties the pointee of an owned raw-pointee field.
            let storage_root = self.move_has_storage_root(field);
            let shape = matches!(field.kind, ValueKind::Conditional { .. })
                || self.move_moves_pointee(field)
                || storage_root;
            let planned = self.body_plan.map(|plan| {
                if matches!(field.kind, ValueKind::Conditional { .. }) {
                    self.sites.site(field).is_some_and(|site| plan.conditional(site).is_some())
                } else if storage_root {
                    self.part_plan(field).is_some_and(|ops| {
                        ops.iter().any(|op| matches!(op, Operation::Clear { .. }))
                    })
                } else {
                    self.part_plan(field).is_some_and(|ops| ops.iter().any(|op| matches!(op, Operation::Clear { target: Target::Pointee(_) })))
                }
            });
            if field_ty.is_fixed_array()
                || (shape && self.planned_only(planned))
            {
                return true;
            }
            if let ValueKind::StructLit { name, fields } = &field.kind {
                return self.struct_literal_needs_stores(name, fields);
            }
            if let ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } = &field.kind
            {
                return self.conditional_struct_needs_stores(
                    &field_ty,
                    then_value,
                    else_value,
                );
            }
            false
        })
    }

    /// Emits a struct literal as per-field stores into an owned destination.
    ///
    /// Every field is stored in source order, because a C aggregate initializer
    /// cannot mix with later stores without reordering side-effecting fields.
    /// A target that no field reads is dropped first. When a field's value
    /// reads the target, the whole literal is built in a fresh local first, so
    /// every field still reads the old value; the old target is released after
    /// the fields have been evaluated, and the local is then moved in.
    pub(in crate::codegen) fn emit_struct_literal_store(
        &mut self,
        target: &Place,
        ty: &Ty,
        fields: &[(String, Value)],
    ) {
        let target_c = self.place(target);
        // A field that reads the target, or (for an owning type) one that may
        // reach the old value through what it reads, is built before the old
        // value is released, as a whole-value store is: the plan stages the
        // literal first.
        let planned_reads = self.statement_plan().map(|ops| {
            if super::super::plan::transfers(ops) {
                matches!(ops.first(), Some(Operation::Stage { .. }))
            } else {
                self.statement_reads_base()
            }
        });
        let reads_target = self.planned_only(planned_reads);
        if !reads_target {
            self.emit_planned_place_release(target);
            self.emit_struct_literal_fields(&target_c, ty, fields);
            return;
        }
        let local = self.unique_local("__cl_lit");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &local, self.types),
            self.empty_state(ty)
        ));
        self.emit_struct_literal_fields(&CExpr::named(&local), ty, fields);
        self.emit_planned_place_release(target);
        self.push(&format!("        {target_c} = {local};"));
        self.push("    }");
    }

    /// Stores every field of a struct literal into a rendered C lvalue, in
    /// source order.
    ///
    /// A fixed-array field goes through the fixed-array store core, because C
    /// cannot assign an array field. A nested literal that needs stores is
    /// stored field by field into the field lvalue. An owned conditional field
    /// branches through [`Self::emit_planned_conditional_assign`] so the chosen
    /// arm moves into the field; every other field is stored as a plain
    /// assignment, and a moved source is emptied.
    pub(in crate::codegen) fn emit_struct_literal_fields(&mut self, target_c: &CExpr, ty: &Ty, fields: &[(String, Value)]) {
        let outer = self.store_ops.take();
        self.emit_struct_literal_fields_at(target_c, ty, fields);
        self.store_ops = outer;
    }

    /// The field stores of [`Self::emit_struct_literal_fields`].
    pub(in crate::codegen) fn emit_struct_literal_fields_at(
        &mut self,
        target_c: &CExpr,
        ty: &Ty,
        fields: &[(String, Value)],
    ) {
        for (name, field) in fields {
            let field_ty = self.substitute(&field.ty);
            let field_c = CExpr::member(target_c.clone(), CIdent::member(name));
            let part = self.part_plan(field);
            if field_ty.is_fixed_array() {
                let field_target = ArrayTarget::object(field_c.clone());
                let outer = std::mem::replace(&mut self.store_ops, part);
                self.emit_fixed_array_assign_to(&field_target, &field_ty, field, false, false);
                self.store_ops = outer;
                continue;
            }
            if let ValueKind::StructLit { name, fields: inner } = &field.kind {
                if self.struct_literal_needs_stores(name, inner) {
                    self.emit_struct_literal_fields(&field_c, &field_ty, inner);
                    continue;
                }
            }
            let owned = self.planned_only(self.part_owned(field));
            // The per-arm copy form below owns nothing: a place arm would be
            // copied while its source still owns the value. An owning field
            // keeps the save/move branch further down.
            if !owned {
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &field.kind
                {
                    if self.conditional_struct_needs_stores(&field_ty, then_value, else_value) {
                        self.emit_struct_conditional_assign(
                            &field_c,
                            &field_ty,
                            condition,
                            then_value,
                            else_value,
                        );
                        continue;
                    }
                }
            }
            if owned {
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &field.kind
                {
                    self.emit_planned_conditional_assign(
                        &field_c,
                        &field_ty,
                        condition,
                        then_value,
                        else_value,
                    );
                    continue;
                }
            }
            // A null has no type of its own, and a view is a struct in C, so a
            // view field is stored by its declared type.
            let declared = self.field_type(ty, name);
            let stored_ty = if is_struct_view(&declared) { &declared } else { &field_ty };
            let lowered = self.store_value(field, stored_ty);
            self.push(&format!("    {field_c} = {lowered};"));
            if owned {
                self.emit_arm_source_moves(field, &field_ty);
            }
        }
    }

}
