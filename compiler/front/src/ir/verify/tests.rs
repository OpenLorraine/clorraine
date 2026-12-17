//! Focused checks the hand-built specification programs do not reach: a
//! recipe that skips a sibling field, an initializer slot released zero or
//! two times, a jump into a deferred body, and a superseding return that
//! does not release the pending result.

use super::{Invariant, Violation};
use crate::analysis::{analyze, Mode, SourceFile};
use crate::ir::actions::{self, ActionPlan, RecipeKind};
use crate::ir::concrete::{self, ConcreteProgram, OperandSite, Origin, Position};
use crate::ir::{Statement, Terminator};
use crate::own::OwnershipOutput;
use crate::profile::Profile;

/// Analyzes, prepares and plans `text`, lets the edits change the graphs and
/// the plan, and verifies the result.
fn verified(
    text: &str,
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&ConcreteProgram, &mut ActionPlan) + Send + 'static,
) -> Result<(), Violation> {
    let text = text.to_owned();
    crate::stack::spawn_with_stack(256 * 1024 * 1024, move || {
        let mut analysis = analyze(Profile::Host, vec![SourceFile { path: "t.clo".to_owned(), text }], Mode::Full, true);
        let loaded = analysis.loaded.take().expect("a loaded program");
        let (sema, mut ownership) = analysis.typed.take().expect("the program type-checks");
        graph_edit(&mut ownership);
        let program = concrete::prepare(&loaded, &sema, &ownership).expect("prepared");
        let mut plan = actions::plan(&loaded, &sema, &ownership, &program, false).expect("planned");
        plan_edit(&program, &mut plan);
        super::verify_program(&loaded, &sema, &ownership, &program, &plan)
    })
    .expect("the test thread starts")
}

/// The prepared bodies, by their report label, with their lowered graphs.
pub(super) struct Fixture {
    pub(super) bodies: Vec<(String, crate::ir::Function)>,
}

impl Fixture {
    /// The index of the body labelled `label`.
    pub(super) fn index(&self, label: &str) -> usize {
        self.bodies.iter().position(|(found, _)| found == label).unwrap_or_else(|| panic!("no body {label}"))
    }

    /// The graph of the body labelled `label`.
    pub(super) fn graph(&self, label: &str) -> &crate::ir::Function {
        &self.bodies[self.index(label)].1
    }
}

/// Like `verified`, with the edited plan's bodies named by label.
pub(super) fn seeded(
    text: &str,
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Fixture, &mut ActionPlan) + Send + 'static,
) -> Result<(), Violation> {
    seeded_files(&[("t.clo", text)], graph_edit, plan_edit)
}

/// Like `seeded`, with the direct A-normal-form rule forced on.
#[cfg(test)]
pub(super) fn seeded_anf(
    text: &str,
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Fixture, &mut ActionPlan) + Send + 'static,
) -> Result<(), Violation> {
    seeded_files_rule(&[("t.clo", text)], graph_edit, plan_edit, true)
}

/// Like `seeded`, for a program of several files, each with its path.
pub(super) fn seeded_files(
    files: &[(&str, &str)],
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Fixture, &mut ActionPlan) + Send + 'static,
) -> Result<(), Violation> {
    seeded_files_rule(files, graph_edit, plan_edit, false)
}

/// The shared seeding harness; `enforce_nested` chooses the direct
/// A-normal-form verifier.
fn seeded_files_rule(
    files: &[(&str, &str)],
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Fixture, &mut ActionPlan) + Send + 'static,
    enforce_nested: bool,
) -> Result<(), Violation> {
    let files: Vec<SourceFile> =
        files.iter().map(|(path, text)| SourceFile { path: (*path).to_owned(), text: (*text).to_owned() }).collect();
    crate::stack::spawn_with_stack(256 * 1024 * 1024, move || {
        let mut analysis = analyze(Profile::Host, files, Mode::Full, true);
        let loaded = analysis.loaded.take().expect("a loaded program");
        let (sema, mut ownership) = analysis.typed.take().expect("the program type-checks");
        graph_edit(&mut ownership);
        let program = concrete::prepare(&loaded, &sema, &ownership).expect("prepared");
        let mut plan = actions::plan(&loaded, &sema, &ownership, &program, false).expect("planned");
        let fixture = Fixture {
            bodies: program
                .bodies()
                .iter()
                .map(|body| (super::label(body), ownership.functions[body.function()].clone()))
                .collect(),
        };
        plan_edit(&fixture, &mut plan);
        if enforce_nested {
            super::verify_in(&ownership, &program, &plan, &sema.table, Some(&sema), true)
        } else {
            super::verify_program(&loaded, &sema, &ownership, &program, &plan)
        }
    })
    .expect("the test thread starts")
}

/// The violation's invariant and function.
pub(super) fn reported(result: Result<(), Violation>) -> (Invariant, String) {
    let violation = result.expect_err("the change must fail verification");
    (violation.invariant, violation.function)
}

