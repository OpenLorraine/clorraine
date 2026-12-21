//! Owned conditionals and struct literals stored through statements.
//!
//! An owned conditional moves only its chosen arm into the destination, so
//! the work of each arm runs on that arm's path: the arm's store, and the
//! emptying of the arm's own sources. A store that keeps the destination's
//! old value in a save slot lets an arm that names the destination store the
//! saved value back and empty the save, so the save's release does nothing.
//! A `take` evaluated inside the conditional may consume part of the saved
//! storage through another spelling; the store then empties the consumed
//! range of the save before it is released.
//!
//! A struct literal with a field a C initializer cannot express is stored
//! field by field; such a literal is staged before the old value is released
//! when one of its fields may read that value.

use super::analysis::{arm_has_storage_root, value_moves_pointee, value_reads_base};
use super::{ArmEntry, ArmPlan, BodyPlan, ConditionalPlan, Operation, Planner, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Place, PlaceBase, Statement, Value, ValueKind};
use crate::types::TyKind;

/// The operations of one field of a nested literal stored field by field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldRange {
    /// The field's operand path.
    pub path: Vec<u32>,
    /// Its first operation index.
    pub start: usize,
    /// The index after its last operation.
    pub end: usize,
}

/// Where the chosen arm of a conditional goes and what it may restore.
#[derive(Clone, Copy)]
pub(super) struct ArmDestination<'d> {
    /// The storage the arm is stored into, or `None` when a consumer (a
    /// callee, a return) takes the arm without a planned store.
    pub(super) target: Option<&'d Target>,
    /// True when the store keeps the destination's old value in save slot 0.
    pub(super) saved: bool,
    /// The destination place, when the store can name it; an arm spelled
    /// exactly as this place restores the save.
    pub(super) place: Option<&'d Place>,
    /// True when the destination is reached through an element or a pointer,
    /// so a projected arm may name it through another spelling.
    pub(super) element: bool,
    /// True when the destination is a fixed array, whose every storage arm
    /// may name it through another spelling.
    pub(super) fixed_array: bool,
    /// True when a literal arm is built field by field in an arm local before
    /// it moves in, with no destination place for the fields to name: the
    /// per-arm struct store of a discard, and a returned owned conditional.
    pub(super) literal_local: bool,
    /// The place of an assigned destination, directly or through the address
    /// of a named place: an arm whose evaluation may change it takes the save
    /// anew before its store.
    pub(super) refresh: Option<&'d Place>,
}

