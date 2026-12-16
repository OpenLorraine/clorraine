//! Seeded defects of the third review: written fills of a discarded
//! conditional's arm planned as no work, an emptying wider than the value
//! that moves, and a branch fact a call inside the same statement changes.

use super::seeds::{caught, clean, ops, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, RecipeId, Target};
use crate::ir::concrete::for_each_operand;
use crate::ir::{Place, PlaceBase, Projection, Statement, ValueKind};
use crate::types::Ty;

const DISCARDED: &str = r#"module t;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
struct B { v: String; }
func mkB(): B { return B { v: stringOf("b") }; }
func dis(ok: bool, d: bool): i32 {
    let p: B = B { v: stringOf("p") };
    ok ? Pair { a: (d ? p : mkB()).v, b: stringOf("y") } : Pair { a: stringOf("x"), b: stringOf("z") };
    return i32(len(p.v)) - 1;
}
func main(): i32 { return dis(true, false); }
"#;

/// In the arm the emitter only guards, the fills inside its nested `?:` are
/// never written, but the arm's own fills are: planning those as no work
/// loses their values.
#[test]
fn the_guarded_arms_own_fills_planned_as_no_work_are_reported() {
    clean(DISCARDED);
    let result = seeded(DISCARDED, |_| {}, |fixture, plan| {
        let graph = fixture.graph("t::dis");
        let discard = sites(graph, |statement| matches!(statement, Statement::Discard { .. }));
        let mut fills = Vec::new();
        for_each_operand(graph, |site, value| {
            if site.block == discard[0].block
                && site.position == discard[0].position
                && site.path.len() > 2
                && site.path[..2] == [0, 1]
                && matches!(value.kind, ValueKind::Materialize { .. })
            {
                fills.push(site.clone());
            }
        });
        let mut changed = 0;
        for site in &fills {
            let planned = ops(fixture, plan, "t::dis", site);
            if *planned != [Operation::NoWork] {
                *planned = vec![Operation::NoWork];
                changed += 1;
            }
        }
        assert!(changed >= 1, "the arm's own fill is planned: {fills:?}");
    });
    caught(result, "t::dis");
}

/// The place `p.a` of the struct local `p`, and `p` itself.
fn field(name: &str) -> Place {
    Place {
        base: PlaceBase::Local("p".to_owned()),
        projections: vec![Projection::Field(name.to_owned())],
        ty: Ty::handle("String"),
    }
}

/// Widens every planned emptying of `p.a` in `t::f` to the whole of `p`.
fn widen(text: &str) -> Invariant {
    clean(text);
    let result = seeded(text, |_| {}, |fixture, plan| {
        let whole = Place { base: PlaceBase::Local("p".to_owned()), projections: Vec::new(), ty: Ty::struct_("Pair") };
        let narrow = field("a");
        let widen_ops = |ops: &mut Vec<Operation>| {
            let mut count = 0;
            for op in ops.iter_mut() {
                if matches!(op, Operation::Clear { target: Target::Place(place) } if place.base == narrow.base && place.projections == narrow.projections) {
                    *op = Operation::Clear { target: Target::Place(whole.clone()) };
                    count += 1;
                }
            }
            count
        };
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let mut count = 0;
        for ops in body.sites_mut().values_mut() {
            count += widen_ops(ops);
        }
        for conditional in body.conditionals_mut().values_mut() {
            for arm in &mut conditional.arms {
                count += widen_ops(&mut arm.operations);
            }
        }
        assert!(count > 0, "the plan empties p.a");
    });
    caught(result, "t::f")
}

const PREFIX: &str = r#"module t;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
"#;

#[test]
fn an_emptying_of_the_whole_struct_for_a_field_move_is_reported() {
    let text = format!("{PREFIX}func f(): i32 {{\n    let p: Pair = Pair {{ a: stringOf(\"a\"), b: stringOf(\"b\") }};\n    let t: String = p.a;\n    return i32(len(t)) - 1;\n}}\nfunc main(): i32 {{ return f(); }}\n");
    assert_eq!(widen(&text), Invariant::MissingDrop);
}

#[test]
fn an_emptying_of_the_whole_struct_for_a_field_moved_by_an_arm_is_reported() {
    let text = format!("{PREFIX}func f(c: bool): i32 {{\n    let p: Pair = Pair {{ a: stringOf(\"a\"), b: stringOf(\"b\") }};\n    let t: String = c ? p.a : stringOf(\"y\");\n    return i32(len(t)) - 1;\n}}\nfunc main(): i32 {{ return f(true); }}\n");
    assert_eq!(widen(&text), Invariant::MissingDrop);
}

