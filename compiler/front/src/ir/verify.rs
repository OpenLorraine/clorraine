//! The ownership verifier: an independent check of every planned body.
//!
//! Before any C is written, the verifier runs each concrete body's planned
//! operations along every path the body can take and checks the codegen
//! chapter's ownership rules against obligations it derives on its own: the
//! lowering's records of where each owner was born and with which scope,
//! the parameter modes, the graph's transfers (moves, move-outs, returned
//! sources and the places a fill consumes) and each owner's concrete type.
//! It never takes a planned operation as evidence that an owner exists.
//!
//! Each tracked place carries the set of states it may be in: never filled,
//! live, handed over but not yet emptied, emptied after a move, released, or
//! holding another owner's value. The walk is a deterministic work list over
//! blocks and cleanup continuations; paths that meet join their place states,
//! and a loop is followed until nothing new is added. A path ends at a
//! `panic`, the one call that leaves without the cleanup ladder.
//!
//! The first violation found is reported with a fixed invariant name, the
//! function (with its instance key) and the IR position, as the internal
//! error `IR verifier: <invariant> in <function> at <position>`.
//!
//! The walk checks ownership of the body's own places: locals, parameters,
//! temporaries, save slots and the pending result. Storage reached through
//! a pointer, a global, a closure environment or an array element is not
//! split into places, so a release or store there constrains nothing.

mod cleanup;
mod flow;
mod recipes;
mod sites;
mod state;
#[cfg(test)]
mod tests;

use std::fmt;

use crate::ir::actions::{ActionPlan, BodyPlan, SlotKind};
use crate::ir::concrete::{ConcreteBody, ConcreteProgram, Origin};
use crate::own::OwnershipOutput;
use crate::types::TypeTable;

/// The ownership rule a violation breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invariant {
    /// An owner still holds a live value where its scope or statement ends.
    MissingDrop,
    /// A place is read after its value moved out and before it is filled.
    ReadAfterMove,
    /// A live value is released by an owner that does not own it, or twice.
    DoubleRelease,
    /// A transferred source still holds its value when it is released.
    MissingSourceEmptying,
    /// A store replaces a live value without releasing or transferring it.
    LiveOverwrite,
    /// An exit runs the wrong `defer` blocks, in the wrong order, or resumes
    /// the wrong continuation.
    InvalidCleanupContinuation,
}

impl Invariant {
    /// The invariant's fixed name in a report.
    pub fn name(self) -> &'static str {
        match self {
            Invariant::MissingDrop => "missing drop",
            Invariant::ReadAfterMove => "read after move",
            Invariant::DoubleRelease => "double release",
            Invariant::MissingSourceEmptying => "missing source emptying",
            Invariant::LiveOverwrite => "live overwrite",
            Invariant::InvalidCleanupContinuation => "invalid cleanup continuation",
        }
    }
}

/// The first violation the verifier found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The broken rule.
    pub invariant: Invariant,
    /// The function: `module::name`, plus `<key>` for an instance of a
    /// generic function, `lambda <site>` (plus `<key>`) for a lifted lambda,
    /// or `module::global` for a module initializer.
    pub function: String,
    /// The IR position: `block B statement I`, `block B terminator`, or
    /// `initializer <occurrence> slot <slot>`.
    pub position: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "IR verifier: {} in {} at {}", self.invariant.name(), self.function, self.position)
    }
}

impl std::error::Error for Violation {}

/// Checks every concrete body and module initializer of a planned program,
/// in emission order, and returns the first violation.
///
/// # Errors
///
/// Returns the first violation, the same one for the same input.
///
/// # Example
///
/// ```ignore
/// let plan = actions::plan(loaded, sema, ownership, &program, false)?;
/// verify::verify(ownership, &program, &plan, &sema.table)
///     .unwrap_or_else(|violation| panic!("internal compiler error: {violation}"));
/// ```
pub fn verify(
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    plan: &ActionPlan,
    types: &TypeTable,
) -> Result<(), Violation> {
    let mut recipes = recipes::Coverage::new(plan.recipes(), types);
    check_initializers(plan, &mut recipes)?;
    let context = crate::ir::concrete::Context {
        types,
        lifted: ownership.monomorphization.lifted_specializations(),
    };
    for (body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
        verify_body(ownership, body_plan, &context, &mut recipes, body)?;
    }
    Ok(())
}

