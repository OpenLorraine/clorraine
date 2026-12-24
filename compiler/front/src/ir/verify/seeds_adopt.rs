//! Seeded defects of adopted temporaries: a literal a temporary adopts
//! moves its fields' sources into it, and the adopted value is its
//! consumer's until the consumer stores it.

use super::seeds::{caught, clean, ops, sites};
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
    let t: V = V { w: W { k: K { p: c ? mkP("c") : mkP("q"), n: 1 }, s: c ? mkP("b").a : note("o") }, m: note("o") };
    return i32(len(t.w.s)) + i32(len(y));
}
func four(c: bool): i32 {
    let t: U = U { v: V { w: W { k: K { p: c ? mkP("c") : mkP("q"), n: 1 }, s: c ? note("b") : note("o") }, m: c ? note("m") : note("n") }, z: note("z") };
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
        matches!(statement, Statement::Adopt { value, .. } if matches!(value.kind, ValueKind::StructLit { .. }))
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
/// literal instead of emptying it frees the value the literal now holds:
/// the moved source is released before it is emptied.
#[test]
fn an_adopted_literal_whose_moved_field_source_is_released_is_reported() {
    let result = seeded(ADOPTED, |_| {}, |fixture, plan| {
        let recipe = plan.recipes().iter().position(|recipe| recipe.ty == Ty::struct_("K")).expect("the K recipe");
        let site = adopted_literal(fixture, plan);
        let planned = ops(fixture, plan, "t::three", &site);
        let at = planned.iter().position(|op| matches!(op, Operation::Clear { target: Target::Temp(_) })).expect("the emptying");
        let Operation::Clear { target } = planned[at].clone() else { unreachable!() };
        planned[at] = Operation::Release { target, recipe: clc_ir::build::recipe_id(recipe as u32) };
    });
    assert_eq!(caught(result, "t::three"), Invariant::MissingSourceEmptying);
}

const ADOPTED_RELEASED: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func f(c: bool): i32 {
    let y2: String = stringOf("y");
    let t: W = W { k: K { p: c ? mkP("c") : mkP("q"), n: 1 }, s: y2 };
    return i32(len(t.s));
}
func main(): i32 { return f(true) + f(false) - 2; }
"#;

/// A temporary an adopting fill made is its consumer's: releasing it before
/// the consumer stores it leaves the consumer storing freed storage, which
/// it then releases again.
#[test]
fn an_adopted_temporary_released_before_its_consumer_stores_it_is_reported() {
    clean(ADOPTED_RELEASED);
    let result = seeded(ADOPTED_RELEASED, |_| {}, |fixture, plan| {
        let recipe = plan.recipes().iter().position(|recipe| recipe.ty == Ty::struct_("K")).expect("the K recipe");
        let site = sites(fixture.graph("t::f"), |statement| {
            matches!(statement, Statement::Adopt { value, .. } if matches!(&value.kind, ValueKind::StructLit { name, .. } if name == "K"))
        })
        .into_iter()
        .next()
        .expect("K's adopting fill");
        let temp = plan.bodies_mut()[fixture.index("t::f")]
            .operations_mut(&site)
            .expect("the fill's operations")
            .iter()
            .find_map(|op| match op {
                Operation::Store { target: Target::Place(place), .. } => Some(Target::Place(place.clone())),
                Operation::Store { target: Target::Temp(temp), .. } => Some(Target::Temp(*temp)),
                _ => None,
            })
            .expect("the adopted temporary");
        ops(fixture, plan, "t::f", &site).push(Operation::Release { target: temp, recipe: clc_ir::build::recipe_id(recipe as u32) });
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}
