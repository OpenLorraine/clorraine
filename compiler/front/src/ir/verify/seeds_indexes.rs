//! Seeded defects of the plan's part and field indexes: the emitter writes a
//! nested part's work from the range the part index names, so a range that
//! no longer names its part's operations must be reported.

use super::seeds::{clean, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::{PlaceBase, Statement};

const FIELDS: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct P { a: String; b: String; xs: String[2]; n: i32; }
func f(c: bool): i32 {
    let s: String = stringOf("s");
    let t: String = stringOf("t");
    let v: P = P { a: stringOf("i"), b: stringOf("j"), xs: [stringOf("k"), stringOf("l")], n: 0 };
    v = P { a: s, b: c ? stringOf("p") : stringOf("q"), xs: [t, stringOf("m")], n: 1 };
    print(v.a);
    print(v.xs[0]);
    return v.n;
}
func main(): i32 { return f(true); }
"#;

/// Every part of the literal stores that plans work, emptied one at a time,
/// is reported: the emitter would otherwise write none of its work.
#[test]
fn an_emptied_part_range_is_reported() {
    clean(FIELDS);
    let parts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let found = parts.clone();
    seeded(FIELDS, |_| {}, move |fixture, plan| {
        let body = &plan.bodies()[fixture.index("t::f")];
        let sites = body.part_sites();
        let busy = sites.into_iter().filter(|site| body.part(site).is_some_and(|ops| !ops.is_empty()));
        found.lock().expect("the part list").extend(busy);
    })
    .expect("the unchanged program verifies clean");
    let parts = parts.lock().expect("the part list").clone();
    assert!(parts.len() >= 4, "the literal fields and elements plan work: {parts:?}");
    for part in parts {
        let emptied = part.clone();
        let result = seeded(FIELDS, |_| {}, move |fixture, plan| {
            plan.bodies_mut()[fixture.index("t::f")].empty_part(&emptied);
        });
        let Err(violation) = result else {
            panic!("emptying the part at {part:?} must fail verification");
        };
        assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::InvalidCleanupContinuation, "t::f"), "{part:?}");
    }
}

const ELEMENTS: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
func f(): i32 {
    let y: String = stringOf("y");
    let z: String = stringOf("z");
    let xs: String[2] = [stringOf("a"), stringOf("b")];
    xs = [y, z];
    print(xs[1]);
    return 0;
}
func main(): i32 { return f(); }
"#;

/// The last element of an array literal stored element by element has no
/// sibling after it and no enclosing part: with its range emptied, the
/// emitter would store the element without emptying its source. The extent
/// its group covered when it was planned still bounds it.
#[test]
fn an_emptied_last_element_of_an_array_store_is_reported() {
    clean(ELEMENTS);
    let result = seeded(ELEMENTS, |_| {}, |fixture, plan| {
        let found = sites(fixture.graph("t::f"), |statement| {
            matches!(statement, Statement::Assign { target, .. } if target.projections.is_empty() && target.base == PlaceBase::Local("xs".to_owned()))
        });
        let mut last = found.last().expect("the assignment to xs").clone();
        last.path.extend([0, 1]);
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        assert!(body.part(&last).is_some_and(|ops| !ops.is_empty()), "the last element moves its source");
        body.empty_part(&last);
    });
    let Err(violation) = result else {
        panic!("emptying the last element's part must fail verification");
    };
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::InvalidCleanupContinuation, "t::f"));
}