impl Planner<'_, '_, '_> {
    /// Records the per-arm plan of the conditional at `site`.
    pub(super) fn plan_arms(&mut self, site: &OperandSite, value: &Value, destination: ArmDestination<'_>) {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        else {
            return;
        };
        let mut arms = Vec::new();
        for (step, arm) in [(1u32, then_value.as_ref()), (2, else_value.as_ref())] {
            let mut path = site.path.clone();
            path.push(step);
            self.leaf_arms(&Planner::operand(site, &path), arm, destination, &mut arms);
        }
        let consumed_range = destination.saved
            && [condition.as_ref(), then_value.as_ref(), else_value.as_ref()]
                .into_iter()
                .any(|part| self.consumes_saved(part, destination.place, false));
        self.conditionals.insert(site.clone(), ConditionalPlan { arms, consumed_range });
    }

    /// Collects the leaf arms of a conditional arm, nested conditionals
    /// included.
    fn leaf_arms(&mut self, site: &OperandSite, arm: &Value, destination: ArmDestination<'_>, out: &mut Vec<ArmPlan>) {
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &arm.kind
        {
            for (step, nested) in [(1u32, then_value.as_ref()), (2, else_value.as_ref())] {
                let mut path = site.path.clone();
                path.push(step);
                self.leaf_arms(&Planner::operand(site, &path), nested, destination, out);
            }
            return;
        }
        let store = |ops: &mut Vec<Operation>| {
            if let Some(target) = destination.target {
                ops.push(Operation::Store {
                    target: target.clone(),
                    transfer: true,
                });
            }
        };
        let mut operations = Vec::new();
        let outer_parts = self.begin_arm_parts();
        // An arm spelled as the destination itself, directly or through
        // constant projections, restores the save.
        let names_destination = destination.saved
            && destination.place.is_some_and(|saved| {
                super::exits::projected_place(arm)
                    .is_some_and(|place| place.base == saved.base && place.projections == saved.projections)
            });
        if names_destination {
            store(&mut operations);
            operations.push(Operation::Clear {
                target: Target::Saved(0),
            });
            self.end_arm_parts(site, outer_parts);
            out.push(ArmPlan {
                arm: site.clone(),
                entry: ArmEntry::Restore,
                operations,
                fields: Vec::new(),
                inner: Vec::new(),
            });
            return;
        }
        // With a save, an arm that may be the destination through another
        // spelling compares the two addresses: an element destination and a
        // projected arm, a fixed-array destination and any storage arm, or a
        // raw-pointer read, which may point at the destination.
        let may_alias = destination.saved
            && ((destination.element && arm_is_projected_place(arm))
                || (destination.fixed_array && arm_has_storage_root(arm))
                || value_moves_pointee(arm)
                || (!destination.fixed_array && arm_is_addressable_projection(arm)));
        let entry = if may_alias {
            if let Some(target) = destination.target {
                operations.push(Operation::CompareAddresses {
                    target: target.clone(),
                    source: arm_storage(site, arm),
                });
            }
            ArmEntry::RestoreWhenSameAddress
        } else {
            ArmEntry::Transfer
        };
        // A literal arm is built field by field in an arm local, which then
        // moves into the destination whole: in a saved store, and where the
        // per-arm struct store or a returned conditional builds a literal
        // that needs stores.
        let built = match &arm.kind {
            ValueKind::StructLit { name, fields } if entry == ArmEntry::Transfer && destination.target.is_some() => {
                (destination.saved && destination.place.is_some())
                    || (destination.literal_local && self.literal_needs_stores(name, fields))
            }
            _ => false,
        };
        // An arm whose evaluation may change the destination while the save
        // still holds the old value (it moves part of the destination out,
        // or lends it writably) takes the save again from the destination
        // right before storing, so the save releases only what the
        // destination no longer holds (#324, #325): a literal built in its
        // own storage, a call or filled temporary stored whole, and an array
        // literal staged for a fixed-array destination.
        let refresh = destination.saved
            && entry == ArmEntry::Transfer
            && (built
                || matches!(
                    arm.kind,
                    ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } | ValueKind::Materialize { .. }
                )
                || (destination.fixed_array && matches!(arm.kind, ValueKind::ArrayLit { .. })))
            && destination.refresh.is_some_and(|place| self.arm_may_modify(arm, place));
        let refresh_save = |ops: &mut Vec<Operation>| {
            if let (true, Some(target)) = (refresh, destination.target) {
                ops.push(Operation::SaveOld { slot: 0, target: target.clone() });
            }
        };
        if !built {
            refresh_save(&mut operations);
            store(&mut operations);
        }
        // The chosen arm moves its sources into the destination, a temporary
        // included. A literal's fields are written in turn; where each
        // field's work starts is kept with the arm.
        let mut field_starts = Vec::new();
        let outer_ranges = std::mem::replace(&mut self.field_ranges, built.then(Vec::new));
        let saved = std::mem::replace(&mut self.clear_temps, true);
        match &arm.kind {
            // A fresh call result has no source to empty.
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => {}
            // Each field is stored into the arm local as a literal statement
            // stores it; an owned conditional field keeps the field's old
            // value in a save as every owned conditional store does.
            ValueKind::StructLit { fields, .. } if built => {
                let local = Target::Pointee(site.clone());
                for (index, (name, field)) in fields.iter().enumerate() {
                    field_starts.push(operations.len());
                    if let Err(error) = self.plan_literal_field(site, None, &local, index, name, field, &mut operations) {
                        self.deferred_error.get_or_insert(error);
                    }
                }
                field_starts.push(operations.len());
            }
            ValueKind::StructLit { fields, .. } => {
                for (index, (_, field)) in fields.iter().enumerate() {
                    field_starts.push(operations.len());
                    if self.owns(&self.value_type(field)) {
                        let mut path = site.path.clone();
                        path.push(index as u32);
                        self.source_clears(&Planner::operand(site, &path), field, &mut operations);
                    }
                }
                field_starts.push(operations.len());
            }
            ValueKind::ArrayLit { elements, .. } if destination.fixed_array => {
                if let (Some(target), Some(whole)) = (destination.place, destination.target) {
                    let arm_ty = self.value_type(arm);
                    if let Err(error) = self.plan_array_elements(site, Some(target), whole, &arm_ty, elements, &mut operations) {
                        self.deferred_error.get_or_insert(error);
                    }
                } else {
                    self.source_clears(site, arm, &mut operations);
                }
            }
            _ => self.source_clears(site, arm, &mut operations),
        }
        self.clear_temps = saved;
        let inner = std::mem::replace(&mut self.field_ranges, outer_ranges).unwrap_or_default();
        if built {
            refresh_save(&mut operations);
            store(&mut operations);
        }
        self.end_arm_parts(site, outer_parts);
        out.push(ArmPlan {
            arm: site.clone(),
            entry,
            operations,
            fields: field_starts,
            inner,
        });
    }

    /// True when evaluating `arm` (a conditional arm, or a whole right side)
    /// may change storage overlapping `destination` before it is stored, as
    /// the emitter decides it.
    pub(super) fn arm_may_modify(&self, arm: &Value, destination: &Place) -> bool {
        let facts = crate::ir::ModifyFacts {
            owns: &|value| self.owns(&self.value_type(value)),
            modes: &|call| crate::ir::call_modes(self.types, Some(self.loaded), self.graph, call),
            writable_captures: &|site| crate::ir::writable_captures(self.closures, site),
        };
        crate::ir::arm_may_modify(arm, destination, &facts)
            || self.raw_alias_call_modifies(arm, destination)
    }

    /// True when evaluating `value` calls through a raw pointer that may
    /// address storage overlapping `destination`.
    fn raw_alias_call_modifies(&self, value: &Value, destination: &Place) -> bool {
        let aliases = raw_pointer_aliases(self.graph);
        if aliases.is_empty() {
            return false;
        }
        fn arg_aliases(value: &Value, destination: &Place, aliases: &[(Place, Place)]) -> bool {
            raw_alias_targets(value, aliases)
                .iter()
                .any(|alias| crate::ir::modifies::places_overlap(alias, destination))
        }
        fn walk(
            value: &Value,
            destination: &Place,
            aliases: &[(Place, Place)],
        ) -> bool {
            let call_modifies = match &value.kind {
                ValueKind::Call { args, receiver, .. } => receiver
                    .as_deref()
                    .is_some_and(|receiver| arg_aliases(receiver, destination, aliases))
                    || args.iter().any(|arg| arg_aliases(arg, destination, aliases)),
                ValueKind::ClosureCall { args, .. } => {
                    args.iter().any(|arg| arg_aliases(arg, destination, aliases))
                }
                _ => false,
            };
            call_modifies
                || crate::ir::concrete::value_children(value)
                    .into_iter()
                    .any(|child| walk(child, destination, aliases))
        }
        walk(value, destination, &aliases)
    }

    /// True when a saved store's whole right side is a call that may change
    /// the destination before it is stored (it lends the destination
    /// writably): the call runs before the save is taken anew (#325).
    pub(super) fn whole_call_may_modify(&self, value: &Value, destination: Option<&Place>) -> bool {
        matches!(value.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. })
            && destination.is_some_and(|place| self.arm_may_modify(value, place))
    }

    /// True when evaluating `value` may consume part of the saved destination
    /// before the chosen arm is stored: an owning `take` inside a
    /// materialization, a materialized place over the same base (any
    /// materialized place when the destination has no nameable place), or a
    /// read through a raw pointer of an owned value.
    fn consumes_saved(&self, value: &Value, saved: Option<&Place>, materialized: bool) -> bool {
        match &value.kind {
            ValueKind::Materialize {
                value: inner,
                move_outs,
                value_move_outs,
                ..
            } => {
                if !move_outs.is_empty() || !value_move_outs.is_empty() {
                    return true;
                }
                self.consumes_saved(inner, saved, true)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.consumes_saved(condition, saved, materialized)
                    || self.consumes_saved(then_value, saved, materialized)
                    || self.consumes_saved(else_value, saved, materialized)
            }
            ValueKind::Place(place) => materialized && saved.is_none_or(|saved| place.base == saved.base),
            ValueKind::Member { base, .. } => self.consumes_saved(base, saved, materialized),
            ValueKind::Index { base, index } => {
                self.consumes_saved(base, saved, materialized) || self.consumes_saved(index, saved, materialized)
            }
            ValueKind::Unary { op, operand } => {
                (matches!(op, crate::ast::UnaryOp::Deref) && self.owns(&self.value_type(value)))
                    || self.consumes_saved(operand, saved, materialized)
            }
            ValueKind::Intrinsic { args, .. } => args.iter().any(|arg| self.consumes_saved(arg, saved, materialized)),
            ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => {
                self.consumes_saved(inner, saved, materialized)
            }
            ValueKind::RawView { pointer, length, .. } => {
                self.consumes_saved(pointer, saved, materialized)
                    || self.consumes_saved(length, saved, materialized)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.consumes_saved(source, saved, materialized)
                    || self.consumes_saved(lo, saved, materialized)
                    || self.consumes_saved(hi, saved, materialized)
            }
            ValueKind::IsNaN(inner) => self.consumes_saved(inner, saved, materialized),
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                crate::ir::TemplatePart::Literal(_) => false,
                crate::ir::TemplatePart::Placeholder { value: inner, .. } => self.consumes_saved(inner, saved, materialized),
            }),
            ValueKind::Closure { captures, .. } => {
                captures.iter().any(|capture| self.consumes_saved(capture, saved, materialized))
            }
            ValueKind::Binary { left, right, .. } => {
                self.consumes_saved(left, saved, materialized) || self.consumes_saved(right, saved, materialized)
            }
            ValueKind::Cast { value: inner, .. } => self.consumes_saved(inner, saved, materialized),
            ValueKind::Call { args, receiver, .. } => {
                receiver.as_deref().is_some_and(|receiver| self.consumes_saved(receiver, saved, materialized))
                    || args.iter().any(|arg| self.consumes_saved(arg, saved, materialized))
            }
            ValueKind::ClosureCall { callable, args } => {
                self.consumes_saved(callable, saved, materialized)
                    || args.iter().any(|arg| self.consumes_saved(arg, saved, materialized))
            }
            ValueKind::DiscardThen { effects, value: inner } => {
                self.consumes_saved(effects, saved, materialized) || self.consumes_saved(inner, saved, materialized)
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().any(|(_, field)| self.consumes_saved(field, saved, materialized))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.consumes_saved(element, saved, materialized))
                    || fill.as_deref().is_some_and(|fill| self.consumes_saved(fill, saved, materialized))
            }
            _ => false,
        }
    }

    /// True when a struct literal is stored field by field: it writes its
    /// fields out of declaration order, or a field is a fixed array, an owned
    /// conditional, a raw-pointee move, a deferred fill, or a nested literal
    /// or struct conditional that needs stores.
    pub(super) fn literal_needs_stores(&self, name: &str, fields: &[(String, Value)]) -> bool {
        if let Some(declared) = self.types.struct_fields(name) {
            let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
            let in_order: Vec<&str> = declared
                .iter()
                .map(|(field, _)| field.as_str())
                .filter(|field| written.contains(field))
                .collect();
            if written != in_order {
                return true;
            }
        }
        fields.iter().any(|(_, field)| {
            let field_ty = self.value_type(field);
            if field_ty.is_fixed_array()
                || (self.owns(&field_ty)
                    && (matches!(field.kind, ValueKind::Conditional { .. })
                        || value_moves_pointee(field)
                        || super::analysis::arm_has_storage_root(field)))
            {
                return true;
            }
            if has_deferred_fill(field) {
                return true;
            }
            match &field.kind {
                ValueKind::StructLit { name, fields } => self.literal_needs_stores(name, fields),
                ValueKind::Conditional {
                    then_value,
                    else_value,
                    ..
                } => self.struct_conditional_needs_stores(&field_ty, then_value, else_value),
                _ => false,
            }
        })
    }

    /// True when a struct conditional of a duplicable type stores per arm
    /// because an arm is a literal that needs stores.
    pub(super) fn struct_conditional_needs_stores(&self, ty: &crate::types::Ty, then_value: &Value, else_value: &Value) -> bool {
        if !matches!(ty.kind, TyKind::Struct(..)) {
            return false;
        }
        [then_value, else_value].into_iter().any(|arm| match &arm.kind {
            ValueKind::StructLit { name, fields } => self.literal_needs_stores(name, fields),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.struct_conditional_needs_stores(ty, then_value, else_value),
            _ => false,
        })
    }

    /// The operations of an owned struct literal stored field by field into
    /// `target`: the old value is released before the fields are stored, or
    /// after the literal is staged when a field may read it. Each owned
    /// conditional field moves its chosen arm, and a raw-pointee field empties
    /// its pointee.
    pub(super) fn plan_literal_store(
        &mut self,
        site: &OperandSite,
        target: &Place,
        fields: &[(String, Value)],
        recipe: super::RecipeId,
    ) -> Result<Vec<Operation>, super::PlanningError> {
        let place = Target::Place(target.clone());
        let reads_target = fields
            .iter()
            .any(|(_, field)| value_reads_base(field, target) || !self.store_value_is_stable(target, field));
        let mut ops = Vec::new();
        if reads_target {
            // The staged literal stores its fields into the staging slot,
            // moving their sources, before the old value is released and the
            // staged value moves in.
            ops.push(Operation::Stage { slot: 0 });
            self.plan_literal_fields_at(site, None, &Target::Saved(0), fields, &mut ops)?;
        }
        ops.push(Operation::Release {
            target: place.clone(),
            recipe,
        });
        ops.push(Operation::Store {
            target: place,
            transfer: true,
        });
        if !reads_target {
            self.plan_literal_fields(site, target, fields, &mut ops)?;
        }
        Ok(ops)
    }

    /// The per-field work of a literal stored field by field into `target`.
    ///
    /// Fields are stored in source order. A fixed-array field's store releases
    /// the field's old value (empty when the whole target was released first,
    /// so the release frees nothing); an owned conditional field keeps the
    /// field's old value in a save while its chosen arm moves in, then
    /// releases the save; a nested literal stores its own fields; every other
    /// owned field empties the source it moved from.
    pub(super) fn plan_literal_fields(
        &mut self,
        site: &OperandSite,
        target: &Place,
        fields: &[(String, Value)],
        ops: &mut Vec<Operation>,
    ) -> Result<(), super::PlanningError> {
        self.plan_literal_fields_at(site, Some(target), &Target::Place(target.clone()), fields, ops)
    }

    /// The per-field work of a literal stored field by field into `target`,
    /// or into the unnamed storage `whole` when there is no place. Storage a
    /// literal is built in (a discard destination, an arm or return local,
    /// an element of the caller's result) is addressed field by field, at
    /// each field's own operand site; a staging slot is addressed whole.
    pub(super) fn plan_literal_fields_at(
        &mut self,
        site: &OperandSite,
        target: Option<&Place>,
        whole: &Target,
        fields: &[(String, Value)],
        ops: &mut Vec<Operation>,
    ) -> Result<(), super::PlanningError> {
        for (index, (name, field)) in fields.iter().enumerate() {
            let start = ops.len();
            self.plan_literal_field(site, target, whole, index, name, field, ops)?;
            self.record_field(site, index, start, ops.len());
        }
        Ok(())
    }

    /// Records where the operations of field `index` of the literal at
    /// `site` lie, when the operations being planned record them.
    fn record_field(&mut self, site: &OperandSite, index: usize, start: usize, end: usize) {
        if let Some(ranges) = &mut self.field_ranges {
            let mut path = site.path.clone();
            path.push(index as u32);
            ranges.push(FieldRange { path, start, end });
        }
    }

    /// The work of the field at `index` of a literal stored field by field:
    /// see [`Self::plan_literal_fields_at`].
    #[allow(clippy::too_many_arguments)]
    fn plan_literal_field(
        &mut self,
        site: &OperandSite,
        target: Option<&Place>,
        whole: &Target,
        index: usize,
        name: &str,
        field: &Value,
        ops: &mut Vec<Operation>,
    ) -> Result<(), super::PlanningError> {
        let mut path = site.path.clone();
        path.push(index as u32);
        let start = ops.len();
        self.plan_literal_field_work(site, target, whole, index, name, field, ops)?;
        self.record_part(&Planner::operand(site, &path), start, ops.len());
        Ok(())
    }

    /// The work of [`Self::plan_literal_field`].
    #[allow(clippy::too_many_arguments)]
    fn plan_literal_field_work(
        &mut self,
        site: &OperandSite,
        target: Option<&Place>,
        whole: &Target,
        index: usize,
        name: &str,
        field: &Value,
        ops: &mut Vec<Operation>,
    ) -> Result<(), super::PlanningError> {
        let mut path = site.path.clone();
        path.push(index as u32);
        let field_site = Planner::operand(site, &path);
        let field_ty = self.value_type(field);
        if !self.owns(&field_ty) {
            return Ok(());
        }
        let field_place = target.map(|target| {
            let mut field_place = target.clone();
            field_place.projections.push(crate::ir::Projection::Field(name.to_owned()));
            field_place.ty = field_ty.clone();
            field_place
        });
        let destination = match (&field_place, whole) {
            (Some(place), _) => Target::Place(place.clone()),
            (None, Target::Pointee(_)) => Target::Pointee(field_site.clone()),
            (None, whole) => whole.clone(),
        };
        if matches!(field.kind, ValueKind::Conditional { .. }) {
            let Some(recipe) = self.release(&field_site, &field_ty)? else {
                return Ok(());
            };
            let slot = next_slot(ops);
            ops.push(Operation::SaveOld { slot, target: destination.clone() });
            self.plan_arms(
                &field_site,
                field,
                ArmDestination {
                    target: Some(&destination),
                    saved: true,
                    place: field_place.as_ref(),
                    element: false,
                    fixed_array: field_ty.is_fixed_array(),
                    // A literal arm with no field place to name is built in
                    // an arm local, as every literal arm of a field store is.
                    literal_local: true,
                    refresh: None,
                },
            );
            ops.push(Operation::Store { target: destination, transfer: true });
            ops.push(Operation::ReleaseSaved { slot, recipe });
        } else if field_ty.is_fixed_array() {
            if let Some(recipe) = self.release(&field_site, &field_ty)? {
                ops.push(Operation::Release { target: destination.clone(), recipe });
            }
            ops.push(Operation::Store { target: destination.clone(), transfer: true });
            match &field.kind {
                ValueKind::ArrayLit { elements, .. } => {
                    self.plan_array_elements(&field_site, field_place.as_ref(), &destination, &field_ty, elements, ops)?
                }
                _ => self.source_clears(&field_site, field, ops),
            }
        } else if let Some(inner_fields) = match &field.kind {
            ValueKind::StructLit { name: inner_name, fields: inner_fields } if self.literal_needs_stores(inner_name, inner_fields) => {
                Some(inner_fields)
            }
            _ => None,
        } {
            self.plan_literal_fields_at(&field_site, field_place.as_ref(), &destination, inner_fields, ops)?;
        } else {
            // A field stored through a statement moves its source, a
            // temporary included, even inside a returned literal; a nested
            // literal stored whole moves each of its fields' sources.
            let saved = self.clear_temps;
            self.clear_temps = true;
            self.source_clears(&field_site, field, ops);
            self.clear_temps = saved;
        }
        Ok(())
    }
}

