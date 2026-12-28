//! The ownership verifier: an independent check of every planned body.
//!
//! Before any C is written, the verifier runs each concrete body's planned
//! operations along every path the body can take and checks the codegen
//! chapter's ownership rules against obligations it derives on its own from
//! the graph and the lowering's records: where each owner was born and with
//! which scope, the parameter modes, every owned fill (the place becomes
//! live whatever the plan stores), every transfer (moves, move-outs,
//! returned places, consumed arguments, literal fields and elements), every
//! scope drop and statement release, every scope exit the graph marks, the
//! lent snapshots, and each place's concrete type. It never takes a planned
//! operation as evidence that an owner exists or that its work is complete.
//!
//! Each tracked place carries the set of states it may be in: never filled,
//! live, handed over but not yet emptied, emptied after a move, released,
//! holding another owner's value, or holding a value its consumer adopts.
//! The walk is a deterministic work list over blocks and cleanup
//! continuations (reached `defer` registrations, running `defer` bodies and
//! branch facts); paths that meet join their place states, and a loop is
//! followed until nothing new is added. A path ends at a `panic`, the one
//! call that leaves without the cleanup ladder, or where the function
//! returns, when every owner must be empty and every reached `defer` run.
//!
//! The first violation found is reported with a fixed invariant name, the
//! function (with its instance key) and the IR position, as the internal
//! error `IR verifier: <invariant> in <function> at <position>`.
//!
//! The walk checks ownership of the body's own places: locals, parameters,
//! temporaries, save slots and the pending result. Storage reached through
//! a pointer, a global, a closure environment or a `for borrow` alias is
//! not tracked, and an array's elements are not split into places.

mod anf;
mod array_copies;
mod body_order;
mod built;
mod changes;
mod cleanup;
mod early;
mod flow;
mod init;
mod indexes;
mod init_exprs;
mod moves;
mod ops;
mod reads;
mod recipes;
mod sites;
mod staged;
mod state;
mod storage;
mod work;
#[cfg(test)]
mod seeds;
#[cfg(test)]
mod seeds_anf;
#[cfg(test)]
mod seeds_arrays;
#[cfg(test)]
mod seeds_more;
#[cfg(test)]
mod seeds_review;
#[cfg(test)]
mod seeds_init;
#[cfg(test)]
mod seeds_records;
#[cfg(test)]
mod seeds_indexes;
#[cfg(test)]
mod seeds_moves;
#[cfg(test)]
mod seeds_staged;
#[cfg(test)]
mod seeds_order;
#[cfg(test)]
mod seeds_parts;
#[cfg(test)]
mod seeds_leaks;
#[cfg(test)]
mod seeds_taken;
#[cfg(test)]
mod seeds_third;
#[cfg(test)]
mod seeds_fourth;
#[cfg(test)]
mod seeds_adopt;
#[cfg(test)]
mod seeds_values;
#[cfg(test)]
mod seeds_built;
#[cfg(test)]
mod seeds_handover;
#[cfg(test)]
mod seeds_refresh;
#[cfg(test)]
mod seeds_discards;
#[cfg(test)]
mod tests;

use std::fmt;

use crate::ir::actions::{ActionPlan, BodyPlan};
use crate::ir::concrete::{self, ConcreteBody, ConcreteProgram, Origin};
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
    /// An effect is nested in a value, a check has no planned decision, or a
    /// planned check condition is not pure.
    NestedEffect,
    /// A move, alias or discard fact is missing or contradicts the planned
    /// ownership work and the body graph.
    InvalidMove,
    /// An array parameter that the body changes, or reads after memory outside
    /// the body was written, is not copied, or a view of a copied one is
    /// returned.
    UncopiedArray,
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
            Invariant::NestedEffect => "nested effect",
            Invariant::InvalidMove => "invalid move",
            Invariant::UncopiedArray => "uncopied array",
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
    verify_in(ownership, program, plan, types, None, nested_effect_enabled())
}

