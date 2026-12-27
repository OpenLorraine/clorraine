//! Seeded defects of the correctness re-review: a nested fill the plan does
//! not list, a missing body plan, branch facts a lend or a pointer store
//! changes, a lowering that lost a loop initializer's exits, and an owning
//! instance that keeps only the emptying of its source.

use super::seeds::{caught, clean, drops, named, ops, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, Target};
use crate::ir::{Place, PlaceBase, Statement};
use crate::types::Ty;

const EAT: &str = r#"module t;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func eat(take p: Pair): i32 { return i32(len(p.a)); }
func f(): i32 {
    let s: String = stringOf("s");
    let t: String = stringOf("t");
    return eat(Pair { a: s, b: t }) - 1;
}
func main(): i32 { return f(); }
"#;

/// The move-outs that empty a literal's field sources, removed from the
/// plan: the graph still moves them, so the owners stay full.
#[test]
fn nested_fills_missing_from_the_plan_are_reported() {
    clean(EAT);
    let result = seeded(EAT, |_| {}, |fixture, plan| {
        let moving = sites(fixture.graph("t::f"), |statement| {
            matches!(statement, Statement::MoveOut { place } if matches!(&place.base, PlaceBase::Local(name) if name == "s" || name == "t"))
        });
        assert!(moving.len() >= 2, "both fields move their owners: {moving:?}");
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        for site in &moving {
            assert!(body.sites_mut().remove(site).is_some(), "the move-out at {site:?} is planned");
        }
    });
    assert_eq!(caught(result, "t::f"), Invariant::MissingSourceEmptying);
}

/// A prepared body left without its plan.
#[test]
fn a_body_without_its_plan_is_reported() {
    let text = super::seeds::ONE;
    clean(text);
    let last = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let seen = std::sync::Arc::clone(&last);
    let result = seeded(text, |_| {}, move |fixture, plan| {
        let (label, _) = fixture.bodies.last().expect("a body");
        *seen.lock().expect("the label") = label.clone();
        assert_eq!(plan.body_list_mut().len(), fixture.bodies.len(), "one plan per body");
        plan.body_list_mut().pop();
    });
    let last = last.lock().expect("the label").clone();
    assert_eq!(caught(result, &last), Invariant::InvalidCleanupContinuation);
}

/// A place naming the plain local `name` of type `String`.
fn string_local(name: &str) -> Place {
    Place { base: PlaceBase::Local(name.to_owned()), projections: Vec::new(), ty: Ty::handle("String") }
}

const LENT_FLAG: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func clear(borrow b: bool): void { b = false; }
func f(): i32 {
    let s: String = stringOf("s");
    let flag: bool = true;
    if (flag) {
        let t: String = stringOf("t");
        print(t);
    }
    clear(flag);
    let n: i32 = flag ? 0 : i32(len(s));
    return n;
}
func main(): i32 { return f(); }
"#;

const POINTED_FLAG: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func f(): i32 {
    let s: String = stringOf("s");
    let flag: bool = true;
    let p: raw bool = unsafe &flag;
    if (flag) {
        let t: String = stringOf("t");
        print(t);
    }
    unsafe { *p = false; }
    let n: i32 = flag ? 0 : i32(len(s));
    return n;
}
func main(): i32 { return f(); }
"#;

/// Releases `s` on the path where the flag was true; the flag then changes
/// behind the walk's back, so the later read of `s` must be reported.
fn release_on_the_flag_path(text: &str) -> Invariant {
    clean(text);
    let result = seeded(text, |_| {}, |fixture, plan| {
        let at = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
        let fill = sites(fixture.graph("t::f"), |statement| matches!(statement, Statement::Assign { target, .. } if named(target, "t")));
        ops(fixture, plan, "t::f", &fill[0]).push(Operation::Release { target: Target::Place(string_local("s")), recipe: clc_ir::build::recipe_id(at as u32) });
    });
    caught(result, "t::f")
}