impl ArmPlan {
    /// The storage the arm stores its value into: the first store that does
    /// not fill a field of a literal arm built in its own storage.
    pub fn destination_store(&self) -> Option<&Target> {
        self.operations.iter().find_map(|op| match op {
            Operation::Store { target: Target::Pointee(site), .. }
                if site.path.len() > self.arm.path.len() && site.path.starts_with(&self.arm.path) =>
            {
                None
            }
            Operation::Store { target, .. } => Some(target),
            _ => None,
        })
    }

    /// Where the planned work of a site nested in this arm runs among the
    /// arm's operations, when the arm is a struct literal: the literal's
    /// fields are written in turn, so the work runs within the operations of
    /// the field it lies in. Work that fills a temporary the field empties
    /// runs right before that emptying, as an array literal's elements are
    /// each written and emptied in turn. Other work runs right before the
    /// field's save or store into the arm's storage (a field built there
    /// releases what that storage held before its value is evaluated) or
    /// before the field's first emptying, and after them when the field has
    /// neither, before the next field's work. `None` runs it before the
    /// arm's own operations; the operation count runs it after all of them.
    pub fn nested_work_position(&self, plan: &BodyPlan, nested: &OperandSite) -> Option<usize> {
        if self.fields.is_empty() || nested.path.len() <= self.arm.path.len() || !nested.path.starts_with(&self.arm.path) {
            return None;
        }
        // The deepest field holding the site: a field of a nested literal
        // stored field by field, or one of the arm literal's own.
        if let Some(range) = deepest_field(&self.inner, nested) {
            return Some(field_work_position(plan, &self.operations, range, nested));
        }
        let index = nested.path[self.arm.path.len()] as usize;
        let (start, end) = (*self.fields.get(index)?, *self.fields.get(index + 1)?);
        let field = FieldRange { path: nested.path[..=self.arm.path.len()].to_vec(), start, end };
        Some(field_work_position(plan, &self.operations, &field, nested))
    }
}

