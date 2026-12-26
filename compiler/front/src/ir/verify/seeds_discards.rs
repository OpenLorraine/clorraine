//! Seeded defects in discarded literals: a fill the emitter writes, planned
//! as no work. A discarded literal lowers each fresh leaf into an explicit
//! statement temporary whose store must be planned; planning that store as no
//! work loses the value the statement produced.

use super::seeds::{caught, clean, ops};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{DiscardForm, Operation};
use crate::ir::concrete::{OperandSite, Position};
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

/// The owning fill site in `d` to plan as no work: the first one in a
/// conditional arm, or the last one in the entry block.
fn fill_site(fixture: &super::tests::Fixture, plan: &crate::ir::actions::ActionPlan) -> OperandSite {
    let graph = fixture.graph("t::d");
    let index = fixture.index("t::d");
    let mut entry = Vec::new();
    let mut arm = Vec::new();
    for block in &graph.blocks {
        for (at, instr) in block.statements.iter().enumerate() {
            let target = match &instr.statement {
                Statement::Assign { target, .. } | Statement::Adopt { target, .. } => target,
                _ => continue,
            };
            let owns = matches!(
                target.ty.kind,
                crate::types::TyKind::Handle(_)
                    | crate::types::TyKind::Struct(..)
                    | crate::types::TyKind::Array { .. }
            );
            if !owns {
                continue;
            }
            let site = OperandSite {
                block: block.id,
                position: Position::Statement(at),
                path: Vec::new(),
            };
            let written = plan.bodies()[index]
                .operations(&site)
                .is_some_and(|planned| planned.iter().any(|op| matches!(op, Operation::Store { .. })));
            if !written {
                continue;
            }
            if block.id == 0 {
                entry.push(site);
            } else {
                arm.push(site);
            }
        }
    }
    arm.into_iter()
        .next()
        .or_else(|| entry.pop())
        .unwrap_or_else(|| panic!("an owning fill in t::d"))
}

/// Plans the written owning fill of the discarded `statement` as no work,
/// and returns the report.
fn no_work_at(statement: &str) -> Invariant {
    let text = program(statement);
    clean(&text);
    let result = seeded(&text, |_| {}, |fixture, plan| {
        let site = fill_site(fixture, plan);
        let planned = ops(fixture, plan, "t::d", &site);
        assert!(
            planned.iter().any(|op| matches!(op, Operation::Store { .. })),
            "the fill at {site:?} is written: {planned:?}"
        );
        *planned = vec![Operation::NoWork];
    });
    caught(result, "t::d")
}

/// The issue's program: the field `n` is filled after `w` moves `y`, so the
/// call's result is filled where it stands, consuming the owned argument.
#[test]
fn the_written_fill_of_a_discarded_literals_field_planned_as_no_work_is_reported() {
    let statement = r#"V { m: stringOf("m"), w: W { k: K { p: mkP("e"), n: 2 }, s: y }, n: cntP(mkP("t")) };"#;
    assert_eq!(no_work_at(statement), Invariant::MissingDrop);
}

/// A call that consumes an owned literal argument, filled after a field that
/// moves a local.
#[test]
fn the_written_fill_of_a_call_with_an_owned_argument_planned_as_no_work_is_reported() {
    let statement = r#"K { p: P { a: y }, n: cntP(P { a: stringOf("b") }) };"#;
    assert_eq!(no_work_at(statement), Invariant::MissingDrop);
}

/// The fill sits in a field of a nested literal.
#[test]
fn the_written_fill_of_a_nested_literal_field_planned_as_no_work_is_reported() {
    let statement = r#"W { s: y, k: K { p: mkP("e"), n: cntP(mkP("q")) } };"#;
    assert_eq!(no_work_at(statement), Invariant::MissingDrop);
}

/// The fill sits in a `?:` arm inside a filled value: the written value
/// plans its arms and their fills.
#[test]
fn a_fill_under_a_written_arm_planned_as_no_work_is_reported() {
    let statement = r#"K { p: mkP("a"), n: c ? cntP(mkP("b")) : cntP(mkP("x")) + cntP(mkP("z")) };"#;
    assert_eq!(no_work_at(statement), Invariant::MissingDrop);
}

/// The fill is a field of a discarded array literal's element.
#[test]
fn the_written_fill_of_an_array_element_planned_as_no_work_is_reported() {
    let statement = r#"[K { p: mkP("a"), n: cntP(mkP("b")) }, K { p: mkP("c"), n: 1 }];"#;
    assert_eq!(no_work_at(statement), Invariant::MissingDrop);
}

/// A discarded literal with conditional arms still verifies clean: each
/// chosen arm lowers its fresh fills into explicit statements whose stores
/// are planned, including the fill of `n` beside the field's arms.
#[test]
fn a_discarded_literal_with_conditional_arms_plans_its_written_fills() {
    let statement = r#"V { m: stringOf("m"), w: c ? W { k: K { p: mkP("e"), n: cntP(mkP("q")) }, s: stringOf("s") } : W { k: K { p: mkP("f"), n: 2 }, s: y }, n: cntP(mkP("t")) };"#;
    let text = program(statement);
    let result = seeded(&text, |_| {}, |fixture, plan| {
        let graph = fixture.graph("t::d");
        let index = fixture.index("t::d");
        let mut written = 0;
        for block in &graph.blocks {
            for (at, instr) in block.statements.iter().enumerate() {
                let site = OperandSite {
                    block: block.id,
                    position: Position::Statement(at),
                    path: Vec::new(),
                };
                let Some(planned) = plan.bodies()[index].operations(&site) else {
                    continue;
                };
                let call = match &instr.statement {
                    Statement::Assign { value, .. } | Statement::Adopt { value, .. } => {
                        matches!(value.kind, ValueKind::Call { .. })
                    }
                    _ => false,
                };
                if call {
                    assert!(
                        planned.iter().any(|op| matches!(op, Operation::Store { .. })),
                        "the call fill at {site:?} is written: {planned:?}"
                    );
                    written += 1;
                }
            }
        }
        assert!(written >= 6, "the conditional arms lower their fills: {written}");
    });
    assert!(result.is_ok(), "the unchanged plan verifies clean: {result:?}");
}

/// A literal that owns nothing and has a chosen array in it is built in a
/// destination too, and planning it as a plain value is reported.
#[test]
fn a_discarded_literal_with_a_chosen_array_names_its_destination() {
    let text = r#"module t;
struct X { v: i32[2]; n: i32; }
func d(c: bool, z: i32[2]): i32 { X { v: c ? [1, 2] : z, n: z[1] }; return z[0]; }
func main(): i32 { return d(true, [0, 1]); }
"#;
    clean(text);
    let result = seeded(text, |_| {}, |fixture, plan| {
        let form = plan.bodies_mut()[fixture.index("t::d")].discards_mut().values_mut().next().expect("the discard");
        assert_eq!(*form, DiscardForm::Destination);
        *form = DiscardForm::Value;
    });
    assert_eq!(caught(result, "t::d"), Invariant::InvalidMove);
}
