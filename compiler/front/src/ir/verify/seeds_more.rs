//! Seeded defects of the second review: an emptying justified only by a
//! read, branch facts a call invalidates, the unwritten-fill shape, the
//! positions a view binding keeps through a conditional or an array, a
//! released out-slot, and a walked block the plan calls unreached.

use super::seeds::{caught, clean, named, ops, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, RecipeId, Target};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{Place, PlaceBase, Statement, ValueKind};
use crate::types::Ty;

/// A place naming the plain local `name` of type `String`.
fn string_local(name: &str) -> Place {
    Place { base: PlaceBase::Local(name.to_owned()), projections: Vec::new(), ty: Ty::handle("String") }
}

/// The id of the `String` recipe.
fn string_recipe(plan: &crate::ir::actions::ActionPlan) -> RecipeId {
    let at = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
    clc_ir::build::recipe_id(at as u32)
}

const READ: &str = r#"module t;
import { String, stringOf } from std.text;
func f(): i32 {
    let s: String = stringOf("s");
    let n: i32 = i32(len(s));
    return n - 1;
}
func main(): i32 { return f(); }
"#;

/// Reading a place is no transfer: emptying it at the read loses its value.
#[test]
fn an_emptying_justified_only_by_a_read_is_reported() {
    clean(READ);
    let result = seeded(READ, |_| {}, |fixture, plan| {
        let site = sites(fixture.graph("t::f"), |statement| matches!(statement, Statement::Assign { target, .. } if named(target, "n")));
        ops(fixture, plan, "t::f", &site[0]).push(Operation::Clear { target: Target::Place(string_local("s")) });
    });
    assert_eq!(caught(result, "t::f"), Invariant::MissingDrop);
}

const GLOBAL_FLAG: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
let gflag: bool = true;
func toggle(): void { gflag = !gflag; }
func f(): i32 {
    let s: String = stringOf("s");
    if (gflag) {
        let t: String = stringOf("t");
        print(t);
    }
    toggle();
    let n: i32 = gflag ? 0 : i32(len(s));
    return n;
}
func main(): i32 { return f(); }
"#;

const BORROWED_FLAG: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct Flags { on: bool; }
func flip(borrow f: Flags): void { f.on = !f.on; }
func f(): i32 {
    let s: String = stringOf("s");
    let g: Flags = Flags { on: true };
    if (g.on) {
        let t: String = stringOf("t");
        print(t);
    }
    flip(g);
    let n: i32 = g.on ? 0 : i32(len(s));
    return n;
}
func main(): i32 { return f(); }
"#;

/// Releases `s` on the path where the program's flag was true, so the later
/// read of `s` is reported unless a stale fact hides it.
fn release_on_the_flag_path(text: &str) -> Invariant {
    clean(text);
    let result = seeded(text, |_| {}, |fixture, plan| {
        let recipe = string_recipe(plan);
        let fill = sites(fixture.graph("t::f"), |statement| matches!(statement, Statement::Assign { target, .. } if named(target, "t")));
        ops(fixture, plan, "t::f", &fill[0]).push(Operation::Release { target: Target::Place(string_local("s")), recipe });
    });
    caught(result, "t::f")
}

/// A global flag a call may change no longer selects a conditional's side.
#[test]
fn a_global_fact_a_call_may_change_does_not_hide_a_read() {
    assert_eq!(release_on_the_flag_path(GLOBAL_FLAG), Invariant::ReadAfterMove);
}

/// A flag passed to a `borrow` formal no longer selects a conditional's side.
#[test]
fn a_borrowed_fact_a_call_may_change_does_not_hide_a_read() {
    assert_eq!(release_on_the_flag_path(BORROWED_FLAG), Invariant::ReadAfterMove);
}

const WRITTEN_ARMS: &str = r#"module t;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
struct P { a: String; }
func mkP(): P { return P { a: stringOf("a") }; }
func d(ok: bool): i32 {
    ok ? Pair { a: mkP().a, b: stringOf("y") } : Pair { a: stringOf("x"), b: stringOf("z") };
    return 0;
}
func main(): i32 { return d(true); }
"#;

/// A discarded struct conditional lowers each arm's fresh leaves into
/// explicit statement fills: planning the then arm's written fills as no
/// work loses their values.
#[test]
fn fills_the_emitter_writes_planned_as_no_work_are_reported() {
    clean(WRITTEN_ARMS);
    let result = seeded(WRITTEN_ARMS, |_| {}, |fixture, plan| {
        let graph = fixture.graph("t::d");
        let index = fixture.index("t::d");
        let mut fills = Vec::new();
        for block in &graph.blocks {
            for (at, instr) in block.statements.iter().enumerate() {
                let owned_fill = matches!(
                    &instr.statement,
                    Statement::Assign { target, .. } | Statement::Adopt { target, .. }
                        if matches!(target.base, PlaceBase::Temp(_))
                );
                if !owned_fill {
                    continue;
                }
                let site = OperandSite {
                    block: block.id,
                    position: Position::Statement(at),
                    path: Vec::new(),
                };
                if plan.bodies()[index]
                    .operations(&site)
                    .is_some_and(|planned| planned.iter().any(|op| matches!(op, Operation::Store { .. })))
                {
                    fills.push(site);
                }
            }
        }
        assert!(fills.len() >= 2, "the then arm fills temporaries: {fills:?}");
        for site in &fills {
            *ops(fixture, plan, "t::d", site) = vec![Operation::NoWork];
        }
    });
    caught(result, "t::d");
}