/// The deepest of `ranges` whose field holds the site `nested`.
pub fn deepest_field<'r>(ranges: &'r [FieldRange], nested: &OperandSite) -> Option<&'r FieldRange> {
    ranges
        .iter()
        .filter(|range| nested.path.len() > range.path.len() && nested.path.starts_with(&range.path))
        .max_by_key(|range| range.path.len())
}

/// Where the planned work of the site `nested`, inside the literal field
/// `field` whose operations lie in `operations`, runs: see
/// [`ArmPlan::nested_work_position`].
pub fn field_work_position(plan: &BodyPlan, operations: &[Operation], field: &FieldRange, nested: &OperandSite) -> usize {
    let (start, end) = (field.start, field.end);
    let range = &operations[start..end];
    let filled: Vec<u32> = plan
        .operations(nested)
        .unwrap_or_default()
        .iter()
        .filter_map(|op| match op {
            Operation::Store { target: Target::Temp(temp), .. } => Some(*temp),
            _ => None,
        })
        .collect();
    let emptied = range
        .iter()
        .position(|op| matches!(op, Operation::Clear { target: Target::Temp(temp) } if filled.contains(temp)));
    let at = emptied.or_else(|| {
        range.iter().position(|op| match op {
            Operation::SaveOld { target: Target::Pointee(site), .. } | Operation::Store { target: Target::Pointee(site), .. } => {
                site.path.starts_with(&field.path)
            }
            Operation::Clear { .. } => true,
            _ => false,
        })
    });
    at.map_or(end, |at| start + at)
}

