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
