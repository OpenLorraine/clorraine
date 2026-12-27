//! Stores, transfers and source emptying.
//!
//! A store over an owned place releases the place's old value exactly once,
//! in the order that keeps a right side that may read the old value safe: a
//! right side that cannot observe it runs after the release; one that may
//! reach it through other storage is staged first; one that reads the target
//! itself keeps the old value in a save slot until the store has run. A
//! transfer empties its source; a duplicable instance copies and keeps it.

use super::analysis::{
    store_value_is_constant, value_moves_pointee, value_names_storage, value_reads_alias, value_reads_base,
    value_reads_named_binding, value_reads_raw_deref, value_reads_with,
};
use super::conditionals::ArmDestination;
use super::{Operation, Planner, PlanningError, Target};
use crate::ir::concrete::{OperandSite, Position};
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
                    literal_local: false,
                    refresh: Some(target),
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
                || self.raw_read_may_reach(target, value)
                || (self.raw_reachable(&target.base) && self.calls_with_module_pointer(value));
            if matches!(value.kind, ValueKind::Call { .. }) {
                ops.push(Operation::Stage { slot: 0 });
                ops.push(Operation::Release { target: place.clone(), recipe });
                ops.push(Operation::Store { target: place, transfer: true });
            } else if let (true, ValueKind::ArrayLit { elements, .. }) = (reads_target, &value.kind) {
                // A literal that reads the destination is evaluated into a
                // staged array first, each element moving its source as it is
                // stored there; the old bytes are then saved, the staged
                // elements move in, and the save is released.
                ops.push(Operation::Stage { slot: 0 });
                self.plan_array_elements(&value_site, None, &Target::Saved(0), &ty, elements, &mut ops)?;
                let slot = super::conditionals::next_slot(&ops);
                ops.push(Operation::SaveOld { slot, target: place.clone() });
                ops.push(Operation::Store { target: place, transfer: true });
                ops.push(Operation::Clear { target: Target::Saved(0) });
                ops.push(Operation::ReleaseSaved { slot, recipe });
            } else if let ValueKind::ArrayLit { elements, .. } = &value.kind {
                // The old elements are released, then every element is stored
                // in place and moves its source.
                ops.push(Operation::Release { target: place.clone(), recipe });
                ops.push(Operation::Store { target: place.clone(), transfer: true });
                self.plan_array_elements(&value_site, Some(target), &place, &ty, elements, &mut ops)?;
            } else if reads_target
                && (self.raw_read_may_reach(target, value)
                    || (value_moves_pointee(value) && self.raw_reachable(&target.base)))
            {
                // A value read through a raw pointer (`*p`, `p.xs`, `(*p).xs`)
                // may be the destination itself: the comparison comes before the source
                // is emptied, so a source that is the destination keeps its
                // value and the duplicate save is emptied instead of
                // released.
                ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
                ops.push(Operation::Store { target: place.clone(), transfer: true });
                ops.push(Operation::CompareAddresses {
                    target: place,
                    source: value_storage(&value_site, value),
                });
                self.source_clears(&value_site, value, &mut ops);
                ops.push(Operation::ReleaseSaved { slot: 0, recipe });
            } else if reads_target {
                // Any other right side that may read the destination is
                // copied in and its sources emptied before the addresses are
                // compared; equal addresses empty the duplicate save instead
                // of releasing it.
                ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
                ops.push(Operation::Store { target: place.clone(), transfer: true });
                self.source_clears(&value_site, value, &mut ops);
                ops.push(Operation::CompareAddresses {
                    target: place,
                    source: value_storage(&value_site, value),
                });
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
        // A value read through an explicit dereference (`*p`, `(*p).s`) may be
        // the destination when a raw pointer can reach that.
        let raw_projection = moves_pointee && self.raw_reachable(&target.base);
        // The destination behind a pointer may be the variable that the value
        // names.
        let named_through_raw = value_names_storage(value) && self.reached_through_raw(target);
        let reads_target = value_reads_base(value, target)
            || self.raw_read_may_reach(target, value)
            || raw_projection
            || named_through_raw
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
                || named_through_raw
                || (value_names_storage(value) && self.raw_read_may_reach(target, value));
            ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
            if self.whole_call_may_modify(value, Some(target)) {
                ops.push(Operation::SaveOld { slot: 0, target: place.clone() });
            }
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
    /// value is never released. A literal only statements can fill is zeroed
    /// and stored field by field, each field moving its source.
    pub(super) fn plan_adopt(
        &mut self,
        site: &OperandSite,
        target: &Place,
        value: &Value,
    ) -> Result<Vec<Operation>, PlanningError> {
        let ty = self.place_type(target);
        let mut ops = vec![Operation::Store {
            target: Target::Place(target.clone()),
            transfer: self.owns(&ty),
        }];
        if let ValueKind::StructLit { name, fields } = &value.kind {
            if self.literal_needs_stores(name, fields) {
                self.plan_literal_fields(&Planner::operand(site, &[0]), target, fields, &mut ops)?;
            }
        }
        Ok(ops)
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
        let start = ops.len();
        self.source_clears_work(site, value, ops);
        self.record_part(site, start, ops.len());
    }

    /// The emptying of [`Self::source_clears`].
    fn source_clears_work(&mut self, site: &OperandSite, value: &Value, ops: &mut Vec<Operation>) {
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
                        literal_local: false,
                        refresh: None,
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

    /// The work of storing an array literal's elements one by one into
    /// `target`, or into the unnamed storage `whole` (a staged array, the
    /// caller's result) when there is no place, in element order. In storage
    /// a literal is built in (a discard destination, an arm or return local)
    /// each element is addressed at its own operand site.
    ///
    /// A row of a multi-extent array is itself an array store: a literal row
    /// stores its elements, a call row is staged and released over the old
    /// row, a conditional row keeps the old row in a save while its chosen
    /// arm moves in, and any other owned row releases the old row and moves
    /// its source. An element literal with fields only statements can fill
    /// stores its fields; an owned conditional element keeps the old element
    /// in a save while its chosen arm moves in; every other owned element
    /// moves its source as it is stored, a temporary included. Save slots
    /// continue the site's numbering.
    pub(super) fn plan_array_elements(
        &mut self,
        site: &OperandSite,
        target: Option<&Place>,
        whole: &Target,
        ty: &Ty,
        elements: &[Value],
        ops: &mut Vec<Operation>,
    ) -> Result<(), PlanningError> {
        let crate::types::TyKind::Array { element, extents } = &ty.kind else {
            return Ok(());
        };
        for (index, value) in elements.iter().enumerate() {
            let mut path = site.path.clone();
            path.push(index as u32);
            let element_site = Planner::operand(site, &path);
            let start = ops.len();
            self.plan_array_element(site, target, whole, element, extents, index, value, ops)?;
            self.record_part(&element_site, start, ops.len());
        }
        Ok(())
    }

    /// The work of storing the element or row at `index` of an array literal:
    /// see [`Self::plan_array_elements`].
    #[allow(clippy::too_many_arguments)]
    fn plan_array_element(
        &mut self,
        site: &OperandSite,
        target: Option<&Place>,
        whole: &Target,
        element: &Ty,
        extents: &[Option<usize>],
        index: usize,
        value: &Value,
        ops: &mut Vec<Operation>,
    ) -> Result<(), PlanningError> {
        let row_ty = (extents.len() > 1).then(|| Ty::array(element.clone(), extents[1..].to_vec()));
        let element_ty = row_ty.clone().unwrap_or_else(|| element.clone());
        let mut path = site.path.clone();
        path.push(index as u32);
        let element_site = Planner::operand(site, &path);
        let place = target.map(|target| {
            let mut place = target.clone();
            place.projections.push(Projection::Element(Some(index)));
            place.ty = element_ty.clone();
            place
        });
        let destination = match (&place, whole) {
            (Some(place), _) => Target::Place(place.clone()),
            (None, Target::Pointee(whole)) if !(whole.position == Position::Terminator && whole.path.is_empty()) => {
                Target::Pointee(element_site.clone())
            }
            (None, whole) => whole.clone(),
        };
        let slot = super::conditionals::next_slot(ops);
        if row_ty.is_some() {
            if let ValueKind::ArrayLit { elements: row, .. } = &value.kind {
                self.plan_array_elements(&element_site, place.as_ref(), whole, &element_ty, row, ops)?;
                return Ok(());
            }
            let Some(recipe) = self.release(&element_site, &element_ty)? else {
                ops.push(Operation::Store { target: destination, transfer: false });
                return Ok(());
            };
            // A row of a returned array is stored into the result, but its
            // old value, and a conditional row's chosen arm, are the row's
            // own: they name the row, not the whole result.
            let row = match (&place, whole) {
                (None, Target::Pointee(whole)) if whole.position == Position::Terminator && whole.path.is_empty() => {
                    Target::Pointee(element_site.clone())
                }
                _ => destination.clone(),
            };
            match &value.kind {
                ValueKind::Conditional { .. } => {
                    ops.push(Operation::SaveOld { slot, target: row.clone() });
                    self.plan_arms(
                        &element_site,
                        value,
                        ArmDestination {
                            target: Some(&row),
                            saved: true,
                            place: place.as_ref(),
                            element: false,
                            fixed_array: true,
                            literal_local: false,
                            refresh: None,
                        },
                    );
                    ops.push(Operation::Store { target: destination, transfer: true });
                    ops.push(Operation::ReleaseSaved { slot, recipe });
                }
                ValueKind::Call { .. } => {
                    ops.push(Operation::Stage { slot });
                    ops.push(row_release(&row, recipe));
                    ops.push(Operation::Store { target: destination, transfer: true });
                }
                _ => {
                    ops.push(row_release(&row, recipe));
                    ops.push(Operation::Store { target: destination, transfer: true });
                    self.source_clears(&element_site, value, ops);
                }
            }
            return Ok(());
        }
        // An element literal stores its fields into its place, or, when
        // the whole has no place (a discard destination, a return local,
        // the caller's result, an array staged before its store), fills its
        // part of the whole and builds its fields in the element's own
        // storage there.
        if let (ValueKind::StructLit { name, fields }, true) =
            (&value.kind, place.is_some() || matches!(whole, Target::Pointee(_) | Target::Saved(_)))
        {
            if self.literal_needs_stores(name, fields) {
                if place.is_none() {
                    ops.push(Operation::Store { target: destination.clone(), transfer: true });
                }
                self.plan_literal_fields_at(&element_site, place.as_ref(), &destination, fields, ops)?;
                return Ok(());
            }
        }
        if !self.owns(&element_ty) {
            ops.push(Operation::Store { target: destination, transfer: false });
            return Ok(());
        }
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            let Some(recipe) = self.release(&element_site, &element_ty)? else {
                return Ok(());
            };
            ops.push(Operation::SaveOld { slot, target: destination.clone() });
            self.plan_arms(
                &element_site,
                value,
                ArmDestination {
                    target: Some(&destination),
                    saved: true,
                    place: place.as_ref(),
                    element: false,
                    fixed_array: false,
                    literal_local: false,
                    refresh: None,
                },
            );
            ops.push(Operation::Store { target: destination, transfer: true });
            ops.push(Operation::ReleaseSaved { slot, recipe });
            return Ok(());
        }
        ops.push(Operation::Store { target: destination, transfer: true });
        let saved = self.clear_temps;
        self.clear_temps = true;
        self.source_clears(&element_site, value, ops);
        self.clear_temps = saved;
        Ok(())
    }

    /// True when an owning store's value cannot observe the destination's old
    /// value, so the old value may be released before the value is evaluated.
    pub(super) fn store_value_is_stable(&self, target: &Place, value: &Value) -> bool {
        if store_value_is_constant(value) {
            return true;
        }
        if matches!(target.base, PlaceBase::Global(_)) || self.reached_through_raw(target) {
            return false;
        }
        // The value may read the destination through a pointer, or a function
        // of the program through one that the module holds.
        if self.raw_reachable(&target.base) && self.calls_with_module_pointer(value) || self.raw_read_may_reach(target, value) {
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

    /// True when `value` reads a place or temporary whose type can reach
    /// other storage.
    pub(super) fn value_reads_reaching_storage(&self, value: &Value, views: bool) -> bool {
        value_reads_with(
            value,
            &|place| self.types.reaches_storage(&self.place_type(place), views),
            &|temp| self.types.reaches_storage(&self.value_type(temp), views),
        )
    }
}

/// The release of an array row's old value: the row itself, or the staged
/// array the row belongs to.
fn row_release(destination: &Target, recipe: super::RecipeId) -> Operation {
    match destination {
        Target::Saved(slot) => Operation::ReleaseSaved { slot: *slot, recipe },
        target => Operation::Release { target: target.clone(), recipe },
    }
}

/// The storage a stored value names, for a runtime address comparison.
pub(super) fn value_storage(site: &OperandSite, value: &Value) -> Target {
    match super::exits::projected_place(value) {
        Some(place) => Target::Place(place),
        None => Target::Pointee(site.clone()),
    }
}