/// The next unused save or stage slot of a site's operations.
pub(super) fn next_slot(ops: &[Operation]) -> u32 {
    ops.iter()
        .filter_map(|op| match op {
            Operation::SaveOld { slot, .. } | Operation::Stage { slot } => Some(*slot + 1),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// The storage a projected arm addresses, for a runtime comparison.
fn arm_storage(site: &OperandSite, arm: &Value) -> Target {
    match super::exits::projected_place(arm) {
        Some(place) => Target::Place(place),
        None => Target::Pointee(site.clone()),
    }
}

/// True when an arm is a projection that may name the destination through
/// another index or alias spelling.
fn arm_is_projected_place(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Member { .. } | ValueKind::Index { .. } => true,
        ValueKind::Place(place) => !place.projections.is_empty() || matches!(place.base, PlaceBase::DerefTemp { .. }),
        _ => false,
    }
}

/// True when an arm is a member or element read of storage whose address can
/// be taken: such an arm may name the destination through another spelling,
/// so a saved store compares the two addresses after storing it.
fn arm_is_addressable_projection(value: &Value) -> bool {
    matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) && is_addressable(value)
}

/// True when a value has storage whose address is a legal C lvalue: a place,
/// a temporary, a dereference, or a projection or conditional of them. A
/// call result is an rvalue.
fn is_addressable(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } | ValueKind::Aggregate => true,
        ValueKind::Unary {
            op: crate::ast::UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => is_addressable(base),
        ValueKind::Conditional {
            then_value, else_value, ..
        } => is_addressable(then_value) && is_addressable(else_value),
        _ => false,
    }
}

