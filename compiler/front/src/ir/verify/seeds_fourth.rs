//! Seeded defects of the fourth review: a path past the partition bound
//! that must still be walked, the fills of a filled `?:` inside an arm
//! the emitter only guards, and the work inside a nested conditional's arm
//! that runs with that arm.

use super::seeds::{caught, clean, ops, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, RecipeId, Target};
use crate::ir::concrete::for_each_operand;
use crate::ir::{Place, PlaceBase, Statement, ValueKind};
use crate::types::Ty;

/// An `if`/`else if` chain over `arms` boolean parameters, each arm filling
/// its own string, with an owner before the chain and a read after it.
fn chain(arms: usize) -> String {
    let params: Vec<String> = (0..arms).map(|index| format!("f{index}: bool")).collect();
    let mut body = String::new();
    for index in 0..arms {
        let head = if index == 0 { "if" } else { " else if" };
        body.push_str(&format!("{head} (f{index}) {{\n        let t{index}: String = stringOf(\"t\");\n        print(t{index});\n    }}"));
    }
    body.push_str(" else {\n        print(\"none\");\n    }\n");
    let args: Vec<&str> = (0..arms).map(|index| if index == arms - 1 { "true" } else { "false" }).collect();
    format!(
        "module t;\nimport {{ String, stringOf }} from std.text;\nimport {{ print }} from std.io;\nfunc f({}): i32 {{\n    let s: String = stringOf(\"s\");\n    {body}    print(s);\n    return 0;\n}}\nfunc main(): i32 {{ return f({}); }}\n",
        params.join(", "),
        args.join(", ")
    )
}

/// Releases `s` where `t{arm}` is filled: the read of `s` after the chain
/// reads released storage on that arm's path.
fn release_in_arm(text: &str, arm: usize) -> Invariant {
    let name = format!("t{arm}");
    let result = seeded(text, |_| {}, move |fixture, plan| {
        let at = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
        let fill = sites(fixture.graph("t::f"), |statement| {
            matches!(statement, Statement::Assign { target, .. } if target.projections.is_empty() && target.base == PlaceBase::Local(name.clone()))
        });
        let s = Place { base: PlaceBase::Local("s".to_owned()), projections: Vec::new(), ty: Ty::handle("String") };
        ops(fixture, plan, "t::f", &fill[0]).push(Operation::Release { target: Target::Place(s), recipe: RecipeId::new(at as u32) });
    });
    caught(result, "t::f")
}

/// Every arm of a twenty-arm chain is walked: an arm past the partition
/// bound that releases `s` is reported like the first.
#[test]
fn every_arm_of_a_twenty_arm_chain_is_walked() {
    let text = chain(20);
    clean(&text);
    for arm in [0, 15, 16, 17, 18, 19] {
        assert_eq!(release_in_arm(&text, arm), Invariant::ReadAfterMove, "arm {arm}");
    }
}

/// The same for twenty-four arms.
#[test]
fn every_arm_of_a_twenty_four_arm_chain_is_walked() {
    let text = chain(24);
    clean(&text);
    for arm in [0, 15, 16, 19, 20, 23] {
        assert_eq!(release_in_arm(&text, arm), Invariant::ReadAfterMove, "arm {arm}");
    }
}

const FILLED_SELECTION: &str = r#"module t;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func eat(take s: String): String { return s; }
func g(ok: bool, c: bool): i32 {
    let t: String = stringOf("t");
    ok ? Pair { a: eat(c ? stringOf("p") : stringOf("q")), b: t } : Pair { a: stringOf("x"), b: t };
    return 0;
}
func main(): i32 { return g(true, true) + g(true, false) + g(false, true); }
"#;

