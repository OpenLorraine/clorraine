//! Seeded initializer defects inside a lent literal whose conditional field
//! moves its chosen arm in: the literal's own release discharges only what
//! moved into it, so each other part, and the literal itself, stays owed.

use super::seeds::clean;
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::ActionPlan;

const PARTS: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct N { a: String; n: i32; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkN(): N { return N { a: stringOf("n"), n: 3 }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
let flag: bool = true;
let cG: bool = false;
let gK: i32 = cntK(flag ? K { p: cG ? mkP("s") : P { a: note("t") }, n: mkN().n } : K { p: mkP("u"), n: 1 });
let gP: i32 = cntP(flag ? P { a: cG ? note("d") : mkP("m").a } : P { a: note("h") });
func main(): i32 { return gK + gP - 5; }
"#;

/// Drops the slots of `global` that hold the expression spelled `expr`,
/// with their releases.
fn without_slot_of(plan: &mut ActionPlan, global: &str, expr: &str) {
    let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
    let dropped: Vec<_> = init
        .slots()
        .iter()
        .filter(|slot| PARTS.get(slot.span.start as usize..slot.span.end as usize) == Some(expr))
        .map(|slot| slot.id.clone())
        .collect();
    assert!(!dropped.is_empty(), "{global} has a slot for `{expr}`");
    init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
    init.releases_mut().retain(|id| !dropped.contains(id));
    for (_, releases) in plan.module_releases_mut() {
        releases.retain(|id| !dropped.contains(id));
    }
}

/// The report for `global` with the slot of `expr` dropped.
fn caught(global: &'static str, expr: &'static str) -> Invariant {
    clean(PARTS);
    let result = seeded(PARTS, |_| {}, move |_, plan| without_slot_of(plan, global, expr));
    let violation = result.expect_err("the change must fail verification");
    assert_eq!(violation.function, format!("t::{global}"), "the report names the binding");
    violation.invariant
}

/// The stored `K` literal holds the arm moved into its `p` field: without
/// its slot nothing releases it.
#[test]
fn a_literal_holding_a_moved_arm_without_its_slot_is_reported() {
    assert_eq!(caught("gK", r#"K { p: cG ? mkP("s") : P { a: note("t") }, n: mkN().n }"#), Invariant::MissingDrop);
}

/// `mkN().n` copies an integer into the literal; the struct it reads from
/// is not held by the literal and must still be released.
#[test]
fn a_fresh_struct_a_non_owning_field_reads_without_its_slot_is_reported() {
    assert_eq!(caught("gK", "mkN()"), Invariant::MissingDrop);
}

/// The stored `P` literal holds the field read moved through its
/// conditional field: without its slot nothing releases it.
#[test]
fn a_literal_holding_a_moved_field_read_without_its_slot_is_reported() {
    assert_eq!(caught("gP", r#"P { a: cG ? note("d") : mkP("m").a }"#), Invariant::MissingDrop);
}

const PINNED: &str = r#"module t;
import { String, stringOf } from std.text;
struct S { s: String; n: i32; }
let counter: i32 = 0;
let flag: bool = true;
func next(): i32 { counter = counter + 1; return counter; }
func score(s: S, k: i32): i32 { return i32(len(s.s)) + k; }
let u: i32 = score(flag ? S { s: stringOf("x"), n: counter } : S { s: stringOf("y"), n: 7 }, next());
func main(): i32 { return u - 2; }
"#;

/// A conditional a later argument could change is stored in a slot of its
/// own, and its literal arms move into that slot: releasing the slot
/// releases them. With that slot gone, the literal is reported.
#[test]
fn a_pinned_conditional_releases_its_literal_arms_and_without_its_slot_is_reported() {
    clean(PINNED);
    let expr = r#"flag ? S { s: stringOf("x"), n: counter } : S { s: stringOf("y"), n: 7 }"#;
    let result = seeded(PINNED, |_| {}, move |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "u").expect("the binding");
        let dropped: Vec<_> = init
            .slots()
            .iter()
            .filter(|slot| PINNED.get(slot.span.start as usize..slot.span.end as usize) == Some(expr))
            .map(|slot| slot.id.clone())
            .collect();
        assert!(!dropped.is_empty(), "the conditional is pinned in a slot");
        init.slots_mut().retain(|slot| !dropped.contains(&slot.id));
        init.releases_mut().retain(|id| !dropped.contains(id));
    });
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingDrop, "t::u"));
}
