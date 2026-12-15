//! Seeded defects in discarded literals: a fill the emitter writes, planned
//! as no work. A discarded literal with no destination of its own runs only
//! its guards, and the guard walk writes every fill it reaches, one that
//! owns nothing included; only the fills it skips may plan no work (#330).

use super::seeds::{caught, clean, ops, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::Operation;
use crate::ir::concrete::{for_each_operand, OperandSite};
use crate::ir::{Statement, ValueKind};

const HEAD: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct V { w: W; m: String; n: i32; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func d(c: bool): i32 {
    let y: String = stringOf("y");
"#;

/// The program whose `d` discards `statement`.
fn program(statement: &str) -> String {
    format!("{HEAD}    {statement}\n    return 0;\n}}\nfunc main(): i32 {{ return d(true) + d(false); }}\n")
}

/// The site at `path` of the discard in `d`.
fn discard_site(fixture: &super::tests::Fixture, path: &[u32]) -> OperandSite {
    let discard = sites(fixture.graph("t::d"), |statement| matches!(statement, Statement::Discard { .. }));
    OperandSite { block: discard[0].block, position: discard[0].position, path: path.to_vec() }
}

/// Plans the written fill at `path` of the discarded `statement` as no
/// work, and returns the report.
fn no_work_at(statement: &str, path: &'static [u32]) -> Invariant {
    let text = program(statement);
    clean(&text);
    let result = seeded(&text, |_| {}, move |fixture, plan| {
        let site = discard_site(fixture, path);
        let mut fill = false;
        for_each_operand(fixture.graph("t::d"), |found, value| {
            fill |= *found == site && matches!(value.kind, ValueKind::Materialize { .. });
        });
        assert!(fill, "a fill at {path:?}");
        let planned = ops(fixture, plan, "t::d", &site);
        assert!(planned.iter().any(|op| matches!(op, Operation::Store { .. })), "the fill is written: {planned:?}");
        *planned = vec![Operation::NoWork];
    });
    caught(result, "t::d")
}

/// The issue's program: the field `n` is filled after `w` moves `y`, so the
/// call's result is filled where it stands, consuming the owned argument.
#[test]
fn the_written_fill_of_a_discarded_literals_field_planned_as_no_work_is_reported() {
    let statement = r#"V { m: stringOf("m"), w: W { k: K { p: mkP("e"), n: 2 }, s: y }, n: cntP(mkP("t")) };"#;
    assert_eq!(no_work_at(statement, &[0, 2]), Invariant::MissingDrop);
}

/// A call that consumes an owned literal argument, filled after a field that
/// moves a local.
#[test]
fn the_written_fill_of_a_call_with_an_owned_argument_planned_as_no_work_is_reported() {
    let statement = r#"K { p: P { a: y }, n: cntP(P { a: stringOf("b") }) };"#;
    assert_eq!(no_work_at(statement, &[0, 1]), Invariant::MissingDrop);
}

/// The fill sits in a field of a nested literal.
#[test]
fn the_written_fill_of_a_nested_literal_field_planned_as_no_work_is_reported() {
    let statement = r#"W { s: y, k: K { p: mkP("e"), n: cntP(mkP("q")) } };"#;
    assert_eq!(no_work_at(statement, &[0, 1, 1]), Invariant::MissingDrop);
}

/// The fill sits in a `?:` arm inside a filled value: the guard walk writes
/// the whole filled value, its arms included.
#[test]
fn a_fill_under_a_written_arm_planned_as_no_work_is_reported() {
    let statement = r#"K { p: mkP("a"), n: c ? cntP(mkP("b")) : cntP(mkP("x")) + cntP(mkP("z")) };"#;
    assert_eq!(no_work_at(statement, &[0, 1, 0, 2, 0]), Invariant::MissingDrop);
}

/// The fill is a field of a discarded array literal's element.
#[test]
fn the_written_fill_of_an_array_element_planned_as_no_work_is_reported() {
    let statement = r#"[K { p: mkP("a"), n: cntP(mkP("b")) }, K { p: mkP("c"), n: 1 }];"#;
    assert_eq!(no_work_at(statement, &[0, 0, 1]), Invariant::MissingDrop);
}

/// The #312 shape still verifies clean: the fills inside the field's
/// conditional arm are skipped by the guard walk, planned as no work, and
/// the fill of `n` beside them is written with its store.
#[test]
fn the_fills_the_guard_walk_skips_still_verify_clean_with_no_work() {
    let statement = r#"V { m: stringOf("m"), w: c ? W { k: K { p: mkP("e"), n: cntP(mkP("q")) }, s: stringOf("s") } : W { k: K { p: mkP("f"), n: 2 }, s: y }, n: cntP(mkP("t")) };"#;
    let text = program(statement);
    let result = seeded(&text, |_| {}, |fixture, plan| {
        let skipped = discard_site(fixture, &[0, 1, 1, 0, 1, 0]);
        assert_eq!(*ops(fixture, plan, "t::d", &skipped), [Operation::NoWork], "the guard walk skips the arm's fill");
        let written = discard_site(fixture, &[0, 2]);
        let planned = ops(fixture, plan, "t::d", &written);
        assert!(planned.iter().any(|op| matches!(op, Operation::Store { .. })), "the field's fill is written: {planned:?}");
    });
    assert_eq!(result, Ok(()));
}
