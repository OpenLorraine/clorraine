//! Module initializers: their owned slots, emptied positions and releases.
//!
//! An initializer has no lowered body, so its plan is checked against the
//! calls it makes and the binding's declared type. A slot whose expression a
//! `take` formal receives is consumed by the callee and never released by
//! the initializer, whatever kind the plan gives it; a slot only lent to a
//! call is the initializer's to release unless the binding retains it. Each
//! owned slot is released exactly once, by a covering recipe of its own
//! type, right after its binding's store (newest first) or when the module's
//! initialization ends. A view binding that keeps a position of a released
//! temporary needs that position emptied before the release, and every
//! emptied position belongs to a slot the initializer releases.

use super::recipes::{owns, same_type, Coverage};
use super::{Invariant, Violation};
use crate::ast::Mode;
use crate::ir::actions::{ActionPlan, InitializerPlan, SlotId, SlotKind};
use crate::types::TypeTable;

/// Checks every module initializer of the plan.
pub(super) fn check(plan: &ActionPlan, types: &TypeTable, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
    for init in plan.initializers() {
        check_one(plan, init, types, recipes)?;
    }
    Ok(())
}

/// The report position of a slot.
fn at(id: &SlotId) -> String {
    format!("initializer {} slot {}", id.occurrence, id.slot)
}

fn check_one(plan: &ActionPlan, init: &InitializerPlan, types: &TypeTable, recipes: &mut Coverage<'_>) -> Result<(), Violation> {
    let function = format!("{}::{}", init.module, init.global);
    let violation = |invariant, id: &SlotId| Violation { invariant, function: function.clone(), position: at(id) };
    let survivors = plan.module_releases(&init.module);
    let released = |id: &SlotId| init.releases().iter().chain(survivors).filter(|found| *found == id).count();
    // Which formal receives each slot's expression: a `take` of a formal
    // known to own consumes it; any other mode, or a `take` widened to a
    // view, only lends it; a formal of unresolved type decides nothing.
    let received = |slot: &crate::ir::actions::InitSlot, taken: bool| {
        init.calls().iter().any(|call| {
            call.arguments.iter().zip(&call.modes).enumerate().any(|(index, (argument, mode))| {
                if *argument != Some(slot.span) {
                    return false;
                }
                let formal = call.formals.get(index);
                let consumes = *mode == Mode::Take
                    && formal.is_some_and(|formal| !crate::types::contains_param(formal) && owns(types, formal));
                let lends = *mode != Mode::Take || formal.is_some_and(|formal| crate::borrow::is_view_like(formal));
                if taken {
                    consumes
                } else {
                    lends
                }
            })
        })
    };
    for slot in init.slots() {
        let count = released(&slot.id);
        if received(slot, true) && count > 0 {
            return Err(violation(Invariant::DoubleRelease, &slot.id));
        }
        match slot.kind {
            SlotKind::Owned => {
                let covered = slot.recipe.is_some_and(|id| {
                    recipes.recipe(id).is_some_and(|recipe| same_type(&recipe.ty, &slot.ty)) && recipes.covers(id)
                });
                if count == 0 || !covered {
                    return Err(violation(Invariant::MissingDrop, &slot.id));
                }
                if count > 1 {
                    return Err(violation(Invariant::DoubleRelease, &slot.id));
                }
                if !init.registered().contains(&slot.id) {
                    return Err(violation(Invariant::InvalidCleanupContinuation, &slot.id));
                }
            }
            SlotKind::Retained | SlotKind::Adopted => {
                if count > 0 {
                    return Err(violation(Invariant::DoubleRelease, &slot.id));
                }
                // A value only lent to its call has no consumer to adopt it.
                if slot.kind == SlotKind::Adopted && received(slot, false) && !received(slot, true) {
                    return Err(violation(Invariant::MissingDrop, &slot.id));
                }
            }
        }
    }
    for id in init.releases() {
        if !init.slots().iter().any(|slot| slot.id == *id && slot.kind == SlotKind::Owned) {
            return Err(violation(Invariant::DoubleRelease, id));
        }
    }
    // An emptied position belongs to a slot the initializer releases, after
    // the emptying.
    for clear in init.clears() {
        let owned = init.slots().iter().any(|slot| slot.id == clear.slot && slot.kind == SlotKind::Owned);
        if !owned || released(&clear.slot) == 0 {
            return Err(violation(Invariant::InvalidCleanupContinuation, &clear.slot));
        }
    }
    // A view binding keeps a position of a fresh value: when the
    // initializer releases that value, the position must be emptied first.
    for kept in init.kept() {
        let owner = init
            .slots()
            .iter()
            .find(|slot| slot.id.occurrence == kept.slot.occurrence && slot.kind == SlotKind::Owned && released(&slot.id) > 0);
        if let Some(owner) = owner {
            if !init.clears().iter().any(|clear| clear.slot == owner.id && clear.path == kept.path) {
                return Err(violation(Invariant::MissingSourceEmptying, &owner.id));
            }
        }
    }
    // Each binding releases the owners it does not keep newest first, right
    // after its store.
    let order: Vec<&SlotId> = init.registered().iter().rev().filter(|id| init.releases().contains(id)).collect();
    if order.len() != init.releases().len() || order.iter().zip(init.releases()).any(|(want, got)| *want != got) {
        let first = init.releases().first().map(at).unwrap_or_else(|| "initializer 0 slot 0".to_owned());
        return Err(Violation { invariant: Invariant::InvalidCleanupContinuation, function, position: first });
    }
    Ok(())
}
