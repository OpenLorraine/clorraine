//! Seeded defects in taking a save anew: a right side whose evaluation may
//! change the saved destination (it moves part of it out through a
//! materialized conditional or into a call argument's literal, or lends it
//! writably to a `borrow` callee) leaves the save holding a value the
//! destination no longer has, so the save must be taken anew right before
//! the store (#324, #325). The verifier derives those changes on its own, so
//! each seed holds whatever the planner's trigger decides.

use super::seeds::{caught, clean, sites};
use super::tests::{seeded, seeded_files, Fixture};
use super::Invariant;
use crate::ir::actions::{ActionPlan, ArmPlan, Operation};
use crate::ir::concrete::OperandSite;
use crate::ir::Statement;

/// The declarations every fixture shares.
const PRELUDE: &str = r#"module t;
import { String, stringOf, clone } from std.text;
import { print } from std.io;
struct Pair { a: String; b: String; }
func mkP(): Pair { return Pair { a: stringOf("m1"), b: stringOf("m2") }; }
func bump(borrow p: Pair): String { p.b = stringOf("new"); return stringOf("r"); }
func rebuild(borrow p: Pair): Pair { p.b = stringOf("new"); return Pair { a: stringOf("ra"), b: clone(p.b) }; }
func look(const p: Pair): String { return clone(p.a); }
let gf: func(borrow Pair): Pair = rebuild;
let gs: func(borrow Pair): String = bump;
"#;

