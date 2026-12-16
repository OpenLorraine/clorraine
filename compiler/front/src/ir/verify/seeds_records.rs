//! Seeded defects of an initializer plan's per-expression records: each
//! record the emitter reads by expression must agree with the expression.

use super::seeds::clean;
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{ActionPlan, InitEmptying, InitSave};
use crate::types::Ty;

const PINS: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct Q { a: String; n: i32; }
func next(): i32 { return 1; }
func two(p: P, n: i32): i32 { return i32(len(p.a)) + n; }
func three(q: Q, n: i32): i32 { return i32(len(q.a)) + q.n + n; }
func pair(): P[2] { return [P { a: stringOf("p") }, P { a: stringOf("qq") }]; }
let idx: usize = 1;
let count: i32 = 2;
let g: i32 = three(Q { a: stringOf("x"), n: count }, next());
let h: i32 = two(pair()[idx], next());
func main(): i32 { return g + h - 7; }
"#;

/// Changes the initializer of binding `global` and returns the report.
fn changed(global: &'static str, edit: impl FnOnce(&mut ActionPlan, &'static str) + Send + 'static) -> (Invariant, String) {
    clean(PINS);
    let result = seeded(PINS, |_| {}, move |_, plan| edit(plan, global));
    let violation = result.expect_err("the change must fail verification");
    (violation.invariant, violation.function)
}

fn init<'p>(plan: &'p mut ActionPlan, global: &str) -> &'p mut crate::ir::actions::InitializerPlan {
    plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding")
}

/// A pinned owned literal whose copy names no owned slot leaves the copy
/// unreleased.
#[test]
fn a_pinned_owner_without_its_slot_is_reported() {
    let found = changed("g", |plan, global| {
        let records = init(plan, global).records_mut();
        assert_eq!(records.pins.len(), 1, "the literal is pinned");
        records.pins[0].slot = None;
    });
    assert_eq!(found, (Invariant::MissingDrop, "t::g".to_owned()));
}

/// An expression whose value owns storage needs a release recipe.
#[test]
fn an_owning_expression_without_its_recipe_is_reported() {
    let found = changed("g", |plan, global| {
        let records = init(plan, global).records_mut();
        let owning = records.occurrences.values_mut().find(|occurrence| occurrence.release.is_some()).expect("an owning expression");
        owning.release = None;
    });
    assert_eq!(found, (Invariant::MissingDrop, "t::g".to_owned()));
}

/// An operand left in place unpinned must own storage.
#[test]
fn an_unpinned_operand_that_owns_nothing_is_reported() {
    let found = changed("h", |plan, global| {
        let records = init(plan, global).records_mut();
        assert!(records.unpinned.is_empty(), "the element read stays in place with its index pinned");
        // The binding's value, an integer, owns nothing.
        records.unpinned.push(Some(0));
    });
    assert_eq!(found, (Invariant::DoubleRelease, "t::h".to_owned()));
}

/// A store empties only a position of a value that owns storage.
#[test]
fn an_emptying_of_a_value_that_owns_nothing_is_reported() {
    let found = changed("g", |plan, global| {
        let records = init(plan, global).records_mut();
        assert!(!records.emptyings.is_empty(), "the copy empties the String it took over");
        records.emptyings.push(InitEmptying { occurrence: Some(0), path: String::new(), guard: Vec::new() });
    });
    assert_eq!(found, (Invariant::LiveOverwrite, "t::g".to_owned()));
}

/// A released save belongs to a store of a conditional.
#[test]
fn a_released_save_of_no_conditional_is_reported() {
    let found = changed("g", |plan, global| {
        let records = init(plan, global).records_mut();
        records.saves.push(InitSave { after: 0, ty: Ty::i32_ty(), guard: Vec::new(), occurrence: Some(0), released: true });
    });
    assert_eq!(found, (Invariant::DoubleRelease, "t::g".to_owned()));
}

/// A call record names its own call expression.
#[test]
fn a_call_record_of_another_expression_is_reported() {
    let found = changed("g", |plan, global| {
        let records = init(plan, global).records_mut();
        let call = records.calls.first_mut().expect("the binding calls");
        call.occurrence += 1;
    });
    assert_eq!(found, (Invariant::InvalidCleanupContinuation, "t::g".to_owned()));
}

/// An argument that reads a module binding a later argument can change is
/// pinned: the literal `Q { a: stringOf("x"), n: count }` reads `count`
/// before `next()` runs. Recording it as left in place instead leaves the
/// read inline, where C may evaluate it after the later argument.
#[test]
fn a_pinned_operand_recorded_as_unpinned_is_reported() {
    let found = changed("g", |plan, global| {
        let records = init(plan, global).records_mut();
        let pin = records.pins.iter().position(|pin| pin.slot.is_some()).expect("the pinned literal");
        let occurrence = records.pins.remove(pin).occurrence;
        records.unpinned.push(occurrence);
    });
    assert_eq!(found, (Invariant::InvalidCleanupContinuation, "t::g".to_owned()));
}

/// The same literal with its pin removed and nothing in its place.
#[test]
fn a_removed_pin_of_an_argument_read_is_reported() {
    let found = changed("g", |plan, global| {
        let records = init(plan, global).records_mut();
        assert_eq!(records.pins.len(), 1, "the literal is pinned");
        records.pins.clear();
    });
    assert_eq!(found, (Invariant::InvalidCleanupContinuation, "t::g".to_owned()));
}

/// An owned element read at a run-time index stays in place, and the index
/// `idx` is pinned before `next()` changes it. Without that pin the element
/// read uses the changed index.
#[test]
fn a_removed_pin_of_an_element_index_is_reported() {
    let found = changed("h", |plan, global| {
        let records = init(plan, global).records_mut();
        assert!(records.pins.iter().any(|pin| pin.slot.is_none()), "the index is pinned");
        records.pins.retain(|pin| pin.slot.is_some());
    });
    assert_eq!(found, (Invariant::InvalidCleanupContinuation, "t::h".to_owned()));
}
