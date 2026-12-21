//! Seeded defects for the A-normal-form invariant: clean graphs pass, and
//! each effect nested in a pure value, update operator, obsolete guard
//! statement, malformed check operand or missing check decision reports
//! `nested effect` at the changed function and position.

use super::tests::seeded_anf;
use super::Invariant;
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{CheckCode, CheckOperands, Function, Instr, PlaceBase, Statement, Value, ValueKind};
use crate::types::Ty;

const ANF: &str = r#"module t;

func helper(): i32 { return 7; }

func clean(a: i32, b: i32, c: bool): i32 {
    let sum: i32 = a + b;
    let pick: i32 = c ? a : b;
    let call: i32 = helper();
    let result: i32 = sum + pick + call;
    return result;
}

func main(): i32 {
    let r: i32 = clean(1, 2, true);
    return r;
}
"#;

const ANF_CHECK: &str = r#"module t;

func helper(): i32 { return 7; }

func indexed(xs: i32[4], i: i32): i32 {
    let y: i32 = xs[i];
    return y;
}

func main(): i32 { return 0; }
"#;

/// A call to `helper` returning `ty`.
fn nested_call(ty: Ty) -> Value {
    Value::new(
        ty,
        ValueKind::Call {
            callee: "helper".to_owned(),
            type_args: Vec::new(),
            args: Vec::new(),
            receiver: None,
        },
    )
}

/// The lowered declared function `name`.
fn named_function_mut<'a>(ownership: &'a mut crate::own::OwnershipOutput, name: &str) -> &'a mut Function {
    ownership
        .functions
        .iter_mut()
        .find(|function| function.name == name && function.lambda_site.is_none())
        .unwrap_or_else(|| panic!("no lowered function {name}"))
}

/// The value assigned to the local `name`.
fn named_assign_value_mut<'g>(graph: &'g mut Function, name: &str) -> &'g mut Value {
    for block in &mut graph.blocks {
        for instr in &mut block.statements {
            if let Statement::Assign { target, value } = &mut instr.statement {
                if target.projections.is_empty()
                    && matches!(&target.base, PlaceBase::Local(local) if local == name)
                {
                    return value;
                }
            }
        }
    }
    panic!("no assignment to {name}");
}

/// The report's invariant and function; the position is an IR position.
fn expect_nested(result: Result<(), super::Violation>, function: &str) -> String {
    let violation = result.expect_err("the malformed graph must fail verification");
    assert_eq!(violation.invariant, Invariant::NestedEffect, "{violation}");
    assert_eq!(violation.function, function, "{violation}");
    assert!(
        violation.position.starts_with("block "),
        "the position is an IR position: {violation}"
    );
    violation.position
}

/// Injects a bounds check over the pure operands of the first indexed read;
/// when `nested`, the index operand is a call.
fn inject_bounds_check(graph: &mut Function, nested: bool) {
    let entry = graph.entry;
    let mut found = None;
    for block in &graph.blocks {
        for instr in &block.statements {
            if let Statement::Assign {
                value: Value { kind: ValueKind::Index { base, index }, .. },
                ..
            } = &instr.statement
            {
                found = Some((base.as_ref().clone(), index.as_ref().clone(), instr.span.clone()));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let (base, index, span) = found.expect("an indexed read");
    let index = if nested {
        let ty = index.ty.clone();
        nested_call(ty)
    } else {
        index
    };
    let statement = Statement::Check {
        code: CheckCode::Bounds,
        operands: CheckOperands::Bounds { base, index },
    };
    graph.blocks[entry].statements.insert(0, Instr { span, statement });
}

#[test]
fn a_clean_anf_graph_verifies_clean() {
    assert_eq!(seeded_anf(ANF, |_| {}, |_, _| {}), Ok(()));
}

#[test]
fn a_call_in_a_binary_operand_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let value = named_assign_value_mut(graph, "sum");
            let ValueKind::Binary { left, .. } = &mut value.kind else {
                panic!("sum is a binary expression");
            };
            let ty = left.ty.clone();
            **left = nested_call(ty);
        },
        |_, _| {},
    );
    expect_nested(result, "t::clean");
}

