//! Seeded defects of struct literals staged before their store: the
//! literal is built in a staging slot, and its fields' work moves their
//! sources there. A plan that stages the literal without that work leaves
//! each moved value in its source too.

use super::seeds::{clean, sites};
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, Target};
use crate::ir::{Place, PlaceBase, Statement, Value, ValueKind};

const STAGED_ELEMENT: &str = r#"module t;
import { String, stringOf } from std.text;
struct W { v: String[2]; s: String; }
func f(i: i32): i32 {
    let ws: W[1] = [W { v: [stringOf("a"), stringOf("b")], s: stringOf("r") }];
    let k: i32 = 0;
    while (k < 2) {
        let w: W = W { v: [stringOf("c"), stringOf("d")], s: stringOf("t") };
        ws[i] = W { v: w.v, s: stringOf("h") };
        k = k + 1;
    }
    return i32(len(ws[0].v[1]));
}
func main(): i32 { return f(0) - 1; }
"#;

/// A literal staged for a store at a run-time element builds its fields in
/// the staging slot, and its fixed-array field moves the temporary holding
/// the source out. Planned without that field work (the staged value moved
/// in whole, nothing emptied), the temporary keeps the moved elements.
#[test]
fn a_staged_element_literal_without_its_field_work_is_reported() {
    clean(STAGED_ELEMENT);
    let result = seeded(STAGED_ELEMENT, |_| {}, |fixture, plan| {
        let found = sites(fixture.graph("t::f"), |statement| matches!(statement, Statement::StorePointer { .. }));
        let site = found.last().expect("the element store").clone();
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let ops = body.operations_mut(&site).expect("the store's operations");
        let staged = ops.iter().position(|op| matches!(op, Operation::Stage { .. })).expect("the literal is staged");
        let released = ops.iter().position(|op| matches!(op, Operation::Release { target: Target::Pointee(_), .. })).expect("the element's release");
        assert!(released > staged + 1, "the staged literal plans its fields: {ops:?}");
        ops.drain(staged + 1..released);
        body.forget_parts_at(&site);
    });
    let Err(violation) = result else {
        panic!("a staged element literal without its field work must fail verification");
    };
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingSourceEmptying, "t::f"));
}


const STAGED_PLACE: &str = r#"module t;
import { String, stringOf } from std.text;
struct W { v: String[2]; s: String; }
func f(): i32 {
    let w: W = W { v: [stringOf("a"), stringOf("b")], s: stringOf("r") };
    w = W { v: w.v, s: stringOf("r2") };
    return i32(len(w.v[1]));
}
func main(): i32 { return f() - 1; }
"#;

/// A literal that reads the place it is stored into is staged, and its
/// fixed-array field moves the temporary holding the read value into the
/// staging slot. Without the field's work the temporary keeps it.
#[test]
fn a_staged_literal_without_its_field_work_is_reported() {
    clean(STAGED_PLACE);
    let result = seeded(STAGED_PLACE, |ownership| {
        let graph = ownership
            .functions
            .iter_mut()
            .find(|function| function.name == "f")
            .expect("f");
        let block = &mut graph.blocks[0];
        let mut adopted: Option<(u32, Place)> = None;
        let mut removed = Vec::new();
        for (index, instr) in block.statements.iter().enumerate() {
            match &instr.statement {
                Statement::Adopt { target, value }
                    if matches!(target.base, PlaceBase::Temp(_))
                        && matches!(&value.kind, ValueKind::Place(place)
                            if place.base == PlaceBase::Local("w".to_owned()) && !place.projections.is_empty()) =>
                {
                    let PlaceBase::Temp(temp) = target.base else { unreachable!() };
                    let ValueKind::Place(place) = &value.kind else { unreachable!() };
                    adopted = Some((temp, place.clone()));
                    removed.push(index);
                }
                Statement::MoveOut { place }
                    if place.base == PlaceBase::Local("w".to_owned()) && !place.projections.is_empty() =>
                {
                    removed.push(index);
                }
                _ => {}
            }
        }
        for index in removed.into_iter().rev() {
            block.statements.remove(index);
        }
        let (temp, place) = adopted.expect("the hoisted read of w.v");
        let value = block
            .statements
            .iter_mut()
            .rev()
            .find_map(|instr| match &mut instr.statement {
                Statement::Assign { target, value } if target.base == PlaceBase::Local("w".to_owned()) => Some(value),
                _ => None,
            })
            .expect("the store into w");
        let ValueKind::StructLit { fields, .. } = &mut value.kind else { panic!("a struct literal") };
        let field = &mut fields
            .iter_mut()
            .find(|(name, _)| name == "v")
            .expect("the fixed-array field")
            .1;
        let ty = field.ty.clone();
        let read = Value::new(ty.clone(), ValueKind::Place(place.clone()));
        *field = Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(read),
                move_outs: vec![place],
                value_move_outs: Vec::new(),
                adopting: true,
            },
        );
    }, |fixture, plan| {
        let found = sites(fixture.graph("t::f"), |statement| {
            matches!(statement, Statement::Assign { target, .. } if target.projections.is_empty() && target.base == PlaceBase::Local("w".to_owned()))
        });
        let site = found.last().expect("the store into w").clone();
        let body = &mut plan.bodies_mut()[fixture.index("t::f")];
        let ops = body.operations_mut(&site).expect("the store's operations");
        let staged = ops.iter().position(|op| matches!(op, Operation::Stage { .. })).expect("the literal is staged");
        let released = ops.iter().position(|op| matches!(op, Operation::Release { target: Target::Place(_), .. })).expect("the old value's release");
        assert!(released > staged + 1, "the staged literal plans its fields: {ops:?}");
        ops.drain(staged + 1..released);
        body.forget_parts_at(&site);
    });
    let Err(violation) = result else {
        panic!("a staged literal without its field work must fail verification");
    };
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingSourceEmptying, "t::f"));
}