/// The direct A-normal-form check used by the verifier tests: everything
/// [`verify`] checks with [`Invariant::NestedEffect`] forced on.
///
/// # Errors
///
/// Returns the first violation, the same one for the same input.
#[doc(hidden)]
pub fn verify_anf(
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    plan: &ActionPlan,
    types: &TypeTable,
) -> Result<(), Violation> {
    verify_in(ownership, program, plan, types, None, true)
}

/// Whether the ordinary verifier enforces the A-normal-form rule.
///
/// The invariant stays off for ordinary compiles until lowering emits
/// A-normal-form bodies; `CLORRAINE_FORCE_ANF_VERIFIER=1` forces it in debug
/// builds so the switch can be exercised before the default is enabled.
fn nested_effect_enabled() -> bool {
    const DEFAULT_ENFORCE: bool = true;
    DEFAULT_ENFORCE
        || (cfg!(debug_assertions)
            && std::env::var_os("CLORRAINE_FORCE_ANF_VERIFIER").is_some_and(|value| value == "1"))
}

/// [`verify`], reading lambda captures from the checker's records when they
/// are given.
fn verify_in(
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    plan: &ActionPlan,
    types: &TypeTable,
    sema: Option<&crate::sema::SemaOutput>,
    enforce_nested_effect: bool,
) -> Result<(), Violation> {
    let mut recipes = recipes::Coverage::new(plan.recipes(), types, &ownership.deleter_identities);
    init::check(plan, types, &mut recipes)?;
    moves::check_initializers(ownership, plan)?;
    let context = crate::ir::concrete::Context {
        types,
        lifted: ownership.monomorphization.lifted_specializations(),
        loaded: None,
    };
    check_counts(program, plan)?;
    for (body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
        verify_body(ownership, body_plan, &context, &mut recipes, body, sema, enforce_nested_effect)?;
    }
    for (module, function) in &ownership.initializer_functions {
        let Some(body_plan) = plan.initializer_body(module) else {
            return Err(Violation {
                invariant: Invariant::InvalidCleanupContinuation,
                function: format!("{module}::__cl_init"),
                position: "missing initializer plan".to_owned(),
            });
        };
        let body = crate::ir::concrete::prepare_body(types, function, &std::collections::BTreeMap::new(), None)
            .expect("internal error: the IR initializer body prepares");
        let init_label = format!("{module}::__cl_init");
        verify_graph(&init_label, function, body_plan, &context, &mut recipes, &body, sema, enforce_nested_effect)?;
    }
    Ok(())
}

/// Checks a planned program the way the compiler does before emission:
/// everything [`verify`] checks, and each module initializer's expression,
/// read from the source and the checker's types, against the slots the plan
/// gives its fresh owners.
///
/// # Errors
///
/// Returns the first violation, the same one for the same input.
///
/// # Example
///
/// ```ignore
/// verify::verify_program(loaded, sema, ownership, &program, &plan)
///     .unwrap_or_else(|violation| panic!("internal compiler error: {violation}"));
/// ```
pub fn verify_program(
    loaded: &crate::load::Loaded,
    sema: &crate::sema::SemaOutput,
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    plan: &ActionPlan,
) -> Result<(), Violation> {
    init_exprs::check(loaded, sema, plan)?;
    verify_in(ownership, program, plan, &sema.table, Some(sema), nested_effect_enabled())?;
    array_copies::check(loaded, sema, ownership, program, plan)
}

/// [`verify_program`] with the deterministic fault of [`verify_with_fault`]
/// injected, so a forced run passes through every check an ordinary one
/// does.
///
/// # Errors
///
/// Returns the first violation; with the fault, normally the injected one.
pub fn verify_program_with_fault(
    loaded: &crate::load::Loaded,
    sema: &crate::sema::SemaOutput,
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    plan: &ActionPlan,
) -> Result<(), Violation> {
    init_exprs::check(loaded, sema, plan)?;
    verify_with_fault(ownership, program, plan, &sema.table)
}