#[test]
fn a_call_in_a_conditional_arm_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let value = named_assign_value_mut(graph, "pick");
            let ValueKind::Conditional { then_value, .. } = &mut value.kind else {
                panic!("pick is a conditional expression");
            };
            let ty = then_value.ty.clone();
            **then_value = nested_call(ty);
        },
        |_, _| {},
    );
    expect_nested(result, "t::clean");
}

#[test]
fn a_call_in_a_terminator_value_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let block = graph
                .blocks
                .iter_mut()
                .find(|block| matches!(block.terminator, crate::ir::Terminator::Return { value: Some(_), .. }))
                .expect("a value return");
            let crate::ir::Terminator::Return { value: Some(value), .. } = &mut block.terminator else {
                unreachable!()
            };
            let ty = value.ty.clone();
            *value = nested_call(ty);
        },
        |_, _| {},
    );
    expect_nested(result, "t::clean");
}

#[test]
fn a_call_in_a_check_operand_is_nested() {
    let result = seeded_anf(
        ANF_CHECK,
        |ownership| {
            let graph = named_function_mut(ownership, "indexed");
            inject_bounds_check(graph, true);
        },
        |_, _| {},
    );
    expect_nested(result, "t::indexed");
}

#[test]
fn a_check_without_a_planned_decision_is_nested() {
    let result = seeded_anf(
        ANF_CHECK,
        |ownership| {
            let graph = named_function_mut(ownership, "indexed");
            inject_bounds_check(graph, false);
        },
        |fixture, plan| {
            let index = fixture.index("t::indexed");
            let check_site = OperandSite {
                block: 0,
                position: Position::Statement(0),
                path: Vec::new(),
            };
            assert!(plan.bodies_mut()[index].forget_check(&check_site).is_some());
        },
    );
    expect_nested(result, "t::indexed");
}

#[test]
fn a_non_pure_planned_check_condition_is_nested() {
    let result = seeded_anf(
        ANF_CHECK,
        |ownership| {
            let graph = named_function_mut(ownership, "indexed");
            inject_bounds_check(graph, false);
        },
        |fixture, plan| {
            let index = fixture.index("t::indexed");
            let check_site = OperandSite {
                block: 0,
                position: Position::Statement(0),
                path: Vec::new(),
            };
            plan.bodies_mut()[index].checks_mut().get_mut(&check_site).expect("a planned check").condition =
                Some(nested_call(Ty::i32_ty()));
        },
    );
    expect_nested(result, "t::indexed");
}

#[test]
fn an_update_operator_in_a_value_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let value = named_assign_value_mut(graph, "sum");
            let ValueKind::Binary { left, .. } = &mut value.kind else {
                panic!("sum is a binary expression");
            };
            let ty = left.ty.clone();
            let operand = left.clone();
            **left = Value::new(
                ty,
                ValueKind::Unary {
                    op: crate::ast::UnaryOp::PostIncrement,
                    operand,
                },
            );
        },
        |_, _| {},
    );
    expect_nested(result, "t::clean");
}

#[test]
fn an_obsolete_statement_guard_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let entry = graph.entry;
            let span = graph.blocks[entry].statements[0].span.clone();
            graph.blocks[entry]
                .statements
                .insert(0, Instr { span, statement: Statement::Guards { checks: Vec::new() } });
        },
        |_, _| {},
    );
    expect_nested(result, "t::clean");
}

#[test]
fn a_check_decision_with_the_wrong_code_is_nested() {
    let result = seeded_anf(
        ANF_CHECK,
        |ownership| {
            let graph = named_function_mut(ownership, "indexed");
            inject_bounds_check(graph, false);
        },
        |fixture, plan| {
            let index = fixture.index("t::indexed");
            let check_site = OperandSite {
                block: 0,
                position: Position::Statement(0),
                path: Vec::new(),
            };
            plan.bodies_mut()[index].checks_mut().get_mut(&check_site).expect("a planned check").code =
                CheckCode::Division;
        },
    );
    expect_nested(result, "t::indexed");
}

const TEMPLATE: &str = r#"module t;
func main(): i32 {
    let s: str = $"a{1}";
    return 0;
}
"#;

#[test]
fn a_template_build_with_pure_parts_verifies_clean() {
    assert_eq!(seeded_anf(TEMPLATE, |_| {}, |_, _| {}), Ok(()));
}

