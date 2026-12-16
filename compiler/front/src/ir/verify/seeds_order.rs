//! The order of initializer arguments, and the rows of a returned array.
//!
//! An argument that reads a module binding a later argument can change has
//! that read stored first: by a pin, or by a store the walk makes for its
//! own reasons (a condition evaluated once ahead of its arms, a result kept
//! in a local). Correct programs of each form verify clean, and a removed
//! pin of an index read inside a conditional arm is reported. A returned
//! array of rows releases each row's old value by the row, not by the
//! whole result.

use super::seeds::clean;
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{Operation, Target};
use crate::ir::concrete::Position;

const STORED: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
let cT: bool = true;
let jdx: usize = 1;
func flipC(): i32 { cT = false; return 1; }
func nextJ(): i32 { jdx = 0; return 1; }
func two(p: P, n: i32): i32 { return i32(len(p.a)) + n; }
func twoS(s: String, n: i32): i32 { return i32(len(s)) + n; }
func twoI(a: i32, n: i32): i32 { return a + n; }
func pair(): P[2] { return [P { a: stringOf("p") }, P { a: stringOf("qq") }]; }
let gp: i32 = two(cT ? P { a: stringOf("a") } : P { a: stringOf("bb") }, flipC());
let gs: i32 = twoS(cT ? stringOf("a") : stringOf("bb"), flipC());
let gj: i32 = two(jdx > 0 ? pair()[1] : P { a: stringOf("x") }, nextJ());
let gl: i32 = twoI(i32(len(pair()[jdx].a)), nextJ());
func main(): i32 { return gp + gs + gj + gl; }
"#;

/// A condition the walk stores once ahead of its arms, and a `len` result
/// it keeps in a local, are read before the later argument: each form
/// verifies clean.
#[test]
fn reads_the_walk_stores_ahead_of_a_later_argument_verify_clean() {
    clean(STORED);
}

const ARM: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
let idx: usize = 1;
func next(): i32 { idx = 0; return 1; }
func two(p: P, n: i32): i32 { return i32(len(p.a)) + n; }
func pair(): P[2] { return [P { a: stringOf("p") }, P { a: stringOf("qq") }]; }
let g: i32 = two(true ? pair()[idx] : P { a: stringOf("x") }, next());
func main(): i32 { return g - 3; }
"#;

/// The index `idx` of an element read in a conditional arm is pinned
/// before `next()` changes it. Without that pin the arm reads the changed
/// index.
#[test]
fn a_removed_pin_of_an_index_in_a_conditional_arm_is_reported() {
    clean(ARM);
    let result = seeded(ARM, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "g").expect("the binding");
        let records = init.records_mut();
        assert_eq!(records.pins.len(), 1, "the arm's index is pinned");
        records.pins.clear();
    });
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::InvalidCleanupContinuation, "t::g"));
}

const GRID: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { a: String; }
func pair(): P[2] { return [P { a: stringOf("p") }, P { a: stringOf("qq") }]; }
func grid(c: bool): P[2][2] { return [c ? pair() : pair(), pair()]; }
func main(): i32 { let g: P[2][2] = grid(true); return i32(len(g[1][1].a)) - 2; }
"#;

/// A returned array of call and conditional rows verifies clean: each row
/// releases its old value by the row's own operand.
#[test]
fn a_returned_array_of_rows_verifies_clean() {
    clean(GRID);
}

/// A row release that names the whole result with the row's recipe is
/// reported: the recipe does not release the result's type.
#[test]
fn a_row_release_naming_the_whole_result_is_reported() {
    let result = seeded(GRID, |_| {}, |fixture, plan| {
        let graph = fixture.graph("t::grid");
        let block = graph.blocks.iter().find(|block| matches!(block.terminator, crate::ir::Terminator::Return { value: Some(_), .. })).expect("the return");
        let site = crate::ir::concrete::OperandSite { block: block.id, position: Position::Terminator, path: Vec::new() };
        let body = &mut plan.bodies_mut()[fixture.index("t::grid")];
        let ops = body.operations_mut(&site).expect("the return's operations");
        let row = ops
            .iter_mut()
            .find(|op| matches!(op, Operation::Release { target: Target::Pointee(row), .. } if !row.path.is_empty()))
            .expect("the call row's release");
        if let Operation::Release { target, .. } = row {
            *target = Target::Pointee(site.clone());
        }
    });
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::MissingDrop, "t::grid"));
}