/// A program whose `t::f` runs `statement` on a pair `p` and a pair array
/// `xs`, then reads them.
fn program(statement: &str) -> String {
    format!(
        "{PRELUDE}func f(ok: bool, c: bool, i: i32): i32 {{
    let p: Pair = Pair {{ a: stringOf(\"a\"), b: stringOf(\"b\") }};
    let xs: Pair[2] = [mkP(), mkP()];
    {statement}
    print(p.a);
    print(xs[0].a);
    return 0;
}}
func main(): i32 {{ return f(true, true, 0); }}
"
    )
}

/// The root site of the last assignment or pointer store in `t::f`.
fn store_site(fixture: &Fixture) -> OperandSite {
    let found = sites(fixture.graph("t::f"), |statement| {
        matches!(statement, Statement::Assign { .. } | Statement::StorePointer { .. })
    });
    found.last().expect("the store").clone()
}

/// Removes the save taken anew from every arm of the stored conditional,
/// requiring one to be there.
fn drop_arm_refresh(fixture: &Fixture, plan: &mut ActionPlan) {
    let site = store_site(fixture);
    let body = &mut plan.bodies_mut()[fixture.index("t::f")];
    let mut removed = 0;
    for plan in body.conditionals_mut().values_mut() {
        if plan.arms.first().is_some_and(|arm| arm.arm.block == site.block && arm.arm.position == site.position) {
            for arm in &mut plan.arms {
                removed += remove_saves(arm);
            }
        }
    }
    assert!(removed > 0, "an arm takes the save anew");
}

/// Removes the saves an arm takes anew from its destination, returning how
/// many it had.
fn remove_saves(arm: &mut ArmPlan) -> usize {
    let Some(destination) = arm.destination_store().cloned() else {
        return 0;
    };
    let before = arm.operations.len();
    arm.operations.retain(|op| !matches!(op, Operation::SaveOld { target, .. } if *target == destination));
    before - arm.operations.len()
}

/// Expects `statement` to verify clean, and to be reported as a double
/// release once its arms no longer take the save anew.
fn arm_refresh_is_required(statement: &str) {
    let text = program(statement);
    clean(&text);
    let result = seeded(&text, |_| {}, drop_arm_refresh);
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}

/// A literal arm moving a field of the destination out through a
/// conditional of the destination itself.
#[test]
fn an_arm_moving_out_through_a_materialized_conditional_must_take_the_save_anew() {
    arm_refresh_is_required(r#"p = ok ? Pair { a: (c ? p : mkP()).a, b: stringOf("y") } : Pair { a: stringOf("x"), b: stringOf("z") };"#);
}

/// A literal arm lending the destination to a `borrow` callee.
#[test]
fn a_literal_arm_lending_the_destination_writably_must_take_the_save_anew() {
    arm_refresh_is_required(r#"p = ok ? Pair { a: bump(p), b: stringOf("n") } : Pair { a: stringOf("s"), b: stringOf("t") };"#);
}

/// A call arm lending the destination to a `borrow` callee.
#[test]
fn a_call_arm_lending_the_destination_writably_must_take_the_save_anew() {
    arm_refresh_is_required("p = ok ? rebuild(p) : mkP();");
}

/// A call arm lending an element of the destination array.
#[test]
fn a_call_arm_lending_an_element_of_the_destination_array_must_take_the_save_anew() {
    let text = program("xs[0] = ok ? rebuild(xs[0]) : mkP();");
    clean(&text);
    let result = seeded(&text, |_| {}, |fixture, plan| {
        let found = sites(fixture.graph("t::f"), |statement| {
            matches!(
                statement,
                Statement::Assign { value: crate::ir::Value { kind: crate::ir::ValueKind::Call { callee, .. }, .. }, .. }
                    if callee == "rebuild"
            )
        });
        assert_eq!(found.len(), 1, "the call arm's store");
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let ops = body.operations_mut(&found[0]).expect("the store's work");
        let saves: Vec<usize> =
            ops.iter().enumerate().filter(|(_, op)| matches!(op, Operation::SaveOld { .. })).map(|(at, _)| at).collect();
        assert_eq!(saves.len(), 2, "the save is taken, then taken anew: {ops:?}");
        ops.remove(saves[1]);
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}

/// A literal arm passing a literal that moves a field of the destination to
/// a `const` call: the verifier derives the move itself, so the arm must
/// take the save anew whatever the planner's own trigger decides.
#[test]
fn an_arm_moving_into_a_call_argument_literal_must_take_the_save_anew() {
    arm_refresh_is_required(r#"p = ok ? Pair { a: look(Pair { a: p.b, b: stringOf("x") }), b: stringOf("y") } : mkP();"#);
}

/// A call arm through a func-typed local lending the destination: the
/// verifier reads the lend from the lowering's call record.
#[test]
fn a_call_arm_through_a_func_typed_local_must_take_the_save_anew() {
    arm_refresh_is_required("let fv: func(borrow Pair): Pair = rebuild; p = ok ? fv(p) : mkP();");
}

/// A call arm and a literal arm calling through a module-level func-typed
/// global that lends the destination: the verifier reads the lend from the
/// global's type.
#[test]
fn an_arm_calling_through_a_func_typed_global_must_take_the_save_anew() {
    arm_refresh_is_required("p = ok ? gf(p) : mkP();");
    arm_refresh_is_required(r#"p = ok ? Pair { a: gs(p), b: stringOf("y") } : mkP();"#);
}

/// An array-literal arm of a fixed-array destination lending one of its
/// elements to a `borrow` callee.
#[test]
fn a_fixed_array_literal_arm_lending_the_destination_must_take_the_save_anew() {
    arm_refresh_is_required(r#"xs = ok ? [mkP(), Pair { a: bump(xs[0]), b: stringOf("y") }] : [mkP(), mkP()];"#);
}

/// A whole right side that is a call lending the destination: the save
/// taken right before the store is removed.
#[test]
fn a_whole_call_lending_the_destination_writably_must_take_the_save_anew() {
    let text = program("p = rebuild(p);");
    clean(&text);
    let result = seeded(&text, |_| {}, |fixture, plan| {
        let site = store_site(fixture);
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let ops = body.operations_mut(&site).expect("the store's work");
        let saves: Vec<usize> =
            ops.iter().enumerate().filter(|(_, op)| matches!(op, Operation::SaveOld { .. })).map(|(at, _)| at).collect();
        assert_eq!(saves.len(), 2, "the save is taken, then taken anew: {ops:?}");
        ops.remove(saves[1]);
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}

/// The controls: a `const` lend and a copied field do not change the
/// destination, so their arms take no save anew.
#[test]
fn an_arm_that_only_reads_the_destination_takes_no_save_anew() {
    for statement in [
        "p = ok ? Pair { a: clone(p.b), b: stringOf(\"n\") } : mkP();",
        "p = ok ? mkP() : Pair { a: stringOf(\"s\"), b: clone(p.a) };",
    ] {
        let text = program(statement);
        clean(&text);
        let result = seeded(&text, |_| {}, move |fixture, plan| {
            let site = store_site(fixture);
            let body = &mut plan.bodies_mut()[fixture.index("t::f")];
            let mut removed = 0;
            for plan in body.conditionals_mut().values_mut() {
                for arm in plan.arms.iter_mut().filter(|arm| arm.arm.block == site.block && arm.arm.position == site.position) {
                    removed += remove_saves(arm);
                }
            }
            assert_eq!(removed, 0, "no arm of {statement} takes the save anew");
        });
        assert!(result.is_ok(), "{statement}: {result:?}");
    }
}

/// A module whose func-typed globals lend their argument writably.
const GLOBALS: &str = r#"module glib;
import { String, stringOf, clone } from std.text;
export struct Pair { a: String; b: String; }
export func rebuild(borrow p: Pair): Pair { p.b = stringOf("new"); return Pair { a: stringOf("ra"), b: clone(p.b) }; }
export let gf: func(borrow Pair): Pair = rebuild;
"#;

/// A call through an imported func-typed global under another name: the
/// lowering names the global by its declaring module (`glib.gf`), which the
/// verifier resolves, so a whole call and a call arm whose refresh is
/// removed are reported.
#[test]
fn a_call_through_an_aliased_imported_global_must_take_the_save_anew() {
    let main = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
import { Pair, gf as hf } from glib;
func mkP(): Pair { return Pair { a: stringOf("m1"), b: stringOf("m2") }; }
func f(ok: bool): i32 {
    let p: Pair = mkP();
    p = hf(p);
    p = ok ? hf(p) : mkP();
    print(p.a);
    return 0;
}
func main(): i32 { return f(true); }
"#;
    let files = [("t.clo", main), ("glib.clo", GLOBALS)];
    seeded_files(&files, |_| {}, |fixture, _| {
        let callees: Vec<String> = fixture
            .graph("t::f")
            .blocks
            .iter()
            .flat_map(|block| &block.statements)
            .filter_map(|instr| match &instr.statement {
                Statement::Assign { value: crate::ir::Value { kind: crate::ir::ValueKind::Call { callee, .. }, .. }, .. } => {
                    Some(callee.clone())
                }
                _ => None,
            })
            .collect();
        assert!(callees.iter().any(|callee| callee == "glib.gf"), "the lowering names the global by its module: {callees:?}");
    })
    .expect("the unchanged program verifies clean");
    let whole = seeded_files(&files, |_| {}, |fixture, plan| {
        let found = sites(fixture.graph("t::f"), |statement| matches!(statement, Statement::Assign { .. }));
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let mut removed = 0;
        for site in &found {
            if let Some(ops) = body.operations_mut(site) {
                let saves: Vec<usize> =
                    ops.iter().enumerate().filter(|(_, op)| matches!(op, Operation::SaveOld { .. })).map(|(at, _)| at).collect();
                if saves.len() == 2 {
                    ops.remove(saves[1]);
                    removed += 1;
                }
            }
        }
        assert_eq!(removed, 1, "the whole call takes the save anew");
    });
    assert_eq!(caught(whole, "t::f"), Invariant::DoubleRelease);
    let arm = seeded_files(&files, |_| {}, drop_arm_refresh);
    assert_eq!(caught(arm, "t::f"), Invariant::DoubleRelease);
}