const DISCARDED_LITERAL: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct V { w: W; m: String; n: i32; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func d(c: bool): i32 {
    let y: String = stringOf("y");
    V { m: stringOf("m"), w: c ? W { k: K { p: c ? mkP("c") : mkP("o"), n: cntP(mkP("n")) }, s: y } : W { k: K { p: mkP("e"), n: 2 }, s: stringOf("e") }, n: cntP(mkP("t")) };
    return 0;
}
func main(): i32 { return d(true) + d(false); }
"#;

/// A discarded literal lowers its field's conditional arms into explicit
/// statements, and every fresh call fill in every arm plans its store; the
/// unchanged plan verifies clean.
#[test]
fn a_discarded_literal_plans_a_store_for_every_conditional_arm_fill() {
    clean(DISCARDED_LITERAL);
    let result = seeded(DISCARDED_LITERAL, |_| {}, |fixture, plan| {
        let graph = fixture.graph("t::d");
        let index = fixture.index("t::d");
        let mut fills = 0;
        for block in &graph.blocks {
            for (at, instr) in block.statements.iter().enumerate() {
                let call = matches!(
                    &instr.statement,
                    Statement::Assign { value, .. } | Statement::Adopt { value, .. }
                        if matches!(value.kind, ValueKind::Call { .. })
                );
                if !call {
                    continue;
                }
                let site = OperandSite {
                    block: block.id,
                    position: Position::Statement(at),
                    path: Vec::new(),
                };
                let planned = plan.bodies()[index]
                    .operations(&site)
                    .unwrap_or_else(|| panic!("the call fill at {site:?} is planned"));
                assert!(
                    planned.iter().any(|op| matches!(op, Operation::Store { .. })),
                    "the call fill at {site:?} is written: {planned:?}"
                );
                assert_ne!(planned, [Operation::NoWork], "the call fill at {site:?} is written");
                fills += 1;
            }
        }
        assert!(fills >= 6, "the conditional arms lower written fills: {fills}");
    });
    assert!(result.is_ok(), "the unchanged plan verifies clean: {result:?}");
}

const VIEW_SELECTS: [(&str, &str); 2] = [
    ("v1", r#"module t;
import { String, stringOf } from std.text;
struct P { name: String; tag: String; }
func mk(): P { return P { name: stringOf("nm"), tag: stringOf("tg") }; }
let flag: bool = true;
let v1: str = flag ? mk().name : mk().tag;
func main(): i32 { return i32(len(v1)) - 2; }
"#),
    ("vs", r#"module t;
import { String, stringOf } from std.text;
struct P { name: String; tag: String; }
func mk(): P { return P { name: stringOf("nm"), tag: stringOf("tg") }; }
let vs: str[2] = [mk().name, mk().tag];
func main(): i32 { return i32(len(vs[0])) + i32(len(vs[1])) - 4; }
"#),
];

/// Removes every emptying of the view binding `global`.
fn without_clears(global: &'static str, text: &str) -> Invariant {
    clean(text);
    let result = seeded(text, |_| {}, move |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == global).expect("the binding");
        init.clears_mut().clear();
    });
    caught(result, &format!("t::{global}"))
}

/// A view binding keeps a position of the fresh value each conditional arm
/// selects: removing those emptyings is reported.
#[test]
fn view_positions_kept_through_arms_need_their_emptying() {
    let (global, text) = VIEW_SELECTS[0];
    assert_eq!(without_clears(global, text), Invariant::MissingSourceEmptying);
}

/// A view array binding keeps a position of each element's fresh value.
#[test]
fn view_positions_kept_through_elements_need_their_emptying() {
    let (global, text) = VIEW_SELECTS[1];
    assert_eq!(without_clears(global, text), Invariant::MissingSourceEmptying);
}

const OUT_SLOT: &str = r#"module t;
import { String, stringOf } from std.text;
func slot(borrow s: String?): i32 { s = stringOf("x"); return 0; }
func main(): i32 {
    let b: String? = null;
    return slot(b);
}
"#;

/// An out-slot hands its value to the caller: releasing it on the way out,
/// with no store after the release, is a double release.
#[test]
fn a_released_out_slot_is_reported() {
    clean(OUT_SLOT);
    let result = seeded(OUT_SLOT, |_| {}, |fixture, plan| {
        let recipe = string_recipe(plan);
        let slot = Place { base: PlaceBase::Param("s".to_owned()), projections: Vec::new(), ty: Ty { nullable: true, ..Ty::handle("String") } };
        let ret = OperandSite { block: 0, position: Position::Terminator, path: Vec::new() };
        ops(fixture, plan, "t::slot", &ret).push(Operation::Release { target: Target::Place(slot), recipe });
    });
    assert_eq!(caught(result, "t::slot"), Invariant::DoubleRelease);
}

/// A block the walk reaches must not be one the plan calls unreached: the
/// emitter would not write it.
#[test]
fn a_walked_block_the_plan_calls_unreached_is_reported() {
    let text = super::seeds::ONE;
    clean(text);
    let result = seeded(text, |_| {}, |fixture, plan| {
        let index = fixture.index("t::one");
        plan.bodies_mut()[index].unreached_mut().insert(0);
    });
    assert_eq!(caught(result, "t::one"), Invariant::InvalidCleanupContinuation);
}
