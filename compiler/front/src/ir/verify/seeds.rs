//! Seeded defects the verifier must report: each test starts from a program
//! that verifies clean, changes one planned decision (or one graph fact) the
//! way a faulty planner or lowering could, and requires a report in the
//! changed function. This file holds the fills, exits and cleanup order;
//! `seeds_values` holds reads, emptyings, lends, adoption, initializers,
//! recipes and the step bound.

use super::tests::{reported, seeded, Fixture};
use super::Invariant;
use crate::ir::actions::{ActionPlan, CleanupStep, Operation};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{Function, Place, PlaceBase, Statement};

/// Verifies `text` unchanged and requires it clean.
pub(super) fn clean(text: &str) {
    if let Err(violation) = seeded(text, |_| {}, |_, _| {}) {
        panic!("the unchanged program must verify clean: {violation}");
    }
}

/// The root sites of the statements of `graph` matching `pred`.
pub(super) fn sites(graph: &Function, pred: impl Fn(&Statement) -> bool) -> Vec<OperandSite> {
    let mut found = Vec::new();
    for (block, data) in graph.blocks.iter().enumerate() {
        for (index, instr) in data.statements.iter().enumerate() {
            if pred(&instr.statement) {
                found.push(OperandSite { block, position: Position::Statement(index), path: Vec::new() });
            }
        }
    }
    found
}

/// True when `place` is the plain local or parameter `name`.
pub(super) fn named(place: &Place, name: &str) -> bool {
    place.projections.is_empty() && matches!(&place.base, PlaceBase::Local(found) | PlaceBase::Param(found) if found == name)
}

/// The scope drops of `name`.
pub(super) fn drops(graph: &Function, name: &str) -> Vec<OperandSite> {
    sites(graph, |statement| matches!(statement, Statement::Drop { place, .. } if named(place, name)))
}

/// The scope `name` is dropped by.
pub(super) fn drop_scope(graph: &Function, name: &str) -> usize {
    graph
        .blocks
        .iter()
        .flat_map(|block| &block.statements)
        .find_map(|instr| match &instr.statement {
            Statement::Drop { place, scope, .. } if named(place, name) => Some(*scope),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no drop of {name}"))
}

/// The planned operations at `site` of the body `label`.
pub(super) fn ops<'p>(fixture: &Fixture, plan: &'p mut ActionPlan, label: &str, site: &OperandSite) -> &'p mut Vec<Operation> {
    plan.bodies_mut()[fixture.index(label)].operations_mut(site).unwrap_or_else(|| panic!("no entry at {site:?}"))
}

/// Requires a report in `function`.
pub(super) fn caught(result: Result<(), super::Violation>, function: &str) -> Invariant {
    let (invariant, found) = reported(result);
    assert_eq!(found, function, "the report names the changed function");
    invariant
}

pub(super) const ONE: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func one(): i32 {
    let s: String = stringOf("a");
    print(s);
    return 0;
}
func main(): i32 { return one(); }
"#;

/// An owned fill makes its place live whether or not the plan stores: with
/// the store and the scope release both removed, the value is lost.
#[test]
fn a_fill_whose_store_and_drop_are_removed_is_reported() {
    clean(ONE);
    let result = seeded(ONE, |_| {}, |fixture, plan| {
        let label = "t::one";
        let graph = fixture.graph(label);
        let fill = sites(graph, |statement| matches!(statement, Statement::Assign { target, .. } if named(target, "s")));
        ops(fixture, plan, label, &fill[0]).retain(|op| !matches!(op, Operation::Store { .. }));
        let drop = drops(graph, "s");
        *ops(fixture, plan, label, &drop[0]) = vec![Operation::NoWork];
    });
    assert_eq!(caught(result, "t::one"), Invariant::MissingDrop);
}

/// Generic bodies whose owning instance is planned exactly like the copy
/// instance.
const HOLD: [&str; 3] = [
    r#"module t;
import { String, stringOf } from std.text;
func hold<T>(take x: T): i32 { let y: T = x; return 0; }
func main(): i32 { return hold<i32>(1) + hold<String>(stringOf("w")) - 0; }
"#,
    r#"module t;
import { String, stringOf } from std.text;
func hold<T>(take x: T): i32 { return 0; }
func main(): i32 { return hold<i32>(1) + hold<String>(stringOf("w")); }
"#,
    r#"module t;
import { String, stringOf } from std.text;
func hold<T>(take x: T): T { let y: T = x; let z: T = y; return z; }
func main(): i32 { let w: String = hold<String>(stringOf("w")); return hold<i32>(1) - 1; }
"#,
];

#[test]
fn an_owning_instance_planned_like_the_copy_instance_is_reported() {
    for (variant, text) in HOLD.iter().enumerate() {
        eprintln!("hold variant {variant}");
        clean(text);
        let result = seeded(text, |_| {}, |fixture, plan| {
            let copy = plan.bodies()[fixture.index("t::hold<i32>")].clone();
            plan.bodies_mut()[fixture.index("t::hold<String>")] = copy;
        });
        caught(result, "t::hold<String>");
    }
}

pub(super) const LOOP: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func brk(n: i32): i32 {
    let k: i32 = 0;
    while (k < n) {
        let s: String = stringOf("x");
        print(s);
        break;
    }
    return k;
}
func main(): i32 { return brk(1); }
"#;