#[test]
fn a_template_build_with_an_impure_placeholder_is_nested() {
    let result = seeded_anf(
        TEMPLATE,
        |ownership| {
            let graph = named_function_mut(ownership, "main");
            let value = named_assign_value_mut(graph, "s");
            let planted = value.kind.clone();
            let ty = value.ty.clone();
            *value = Value::new(
                ty,
                ValueKind::TemplateBuild(vec![crate::ir::TemplatePart::Placeholder {
                    value: nested_call(Ty::i32_ty()),
                    owned: false,
                    form: crate::ir::TextForm::I32,
                }]),
            );
            let _ = planted;
        },
        |_, _| {},
    );
    assert!(!expect_nested(result, "t::main").is_empty());
}

#[test]
fn a_retired_closure_value_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let value = named_assign_value_mut(graph, "sum");
            let ValueKind::Binary { left, .. } = &mut value.kind else {
                panic!("sum is a binary expression");
            };
            let ty = left.ty.clone();
            **left = Value::new(ty, ValueKind::Closure { site: 0, captures: Vec::new() });
        },
        |_, _| {},
    );
    expect_nested(result, "t::clean");
}

#[test]
fn a_retired_intrinsic_value_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let value = named_assign_value_mut(graph, "call");
            let ty = value.ty.clone();
            *value = Value::new(
                ty,
                ValueKind::Intrinsic {
                    name: "slice".to_owned(),
                    args: Vec::new(),
                    type_arg: None,
                },
            );
        },
        |_, _| {},
    );
    assert!(!expect_nested(result, "t::clean").is_empty());
}

const GUARDED_INDEX: &str = r#"module t;
func pick(): i32 { return 0; }
func main(): i32 {
    let xs: i32[2] = [1, 2];
    let y: i32 = xs[pick()];
    return y;
}
"#;

const STRUCTURAL_LEN: &str = r#"module t;
func main(): i32 {
    let a: i32[2] = [1, 2];
    let b: i32[2] = [3, 4];
    let c: bool = true;
    while (len(c ? a : b) > 0) {
        break;
    }
    return 0;
}
"#;

#[test]
fn a_retired_closure_call_value_is_nested() {
    let result = seeded_anf(
        ANF,
        |ownership| {
            let graph = named_function_mut(ownership, "clean");
            let value = named_assign_value_mut(graph, "sum");
            let ValueKind::Binary { left, .. } = &mut value.kind else {
                panic!("sum is a binary expression");
            };
            let ty = left.ty.clone();
            **left = Value::new(
                ty.clone(),
                ValueKind::ClosureCall {
                    callable: Box::new(Value::new(
                        ty,
                        ValueKind::Closure { site: 0, captures: Vec::new() },
                    )),
                    args: Vec::new(),
                },
            );
        },
        |_, _| {},
    );
    expect_nested(result, "t::clean");
}

#[test]
fn a_retired_materialize_value_is_nested() {
    let result = seeded_anf(
        GUARDED_INDEX,
        |ownership| {
            let graph = named_function_mut(ownership, "main");
            let placeholder = Value::new(Ty::unknown(), ValueKind::Aggregate);
            let old = std::mem::replace(named_assign_value_mut(graph, "y"), placeholder);
            let ty = old.ty.clone();
            *named_assign_value_mut(graph, "y") = Value::new(
                ty,
                ValueKind::Materialize {
                    temp: Some(0),
                    destination: None,
                    value: Box::new(old),
                    move_outs: Vec::new(),
                    value_move_outs: Vec::new(),
                    adopting: false,
                },
            );
        },
        |_, _| {},
    );
    expect_nested(result, "t::main");
}

#[test]
fn a_retired_discard_then_value_is_nested() {
    let result = seeded_anf(
        STRUCTURAL_LEN,
        |ownership| {
            let graph = named_function_mut(ownership, "main");
            let placeholder = Value::new(Ty::unknown(), ValueKind::Aggregate);
            let old = std::mem::replace(named_assign_value_mut(graph, "c"), placeholder);
            let ty = old.ty.clone();
            *named_assign_value_mut(graph, "c") = Value::new(
                ty,
                ValueKind::DiscardThen {
                    effects: Box::new(Value::new(Ty::usize_ty(), ValueKind::Int(0))),
                    value: Box::new(old),
                },
            );
        },
        |_, _| {},
    );
    expect_nested(result, "t::main");
}