const PAIR: &str = r#"module t;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func keep(): i32 {
    let p: Pair = Pair { a: stringOf("a"), b: stringOf("b") };
    return i32(len(p.b));
}
func main(): i32 { return keep() - 1; }
"#;

#[test]
fn a_struct_recipe_that_skips_a_sibling_field_is_a_missing_drop() {
    assert_eq!(verified(PAIR, |_| {}, |_, _| {}), Ok(()));
    let result = verified(
        PAIR,
        |_| {},
        |_, plan| {
            let pair = plan
                .recipes_mut()
                .iter_mut()
                .find(|recipe| matches!(&recipe.kind, RecipeKind::Struct { fields, .. } if fields.len() == 2))
                .expect("the Pair recipe");
            if let RecipeKind::Struct { fields, .. } = &mut pair.kind {
                // The root release still runs; only the second sibling is lost.
                fields.pop();
            }
        },
    );
    assert_eq!(reported(result), (Invariant::MissingDrop, "t::keep".to_owned()));
}

const INITIALIZER: &str = r#"module t;
import { String, stringOf } from std.text;
func size(s: String): i32 { return i32(len(s)); }
let n: i32 = size(stringOf("abc"));
func main(): i32 { return n - 3; }
"#;

#[test]
fn an_owned_initializer_slot_must_be_released_exactly_once() {
    assert_eq!(verified(INITIALIZER, |_| {}, |_, _| {}), Ok(()));
    let dropped = verified(
        INITIALIZER,
        |_| {},
        |_, plan| {
            let init = plan.initializers_mut().iter_mut().find(|init| init.global == "n").expect("n");
            assert!(!init.releases_mut().is_empty(), "the temporary string is released after the store");
            init.releases_mut().clear();
        },
    );
    let violation = dropped.expect_err("an unreleased owned slot");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingDrop, "t::n"));
    assert!(violation.position.starts_with("initializer "), "{violation}");
    let doubled = verified(
        INITIALIZER,
        |_| {},
        |_, plan| {
            let init = plan.initializers_mut().iter_mut().find(|init| init.global == "n").expect("n");
            let first = init.releases_mut()[0].clone();
            init.releases_mut().push(first);
        },
    );
    assert_eq!(reported(doubled), (Invariant::DoubleRelease, "t::n".to_owned()));
}

const DEFERRED: &str = r#"module t;
import { print } from std.io;
func run(flag: bool): i32 {
    defer { print("later"); }
    if (flag) {
        print("flag");
    }
    return 0;
}
func main(): i32 { return run(true); }
"#;

#[test]
fn a_jump_into_a_deferred_body_is_an_invalid_continuation() {
    assert_eq!(verified(DEFERRED, |_| {}, |_, _| {}), Ok(()));
    let result = verified(
        DEFERRED,
        |ownership| {
            let graph = ownership.functions.iter_mut().find(|function| function.name == "run").expect("run");
            let entry = graph
                .blocks
                .iter()
                .flat_map(|block| &block.statements)
                .find_map(|instr| match instr.statement {
                    Statement::Defer { block, .. } => Some(block),
                    _ => None,
                })
                .expect("a deferred body");
            let branch = graph
                .blocks
                .iter()
                .position(|block| matches!(block.terminator, Terminator::Branch { .. }))
                .expect("the if");
            // The branch's then-edge now enters the deferred body directly.
            if let Terminator::Branch { on_true, .. } = &mut graph.blocks[branch].terminator {
                *on_true = entry;
            }
        },
        |_, _| {},
    );
    assert_eq!(reported(result), (Invariant::InvalidCleanupContinuation, "t::run".to_owned()));
}

const PREEMPTED: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func preempted(i: i32): String {
    defer {
        if (i == 2) {
            return stringOf("deferred");
        }
    }
    return stringOf("ordinary");
}
func main(): i32 {
    let p: String = preempted(2);
    print(p);
    return 0;
}
"#;

#[test]
fn a_superseding_return_that_keeps_the_pending_result_is_a_live_overwrite() {
    assert_eq!(verified(PREEMPTED, |_| {}, |_, _| {}), Ok(()));
    let result = verified(
        PREEMPTED,
        |_| {},
        |program, plan| {
            let index = program
                .bodies()
                .iter()
                .position(|body| matches!(body.origin(), Origin::Declared { name, .. } if name == "preempted"))
                .expect("preempted");
            let body = &mut plan.bodies_mut()[index];
            let sites: Vec<OperandSite> = body
                .sites()
                .into_iter()
                .filter(|site| site.position == Position::Terminator && body.result_continuation(site).is_some())
                .cloned()
                .collect();
            assert!(!sites.is_empty(), "the deferred return releases the pending result");
            for site in sites {
                body.results_mut().remove(&site);
            }
        },
    );
    assert_eq!(reported(result), (Invariant::LiveOverwrite, "t::preempted".to_owned()));
}
