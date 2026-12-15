//! Seeded initializer defects the planner's own records cannot reveal: a
//! fresh owner whose slot, and the slot's release, are gone from the plan.

use super::seeds::clean;
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{ActionPlan, SlotKind};

/// Drops every `Owned` slot of the binding `global`, with its releases.
fn without_slots(plan: &mut ActionPlan, global: &str) {
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    let dropped: Vec<_> = init.slots().iter().filter(|slot| slot.kind == SlotKind::Owned).map(|slot| slot.id.clone()).collect();
    assert!(!dropped.is_empty(), "the binding has an owned slot");
    init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
    init.releases_mut().retain(|id| !dropped.contains(id));
    for (_, releases) in plan.module_releases_mut() {
        releases.retain(|id| !dropped.contains(id));
    }
}

/// Requires the report to name `global`'s initializer.
fn caught(text: &str, global: &'static str) -> Invariant {
    clean(text);
    let result = seeded(text, |_| {}, move |_, plan| without_slots(plan, global));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!(violation.function, format!("t::{global}"), "the report names the binding");
    violation.invariant
}

/// A fresh `String` lent to a call: its slot and release are gone.
#[test]
fn a_lent_call_result_without_its_slot_is_reported() {
    let text = r#"module t;
import { String, stringOf } from std.text;
func size(s: String): i32 { return i32(len(s)); }
let n: i32 = size(stringOf("abc"));
func main(): i32 { return n - 3; }
"#;
    assert_eq!(caught(text, "n"), Invariant::MissingDrop);
}

/// A template measured into an integer binding: its slot is gone.
#[test]
fn a_template_at_an_integer_binding_without_its_slot_is_reported() {
    let text = r#"module t;
let k: i32 = 4;
let n: usize = len($"ab{k}");
func main(): i32 { return i32(n) - 3; }
"#;
    assert_eq!(caught(text, "n"), Invariant::MissingDrop);
}

/// An owned literal lent to a call: its parts move into it, and the
/// literal's own slot is gone.
#[test]
fn a_lent_literal_without_its_slot_is_reported() {
    let text = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
func width(p: P): i32 { return i32(len(p.a)); }
let n: i32 = width(P { a: stringOf("q") });
func main(): i32 { return n - 1; }
"#;
    assert_eq!(caught(text, "n"), Invariant::MissingDrop);
}

const LENT_INSIDE: &str = r#"module t;
import { String, stringOf } from std.text;
func copy(s: String): String { return stringOf("c"); }
func size(s: String): i32 { return i32(len(s)); }
func consume(take s: String): i32 { return i32(len(s)); }
let n0: i32 = consume(copy(stringOf("a")));
let n1: i32 = size(copy(stringOf("b")));
func main(): i32 { return n0 + n1 - 2; }
"#;

/// Drops the slots of the binding `global` at `occurrence`, with their
/// releases.
fn without_slot_at(plan: &mut ActionPlan, global: &str, occurrence: u32) {
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    let dropped: Vec<_> = init.slots().iter().filter(|slot| slot.id.occurrence == occurrence).map(|slot| slot.id.clone()).collect();
    assert!(!dropped.is_empty(), "{global} has a slot at {occurrence}");
    init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
    init.releases_mut().retain(|id| !dropped.contains(id));
    for (_, releases) in plan.module_releases_mut() {
        releases.retain(|id| !dropped.contains(id));
    }
}

/// A value lent inside an argument the outer call only lends is released
/// by the initializer: its slot dropped is reported. (Positions: 0 the outer
/// call, 1 its name, 2 the inner call, 3 its name, 4 the lent value.)
#[test]
fn a_value_lent_inside_a_lent_argument_without_its_slot_is_reported() {
    clean(LENT_INSIDE);
    let result = seeded(LENT_INSIDE, |_| {}, |_, plan| without_slot_at(plan, "n1", 4));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingDrop, "t::n1"));
}

/// In the shape of the known leak of issue #110 the lent inner value has no
/// slot while the consumed argument is pinned; with that pin dropped the
/// shape no longer holds, and the unreleased inner value is reported.
#[test]
fn the_known_leak_without_its_pinned_argument_is_reported() {
    clean(LENT_INSIDE);
    let result = seeded(LENT_INSIDE, |_| {}, |_, plan| without_slot_at(plan, "n0", 2));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingDrop, "t::n0"));
}


const FIELD_TAKEN: &str = r#"module t;
import { String, stringOf } from std.text;
struct Q2 { a: String; b: String; }
func mkQ2(): Q2 { return Q2 { a: stringOf("qa"), b: stringOf("qbb") }; }
func eatS(take s: String, k: i32): i32 { return k + i32(len(s)); }
func useS(s: String, k: i32): i32 { return k + i32(len(s)); }
let n1: i32 = eatS(mkQ2().b, 1);
let n2: i32 = useS(mkQ2().b, 1);
func main(): i32 { return n1 + n2 - 8; }
"#;

/// The field-projection shape of the known leak of issue #110: a fresh
/// struct one of whose fields an owning `take` formal consumes while its
/// other owned field remains has no slot, and the taken field is pinned.
/// (Positions: 0 the outer call, 1 its name, 2 the projection, 3 the inner
/// call, 4 its name.)
#[test]
fn a_fresh_struct_whose_field_is_taken_verifies_as_the_known_leak() {
    clean(FIELD_TAKEN);
}

/// With the taken field's pin dropped the shape no longer holds, and the
/// unreleased struct is reported.
#[test]
fn the_field_taken_leak_without_its_pinned_field_is_reported() {
    clean(FIELD_TAKEN);
    let result = seeded(FIELD_TAKEN, |_| {}, |_, plan| without_slot_at(plan, "n1", 2));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingDrop, "t::n1"));
}