/// A `bool` lent to a `borrow` formal may change in the callee.
#[test]
fn a_fact_lent_to_a_borrow_formal_does_not_hide_a_read() {
    assert_eq!(release_on_the_flag_path(LENT_FLAG), Invariant::ReadAfterMove);
}

/// A `bool` written through a pointer to it may change at the store.
#[test]
fn a_fact_written_through_a_pointer_does_not_hide_a_read() {
    assert_eq!(release_on_the_flag_path(POINTED_FLAG), Invariant::ReadAfterMove);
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

/// The lowering lost the loop initializer scope's exit markers and exit
/// records: no cleanup is planned or expected for it, and its owner is
/// still live where the function returns.
#[test]
fn a_lowering_that_lost_a_loop_initializer_exit_is_reported() {
    clean(FOR_INIT);
    let result = seeded(
        FOR_INIT,
        |ownership| {
            let graph = ownership.functions.iter_mut().find(|function| function.name == "fl").expect("fl");
            let scope = graph
                .blocks
                .iter()
                .flat_map(|block| &block.statements)
                .find_map(|instr| match &instr.statement {
                    Statement::Drop { place, scope, .. } if named(place, "s") => Some(*scope),
                    _ => None,
                })
                .expect("the initializer's drop");
            let mut lost = 0;
            for block in &mut graph.blocks {
                for instr in &mut block.statements {
                    if matches!(instr.statement, Statement::ScopeExit { scope: found } | Statement::ScopeEnd { scope: found } if found == scope) {
                        instr.statement = Statement::Nop;
                        lost += 1;
                    }
                }
            }
            let before = clc_ir::build::origins_mut(graph).scope_exits.len();
            clc_ir::build::origins_mut(graph).scope_exits.retain(|exit| exit.scope != scope);
            assert!(lost + before - clc_ir::build::origins_mut(graph).scope_exits.len() > 0, "the scope had exits to lose");
        },
        |_, _| {},
    );
    assert_eq!(caught(result, "t::fl"), Invariant::MissingDrop);
}

const HOLD: &str = r#"module t;
import { String, stringOf } from std.text;
func hold<T>(take x: T): i32 { let y: T = x; return 0; }
func main(): i32 { return hold<i32>(1) + hold<String>(stringOf("w")) - 0; }
"#;

/// The owning instance keeps the emptying of `x` but loses the store into
/// `y` and `y`'s drop: the value is lost.
#[test]
fn an_owning_instance_that_keeps_only_the_emptying_is_reported() {
    clean(HOLD);
    let result = seeded(HOLD, |_| {}, |fixture, plan| {
        let label = "t::hold<String>";
        let graph = fixture.graph(label);
        let fill = sites(graph, |statement| {
            matches!(statement, Statement::Assign { target, .. } | Statement::Move { target, .. } if named(target, "y"))
        });
        let kept: Vec<Operation> = ops(fixture, plan, label, &fill[0])
            .iter()
            .filter(|op| matches!(op, Operation::Clear { .. }))
            .cloned()
            .collect();
        assert!(!kept.is_empty(), "the store empties x");
        *ops(fixture, plan, label, &fill[0]) = kept;
        let drop = drops(graph, "y");
        *ops(fixture, plan, label, &drop[0]) = vec![Operation::NoWork];
    });
    caught(result, "t::hold<String>");
}

const NEVER_TAKEN: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func f(c: bool): i32 {
    if (c) {
        print("a");
    } else {
        if (c) {
            let s: String = stringOf("s");
            print(s);
        }
    }
    return 0;
}
func main(): i32 { return f(true); }
"#;

/// A release missing on the side of a repeated test that no path takes: a path
/// follows the side it knows, and the other one is still checked.
#[test]
fn a_side_that_no_path_takes_is_checked() {
    clean(NEVER_TAKEN);
    let result = seeded(NEVER_TAKEN, |_| {}, |fixture, plan| {
        let released = drops(fixture.graph("t::f"), "s");
        assert!(!released.is_empty(), "the block releases its variable");
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        for site in &released {
            body.sites_mut().remove(site);
        }
    });
    assert_eq!(caught(result, "t::f"), Invariant::MissingDrop);
}
