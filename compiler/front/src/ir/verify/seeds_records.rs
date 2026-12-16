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
        assert_eq!(records.unpinned.len(), 1, "the element read stays in place");
        // The binding's value, an integer, owns nothing.
        records.unpinned[0] = Some(0);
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