/// The neighbor that is not the leak: the same field only lent is released
/// with its struct, whose slot dropped is reported.
#[test]
fn a_fresh_struct_whose_field_is_only_lent_without_its_slot_is_reported() {
    assert_eq!(caught(FIELD_TAKEN, "n2"), Invariant::MissingDrop);
}

const VIEW_LEAKS: &str = r#"module t;
import { String, stringOf } from std.text;
struct S { a: String; b: String; }
struct Q { p: S; }
let counter: i32 = 0;
func next(): i32 { counter = counter + 1; return counter; }
func pick(a: str, n: i32): str { return a; }
func mkS(n: i32): S { return S { a: stringOf("a"), b: stringOf("b") }; }
func mkQ(): Q { return Q { p: S { a: stringOf("qa"), b: stringOf("qb") } }; }
let flag: bool = true;
let chosen: str = pick(mkS(5).a, next());
let arms: str[2] = flag ? [mkS(11).a, mkS(12).a] : ["p", "q"];
let gV: str = (flag ? mkQ() : mkQ()).p.a;
let rows: str[2][2] = [[mkS(5).a, mkS(6).a], [mkS(7).a, mkS(8).a]];
let g: str = mkS(1).a;
func main(): i32 { return i32(len(chosen)) + i32(len(arms[0])) + i32(len(gV)) + i32(len(rows[1][1])) + i32(len(g)) - 5; }
"#;

/// The shapes of the known leak of issue #108: a view binding that keeps a
/// field read from a fresh struct in a call argument, a conditional's array
/// arm, a struct conditional of fresh calls, or nested rows. The plan keeps
/// each struct in a retained slot and never releases its other fields.
#[test]
fn the_view_field_reads_of_issue_108_verify_as_the_known_leak() {
    clean(VIEW_LEAKS);
}

/// With the retained slot dropped the shape no longer holds, and the
/// struct the view reads from is reported: the call argument (positions 0
/// the call, 1 its name, 2 the projection, 3 the inner call) and the
/// struct conditional's first arm (0 the projection, 1 the inner
/// projection, 2 the conditional, 3 its condition, 4 the first call).
#[test]
fn the_issue_108_leaks_without_their_retained_slots_are_reported() {
    for (global, occurrence) in [("chosen", 3), ("gV", 4)] {
        clean(VIEW_LEAKS);
        let result = seeded(VIEW_LEAKS, |_| {}, move |_, plan| without_slot_at(plan, global, occurrence));
        let violation = result.expect_err("the change must fail verification");
        assert_eq!((violation.invariant, violation.function.clone()), (Invariant::MissingDrop, format!("t::{global}")));
    }
}

/// The neighbor that is not the leak: a field read at the top of a view
/// binding binds its root and releases it; with that release gone it is
/// reported.
#[test]
fn a_top_level_view_field_read_without_its_release_is_reported() {
    assert_eq!(caught(VIEW_LEAKS, "g"), Invariant::MissingDrop);
}

const MOVED_ARM: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
func note(t: str): String { return stringOf(t); }
func cntP(p: P): i32 { return i32(len(p.a)); }
let okG: bool = true;
let cG: bool = false;
let gN: i32 = cntP(okG ? P { a: cG ? note("d") : note("o") } : P { a: note("h") });
func main(): i32 { return gN - 1; }
"#;

/// A literal released whole releases the value its conditional field's
/// chosen arm moved into it: the arm's own slot must be emptied as the
/// value moves on. Without those emptyings (the initializer's plan before
/// issue #329 was fixed) the arm's value is released twice.
#[test]
fn a_moved_conditional_arm_whose_slot_is_not_emptied_is_released_twice() {
    clean(MOVED_ARM);
    let result = seeded(MOVED_ARM, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "gN").expect("the binding");
        // The arms' emptyings come before the field's own move-out, the
        // last emptying.
        let clears = init.clears_mut();
        assert!(clears.len() > 1, "the chosen arm's slot is emptied on its own arm: {clears:?}");
        clears.drain(..clears.len() - 1);
    });
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::DoubleRelease, "t::gN"));
}

const MOVED_FIELD: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct N { a: String; n: i32; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkN(): N { return N { a: stringOf("n"), n: 3 }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
let okG: bool = true;
let cG: bool = false;
let gF: i32 = cntP(okG ? P { a: cG ? mkP("m").a : note("o") } : P { a: note("h") });
let gK: i32 = cntK(okG ? K { p: cG ? mkP("s") : mkP("t"), n: mkN().n } : K { p: mkP("u"), n: 1 });
func main(): i32 { return gF + gK - 5; }
"#;

/// A field read from a fresh struct that moves through a conditional
/// field's chosen arm leaves that struct's slot emptied at the field, not
/// whole; an integer field read into a non-owning field moves nothing, and
/// its struct is released as usual.
#[test]
fn a_field_moved_through_a_conditional_arm_verifies_clean() {
    clean(MOVED_FIELD);
}

/// Without the emptying of the moved field the struct's release frees the
/// value the literal also releases.
#[test]
fn a_field_moved_through_a_conditional_arm_without_its_emptying_is_released_twice() {
    let result = seeded(MOVED_FIELD, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "gF").expect("the binding");
        let clears = init.clears_mut();
        let before = clears.len();
        clears.retain(|clear| clear.path != ".a");
        assert_eq!(before - clears.len(), 1, "one emptying of the moved field");
    });
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::DoubleRelease, "t::gF"));
}
