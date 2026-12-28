//! Stores through a pointer-derived address.
//!
//! A store through the address of an element or a raw pointer releases the
//! pointee's old value once. The pointer may reach storage the right side
//! reads through another base, so such a right side keeps the old value in a
//! save until the store has run, and an owned conditional moves only its
//! chosen arm into the pointee.

use super::analysis::{
    pointer_targets_local_storage, store_value_is_constant, value_is_stable_alias_source, value_moves_pointee,
    value_names_storage, value_reads_alias, value_reads_capture, value_reads_named_binding,
};
use super::conditionals::ArmDestination;
use super::stores::value_storage;
use super::{Operation, Planner, PlanningError, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Place, PlaceBase, Value, ValueKind};

impl Planner<'_, '_, '_> {
    /// A store through a pointer-derived address.
    pub(super) fn plan_store_pointer(
        &mut self,
        site: &OperandSite,
        pointer: &Value,
        value: &Value,
    ) -> Result<Vec<Operation>, PlanningError> {
        let ty = self.value_type(pointer);
        let pointee = Target::Pointee(Planner::operand(site, &[0]));
        let value_site = Planner::operand(site, &[1]);
        let Some(recipe) = self.decide(site, &pointer.ty, &ty, self.value_param_origin(pointer))? else {
            return Ok(vec![Operation::Store {
                target: pointee,
                transfer: false,
            }]);
        };
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            // The element keeps its old value in a save while the chosen arm
            // is stored; a projected arm may be the element itself.
            let saved = pointee_place(pointer);
            let stored = crate::ir::stored_place(pointer);
            self.plan_arms(
                &value_site,
                value,
                ArmDestination {
                    target: Some(&pointee),
                    saved: true,
                    place: saved.as_ref(),
                    element: true,
                    fixed_array: ty.is_fixed_array(),
                    literal_local: false,
                    refresh: stored.as_ref(),
                },
            );
            return Ok(vec![
                Operation::SaveOld { slot: 0, target: pointee.clone() },
                Operation::Store { target: pointee, transfer: true },
                Operation::ReleaseSaved { slot: 0, recipe },
            ]);
        }
        if let ValueKind::StructLit { name, fields } = &value.kind {
            if !ty.is_fixed_array() && self.literal_needs_stores(name, fields) {
                // The literal is built in a staged destination, its fields
                // moving their sources there, the element's old value is
                // released, and the staged value moves in.
                let mut ops = vec![Operation::Stage { slot: 0 }];
                self.plan_literal_fields_at(&value_site, None, &Target::Saved(0), fields, &mut ops)?;
                ops.extend([
                    Operation::Release { target: pointee.clone(), recipe },
                    Operation::Store { target: pointee, transfer: true },
                    Operation::Clear { target: Target::Saved(0) },
                ]);
                return Ok(ops);
            }
        }
        let mut ops = Vec::new();
        if ty.is_fixed_array() {
            // The pointer may alias the value, so the old elements are always
            // saved; a stable source of the same storage is compared first.
            if value_names_storage(value) && value_is_stable_alias_source(value) {
                ops.push(Operation::CompareAddresses {
                    target: pointee.clone(),
                    source: Target::Pointee(value_site.clone()),
                });
            }
            match &value.kind {
                // A call fills a staged array before the old elements are
                // released.
                ValueKind::Call { .. } => {
                    ops.push(Operation::Stage { slot: 0 });
                    ops.push(Operation::Release { target: pointee.clone(), recipe });
                    ops.push(Operation::Store { target: pointee, transfer: true });
                }
                // A literal is staged element by element, then the old
                // elements are saved, the staged ones move in, and the save
                // is released.
                ValueKind::ArrayLit { elements, .. } => {
                    let stage = super::conditionals::next_slot(&ops);
                    ops.push(Operation::Stage { slot: stage });
                    self.plan_array_elements(&value_site, None, &Target::Saved(stage), &ty, elements, &mut ops)?;
                    let slot = super::conditionals::next_slot(&ops);
                    ops.push(Operation::SaveOld { slot, target: pointee.clone() });
                    ops.push(Operation::Store { target: pointee, transfer: true });
                    ops.push(Operation::Clear { target: Target::Saved(stage) });
                    ops.push(Operation::ReleaseSaved { slot, recipe });
                }
                // Any other value is copied in and its sources emptied; the
                // addresses then decide whether the save is a duplicate of
                // the value, emptied, or the old value, released.
                _ => {
                    ops.push(Operation::SaveOld { slot: 0, target: pointee.clone() });
                    ops.push(Operation::Store { target: pointee.clone(), transfer: true });
                    self.source_clears(&value_site, value, &mut ops);
                    ops.push(Operation::CompareAddresses {
                        target: pointee,
                        source: value_storage(&value_site, value),
                    });
                    ops.push(Operation::ReleaseSaved { slot: 0, recipe });
                }
            }
            return Ok(ops);
        }
        let stored = crate::ir::stored_place(pointer);
        let captured = stored.as_ref().is_none_or(|place| matches!(place.base, PlaceBase::EnvField { .. } | PlaceBase::DerefTemp { .. }));
        if value_reads_named_binding(value)
            || (captured && value_reads_capture(value))
            || value_reads_alias(value)
            || value_moves_pointee(value)
            || (self.follows_pointer(value) && stored.as_ref().is_none_or(|place| self.exposed(place)))
            || self.element_store_reads_old_value(pointer, value)
        {
            // The right side may read the element through another base, so
            // the old value is saved until the store has run; a right side
            // naming storage may be the element itself, which the addresses
            // decide.
            if value_names_storage(value) {
                ops.push(Operation::CompareAddresses {
                    target: pointee.clone(),
                    source: Target::Pointee(value_site.clone()),
                });
            }
            // A call that may change the element runs between two saves; the
            // second holds what the element has left, and only that one is
            // released.
            let changed = matches!(value.kind, ValueKind::Call { .. })
                && self.may_modify_stored(value, stored.as_ref());
            if changed {
                ops.push(Operation::SaveOld { slot: 0, target: pointee.clone() });
            }
            let slot = super::conditionals::next_slot(&ops);
            ops.push(Operation::SaveOld { slot, target: pointee.clone() });
            ops.push(Operation::Store { target: pointee, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
            ops.push(Operation::ReleaseSaved { slot, recipe });
        } else {
            ops.push(Operation::Release { target: pointee.clone(), recipe });
            ops.push(Operation::Store { target: pointee, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
        }
        Ok(ops)
    }

    /// True when an owning store through `pointer` must evaluate `value`
    /// before it releases the element's old value.
    fn element_store_reads_old_value(&self, pointer: &Value, value: &Value) -> bool {
        if store_value_is_constant(value) {
            return false;
        }
        if pointer_targets_local_storage(pointer) {
            self.value_reads_reaching_storage(value, true) || self.may_read_exposed(value, crate::ir::stored_place(pointer).as_ref())
        } else {
            true
        }
    }
}

/// The place a pointer of the form `&place` addresses, when it has one.
fn pointee_place(pointer: &Value) -> Option<Place> {
    match &pointer.kind {
        ValueKind::Unary {
            op: crate::ops::UnaryOp::AddressOf,
            operand,
        } => super::exits::projected_place(operand),
        _ => None,
    }
}