/// Requires one body plan per prepared body: a body with no plan would be
/// emitted with no ownership work, and a plan with no body is never run.
fn check_counts(program: &ConcreteProgram, plan: &ActionPlan) -> Result<(), Violation> {
    let (bodies, plans) = (program.bodies().len(), plan.bodies().len());
    if bodies == plans {
        return Ok(());
    }
    let first = bodies.min(plans);
    let function = program.bodies().get(first).map(label).unwrap_or_else(|| "<program>".to_owned());
    Err(Violation { invariant: Invariant::InvalidCleanupContinuation, function, position: format!("body {first}") })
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
        loaded: None,
    };
    let mut recipes = recipes::Coverage::new(plan.recipes(), types, &ownership.deleter_identities);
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
            verify_body(ownership, &faulty, &context, &mut recipes, body, None, nested_effect_enabled())?;
        }
    }
    // A program with no release to remove still fails, so the switch always
    // reaches the internal error.
    let function = program.bodies().first().map(label).unwrap_or_else(|| "<program>::main".to_owned());
    Err(Violation { invariant: Invariant::MissingDrop, function, position: "block 0 terminator".to_owned() })
}

/// Verifies every body with the walk's step bound lowered to `limit`.
#[cfg(test)]
pub(super) fn verify_limited(
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    plan: &ActionPlan,
    types: &TypeTable,
    limit: usize,
) -> Result<(), Violation> {
    let context = crate::ir::concrete::Context {
        types,
        lifted: ownership.monomorphization.lifted_specializations(),
        loaded: None,
    };
    let mut recipes = recipes::Coverage::new(plan.recipes(), types, &ownership.deleter_identities);
    for (body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
        let graph = &ownership.functions[body.function()];
        let slots = concrete::slots_of(body, &context, graph);
        flow::Checker::new(label(body), graph, body, body_plan, slots, types).with_limit(limit).run(&mut recipes)?;
    }
    Ok(())
}

/// Verifies one prepared body.
fn verify_body(
    ownership: &OwnershipOutput,
    plan: &BodyPlan,
    context: &crate::ir::concrete::Context<'_>,
    recipes: &mut recipes::Coverage<'_>,
    body: &ConcreteBody,
    sema: Option<&crate::sema::SemaOutput>,
    enforce_nested_effect: bool,
) -> Result<(), Violation> {
    let graph = &ownership.functions[body.function()];
    verify_graph(&label(body), graph, plan, context, recipes, body, sema, enforce_nested_effect)
}

/// Verifies one planned graph and its prepared body under an explicit label.
fn verify_graph(
    label: &str,
    graph: &crate::ir::Function,
    plan: &BodyPlan,
    context: &crate::ir::concrete::Context<'_>,
    recipes: &mut recipes::Coverage<'_>,
    body: &ConcreteBody,
    sema: Option<&crate::sema::SemaOutput>,
    enforce_nested_effect: bool,
) -> Result<(), Violation> {
    let enforce_anf = enforce_nested_effect;
    let checker = flow::Checker::new(
        label.to_owned(),
        graph,
        body,
        plan,
        concrete::slots_of(body, context, graph),
        context.types,
    )
    .with_sema(sema);
    checker.run(recipes)?;
    moves::check_body(label, graph, plan, &concrete::slots_of(body, context, graph))?;
    staged::check(label, graph, plan, &concrete::slots_of(body, context, graph), context.types)?;
    body_order::check(label, graph)?;
    if enforce_anf {
        anf::check(label, graph, plan)?;
    }
    // The flow check reads the indexed parts through bounds-checked lookups,
    // so a defect in the operations themselves is reported as that defect;
    // an index that names the wrong operations is reported here.
    indexes::check(label, plan)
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
