//! The known initializer leaks the independent check exempts, each with its
//! slot taken away and with a neighbour that is not the leak: issue #109
//! (every temporary of a binding that stores a view is kept), the
//! struct-conditional shapes of issue #108, and a field of a fresh struct an
//! owning `take` formal consumes through a conditional's arm (issue #110).

use super::seeds::clean;
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{ActionPlan, SlotKind};

const KEPT: &str = r#"module t;
import { String, stringOf } from std.text;
struct S { a: String; b: String; }
struct Q { p: S; }
struct Lab { name: static str; n: i32; }
func view(s: String): str { return "v"; }
func size(s: String): i32 { return i32(len(s)); }
func pick(a: str, n: i32): str { return a; }
func mkS(n: i32): S { return S { a: stringOf("a"), b: stringOf("b") }; }
func mkQ(): Q { return Q { p: S { a: stringOf("qa"), b: stringOf("qb") } }; }
let okG: bool = true;
let cG: bool = false;
let v: str = pick(view(stringOf("a")), size(stringOf("bb")));
let lab: Lab = Lab { name: "x", n: size(stringOf("ab")) };
let both: str = pick(mkS(5).a, size(stringOf("zz")));
let n: i32 = size(stringOf("bb"));
let chain: str = (okG ? mkQ().p : mkQ().p).a;
let nested: str = (okG ? mkQ() : (cG ? mkQ() : mkQ())).p.a;
let count: i32 = i32(len((okG ? mkQ().p : mkQ().p).a));
func main(): i32 { return i32(len(v)) + lab.n + i32(len(both)) + n + i32(len(chain)) + i32(len(nested)) + count - 11; }
"#;

/// The slots of `global` that hold the expression spelled `expr`.
fn slots_of(plan: &mut ActionPlan, global: &str, expr: &str) -> Vec<crate::ir::actions::SlotId> {
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    let found: Vec<_> = init
        .slots()
        .iter()
        .filter(|slot| KEPT.get(slot.span.start as usize..slot.span.end as usize) == Some(expr))
        .map(|slot| slot.id.clone())
        .collect();
    assert!(!found.is_empty(), "{global} has a slot for `{expr}`");
    found
}

/// Drops the slots of `global` holding `expr`, with their releases.
fn without_slot_of(plan: &mut ActionPlan, global: &str, expr: &str) {
    let dropped = slots_of(plan, global, expr);
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
    init.releases_mut().retain(|id| !dropped.contains(id));
    for (_, releases) in plan.module_releases_mut() {
        releases.retain(|id| !dropped.contains(id));
    }
}

/// Keeps the slots of `global` holding `expr` for the program instead of
/// releasing them.
fn retained_slot_of(plan: &mut ActionPlan, global: &str, expr: &str) {
    let kept = slots_of(plan, global, expr);
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    for slot in init.slots_mut().iter_mut().filter(|slot| kept.contains(&slot.id)) {
        slot.kind = SlotKind::Retained;
        slot.recipe = None;
    }
    init.releases_mut().retain(|id| !kept.contains(id));
    for (_, releases) in plan.module_releases_mut() {
        releases.retain(|id| !kept.contains(id));
    }
}

/// The report for `global` after `edit`.
fn caught(global: &'static str, edit: impl FnOnce(&mut ActionPlan) + Send + 'static) -> Invariant {
    let result = seeded(KEPT, |_| {}, move |_, plan| edit(plan));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!(violation.function, format!("t::{global}"), "the report names the binding");
    violation.invariant
}

/// The documented shapes of #109 and of #108 through a struct conditional
/// verify as the known leaks.
#[test]
fn the_kept_temporaries_of_issues_108_and_109_verify_as_the_known_leaks() {
    clean(KEPT);
}

/// A temporary of a view binding with no slot at all is still reported:
/// the #109 exemption needs the plan to keep it.
#[test]
fn a_kept_temporary_of_issue_109_without_its_slot_is_reported() {
    clean(KEPT);
    for (global, expr) in [("v", r#"stringOf("bb")"#), ("lab", r#"stringOf("ab")"#), ("both", r#"stringOf("zz")"#)] {
        assert_eq!(caught(global, move |plan| without_slot_of(plan, global, expr)), Invariant::MissingDrop, "{global}");
    }
}

/// The neighbour that is not #109: a binding that stores no view releases
/// its temporaries, and keeping one instead is reported.
#[test]
fn a_kept_temporary_of_a_binding_without_a_view_is_reported() {
    clean(KEPT);
    assert_eq!(caught("n", |plan| retained_slot_of(plan, "n", r#"stringOf("bb")"#)), Invariant::MissingDrop);
}

/// A fresh struct a field-chain or nested-conditional arm reaches with no
/// slot at all is still reported: the #108 exemption needs the plan to
/// keep it.
#[test]
fn a_struct_conditional_root_of_issue_108_without_its_slot_is_reported() {
    clean(KEPT);
    for global in ["chain", "nested"] {
        let result = seeded(KEPT, |_| {}, move |_, plan| {
            let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
            let first = init.slots().iter().find(|slot| KEPT.get(slot.span.start as usize..slot.span.end as usize) == Some("mkQ()")).expect("a kept struct").id.clone();
            init.slots_mut().retain(|slot| slot.id != first);
            init.releases_mut().retain(|id| *id != first);
        });
        let violation = result.expect_err("the change must fail verification");
        assert_eq!((violation.invariant, violation.function.clone()), (Invariant::MissingDrop, format!("t::{global}")));
    }
}

/// The neighbour that is not #108: the same read measured into an integer
/// binding releases both structs, and keeping one instead is reported.
#[test]
fn a_struct_conditional_root_of_a_binding_without_a_view_is_reported() {
    clean(KEPT);
    let result = seeded(KEPT, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "count").expect("the binding");
        let first = init.slots().iter().find(|slot| KEPT.get(slot.span.start as usize..slot.span.end as usize) == Some("mkQ()") && slot.kind == SlotKind::Owned).expect("a released struct").id.clone();
        for slot in init.slots_mut().iter_mut().filter(|slot| slot.id == first) {
            slot.kind = SlotKind::Retained;
            slot.recipe = None;
        }
        init.releases_mut().retain(|id| *id != first);
    });
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingDrop, "t::count"));
}

