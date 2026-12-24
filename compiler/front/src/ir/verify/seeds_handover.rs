//! Seeded defects in the storage a literal arm is built in once it has
//! moved into its destination, and in the fields only a store fills: the
//! emitter copies the arm local into the destination without emptying it,
//! so the local is dead after the hand-over.

use super::seeds::{caught, clean, sites};
use super::tests::{seeded, Fixture};
use super::Invariant;
use crate::ir::actions::{ActionPlan, ArmPlan, Operation, RecipeId, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{PlaceBase, Statement};
use crate::types::Ty;

const FIELDS: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct FA { s: String; xs: String[2]; }
func note(t: str): String { return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func f(ok: bool): i32 {
    let q: FA = FA { s: note("i"), xs: arr("i") };
    q = ok ? FA { s: note("s1"), xs: arr("a") } : FA { s: q.s, xs: arr("b") };
    print(q.s);
    return 0;
}
func main(): i32 { return f(true); }
"#;

const BY_VALUE: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct Pair { a: String; b: String; }
func f(ok: bool): i32 {
    let p: Pair = Pair { a: stringOf("a"), b: stringOf("b") };
    p = ok ? Pair { a: p.b, b: stringOf("y") } : Pair { a: stringOf("s"), b: stringOf("t") };
    print(p.a);
    return 0;
}
func main(): i32 { return f(true); }
"#;

/// The site of the conditional the assignment to `name` in `t::f` stores.
fn assignment(fixture: &Fixture, name: &str) -> OperandSite {
    let found = sites(fixture.graph("t::f"), |statement| {
        matches!(statement, Statement::Assign { target, .. } if target.projections.is_empty() && target.base == PlaceBase::Local(name.to_owned()))
    });
    let mut site = found.last().expect("the assignment").clone();
    site.path.push(0);
    site
}

/// `site` extended by `steps`.
fn at(site: &OperandSite, steps: &[u32]) -> OperandSite {
    let mut found = site.clone();
    found.path.extend_from_slice(steps);
    found
}

/// The `String` recipe of the plan.
fn string_recipe(plan: &ActionPlan) -> RecipeId {
    clc_ir::build::recipe_id(plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe") as u32)
}

/// Edits the then-arm of the assignment to `name`.
fn edit_then_arm(fixture: &Fixture, plan: &mut ActionPlan, name: &str, edit: impl FnOnce(&OperandSite, &mut ArmPlan)) {
    let conditional = assignment(fixture, name);
    let body = &mut plan.bodies_mut()[fixture.index("t::f")];
    let arms = &mut body.conditionals_mut().get_mut(&conditional).expect("the arms").arms;
    let arm = arms.iter_mut().find(|arm| arm.arm.path == at(&conditional, &[1]).path).expect("the literal arm");
    edit(&conditional, arm);
}

/// The index of the arm's store into its destination.
fn destination_store(arm: &ArmPlan) -> usize {
    arm.operations
        .iter()
        .position(|op| matches!(op, Operation::Store { target: Target::Place(_), .. }))
        .expect("the destination store")
}

/// A built field released after the arm moved into the destination
/// releases the destination's field: the arm local is dead, not empty.
#[test]
fn a_built_field_released_after_the_hand_over_is_reported() {
    clean(FIELDS);
    let result = seeded(FIELDS, |_| {}, |fixture, plan| {
        let recipe = string_recipe(plan);
        edit_then_arm(fixture, plan, "q", |conditional, arm| {
            let store = destination_store(arm);
            let field = Target::Pointee(at(conditional, &[1, 0]));
            arm.operations.insert(store + 1, Operation::Release { target: field, recipe });
        });
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}

/// A fixed-array field only a store fills, whose store is removed: the
/// release of the field's empty storage ahead of the store now releases
/// storage the plan never fills.
#[test]
fn a_built_field_without_its_store_is_reported() {
    clean(FIELDS);
    let result = seeded(FIELDS, |_| {}, |fixture, plan| {
        edit_then_arm(fixture, plan, "q", |conditional, arm| {
            let field = Target::Pointee(at(conditional, &[1, 1]));
            let before = arm.operations.len();
            arm.operations.retain(|op| !matches!(op, Operation::Store { target, .. } if *target == field));
            assert_eq!(arm.operations.len(), before - 1, "the arm stores its fixed-array field: {:?}", arm.operations);
        });
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}

/// The same field with its store and its release removed: the literal's
/// fixed-array field is never filled, so its value is lost.
#[test]
fn a_built_field_with_no_work_at_all_is_reported() {
    clean(FIELDS);
    let result = seeded(FIELDS, |_| {}, |fixture, plan| {
        edit_then_arm(fixture, plan, "q", |conditional, arm| {
            let field = Target::Pointee(at(conditional, &[1, 1]));
            let before = arm.operations.len();
            arm.operations.retain(|op| {
                !matches!(op, Operation::Store { target, .. } | Operation::Release { target, .. } if *target == field)
            });
            assert_eq!(arm.operations.len(), before - 2, "the arm releases and stores its field: {:?}", arm.operations);
        });
    });
    assert_eq!(caught(result, "t::f"), Invariant::MissingDrop);
}

/// A literal arm whose fields need no store fills none of its storage: a
/// release of a field of that storage before the arm moves in releases the
/// value the field moved from.
#[test]
fn a_release_of_an_unfilled_field_before_the_store_is_reported() {
    clean(BY_VALUE);
    let result = seeded(BY_VALUE, |_| {}, |fixture, plan| {
        let recipe = string_recipe(plan);
        edit_then_arm(fixture, plan, "p", |conditional, arm| {
            let store = destination_store(arm);
            let field = Target::Pointee(at(conditional, &[1, 0]));
            arm.operations.insert(store, Operation::Release { target: field, recipe });
        });
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}

/// The same release after the arm moved in releases the destination's
/// field.
#[test]
fn a_release_of_an_unfilled_field_after_the_store_is_reported() {
    clean(BY_VALUE);
    let result = seeded(BY_VALUE, |_| {}, |fixture, plan| {
        let recipe = string_recipe(plan);
        edit_then_arm(fixture, plan, "p", |conditional, arm| {
            let store = destination_store(arm);
            let field = Target::Pointee(at(conditional, &[1, 1]));
            arm.operations.insert(store + 1, Operation::Release { target: field, recipe });
        });
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}