/// Verifies the plan with one deterministic fault injected: the first scope
/// drop release, in emission order, whose removal the verifier reports.
///
/// This exists so the internal-error path of a debug compiler can be
/// exercised end to end; it is never part of an ordinary compile.
///
/// # Errors
///
/// Always fails: with the first violation of the unchanged plan, else with
/// the violation the injected fault causes, else (a program with no release
/// whose removal is detectable) with a missing drop at the first body's
/// entry block.
#[doc(hidden)]
pub fn verify_with_fault(
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    plan: &ActionPlan,
    types: &TypeTable,
) -> Result<(), Violation> {
    verify(ownership, program, plan, types)?;
    let context = crate::ir::concrete::Context {
        types,
        lifted: ownership.monomorphization.lifted_specializations(),
    };
    let mut recipes = recipes::Coverage::new(plan.recipes(), types);
    for (body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
        let sites: Vec<crate::ir::concrete::OperandSite> =
            body_plan.sites().into_iter().filter(|site| body_plan.is_drop(site)).cloned().collect();
        for site in sites {
            let releases = body_plan
                .operations(&site)
                .is_some_and(|ops| ops.iter().any(|op| matches!(op, crate::ir::actions::Operation::Release { .. })));
            if !releases {
                continue;
            }
            let mut faulty = body_plan.clone();
            if let Some(ops) = faulty.operations_mut(&site) {
                *ops = vec![crate::ir::actions::Operation::NoWork];
            }
            verify_body(ownership, &faulty, &context, &mut recipes, body)?;
        }
    }
    // A program with no release to remove still fails, so the switch always
    // reaches the internal error.
    let function = program.bodies().first().map(label).unwrap_or_else(|| "<program>::main".to_owned());
    Err(Violation { invariant: Invariant::MissingDrop, function, position: "block 0 terminator".to_owned() })
}

/// Verifies one prepared body.
fn verify_body(
    ownership: &OwnershipOutput,
    plan: &BodyPlan,
    context: &crate::ir::concrete::Context<'_>,
    recipes: &mut recipes::Coverage<'_>,
    body: &ConcreteBody,
) -> Result<(), Violation> {
    let graph = &ownership.functions[body.function()];
    let slots = body.slots(context, graph);
    let checker = flow::Checker::new(label(body), graph, body, plan, slots, context.types);
    checker.run(recipes)
}

/// The name a report gives a body.
fn label(body: &ConcreteBody) -> String {
    match body.origin() {
        Origin::Declared { module, name } => format!("{module}::{name}"),
        Origin::Instance { module, name, .. } => match body.key() {
            Some(key) => format!("{module}::{name}<{key}>"),
            None => format!("{module}::{name}"),
        },
        Origin::Lifted { site, .. } => match body.key() {
            Some(key) => format!("lambda {site}<{key}>"),
            None => format!("lambda {site}"),
        },
    }
}

/// Checks every module initializer's owned slots: each `Owned` slot is
/// released exactly once, by a covering recipe of its own type, either right
/// after its binding's store or when the module's initialization ends; a
/// retained or adopted slot, or anything that is not a slot of the binding,
/// is never released.
fn check_initializers(plan: &ActionPlan, recipes: &mut recipes::Coverage<'_>) -> Result<(), Violation> {
    for init in plan.initializers() {
        let function = format!("{}::{}", init.module, init.global);
        let at = |id: &crate::ir::actions::SlotId| format!("initializer {} slot {}", id.occurrence, id.slot);
        let survivors = plan.module_releases(&init.module);
        for slot in init.slots() {
            let releases = init.releases().iter().chain(survivors).filter(|id| **id == slot.id).count();
            let violation = |invariant| Violation { invariant, function: function.clone(), position: at(&slot.id) };
            match slot.kind {
                SlotKind::Owned => {
                    let covered = slot.recipe.is_some_and(|id| {
                        recipes.recipe(id).is_some_and(|recipe| recipes::same_type(&recipe.ty, &slot.ty)) && recipes.covers(id)
                    });
                    if releases == 0 || !covered {
                        return Err(violation(Invariant::MissingDrop));
                    }
                    if releases > 1 {
                        return Err(violation(Invariant::DoubleRelease));
                    }
                    if !init.registered().contains(&slot.id) {
                        return Err(violation(Invariant::InvalidCleanupContinuation));
                    }
                }
                SlotKind::Retained | SlotKind::Adopted => {
                    if releases > 0 {
                        return Err(violation(Invariant::DoubleRelease));
                    }
                }
            }
        }
        for id in init.releases() {
            if !init.slots().iter().any(|slot| slot.id == *id && slot.kind == SlotKind::Owned) {
                return Err(Violation { invariant: Invariant::DoubleRelease, function, position: at(id) });
            }
        }
        // Each binding releases the owners it does not keep newest first,
        // right after its store.
        let order: Vec<&crate::ir::actions::SlotId> =
            init.registered().iter().rev().filter(|id| init.releases().contains(id)).collect();
        if order.len() != init.releases().len() || order.iter().zip(init.releases()).any(|(want, got)| *want != got) {
            let first = init.releases().first().map(at).unwrap_or_else(|| "initializer 0 slot 0".to_owned());
            return Err(Violation { invariant: Invariant::InvalidCleanupContinuation, function, position: first });
        }
    }
    Ok(())
}