/// True when a value carries a fill or move-out deferred to its own turn.
fn has_deferred_fill(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } => has_deferred_fill(base),
        ValueKind::Index { base, index } => has_deferred_fill(base) || has_deferred_fill(index),
        ValueKind::Unary { operand, .. } => has_deferred_fill(operand),
        ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| has_deferred_fill(field)),
        _ => false,
    }
}


/// True when two places name the same storage path (their types may be
/// unresolved at this stage).
fn same_pointer_storage(one: &Place, two: &Place) -> bool {
    one.base == two.base && one.projections == two.projections
}

/// The storage a raw pointer value may address, following local aliases.
fn raw_alias_targets(value: &Value, aliases: &[(Place, Place)]) -> Vec<Place> {
    match &value.kind {
        ValueKind::Cast { value: inner, .. } => raw_alias_targets(inner, aliases),
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => {
            let mut targets = raw_alias_targets(then_value, aliases);
            targets.extend(raw_alias_targets(else_value, aliases));
            targets
        }
        ValueKind::Unary {
            op: crate::ast::UnaryOp::AddressOf,
            operand,
        } => {
            if let Some(place) = super::exits::projected_place(operand) {
                return vec![place];
            }
            if let ValueKind::Unary {
                op: crate::ast::UnaryOp::Deref,
                operand: pointer,
            } = &operand.kind
            {
                return raw_alias_targets(pointer, aliases);
            }
            Vec::new()
        }
        _ => match super::exits::projected_place(value) {
            Some(place) => aliases
                .iter()
                .filter(|(storage, _)| same_pointer_storage(storage, &place))
                .map(|(_, target)| target.clone())
                .collect(),
            None => Vec::new(),
        },
    }
}