/// The cleanup of a `break` edge removed from the plan: the exit the graph
/// marks has no planned cleanup.
#[test]
fn a_break_exit_without_its_planned_cleanup_is_reported() {
    clean(LOOP);
    let result = seeded(LOOP, |_| {}, |fixture, plan| {
        let label = "t::brk";
        let scope = drop_scope(fixture.graph(label), "s");
        let body = &mut plan.bodies_mut()[fixture.index(label)];
        let before = body.cleanups_mut().len();
        body.cleanups_mut().retain(|exit| exit.scope != scope);
        assert!(body.cleanups_mut().len() < before, "the loop body's exit is planned");
    });
    caught(result, "t::brk");
}

const FOR_INIT: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func fl(n: i32): i32 {
    let total: i32 = 0;
    for (let s: String = stringOf("i"); total < n; total++) {
        print(s);
        if (total == 1) {
            break;
        }
    }
    return total;
}
func main(): i32 { return fl(3) - 1; }
"#;

/// The for-initializer scope's exits lost: its owner is still live when the
/// function ends.
#[test]
fn a_lost_for_initializer_exit_is_reported() {
    clean(FOR_INIT);
    let result = seeded(FOR_INIT, |_| {}, |fixture, plan| {
        let label = "t::fl";
        let scope = drop_scope(fixture.graph(label), "s");
        let body = &mut plan.bodies_mut()[fixture.index(label)];
        let before = body.cleanups_mut().len();
        body.cleanups_mut().retain(|exit| exit.scope != scope);
        assert!(body.cleanups_mut().len() < before, "the initializer scope's exits are planned");
    });
    caught(result, "t::fl");
}

const CLAUSE: &str = r#"module t;
import { println } from std.io;
func h(k: i32): i32 {
    switch (k) {
        case 1:
            defer { println("one"); }
            println("first");
            break;
        case 2:
            println("two");
            break;
    }
    return 0;
}
func main(): i32 { return h(1) + h(2); }
"#;

/// A clause exit that runs the clause's `defer` removed from the plan.
#[test]
fn a_removed_clause_exit_that_runs_a_defer_is_reported() {
    clean(CLAUSE);
    let result = seeded(CLAUSE, |_| {}, |fixture, plan| {
        let body = &mut plan.bodies_mut()[fixture.index("t::h")];
        let before = body.cleanups_mut().len();
        body.cleanups_mut().retain(|exit| !exit.steps.iter().any(|step| matches!(step, CleanupStep::Defer { .. })));
        assert!(body.cleanups_mut().len() < before, "the clause exit runs the defer");
    });
    caught(result, "t::h");
}

const DEFER_READS: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func late(flag: bool): i32 {
    let a: String = stringOf("a");
    let s: String = stringOf("s");
    defer { print(s); }
    if (flag) {
        return 1;
    }
    print(a);
    return 0;
}
func main(): i32 { return late(true) + late(false) - 1; }
"#;

/// Exit steps that release `s` before the `defer` that reads it runs (on
/// every exit, the early return's rung included), or that swap two drops,
/// break the reverse registration order.
#[test]
fn exit_steps_out_of_reverse_registration_order_are_reported() {
    clean(DEFER_READS);
    let swap = |first: fn(&CleanupStep) -> bool, second: fn(&CleanupStep) -> bool| {
        move |fixture: &Fixture, plan: &mut ActionPlan| {
            let body = &mut plan.bodies_mut()[fixture.index("t::late")];
            let mut changed = 0;
            for exit in body.cleanups_mut() {
                let one = exit.steps.iter().position(first);
                let two = exit.steps.iter().position(second);
                if let (Some(one), Some(two)) = (one, two) {
                    exit.steps.swap(one, two);
                    changed += 1;
                }
            }
            assert!(changed >= 2, "both exits are changed");
        }
    };
    let defer_and_drop = swap(|step| matches!(step, CleanupStep::Defer { .. }), |step| matches!(step, CleanupStep::Drop(_)));
    assert_eq!(caught(seeded(DEFER_READS, |_| {}, defer_and_drop), "t::late"), Invariant::InvalidCleanupContinuation);
    let first_drop = |step: &CleanupStep| matches!(step, CleanupStep::Drop(site) if matches!(site.position, Position::Statement(_)));
    let two_drops = move |fixture: &Fixture, plan: &mut ActionPlan| {
        let body = &mut plan.bodies_mut()[fixture.index("t::late")];
        let mut changed = 0;
        for exit in body.cleanups_mut() {
            let found: Vec<usize> = exit.steps.iter().enumerate().filter(|(_, step)| first_drop(step)).map(|(at, _)| at).collect();
            if found.len() >= 2 {
                exit.steps.swap(found[0], found[1]);
                changed += 1;
            }
        }
        assert!(changed >= 1, "an exit with two drops");
    };
    assert_eq!(caught(seeded(DEFER_READS, |_| {}, two_drops), "t::late"), Invariant::InvalidCleanupContinuation);
}

/// The statement at a root site.
pub(super) fn statement_at<'g>(graph: &'g Function, site: &OperandSite) -> &'g Statement {
    let Position::Statement(index) = site.position else { panic!("not a statement") };
    &graph.blocks[site.block].statements[index].statement
}
