//! Views of array parameters that the function changes.
//!
//! A fixed array of duplicable elements is copied when a function is called, so
//! a function that changes such a parameter changes its own copy. A view of the
//! copy ends with the function, so it may not be returned or stored in what the
//! caller lent. A function that leaves the parameter alone hands out a view of
//! the caller's array.

use super::OwnershipOutput;
use crate::diag::{Diagnostic, Diagnostics};
use crate::ir::array_params::{arguments, Program};
use crate::ir::concrete::{self, for_each_operand};
use crate::ir::{Function, PlaceBase, Statement, Value, ValueKind};
use crate::load::Loaded;
use crate::ops::UnaryOp;
use crate::sema::SemaOutput;

/// Reports every view of an array parameter that leaves a function which
/// changes the parameter.
///
/// A generic function is judged for each of its instances: at an element type
/// that owns, the parameter is the caller's array.
pub(super) fn check(loaded: &Loaded, sema: &SemaOutput, output: &OwnershipOutput, diagnostics: &mut Diagnostics) {
    let candidate = |function: &Function| function.params.iter().any(|param| param.ty.is_fixed_array() || param.ty.is_param()) && hands_on(function);
    if diagnostics.error_count() > 0 || !output.functions.iter().any(candidate) {
        return;
    }
    let Ok(bodies) = concrete::prepare(loaded, sema, output) else {
        return;
    };
    let context = concrete::Context { types: &sema.table, lifted: output.monomorphization.lifted_specializations(), loaded: Some(loaded) };
    let program = Program::new(&context, &output.functions, &bodies, &sema.closures, &output.deleter_identities).decided(&output.passed_arrays);
    let mut reported = Vec::new();
    for at in 0..bodies.bodies().len() {
        if !candidate(program.graph(at)) || program.arrays(at).is_empty() {
            continue;
        }
        let used = program.of(at);
        for (name, span) in used.leaving() {
            if used.changes(name) && !reported.contains(&(name.clone(), *span)) {
                diagnostics.push(
                    Diagnostic::error("E10030", format!("borrow of '{name}' does not live long enough"), *span).with_help("finish the use before the owner's scope ends"),
                );
                reported.push((name.clone(), *span));
            }
        }
    }
}

/// True for a function that makes a slice of a parameter, takes the address of a
/// part of it, or passes one on: a view can only leave it then.
fn hands_on(function: &Function) -> bool {
    fn parameter(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => matches!(place.base, PlaceBase::Param(_) | PlaceBase::EnvField { .. }),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => parameter(base),
            ValueKind::Unary { operand, .. } => parameter(operand),
            ValueKind::Cast { value, .. } => parameter(value),
            ValueKind::Conditional { then_value, else_value, .. } => parameter(then_value) || parameter(else_value),
            _ => false,
        }
    }
    // The copy of a parameter that a call gets may stand for the parameter.
    let mut found = arguments::copied(function).into_values().flatten().any(parameter);
    for_each_operand(function, |_, value| {
        found |= match &value.kind {
            ValueKind::SliceView { source, .. } => parameter(source),
            // A loop names the rows of the parameter by their address.
            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => parameter(operand),
            ValueKind::Call { args, .. } => args.iter().any(parameter),
            _ => false,
        };
    });
    let passes = |statement: &Statement| matches!(statement, Statement::Call { args, .. } if args.iter().any(parameter));
    found || function.blocks.iter().flat_map(|block| &block.statements).any(|instr| passes(&instr.statement))
}
