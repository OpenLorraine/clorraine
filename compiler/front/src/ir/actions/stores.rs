//! Stores, transfers and source emptying.
//!
//! A store over an owned place releases the place's old value exactly once,
//! in the order that keeps a right side that may read the old value safe: a
//! right side that cannot observe it runs after the release; one that may
//! reach it through other storage is staged first; one that reads the target
//! itself keeps the old value in a save slot until the store has run. A
//! transfer empties its source; a duplicable instance copies and keeps it.

use super::analysis::{
    pointer_targets_local_storage, store_value_is_constant, value_is_stable_alias_source,
    value_moves_pointee, value_names_storage, value_reads_alias, value_reads_base,
    value_reads_named_binding, value_reads_raw_deref, value_reads_with,
};
use super::{Operation, Planner, PlanningError, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Place, PlaceBase, Projection, Value, ValueKind};
use crate::types::Ty;

impl Planner<'_, '_, '_> {
    /// An assignment of a value to a place.
    pub(super) fn plan_assign(
        &mut self,
        site: &OperandSite,
        target: &Place,
        value: &Value,
    ) -> Result<Option<Vec<Operation>>, PlanningError> {
        let ty = self.place_type(target);
        let value_site = Planner::operand(site, &[0]);
        let place = Target::Place(target.clone());
        let Some(recipe) = self.release(site, &ty)? else {
            return Ok(Some(vec![Operation::Store {
                target: place,
                transfer: false,
            }]));
        };
        let mut ops = Vec::new();
        if ty.is_fixed_array() {
            // A fixed array is copied by bytes; a right side that may read the
            // destination keeps the old elements until the copy has run.
            let reads_target = value_reads_base(value, target)
                || value_reads_named_binding(value)
                || value_reads_alias(value)
                || value_reads_raw_deref(value);
            if matches!(value.kind, ValueKind::Call { .. }) {
                ops.push(Operation::Stage { slot: 0 });
                ops.push(Operation::Release { target: place.clone(), recipe });
                ops.push(Operation::Store { target: place, transfer: true });
            } else if reads_target {
                ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
                ops.push(Operation::Store { target: place, transfer: true });
                self.source_clears(&value_site, value, &mut ops);
                ops.push(Operation::ReleaseSaved { slot: 0, recipe });
            } else {
                ops.push(Operation::Release { target: place.clone(), recipe });
                ops.push(Operation::Store { target: place, transfer: true });
                self.source_clears(&value_site, value, &mut ops);
            }
            return Ok(Some(ops));
        }
        if let ValueKind::Conditional { .. } = &value.kind {
            // An owned conditional moves the chosen arm into the destination
            // on its own path, after releasing the old value.
            ops.push(Operation::Release { target: place.clone(), recipe });
            ops.push(Operation::Store { target: place, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
            return Ok(Some(ops));
        }
        if !self.types.emits_drop(&ty) {
            ops.push(Operation::Store { target: place, transfer: true });
            return Ok(Some(ops));
        }
        let element_target = target
            .projections
            .iter()
            .any(|projection| matches!(projection, Projection::Element(_) | Projection::ElementTemp(_)));
        let moves_pointee = value_moves_pointee(value);
        let reads_target = value_reads_base(value, target)
            || (element_target && moves_pointee)
            || (element_target && (value_reads_named_binding(value) || value_reads_alias(value)))
            || (matches!(target.base, PlaceBase::DerefTemp { .. })
                && (value_reads_named_binding(value) || value_reads_alias(value)));
        if !reads_target && self.store_value_is_stable(target, value) {
            ops.push(Operation::Release { target: place.clone(), recipe });
            ops.push(Operation::Store { target: place, transfer: true });
            if moves_pointee {
                self.source_clears(&value_site, value, &mut ops);
            }
        } else if !reads_target {
            ops.push(Operation::Stage { slot: 0 });
            ops.push(Operation::Release { target: place.clone(), recipe });
            ops.push(Operation::Store { target: place, transfer: true });
            if moves_pointee {
                self.source_clears(&value_site, value, &mut ops);
            }
        } else {
            ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
            ops.push(Operation::Store { target: place, transfer: true });
            if moves_pointee {
                self.source_clears(&value_site, value, &mut ops);
            }
            ops.push(Operation::ReleaseSaved { slot: 0, recipe });
        }
        // A literal field that reads through a raw pointer moves the pointee.
        if let ValueKind::StructLit { fields, .. } = &value.kind {
            for (index, (_, field)) in fields.iter().enumerate() {
                if value_moves_pointee(field) && self.owns(&self.value_type(field)) {
                    ops.push(Operation::Clear {
                        target: Target::Pointee(Planner::operand(site, &[0, index as u32])),
                    });
                }
            }
        }
        Ok(Some(ops))
    }

    /// An adopted temporary: the consumer owns the value, so the previous
    /// value is never released.
    pub(super) fn plan_adopt(&mut self, target: &Place) -> Vec<Operation> {
        let ty = self.place_type(target);
        vec![Operation::Store {
            target: Target::Place(target.clone()),
            transfer: self.owns(&ty),
        }]
    }

    /// A transfer from one place to another.
    pub(super) fn plan_move(
        &mut self,
        site: &OperandSite,
        target: &Place,
        source: &Place,
    ) -> Result<Vec<Operation>, PlanningError> {
        let target_ty = self.place_type(target);
        let source_ty = self.place_type(source);
        let destination = Target::Place(target.clone());
        // A store into a member the declaration saw through a type parameter
        // is a view write at a view instance: the source is widened, not
        // moved.
        let recorded_known = !target.ty.is_unknown() && !crate::types::contains_param(&target.ty);
        if !recorded_known && crate::borrow::is_view_like(&target_ty) && !target_ty.is_fixed_array() {
            return Ok(vec![Operation::Store {
                target: destination,
                transfer: false,
            }]);
        }
        let release = self.release(site, &target_ty)?;
        let owned = self.release(site, &source_ty)?.is_some();
        // The same place on both sides is already where the value belongs.
        if owned && target == source {
            return Ok(Vec::new());
        }
        let mut ops = Vec::new();
        let runtime_source =
            owned && source.projections.iter().any(|projection| matches!(projection, Projection::ElementTemp(_)));
        if runtime_source {
            ops.push(Operation::CompareAddresses {
                target: destination.clone(),
                source: Target::Place(source.clone()),
            });
        }
        if let Some(recipe) = release {
            ops.push(Operation::Release {
                target: destination.clone(),
                recipe,
            });
        }
        ops.push(Operation::Store {
            target: destination,
            transfer: owned,
        });
        if owned {
            ops.push(Operation::Clear {
                target: Target::Place(source.clone()),
            });
        }
        Ok(ops)
    }

    /// The emptying of a place whose value a callee took.
    pub(super) fn plan_move_out(&mut self, site: &OperandSite, place: &Place) -> Result<Vec<Operation>, PlanningError> {
        let ty = self.place_type(place);
        Ok(if self.release(site, &ty)?.is_some() {
            vec![Operation::Clear {
                target: Target::Place(place.clone()),
            }]
        } else {
            Vec::new()
        })
    }

    /// The emptying of the storage a consumed value reads through.
    pub(super) fn plan_move_out_value(
        &mut self,
        site: &OperandSite,
        value: &Value,
    ) -> Result<Vec<Operation>, PlanningError> {
        let ty = self.value_type(value);
        let mut ops = Vec::new();
        if self.release(site, &ty)?.is_some() {
            self.source_clears(&Planner::operand(site, &[0]), value, &mut ops);
        }
        Ok(ops)
    }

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
        let Some(recipe) = self.release(site, &ty)? else {
            return Ok(vec![Operation::Store {
                target: pointee,
                transfer: false,
            }]);
        };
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
            ops.push(Operation::SaveOld { slot: 0, target: pointee.clone() });
            ops.push(Operation::Store { target: pointee, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
            ops.push(Operation::ReleaseSaved { slot: 0, recipe });
            return Ok(ops);
        }
        if let ValueKind::Conditional { .. } = &value.kind {
            ops.push(Operation::Release { target: pointee.clone(), recipe });
            ops.push(Operation::Store { target: pointee, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
            return Ok(ops);
        }
        if value_reads_named_binding(value)
            || value_reads_alias(value)
            || value_moves_pointee(value)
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
            ops.push(Operation::SaveOld { slot: 0, target: pointee.clone() });
            ops.push(Operation::Store { target: pointee, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
            ops.push(Operation::ReleaseSaved { slot: 0, recipe });
        } else {
            ops.push(Operation::Release { target: pointee.clone(), recipe });
            ops.push(Operation::Store { target: pointee, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
        }
        Ok(ops)
    }

    /// A call statement: a result stored into a place is the callee's fresh
    /// value. A call with no result place decides nothing: the lowering binds
    /// every owning or maybe-owning result to a statement temporary, so a
    /// discarded result owns nothing.
    pub(super) fn plan_call(
        &mut self,
        site: &OperandSite,
        result: Option<&Place>,
    ) -> Result<Option<Vec<Operation>>, PlanningError> {
        let Some(place) = result else {
            return Ok(None);
        };
        let ty = self.place_type(place);
        let transfer = self.release(site, &ty)?.is_some();
        Ok(Some(vec![Operation::Store {
            target: Target::Place(place.clone()),
            transfer,
        }]))
    }

    /// The emptying of a stored value's sources: a place, a projection of
    /// storage, a raw read's pointee, each arm of a conditional, and the owned
    /// fields of a literal.
    pub(super) fn source_clears(&self, site: &OperandSite, value: &Value, ops: &mut Vec<Operation>) {
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        {
            let mut then_path = site.path.clone();
            then_path.push(1);
            let mut else_path = site.path.clone();
            else_path.push(2);
            self.source_clears(&Planner::operand(site, &then_path), then_value, ops);
            self.source_clears(&Planner::operand(site, &else_path), else_value, ops);
            return;
        }
        if matches!(value.kind, ValueKind::Null) || !self.owns(&self.value_type(value)) {
            return;
        }
        self.return_source_clears(site, value, ops);
    }

    /// True when an owning store's value cannot observe the destination's old
    /// value, so the old value may be released before the value is evaluated.
    fn store_value_is_stable(&self, target: &Place, value: &Value) -> bool {
        if store_value_is_constant(value) {
            return true;
        }
        if matches!(target.base, PlaceBase::Global(_)) {
            return false;
        }
        let views = self.types.viewable(&self.place_type(target));
        let may_alias = |ty: &Ty| self.types.reaches_storage(ty, views) || self.types.holds_handle(ty);
        if matches!(target.base, PlaceBase::Param(_) | PlaceBase::EnvField { .. })
            && value_reads_with(
                value,
                &|place| {
                    matches!(place.base, PlaceBase::Param(_) | PlaceBase::EnvField { .. })
                        && may_alias(&self.place_type(place))
                },
                &|temp| may_alias(&self.value_type(temp)),
            )
        {
            return false;
        }
        !self.value_reads_reaching_storage(value, views)
    }

    /// True when an owning store through `pointer` must evaluate `value`
    /// before it releases the element's old value.
    fn element_store_reads_old_value(&self, pointer: &Value, value: &Value) -> bool {
        if store_value_is_constant(value) {
            return false;
        }
        if pointer_targets_local_storage(pointer) {
            self.value_reads_reaching_storage(value, true)
        } else {
            true
        }
    }

    /// True when `value` reads a place or temporary whose type can reach
    /// other storage.
    fn value_reads_reaching_storage(&self, value: &Value, views: bool) -> bool {
        value_reads_with(
            value,
            &|place| self.types.reaches_storage(&self.place_type(place), views),
            &|temp| self.types.reaches_storage(&self.value_type(temp), views),
        )
    }
}
