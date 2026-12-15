//! The known initializer leak of issue #110 the independent check exempts:
//! the temporaries an owning `take` argument's subtree leaves unreleased
//! while the plan pins the argument, each with its pin taken away and with
//! a lent neighbour that must still release them.

use super::seeds::clean;
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::ActionPlan;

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

const SUBTREE: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct Q { p: P; s: String; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkQ(): Q { return Q { p: P { a: stringOf("qa") }, s: stringOf("qs") }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func eatP(take p: P): i32 { return i32(len(p.a)); }
func eatK(take k: K): i32 { return i32(len(k.p.a)) + k.n; }
func eatQ(take q: Q): i32 { return i32(len(q.p.a)) + i32(len(q.s)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
let okG: bool = true;
let gA: i32 = eatK(K { p: mkP("a"), n: cntP(mkP("b")) });
let gA2: i32 = eatK(okG ? K { p: mkP("a"), n: cntP(mkP("b")) } : K { p: mkP("c"), n: 1 });
let gB: i32 = eatP(cntP(mkP("b")) > 0 ? mkP("a") : mkP("c"));
let gC: i32 = eatP((okG ? mkQ() : mkQ()).p);
let gD: i32 = eatK(K { p: mkQ().p, n: 1 });
let gD2: i32 = eatQ(okG ? Q { p: mkQ().p, s: note("s") } : mkQ());
let gE: i32 = eatK(K { p: cntP(mkP("b")) > 0 ? mkP("a") : mkP("c"), n: 1 });
let gF: i32 = eatK(K { p: okG ? mkQ().p : mkP("x"), n: 1 });
let lA: i32 = cntK(K { p: mkP("a"), n: cntP(mkP("b")) });
let lB: i32 = cntP(cntP(mkP("b")) > 0 ? mkP("a") : mkP("c"));
let lC: i32 = cntP((okG ? mkQ() : mkQ()).p);
let lD: i32 = cntK(K { p: mkQ().p, n: 1 });
func main(): i32 { return gA + gA2 + gB + gC + gD + gD2 + gE + gF + lA + lB + lC + lD - 25; }
"#;

/// Drops the slots of `global` in `SUBTREE` holding `expr` (the first such
/// expression when `first`), with their releases.
fn without_subtree_slot_of(plan: &mut ActionPlan, global: &str, expr: &str, first: bool) {
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    let mut dropped: Vec<_> = init
        .slots()
        .iter()
        .filter(|slot| SUBTREE.get(slot.span.start as usize..slot.span.end as usize) == Some(expr))
        .map(|slot| slot.id.clone())
        .collect();
    if first {
        dropped.sort_by_key(|id| id.occurrence);
        dropped.truncate(1);
    }
    assert!(!dropped.is_empty(), "{global} has a slot for `{expr}`");
    init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
    init.releases_mut().retain(|id| !dropped.contains(id));
    for (_, releases) in plan.module_releases_mut() {
        releases.retain(|id| !dropped.contains(id));
    }
}

/// The report for `global` of `SUBTREE` with the slot of `expr` dropped.
fn subtree_caught(global: &'static str, expr: &'static str, first: bool) -> Invariant {
    let result = seeded(SUBTREE, |_| {}, move |_, plan| without_subtree_slot_of(plan, global, expr, first));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!(violation.function, format!("t::{global}"), "the report names the binding");
    violation.invariant
}

/// A temporary lent in a field of a taken literal (also through a `?:`
/// arm), in the condition of a taken conditional (also one moved into a
/// taken literal), a field of a conditional of fresh calls taken, and a
/// fresh struct's field moved into a taken literal (also through a `?:` in
/// that field) verify as the known leak of #110 while the plan pins the
/// `take` argument.
#[test]
fn the_temporaries_of_a_taken_subtree_verify_as_the_known_leak() {
    clean(SUBTREE);
}

/// Without the pinned argument each shape is reported.
#[test]
fn the_temporaries_of_a_taken_subtree_without_the_pin_are_reported() {
    clean(SUBTREE);
    for (global, expr) in [
        ("gA", r#"K { p: mkP("a"), n: cntP(mkP("b")) }"#),
        ("gA2", r#"okG ? K { p: mkP("a"), n: cntP(mkP("b")) } : K { p: mkP("c"), n: 1 }"#),
        ("gB", r#"cntP(mkP("b")) > 0 ? mkP("a") : mkP("c")"#),
        ("gC", "(okG ? mkQ() : mkQ()).p"),
        ("gD", "K { p: mkQ().p, n: 1 }"),
        ("gD2", r#"okG ? Q { p: mkQ().p, s: note("s") } : mkQ()"#),
        ("gE", r#"K { p: cntP(mkP("b")) > 0 ? mkP("a") : mkP("c"), n: 1 }"#),
        ("gF", r#"K { p: okG ? mkQ().p : mkP("x"), n: 1 }"#),
    ] {
        assert_eq!(subtree_caught(global, expr, false), Invariant::MissingDrop, "{global}");
    }
}

/// The neighbours that are not #110: the same values lent to a call
/// release their temporaries, and without a temporary's slot each is
/// reported.
#[test]
fn the_temporaries_of_a_lent_subtree_without_their_slots_are_reported() {
    clean(SUBTREE);
    for (global, expr) in [("lA", r#"mkP("b")"#), ("lB", r#"mkP("b")"#), ("lC", "mkQ()"), ("lD", "mkQ()")] {
        assert_eq!(subtree_caught(global, expr, true), Invariant::MissingDrop, "{global}");
    }
}

const NESTED: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct Q { p: P; s: String; }
struct A { xs: String[2]; s: String; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkQ(): Q { return Q { p: P { a: stringOf("qa") }, s: stringOf("qs") }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func pickP(take p: P, n: i32): P { return p; }
func eatP(take p: P): i32 { return i32(len(p.a)); }
func eatK(take k: K): i32 { return i32(len(k.p.a)) + k.n; }
func eatA(take a: A): i32 { return i32(len(a.xs[0])) + i32(len(a.s)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func cntA(a: A): i32 { return i32(len(a.xs[0])) + i32(len(a.s)); }
let gG: i32 = eatK(K { p: pickP(mkP("a"), cntP(mkP("b"))), n: 1 });
let gH: i32 = eatP(pickP(mkP("a"), cntP(mkP("b"))));
let gI: i32 = eatA(A { xs: [mkQ().s, note("x")], s: note("s") });
let gJ: i32 = eatA(A { xs: [cntP(mkP("b")) > 0 ? note("x") : note("z"), note("y")], s: note("s") });
let lG: i32 = cntK(K { p: pickP(mkP("a"), cntP(mkP("b"))), n: 1 });
let lH: i32 = cntP(pickP(mkP("a"), cntP(mkP("b"))));
let lI: i32 = cntA(A { xs: [mkQ().s, note("x")], s: note("s") });
let lJ: i32 = cntA(A { xs: [cntP(mkP("b")) > 0 ? note("x") : note("z"), note("y")], s: note("s") });
func main(): i32 { return gG + gH + gI + gJ + lG + lH + lI + lJ - 18; }
"#;

/// The report for `global` of `NESTED` with the slots of `expr` dropped.
fn nested_caught(global: &'static str, expr: &'static str) -> Invariant {
    let result = seeded(NESTED, |_| {}, move |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
        let dropped: Vec<_> = init
            .slots()
            .iter()
            .filter(|slot| NESTED.get(slot.span.start as usize..slot.span.end as usize) == Some(expr))
            .map(|slot| slot.id.clone())
            .collect();
        assert!(!dropped.is_empty(), "{global} has a slot for `{expr}`");
        init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
        init.releases_mut().retain(|id| !dropped.contains(id));
    });
    let violation = result.expect_err("the change must fail verification");
    assert_eq!(violation.function, format!("t::{global}"), "the report names the binding");
    violation.invariant
}

/// A temporary lent to a call in an owned field of a taken literal, lent
/// inside an argument of the call whose result is taken, a fresh struct's
/// field moved into an array element of a taken literal, and a temporary
/// in a condition inside such an element verify as the known leak of #110
/// while the plan pins the `take` argument.
#[test]
fn the_nested_temporaries_of_a_taken_subtree_verify_as_the_known_leak() {
    clean(NESTED);
}

/// Without the pinned argument each shape is reported.
#[test]
fn the_nested_temporaries_of_a_taken_subtree_without_the_pin_are_reported() {
    clean(NESTED);
    for (global, expr) in [
        ("gG", r#"K { p: pickP(mkP("a"), cntP(mkP("b"))), n: 1 }"#),
        ("gH", r#"pickP(mkP("a"), cntP(mkP("b")))"#),
        ("gI", r#"A { xs: [mkQ().s, note("x")], s: note("s") }"#),
        ("gJ", r#"A { xs: [cntP(mkP("b")) > 0 ? note("x") : note("z"), note("y")], s: note("s") }"#),
    ] {
        assert_eq!(nested_caught(global, expr), Invariant::MissingDrop, "{global}");
    }
}

/// The neighbours that are not #110: the same temporaries lent outside a
/// `take` argument are released, and without their slots each is reported
/// (the struct whose field moves out also has that field's emptying
/// recorded at the slot, which the plan's own records then lack).
#[test]
fn the_nested_temporaries_of_a_lent_value_without_their_slots_are_reported() {
    clean(NESTED);
    for (global, expr, invariant) in [
        ("lG", r#"mkP("b")"#, Invariant::MissingDrop),
        ("lH", r#"mkP("b")"#, Invariant::MissingDrop),
        ("lI", "mkQ()", Invariant::InvalidCleanupContinuation),
        ("lJ", r#"mkP("b")"#, Invariant::MissingDrop),
    ] {
        assert_eq!(nested_caught(global, expr), invariant, "{global}");
    }
}