/// In an arm the emitter only guards, a `?:` that a fill forms is written
/// through the fill's branch store: its arms' fills are written, and
/// planning either as no work loses its value.
#[test]
fn the_arms_of_a_filled_selection_planned_as_no_work_are_reported() {
    clean(FILLED_SELECTION);
    for arm in [1u32, 2] {
        let result = seeded(FILLED_SELECTION, |_| {}, move |fixture, plan| {
            let graph = fixture.graph("t::g");
            let discard = sites(graph, |statement| matches!(statement, Statement::Discard { .. }));
            let mut targets = Vec::new();
            for_each_operand(graph, |site, value| {
                if site.block == discard[0].block
                    && site.position == discard[0].position
                    && site.path.len() > 4
                    && site.path[..2] == [0, 1]
                    && site.path.last() == Some(&arm)
                    && matches!(value.kind, ValueKind::Materialize { .. })
                {
                    targets.push(site.clone());
                }
            });
            let mut changed = 0;
            for site in &targets {
                let planned = ops(fixture, plan, "t::g", site);
                if *planned != [Operation::NoWork] {
                    *planned = vec![Operation::NoWork];
                    changed += 1;
                }
            }
            assert_eq!(changed, 1, "one written fill in the selection's arm {arm}: {targets:?}");
        });
        caught(result, "t::g");
    }
}

const NESTED_ARM: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct Q1 { p: P; }
struct G<T> { v: T; }
struct H<T> { g: G<T>; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkT<T>(take a: T): T { return a; }
func bound(ok: bool, c: bool): i32 {
    let y: String = note("y");
    let t: Q1 = ok ? Q1 { p: c ? P { a: mk(y) } : P { a: note("r") } } : Q1 { p: P { a: note("e") } };
    return i32(len(t.p.a));
}
func assigned(ok: bool, c: bool): i32 {
    let y: String = note("y");
    let t: Q1 = Q1 { p: P { a: note("i") } };
    t = ok ? Q1 { p: c ? P { a: mk(y) } : P { a: note("r") } } : Q1 { p: P { a: note("e") } };
    return i32(len(t.p.a));
}
func returned(ok: bool, c: bool, take y: String): Q1 {
    return ok ? Q1 { p: c ? P { a: mk(y) } : P { a: note("r") } } : Q1 { p: P { a: note("e") } };
}
func gen<T>(ok: bool, c: bool, take y: T, take r: T, take e: T): H<T> {
    let t: H<T> = ok ? H<T> { g: c ? G<T> { v: mkT<T>(y) } : G<T> { v: r } } : H<T> { g: G<T> { v: e } };
    return t;
}
func main(): i32 {
    let q: Q1 = returned(true, false, note("y"));
    let a: H<String> = gen<String>(true, true, note("y"), note("r"), note("e"));
    let b: H<i32> = gen<i32>(true, false, 1, 2, 3);
    let d: H<P> = gen<P>(false, true, P { a: note("y") }, P { a: note("r") }, P { a: note("e") });
    return bound(true, true) + assigned(true, false) + i32(len(q.p.a)) + i32(len(a.g.v)) + b.g.v + i32(len(d.g.v.a)) - 7;
}
"#;

/// A call moving a source inside a nested conditional's arm, under a
/// literal arm of the outer conditional, empties the source on the nested
/// arm's path: bound, assigned, returned and in generic instances at a
/// string, an integer and a struct, the plan verifies clean.
#[test]
fn a_move_inside_a_nested_conditional_arm_verifies_clean() {
    clean(NESTED_ARM);
}

/// The emptying of the moved source taken out of the nested arm is
/// reported: walking that work with the nested arm still checks it.
#[test]
fn a_move_inside_a_nested_conditional_arm_without_its_emptying_is_reported() {
    for label in ["t::bound", "t::assigned"] {
        let result = seeded(NESTED_ARM, |_| {}, move |fixture, plan| {
            let body = &mut plan.bodies_mut()[fixture.index(label)];
            let mut removed = 0;
            for planned in body.sites_mut().values_mut() {
                let before = planned.len();
                planned.retain(|operation| {
                    !matches!(operation, Operation::Clear { target: Target::Place(Place { base: PlaceBase::Local(name), projections, .. }) }
                        if name == "y" && projections.is_empty())
                });
                removed += before - planned.len();
            }
            assert_eq!(removed, 1, "one emptying of `y` in {label}");
        });
        assert_eq!(caught(result, label), Invariant::MissingSourceEmptying, "{label}");
    }
}