const TAKEN: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct Q { p: P; s: String; }
struct Q2 { q: Q; t: String; }
func note(t: str): String { return stringOf(t); }
func mkQ(): Q { return Q { p: P { a: stringOf("qa") }, s: stringOf("qs") }; }
func mkQ2(): Q2 { return Q2 { q: mkQ(), t: stringOf("qt") }; }
func eatP(take p: P): i32 { return i32(len(p.a)); }
func cntP(p: P): i32 { return i32(len(p.a)); }
let okG: bool = true;
let cG: bool = false;
let gT: i32 = eatP(okG ? mkQ().p : P { a: note("E") });
let gN: i32 = eatP(okG ? (cG ? P { a: note("F") } : mkQ().p) : P { a: note("E") });
let gL: i32 = cntP(okG ? mkQ().p : P { a: note("E") });
let gC: i32 = eatP(mkQ2().q.p);
let gA: i32 = eatP(okG ? mkQ2().q.p : P { a: note("E") });
let gM: i32 = eatP(okG ? mkQ().p : mkQ2().q.p);
let gCL: i32 = cntP(mkQ2().q.p);
func main(): i32 { return gT + gN + gL + gC + gA + gM + gCL - 14; }
"#;

/// Drops the slots of `global` in `TAKEN` holding `expr`, with their
/// releases.
fn without_taken_slot_of(plan: &mut ActionPlan, global: &str, expr: &str) {
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    let dropped: Vec<_> = init
        .slots()
        .iter()
        .filter(|slot| TAKEN.get(slot.span.start as usize..slot.span.end as usize) == Some(expr))
        .map(|slot| slot.id.clone())
        .collect();
    assert!(!dropped.is_empty(), "{global} has a slot for `{expr}`");
    init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
    init.releases_mut().retain(|id| !dropped.contains(id));
    for (_, releases) in plan.module_releases_mut() {
        releases.retain(|id| !dropped.contains(id));
    }
}

/// The report for `global` of `TAKEN` with the slot of `expr` dropped.
fn taken_caught(global: &'static str, expr: &'static str) -> Invariant {
    clean(TAKEN);
    let result = seeded(TAKEN, |_| {}, move |_, plan| without_taken_slot_of(plan, global, expr));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!(violation.function, format!("t::{global}"), "the report names the binding");
    violation.invariant
}

/// A field of a fresh struct an owning `take` formal consumes through a
/// conditional's arm, directly or through a nested conditional, verifies
/// as the known leak of #110 while the plan pins the conditional.
#[test]
fn a_field_taken_through_a_conditional_arm_verifies_as_the_known_leak() {
    clean(TAKEN);
}

/// Without the pinned conditional the shape no longer holds and the fresh
/// struct is reported.
#[test]
fn a_field_taken_through_a_conditional_arm_without_its_pin_is_reported() {
    assert_eq!(taken_caught("gT", r#"okG ? mkQ().p : P { a: note("E") }"#), Invariant::MissingDrop);
}

/// The neighbour that is not #110: the same conditional lent to a call
/// releases the fresh struct, and without its slot it is reported.
#[test]
fn a_field_lent_through_a_conditional_arm_without_its_slot_is_reported() {
    assert_eq!(taken_caught("gL", "mkQ()"), Invariant::MissingDrop);
}

/// A field chain of a fresh struct an owning `take` formal consumes,
/// directly, through a conditional's arm, or mixed with a single field in
/// the other arm, is the same known leak of #110 and verifies clean while
/// the plan pins what the formal takes.
#[test]
fn a_field_chain_taken_verifies_as_the_known_leak() {
    clean(TAKEN);
}

/// Without the pin the chain's fresh struct is reported, plain and in an
/// arm.
#[test]
fn a_field_chain_taken_without_its_pin_is_reported() {
    assert_eq!(taken_caught("gC", "mkQ2().q.p"), Invariant::MissingDrop);
    assert_eq!(taken_caught("gA", r#"okG ? mkQ2().q.p : P { a: note("E") }"#), Invariant::MissingDrop);
    assert_eq!(taken_caught("gM", "okG ? mkQ().p : mkQ2().q.p"), Invariant::MissingDrop);
}

/// The neighbour that is not #110: the same chain lent to a call releases
/// the fresh struct, and without its slot it is reported.
#[test]
fn a_field_chain_lent_without_its_slot_is_reported() {
    assert_eq!(taken_caught("gCL", "mkQ2()"), Invariant::MissingDrop);
}
