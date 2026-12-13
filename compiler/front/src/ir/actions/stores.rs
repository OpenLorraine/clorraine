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
use super::conditionals::ArmDestination;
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
        let Some(recipe) = self.decide(site, &target.ty, &ty, self.place_param_origin(target))? else {
            return Ok(Some(vec![Operation::Store {
                target: place,
                transfer: false,
            }]));
        };
        let element_target = target
            .projections
            .iter()
            .any(|projection| matches!(projection, Projection::Element(_) | Projection::ElementTemp(_)));
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            // An owned conditional keeps the old value in a save while the
            // chosen arm is stored; an arm that names the destination stores
            // the save back. The save is released once afterwards.
            self.plan_arms(
                &value_site,
                value,
                ArmDestination {
                    target: Some(&place),
                    saved: true,
                    place: Some(target),
                    element: element_target,
                    fixed_array: ty.is_fixed_array(),
                },
            );
            return Ok(Some(vec![
                Operation::SaveOld { slot: 0, target: place.clone() },
                Operation::Store { target: place, transfer: true },
                Operation::ReleaseSaved { slot: 0, recipe },
            ]));
        }
        let mut ops = Vec::new();
        if ty.is_fixed_array() {
            // A fixed array is copied by bytes; a right side that may read the
            // destination keeps the old elements until the copy has run, and
            // a source that is the destination itself leaves the save a
            // duplicate, which the address comparison empties instead.
            let reads_target = value_reads_base(value, target)
                || value_reads_named_binding(value)
                || value_reads_alias(value)
                || value_reads_raw_deref(value)
                || self.raw_read_may_reach(target, value);
            if matches!(value.kind, ValueKind::Call { .. }) {
                ops.push(Operation::Stage { slot: 0 });
                ops.push(Operation::Release { target: place.clone(), recipe });
                ops.push(Operation::Store { target: place, transfer: true });
            } else if reads_target && matches!(value.kind, ValueKind::ArrayLit { .. }) {
                // A literal that reads the destination is evaluated into a
                // staged array first; the old bytes are then saved, the staged
                // elements move in, and the save is released.
                ops.push(Operation::Stage { slot: 0 });
                ops.push(Operation::SaveOld { slot: 1, target: place.clone() });
                ops.push(Operation::Store { target: place, transfer: true });
                ops.push(Operation::Clear { target: Target::Saved(0) });
                ops.push(Operation::ReleaseSaved { slot: 1, recipe });
            } else if reads_target {
                // The comparison comes before the source is emptied: a
                // source that is the destination keeps its value and the
                // duplicate save is emptied instead of released.
                ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
                ops.push(Operation::Store { target: place.clone(), transfer: true });
                ops.push(Operation::CompareAddresses {
                    target: place,
                    source: value_storage(&value_site, value),
                });
                self.source_clears(&value_site, value, &mut ops);
                ops.push(Operation::ReleaseSaved { slot: 0, recipe });
            } else {
                ops.push(Operation::Release { target: place.clone(), recipe });
                ops.push(Operation::Store { target: place, transfer: true });
                self.source_clears(&value_site, value, &mut ops);
            }
            return Ok(Some(ops));
        }
        if let ValueKind::StructLit { name, fields } = &value.kind {
            if self.literal_needs_stores(name, fields) {
                return Ok(Some(self.plan_literal_store(&value_site, target, fields, recipe)?));
            }
        }
        // An owned replacement always releases the old value, including a
        // type whose release has no expression of its own (a struct whose
        // owned storage is a fixed-array field).
        let moves_pointee = value_moves_pointee(value);
        // A projection read through an explicit dereference (`(*p).s`) is the
        // same read as `p.s` when the destination is reachable through a raw
        // pointer.
        let raw_projection = moves_pointee
            && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
            && self.raw_reachable(&target.base);
        let reads_target = value_reads_base(value, target)
            || self.raw_read_may_reach(target, value)
            || raw_projection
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
            // A source that names storage the destination may be (a raw
            // pointee, a projection through a raw pointer) is compared before
            // it is emptied: equal addresses keep the value and empty the
            // duplicate save.
            let names_raw_storage = moves_pointee
                || (value_names_storage(value) && self.raw_read_may_reach(target, value));
            ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
            ops.push(Operation::Store { target: place.clone(), transfer: true });
            if names_raw_storage {
                ops.push(Operation::CompareAddresses {
                    target: place,
                    source: value_storage(&value_site, value),
                });
            }
            if moves_pointee || names_raw_storage {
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
        let release = self.decide(site, &target.ty, &target_ty, self.place_param_origin(target))?;
        let owned = self.decide(site, &source.ty, &source_ty, self.place_param_origin(source))?.is_some();
        // The same place on both sides is already where the value belongs.
        if owned && target == source {
            return Ok(Vec::new());
        }
        // A source reached through a raw pointer may be the destination
        // itself: the old value is saved, the source moves in and is emptied,
        // and the addresses decide whether the save is released or emptied.
        if let (Some(recipe), true) = (release, owned && self.raw_read_may_reach(target, &Value::new(source_ty.clone(), ValueKind::Place(source.clone())))) {
            return Ok(vec![
                Operation::SaveOld { slot: 0, target: destination.clone() },
                Operation::Store { target: destination.clone(), transfer: true },
                Operation::CompareAddresses { target: destination, source: Target::Place(source.clone()) },
                Operation::Clear { target: Target::Place(source.clone()) },
                Operation::ReleaseSaved { slot: 0, recipe },
            ]);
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
        Ok(if self.decide(site, &place.ty, &ty, self.place_param_origin(place))?.is_some() {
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
        if self.decide(site, &value.ty, &ty, self.value_param_origin(value))?.is_some() {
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
            self.plan_arms(
                &value_site,
                value,
                ArmDestination {
                    target: Some(&pointee),
                    saved: true,
                    place: saved.as_ref(),
                    element: true,
                    fixed_array: ty.is_fixed_array(),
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
                // The literal is built in a staged destination, the element's
                // old value is released, and the staged value moves in.
                return Ok(vec![
                    Operation::Stage { slot: 0 },
                    Operation::Release { target: pointee.clone(), recipe },
                    Operation::Store { target: pointee, transfer: true },
                    Operation::Clear { target: Target::Saved(0) },
                ]);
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
            ops.push(Operation::SaveOld { slot: 0, target: pointee.clone() });
            ops.push(Operation::Store { target: pointee, transfer: true });
            self.source_clears(&value_site, value, &mut ops);
            ops.push(Operation::ReleaseSaved { slot: 0, recipe });
            return Ok(ops);
        }
        if value_reads_named_binding(value)
            || value_reads_alias(value)
            || value_moves_pointee(value)
            || self.pointee_raw_read(pointer, value)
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
        let transfer = self.decide(site, &place.ty, &ty, self.place_param_origin(place))?.is_some();
        Ok(Some(vec![Operation::Store {
            target: Target::Place(place.clone()),
            transfer,
        }]))
    }

    /// The emptying of a stored value's sources: a place, a projection of
    /// storage, a raw read's pointee, each arm of a conditional, and the owned
    /// fields of a literal.
    ///
    /// A conditional's sources are emptied per arm, on the path that chose the
    /// arm, through its [`super::ConditionalPlan`]; a site that already planned
    /// the conditional's arms with a destination keeps that plan.
    pub(super) fn source_clears(&mut self, site: &OperandSite, value: &Value, ops: &mut Vec<Operation>) {
        if let ValueKind::Conditional { .. } = &value.kind {
            if !self.conditionals.contains_key(site) && self.owns(&self.value_type(value)) {
                self.plan_arms(
                    site,
                    value,
                    ArmDestination {
                        target: None,
                        saved: false,
                        place: None,
                        element: false,
                        fixed_array: false,
                    },
                );
            }
            return;
        }
        if matches!(value.kind, ValueKind::Null) || !self.owns(&self.value_type(value)) {
            return;
        }
        self.return_source_clears(site, value, ops);
    }

    /// True when an owning store's value cannot observe the destination's old
    /// value, so the old value may be released before the value is evaluated.
    pub(super) fn store_value_is_stable(&self, target: &Place, value: &Value) -> bool {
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

/// The storage a stored value names, for a runtime address comparison.
fn value_storage(site: &OperandSite, value: &Value) -> Target {
    match super::exits::projected_place(value) {
        Some(place) => Target::Place(place),
        None => Target::Pointee(site.clone()),
    }
}

/// The place a pointer of the form `&place` addresses, when it has one.
fn pointee_place(pointer: &Value) -> Option<Place> {
    match &pointer.kind {
        ValueKind::Unary {
            op: crate::ast::UnaryOp::AddressOf,
            operand,
        } => super::exits::projected_place(operand),
        _ => None,
    }
}
