//! Seeded defects of the fourth review: a path past the partition bound
//! that must still be walked, and the fills of a filled `?:` inside an arm
//! the emitter only guards.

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
        ops(fixture, plan, "t::f", &fill[0]).push(Operation::Release { target: Target::Place(s), recipe: RecipeId(at as u32) });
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