/// The raw pointer storage a function initializes from a place address,
/// including fields, aggregate elements, conditionals, copies and branch
/// reassignments. The analysis is deliberately conservative: every possible
/// alias of a pointer storage place is kept.
fn raw_pointer_aliases(graph: &crate::ir::Function) -> Vec<(Place, Place)> {
    fn add(aliases: &mut Vec<(Place, Place)>, storage: &Place, target: &Place) {
        let known = aliases.iter().any(|(known_storage, known_target)| {
            same_pointer_storage(known_storage, storage) && same_pointer_storage(known_target, target)
        });
        if !known {
            aliases.push((storage.clone(), target.clone()));
        }
    }
    fn collect(target: &Place, value: &Value, aliases: &mut Vec<(Place, Place)>) {
        let targets = raw_alias_targets(value, aliases);
        for target_place in targets {
            add(aliases, target, &target_place);
        }
        match &value.kind {
            ValueKind::StructLit { fields, .. } => {
                for (name, field) in fields {
                    let mut child = target.clone();
                    child.projections.push(crate::ir::Projection::Field(name.clone()));
                    child.ty = field.ty.clone();
                    collect(&child, field, aliases);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for (index, element) in elements.iter().enumerate() {
                    let mut child = target.clone();
                    child.projections.push(crate::ir::Projection::Element(Some(index)));
                    child.ty = element.ty.clone();
                    collect(&child, element, aliases);
                }
                if let Some(fill) = fill {
                    let mut child = target.clone();
                    child.projections.push(crate::ir::Projection::Element(None));
                    child.ty = fill.ty.clone();
                    collect(&child, fill, aliases);
                }
            }
            _ => {}
        }
    }
    let mut aliases: Vec<(Place, Place)> = Vec::new();
    loop {
        let before = aliases.len();
        for block in &graph.blocks {
            for instr in &block.statements {
                match &instr.statement {
                    Statement::Assign { target, value } | Statement::Adopt { target, value } => {
                        collect(target, value, &mut aliases);
                    }
                    _ => {}
                }
            }
        }
        if aliases.len() == before {
            break;
        }
    }
    aliases
}
