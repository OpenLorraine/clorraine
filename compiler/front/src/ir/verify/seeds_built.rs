//! Seeded defects in the storage a struct literal with no place is built
//! in: a literal arm of an owned conditional built in its own local and
//! moved into the destination whole, and a literal element of a fixed-array
//! result built in its element.

use super::seeds::{caught, clean, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, Target};
use crate::ir::concrete::OperandSite;
use crate::ir::{PlaceBase, Statement};
use crate::types::Ty;

const ASSIGNED: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct FA { xs: String[2]; s: String; }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func f(ok: bool, c: bool): i32 {
    let v: FA = FA { xs: arr("i"), s: stringOf("i") };
    v = ok ? FA { xs: arr("a"), s: c ? stringOf("p") : stringOf("q") } : FA { xs: arr("b"), s: stringOf("b") };
    print(v.xs[0]);
    print(v.s);
    return 0;
}
func main(): i32 { return f(true, true); }
"#;

const RETURNED: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct H { xs: String[1]; }
func mk(a: str): H[2] {
    return [H { xs: [stringOf(a)] }, H { xs: [stringOf("w")] }];
}
func main(): i32 {
    let hs: H[2] = mk("h");
    print(hs[0].xs[0]);
    return 0;
}
"#;

/// The site of the conditional the assignment to `v` stores.
fn assignment(fixture: &super::tests::Fixture) -> OperandSite {
    let found = sites(fixture.graph("t::f"), |statement| {
        matches!(statement, Statement::Assign { target, .. } if target.projections.is_empty() && target.base == PlaceBase::Local("v".to_owned()))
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

/// A built field released after its store is handed to the destination
/// released: the later read of `v.xs` reads released storage.
#[test]
fn a_built_field_released_after_its_store_is_read_released() {
    clean(ASSIGNED);
    let result = seeded(ASSIGNED, |_| {}, |fixture, plan| {
        let at_recipe = plan.recipes().iter().position(|recipe| recipe.ty.is_fixed_array()).expect("the array recipe");
        let conditional = assignment(fixture);
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let arms = &mut body.conditionals_mut().get_mut(&conditional).expect("the arms").arms;
        let arm = arms.iter_mut().find(|arm| arm.arm.path == at(&conditional, &[1]).path).expect("the literal arm");
        let field = Target::Pointee(at(&conditional, &[1, 0]));
        let stored = arm
            .operations
            .iter()
            .position(|op| matches!(op, Operation::Store { target, .. } if *target == field))
            .expect("the field store");
        arm.operations.insert(stored + 1, Operation::Release { target: field, recipe: clc_ir::build::recipe_id(at_recipe as u32) });
    });
    assert_eq!(caught(result, "t::f"), Invariant::ReadAfterMove);
}

/// A built field is tracked: a second store into its live value is a live
/// overwrite.
#[test]
fn a_second_store_into_a_live_built_field_is_reported() {
    clean(ASSIGNED);
    let result = seeded(ASSIGNED, |_| {}, |fixture, plan| {
        let conditional = assignment(fixture);
        let field = at(&conditional, &[1, 1]);
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let arms = &mut body.conditionals_mut().get_mut(&field).expect("the field's arms").arms;
        let arm = &mut arms[0];
        let store = Operation::Store { target: Target::Pointee(field.clone()), transfer: true };
        assert!(arm.operations.contains(&store), "the field arm stores into the built field: {:?}", arm.operations);
        arm.operations.push(store);
    });
    assert_eq!(caught(result, "t::f"), Invariant::LiveOverwrite);
}

/// A literal element of a fixed-array result is built in its element,
/// whose fields keep their types: the element field's release with the
/// `String` recipe is reported.
#[test]
fn a_built_element_field_released_with_the_wrong_recipe_is_reported() {
    clean(RETURNED);
    let result = seeded(RETURNED, |_| {}, |fixture, plan| {
        let string = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
        let body = &mut plan.bodies_mut()[fixture.index("t::mk")];
        let mut changed = 0;
        for site in body.sites().into_iter().cloned().collect::<Vec<_>>() {
            for op in body.operations_mut(&site).expect("the site's work") {
                if let Operation::Release { target: Target::Pointee(field), recipe } = op {
                    if field.path.len() == 3 {
                        *recipe = clc_ir::build::recipe_id(string as u32);
                        changed += 1;
                    }
                }
            }
        }
        assert_eq!(changed, 2, "each element's field release is planned at its built field");
    });
    assert_eq!(caught(result, "t::mk"), Invariant::MissingDrop);
}

/// The built storage keeps the type of the literal stored there: a release
/// of a built fixed-array field with the `String` recipe is reported.
#[test]
fn a_built_field_released_with_the_wrong_recipe_is_reported() {
    clean(ASSIGNED);
    let result = seeded(ASSIGNED, |_| {}, |fixture, plan| {
        let string = plan.recipes().iter().position(|recipe| recipe.ty == Ty::handle("String")).expect("the String recipe");
        let conditional = assignment(fixture);
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let arms = &mut body.conditionals_mut().get_mut(&conditional).expect("the arms").arms;
        let arm = arms.iter_mut().find(|arm| arm.arm.path == at(&conditional, &[1]).path).expect("the literal arm");
        let field = Target::Pointee(at(&conditional, &[1, 0]));
        for op in &mut arm.operations {
            if let Operation::Release { target, recipe } = op {
                if *target == field {
                    *recipe = clc_ir::build::recipe_id(string as u32);
                }
            }
        }
    });
    assert_eq!(caught(result, "t::f"), Invariant::MissingDrop);
}

/// A literal arm that moves part of the saved destination out (the
/// emitter's behavior in issue #324) leaves the save releasing the value the
/// new destination holds: it is reported, not accepted.
#[test]
fn a_built_arm_moving_out_of_the_saved_destination_is_reported() {
    clean(ASSIGNED);
    let result = seeded(ASSIGNED, |_| {}, |fixture, plan| {
        let conditional = assignment(fixture);
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let arms = &mut body.conditionals_mut().get_mut(&conditional).expect("the arms").arms;
        let arm = arms.iter_mut().find(|arm| arm.arm.path == at(&conditional, &[2]).path).expect("the literal arm");
        let field = crate::ir::Place {
            base: PlaceBase::Local("v".to_owned()),
            projections: vec![crate::ir::Projection::Field("s".to_owned())],
            ty: Ty::handle("String"),
        };
        arm.operations.insert(0, Operation::Clear { target: Target::Place(field) });
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}

const MOVED_OUT: &str = r#"module t;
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

/// An arm that moves part of the saved destination out takes the save anew
/// from the destination before storing, so the save releases only what the
/// arm did not move (#324): without that, the save releases the moved value
/// a second time.
#[test]
fn a_moved_out_arm_without_taking_the_save_anew_is_reported() {
    clean(MOVED_OUT);
    let result = seeded(MOVED_OUT, |_| {}, |fixture, plan| {
        let found = sites(fixture.graph("t::f"), |statement| {
            matches!(statement, Statement::Assign { target, .. } if target.projections.is_empty() && target.base == PlaceBase::Local("p".to_owned()))
        });
        let mut conditional = found.last().expect("the assignment").clone();
        conditional.path.push(0);
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let arms = &mut body.conditionals_mut().get_mut(&conditional).expect("the arms").arms;
        let arm = arms.iter_mut().find(|arm| arm.arm.path == at(&conditional, &[1]).path).expect("the literal arm");
        let before = arm.operations.len();
        arm.operations.retain(|op| !matches!(op, Operation::SaveOld { .. }));
        assert_eq!(arm.operations.len(), before - 1, "the arm takes the save anew: {:?}", arm.operations);
    });
    assert_eq!(caught(result, "t::f"), Invariant::DoubleRelease);
}