const BODY_ARM: &str = r#"module t;
import { String, stringOf } from std.text;
let k: usize = 0;
func setk(): bool { k = 2; return true; }
func next(): i32 { k = 0; return 1; }
func three(): String[3] { return [stringOf("a"), stringOf("bb"), stringOf("ccc")]; }
func two(s: String, n: i32): i32 { return i32(len(s)) * 10 + n; }
func f(): i32 { return two(setk() ? three()[k] : stringOf("x"), next()); }
func main(): i32 { return f() - 31; }
"#;

/// Replaces, in the returned value of `f`, every read of the temporary
/// that holds a stored module binding with the binding read itself.
fn unpin(value: &mut crate::ir::Value, temp: crate::ir::TempId, read: &crate::ir::Value) -> usize {
    use crate::ir::{PlaceBase, ValueKind};
    let reads_temp = match &value.kind {
        ValueKind::Temp(found) => *found == temp,
        ValueKind::Place(place) => place.projections.is_empty() && place.base == PlaceBase::Temp(temp),
        _ => false,
    };
    if reads_temp {
        *value = read.clone();
        return 1;
    }
    let mut found = 0;
    match &mut value.kind {
        ValueKind::Call { args, .. } => args.iter_mut().for_each(|arg| found += unpin(arg, temp, read)),
        ValueKind::Index { base, index } => found += unpin(base, temp, read) + unpin(index, temp, read),
        ValueKind::Member { base, .. } => found += unpin(base, temp, read),
        ValueKind::Conditional { condition, then_value, else_value } => {
            found += unpin(condition, temp, read) + unpin(then_value, temp, read) + unpin(else_value, temp, read)
        }
        ValueKind::Materialize { value: inner, .. } => found += unpin(inner, temp, read),
        _ => {}
    }
    found
}

/// In a function body the index `k` of the chosen arm is stored on the
/// arm's path before `next()` runs. A body that reads `k` inline instead,
/// where C may read it after `next()`, is reported.
#[test]
fn a_body_argument_reading_a_module_binding_before_a_writing_argument_is_reported() {
    use crate::ir::{PlaceBase, ValueKind};
    clean(BODY_ARM);
    let result = seeded(
        BODY_ARM,
        |ownership| {
            let graph = ownership.functions.iter_mut().find(|function| function.name == "f").expect("f");
            let (temp, read) = graph
                .blocks
                .iter()
                .flat_map(|block| &block.statements)
                .find_map(|instr| match &instr.statement {
                    crate::ir::Statement::Assign { target, value }
                        if matches!(value.kind, ValueKind::Place(ref place) if matches!(place.base, PlaceBase::Global(_)))
                            && target.projections.is_empty() =>
                    {
                        match target.base {
                            PlaceBase::Temp(temp) => Some((temp, value.clone())),
                            _ => None,
                        }
                    }
                    _ => None,
                })
                .expect("the stored index");
            let mut replaced = 0;
            for block in &mut graph.blocks {
                for instr in &mut block.statements {
                    if let crate::ir::Statement::Assign { value, .. } = &mut instr.statement {
                        replaced += unpin(value, temp, &read);
                    }
                }
                if let crate::ir::Terminator::Return { value: Some(value), .. } = &mut block.terminator {
                    replaced += unpin(value, temp, &read);
                }
            }
            assert!(replaced > 0, "the arm reads the stored index");
        },
        |_, _| {},
    );
    let violation = result.expect_err("the change must fail verification");
    assert_eq!((violation.invariant, violation.function.as_str()), (Invariant::ReadAfterMove, "t::f"));
}