#[test]
fn an_emptying_of_the_whole_struct_for_a_returned_field_is_reported() {
    let text = format!("{PREFIX}func f(): String {{\n    let p: Pair = Pair {{ a: stringOf(\"a\"), b: stringOf(\"b\") }};\n    return p.a;\n}}\nfunc main(): i32 {{ return i32(len(f())) - 1; }}\n");
    assert_eq!(widen(&text), Invariant::MissingDrop);
}

#[test]
fn an_emptying_of_the_whole_struct_for_a_literal_field_is_reported() {
    let text = format!("{PREFIX}func f(): i32 {{\n    let p: Pair = Pair {{ a: stringOf(\"a\"), b: stringOf(\"b\") }};\n    let q: Pair = Pair {{ a: p.a, b: stringOf(\"c\") }};\n    return i32(len(q.a)) - 1;\n}}\nfunc main(): i32 {{ return f(); }}\n");
    assert_eq!(widen(&text), Invariant::MissingDrop);
}

/// A place naming the plain local `name` of type `String`.
fn string_local(name: &str) -> Place {
    Place { base: PlaceBase::Local(name.to_owned()), projections: Vec::new(), ty: Ty::handle("String") }
}

/// Releases `s` where `t` is filled, on the path where the flag was true.
fn release_where_t_is_filled(text: &str) -> Invariant {
    clean(text);
    let result = seeded(text, |_| {}, |fixture, plan| {
        let at = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
        let fill = sites(fixture.graph("t::f"), |statement| {
            matches!(statement, Statement::Assign { target, .. } if target.projections.is_empty() && target.base == PlaceBase::Local("t".to_owned()))
        });
        ops(fixture, plan, "t::f", &fill[0]).push(Operation::Release { target: Target::Place(string_local("s")), recipe: RecipeId::new(at as u32) });
    });
    caught(result, "t::f")
}

const FLAGS: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct Flags { on: bool; }
func flipB(borrow f: Flags): bool { f.on = !f.on; return true; }
"#;

/// A call earlier in the same statement flips the flag a later read is
/// guarded by.
#[test]
fn a_fact_a_call_in_the_same_statement_changes_does_not_hide_a_read() {
    let text = format!("{FLAGS}func f(): i32 {{\n    let s: String = stringOf(\"s\");\n    let fl: Flags = Flags {{ on: true }};\n    if (fl.on) {{\n        let t: String = stringOf(\"t\");\n        print(t);\n        let b: bool = flipB(fl) && (!fl.on && len(s) > 0);\n        if (b) {{ return 1; }}\n    }}\n    return 0;\n}}\nfunc main(): i32 {{ return f(); }}\n");
    assert_eq!(release_where_t_is_filled(&text), Invariant::ReadAfterMove);
}

/// The same, with the guarded read in a `?:` arm.
#[test]
fn a_fact_a_call_in_the_same_statement_changes_does_not_select_an_arm() {
    let text = format!("{FLAGS}func f(): i32 {{\n    let s: String = stringOf(\"s\");\n    let fl: Flags = Flags {{ on: true }};\n    if (fl.on) {{\n        let t: String = stringOf(\"t\");\n        print(t);\n        let b: bool = flipB(fl) && (fl.on ? true : len(s) > 0);\n        if (b) {{ return 1; }}\n    }}\n    return 0;\n}}\nfunc main(): i32 {{ return f(); }}\n");
    assert_eq!(release_where_t_is_filled(&text), Invariant::ReadAfterMove);
}

/// The same after the paths joined: each partition of the joined paths keeps
/// its own fact, which the call in the statement changes.
#[test]
fn guarded_states_a_call_in_the_same_statement_changes_do_not_hide_a_read() {
    let text = format!("{FLAGS}func f(): i32 {{\n    let s: String = stringOf(\"s\");\n    let fl: Flags = Flags {{ on: true }};\n    if (fl.on) {{\n        let t: String = stringOf(\"t\");\n        print(t);\n    }}\n    let b: bool = flipB(fl) && (fl.on ? true : len(s) > 0);\n    if (b) {{ return 1; }}\n    return 0;\n}}\nfunc main(): i32 {{ return f(); }}\n");
    assert_eq!(release_where_t_is_filled(&text), Invariant::ReadAfterMove);
}
