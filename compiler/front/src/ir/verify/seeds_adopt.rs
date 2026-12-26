//! Seeded defects of adopted temporaries: a literal that is the chosen arm of
//! a field fills a temporary, its fields' sources move into it, and the value
//! is its consumer's until the consumer stores it.

use super::seeds::{caught, clean, ops, sites, statement_at};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{Place, PlaceBase, Statement, ValueKind};
use crate::types::Ty;

const ADOPTED: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct V { w: W; m: String; }
struct U { v: V; z: String; }
struct G<T> { v: T; }
struct GK<T> { g: G<T>; n: i32; }
struct GW<T> { k: GK<T>; s: String; }
struct GV<T> { w: GW<T>; m: String; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func three(c: bool): i32 {
    let y: String = note("y");
    let t: V = V { w: W { k: K { p: c ? P { a: note("c") } : mkP("q"), n: 1 }, s: c ? mkP("b").a : note("o") }, m: note("o") };
    return i32(len(t.w.s)) + i32(len(y));
}
func four(c: bool): i32 {
    let t: U = U { v: V { w: W { k: K { p: c ? P { a: note("c") } : P { a: note("q") }, n: 1 }, s: c ? note("b") : note("o") }, m: c ? note("m") : note("n") }, z: note("z") };
    return i32(len(t.v.m));
}
func h<T>(c: bool, take a: T, take b: T): GV<T> {
    return GV<T> { w: GW<T> { k: GK<T> { g: c ? G<T> { v: a } : G<T> { v: b }, n: 1 }, s: c ? note("b") : note("o") }, m: note("o") };
}
func main(): i32 {
    let x: GV<String> = h<String>(true, note("a"), note("b"));
    let z: GV<P> = h<P>(false, mkP("a"), mkP("b"));
    return three(true) + four(false) + h<i32>(true, 1, 2).w.k.g.v - 5 + i32(len(x.m)) + i32(len(z.m)) - 2;
}
"#;

/// The site in `three` of the adopted struct literal that moves a
/// temporary into one of its fields.
fn adopted_literal(fixture: &super::tests::Fixture, plan: &mut crate::ir::actions::ActionPlan) -> OperandSite {
    sites(fixture.graph("t::three"), |statement| {
        matches!(statement, Statement::Assign { target, value }
            if matches!(target.base, PlaceBase::Temp(_)) && matches!(value.kind, ValueKind::StructLit { .. }))
    })
    .into_iter()
    .find(|site| ops(fixture, plan, "t::three", site).iter().any(|op| matches!(op, Operation::Clear { target: Target::Temp(_) })))
    .expect("an adopted literal that moves a temporary")
}

/// A literal stored field by field into a temporary the enclosing literal
/// adopts moves each field's source in, conditional fields at two levels
/// and below included: the emptying of a moved temporary is a hand-over,
/// three and four levels deep and in a generic body.
#[test]
fn an_adopted_literal_moving_its_fields_verifies_clean() {
    clean(ADOPTED);
}

/// At the same site, emptying a live owner the adopted literal does not
/// move loses its value.
#[test]
fn an_adopted_literal_emptying_an_unmoved_owner_is_reported() {
    let result = seeded(ADOPTED, |_| {}, |fixture, plan| {
        let site = adopted_literal(fixture, plan);
        let y = Place { base: PlaceBase::Local("y".to_owned()), projections: Vec::new(), ty: Ty::handle("String") };
        ops(fixture, plan, "t::three", &site).push(Operation::Clear { target: Target::Place(y) });
    });
    assert_eq!(caught(result, "t::three"), Invariant::MissingDrop);
}

/// At the same site, releasing the temporary that moved into the adopted
/// literal instead of emptying it frees the value the literal now holds, and
/// the literal's owner frees it again.
#[test]
fn an_adopted_literal_whose_moved_field_source_is_released_is_reported() {
    let result = seeded(ADOPTED, |_| {}, |fixture, plan| {
        let recipe = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
        let site = adopted_literal(fixture, plan);
        let planned = ops(fixture, plan, "t::three", &site);
        let at = planned.iter().position(|op| matches!(op, Operation::Clear { target: Target::Temp(_) })).expect("the emptying");
        let Operation::Clear { target } = planned[at].clone() else { unreachable!() };
        planned[at] = Operation::Release { target, recipe: clc_ir::build::recipe_id(recipe as u32) };
    });
    assert_eq!(caught(result, "t::three"), Invariant::DoubleRelease);
}

const ADOPTED_RELEASED: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; b: String; }
func f(): i32 {
    let t: P = P { a: stringOf("a"), b: stringOf("b") };
    return i32(len(t.a));
}
func main(): i32 { return f() - 1; }
"#;

/// A temporary an adopting fill made is its consumer's: releasing it before
/// the consumer stores it leaves the consumer storing freed storage, which
/// it then releases again.
#[test]
fn an_adopted_temporary_released_before_its_consumer_stores_it_is_reported() {
    clean(ADOPTED_RELEASED);
    let result = seeded(ADOPTED_RELEASED, |_| {}, |fixture, plan| {
        let recipe = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
        let graph = fixture.graph("t::f");
        let site = sites(graph, |statement| matches!(statement, Statement::Adopt { .. })).into_iter().next().expect("the first field's fill");
        let Statement::Adopt { target, .. } = statement_at(graph, &site) else { unreachable!() };
        let release = Operation::Release { target: Target::Place(target.clone()), recipe: clc_ir::build::recipe_id(recipe as u32) };
        ops(fixture, plan, "t::f", &site).push(release);
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}
