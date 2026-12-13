//! Fills and refills of compiler temporaries and named carriers.
//!
//! A materialization stores a value where it is evaluated. A carrier that a
//! loop or a re-executed guard fills again holds the previous fill, so the
//! fill releases that occupant first; the release is null-safe, so the first
//! fill releases nothing. An adopting carrier's consumer owns the value, so it
//! releases nothing. The `take` arguments the fill consumed are emptied after
//! it, on the path that evaluated it.

use super::conditionals::ArmDestination;
use super::{Operation, Planner, PlanningError, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Place, Value, ValueKind};

impl Planner<'_, '_, '_> {
    /// One materialization's operations.
    pub(super) fn plan_materialize(
        &mut self,
        site: &OperandSite,
        value: &Value,
    ) -> Result<Vec<Operation>, PlanningError> {
        let ValueKind::Materialize {
            temp,
            destination,
            value: inner,
            move_outs,
            value_move_outs,
            adopting,
        } = &value.kind
        else {
            return Ok(Vec::new());
        };
        let target = match (destination, temp) {
            (Some(place), _) => Target::Place(place.clone()),
            (None, Some(temp)) => Target::Temp(*temp),
            (None, None) => return Ok(Vec::new()),
        };
        let inner_ty = self.value_type(inner);
        let mut ops = Vec::new();
        let recipe = self.decide(site, &inner.ty, &inner_ty, self.value_param_origin(inner))?;
        let owned = recipe.is_some();
        if let (Some(recipe), false) = (recipe, *adopting) {
            ops.push(Operation::Release {
                target: target.clone(),
                recipe,
            });
        }
        ops.push(Operation::Store {
            target: target.clone(),
            transfer: owned,
        });
        // An owned conditional carrier takes only its chosen arm, so the arm
        // sources it consumes are emptied on that arm's path.
        let mut arm_sources = Vec::new();
        if owned && matches!(inner.kind, ValueKind::Conditional { .. }) {
            let mut path = site.path.clone();
            path.push(0);
            self.plan_arms(
                &Planner::operand(site, &path),
                inner,
                ArmDestination {
                    target: Some(&target),
                    saved: false,
                    place: None,
                    element: false,
                    fixed_array: false,
                },
            );
            leaf_places(inner, &mut arm_sources);
        }
        for place in move_outs {
            if arm_sources.iter().any(|arm| arm.base == place.base && arm.projections == place.projections) {
                continue;
            }
            let ty = self.place_type(place);
            if self.decide(site, &place.ty, &ty, self.place_param_origin(place))?.is_some() {
                ops.push(Operation::Clear {
                    target: Target::Place(place.clone()),
                });
            }
        }
        for (index, moved) in value_move_outs.iter().enumerate() {
            let ty = self.value_type(moved);
            if self.decide(site, &moved.ty, &ty, self.value_param_origin(moved))?.is_some() {
                let mut path = site.path.clone();
                path.push(1 + index as u32);
                self.source_clears(&Planner::operand(site, &path), moved, &mut ops);
            }
        }
        Ok(ops)
    }
}

/// The places the leaf arms of a conditional name through constant
/// projections.
fn leaf_places(value: &Value, out: &mut Vec<Place>) {
    match &value.kind {
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => {
            leaf_places(then_value, out);
            leaf_places(else_value, out);
        }
        _ => out.extend(super::exits::projected_place(value)),
    }
}
