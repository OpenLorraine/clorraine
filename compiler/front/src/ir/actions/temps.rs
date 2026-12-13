//! Fills and refills of compiler temporaries and named carriers.
//!
//! A materialization stores a value where it is evaluated. A carrier that a
//! loop or a re-executed guard fills again holds the previous fill, so the
//! fill releases that occupant first; the release is null-safe, so the first
//! fill releases nothing. An adopting carrier's consumer owns the value, so it
//! releases nothing. The `take` arguments the fill consumed are emptied after
//! it, on the path that evaluated it.

use super::{Operation, Planner, PlanningError, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Value, ValueKind};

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
        let owned = if inner_ty.is_unknown() || crate::types::contains_param(&inner_ty) {
            false
        } else {
            self.owns(&inner_ty)
        };
        if owned && !adopting {
            if let Some(recipe) = self.release(site, &inner_ty)? {
                ops.push(Operation::Release {
                    target: target.clone(),
                    recipe,
                });
            }
        }
        ops.push(Operation::Store {
            target,
            transfer: owned,
        });
        for place in move_outs {
            let ty = self.place_type(place);
            if self.release(site, &ty)?.is_some() {
                ops.push(Operation::Clear {
                    target: Target::Place(place.clone()),
                });
            }
        }
        for (index, moved) in value_move_outs.iter().enumerate() {
            let ty = self.value_type(moved);
            if self.release(site, &ty)?.is_some() {
                let mut path = site.path.clone();
                path.push(1 + index as u32);
                self.source_clears(&Planner::operand(site, &path), moved, &mut ops);
            }
        }
        Ok(ops)
    }
}
