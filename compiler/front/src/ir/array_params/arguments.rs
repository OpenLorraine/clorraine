//! Array arguments that a later argument of the call may change.
//!
//! The lowering copies such an argument into a temporary at its position, so the
//! call gets the values that the array had there. When the called function hands
//! out a view of the parameter, or its address, the caller's array has to be
//! what they name, and the copy must not take its place.

use std::collections::BTreeMap;

use super::flow::{self, Call, Flow};
use super::{can_name, contains, holds, holds_pointers, leaves, passes_storage, shares, Program};
use crate::ir::concrete::{for_each_operand, OperandSite, Position};
use crate::ir::{Function, Instr, PlaceBase, Statement, Terminator, Value, ValueKind};
use crate::ops::{Mode, UnaryOp};
use crate::types::{is_view, Ty, TyKind};

/// What one call needs of an argument that was copied.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Needs {
    /// Neither is wrong: the elements own something, so the array is lent.
    Either,
    /// The values that the array had at the argument's position.
    Values,
    /// The array itself, because a view or a pointer names it after the call.
    Array,
}

/// The temporaries of `graph` that hold the copy of an array and that a call
/// gets, each with the array.
pub(crate) fn copied(graph: &Function) -> BTreeMap<u32, &Value> {
    let mut stored: BTreeMap<u32, &Value> = BTreeMap::new();
    let mut other = Vec::new();
    for instr in graph.blocks.iter().flat_map(|block| &block.statements) {
        let (target, value) = match &instr.statement {
            Statement::Assign { target, value } | Statement::Adopt { target, value } => (target, value),
            Statement::Move { target, .. } => {
                other.push(target);
                continue;
            }
            Statement::Drop { place, .. } | Statement::MoveOut { place } => {
                other.push(place);
                continue;
            }
            _ => continue,
        };
        match target.base {
            PlaceBase::Temp(temp) if target.projections.is_empty() && value.ty.is_fixed_array() && names_an_array(value) && !stored.contains_key(&temp) => {
                stored.insert(temp, value);
            }
            _ => other.push(target),
        }
    }
    for place in other {
        if let PlaceBase::Temp(temp) = place.base {
            stored.remove(&temp);
        }
    }
    if stored.is_empty() {
        return stored;
    }
    // The call is the only one that reads the temporary.
    let mut reads: BTreeMap<u32, usize> = BTreeMap::new();
    let mut passed: BTreeMap<u32, usize> = BTreeMap::new();
    let mut pass = |args: &[Value]| {
        for arg in args {
            if let ValueKind::Temp(temp) = arg.kind {
                *passed.entry(temp).or_default() += 1;
            }
        }
    };
    for_each_operand(graph, |_, value| match &value.kind {
        ValueKind::Temp(temp) => *reads.entry(*temp).or_default() += 1,
        ValueKind::Place(place) => {
            if let PlaceBase::Temp(temp) = place.base {
                *reads.entry(temp).or_default() += 1;
            }
        }
        ValueKind::Call { args, .. } => pass(args),
        _ => {}
    });
    for instr in graph.blocks.iter().flat_map(|block| &block.statements) {
        if let Statement::Call { args, .. } = &instr.statement {
            pass(args);
        }
    }
    stored.retain(|temp, _| reads.get(temp) == Some(&1) && passed.get(temp) == Some(&1));
    stored
}

/// True for the place of an array, or a choice between places whose condition is
/// already stored, so it is the same one whenever it is read.
fn names_an_array(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Index { .. } | ValueKind::Unary { op: UnaryOp::Deref, .. } => true,
        ValueKind::Conditional { condition, then_value, else_value } => matches!(condition.kind, ValueKind::Temp(_) | ValueKind::Bool(_)) && names_an_array(then_value) && names_an_array(else_value),
        _ => false,
    }
}

/// What the calls of the body `at` need of each copied argument, by temporary.
pub(crate) fn needs(program: &Program<'_, '_>, at: usize) -> BTreeMap<u32, Needs> {
    let flow = flow::followed(program, at);
    let types = program.context.types;
    let mut found: BTreeMap<u32, Needs> = BTreeMap::new();
    let mut ask = |call: &Call<'_>, result: Option<Ty>| {
        for (position, arg) in call.arguments().iter().enumerate() {
            let ValueKind::Temp(temp) = arg.kind else {
                continue;
            };
            if !flow.copied.contains_key(&temp) {
                continue;
            }
            let array = flow.slots.value_type(arg);
            let needs = match flow.runs(call) {
                Some(bodies) => bodies.into_iter().map(|body| {
                    let Some(param) = program.graph(body).params.get(position).filter(|_| passes_storage(types, &program.body(body).param_types()[position])) else {
                        return Needs::Either;
                    };
                    let used = program.of(body);
                    if used.lets_out(&param.name) || used.exposes(&param.name) { Needs::Array } else { Needs::Values }
                }).max().unwrap_or(Needs::Either),
                // Only the types say what a function that is not known may do.
                None => {
                    let keeps = |ty: &Ty| (types.can_hold_ending_view(ty) || holds_pointers(types, ty)) && can_name(types, ty, &array);
                    let modes = flow.modes(call);
                    let lent = |at: usize| modes.as_ref().and_then(|modes| modes.get(at)).is_none_or(|mode| *mode == Mode::Borrow);
                    let takes_views = |(other, arg): (usize, &Value)| {
                        let ty = flow.slots.value_type(arg);
                        other != position && !ty.is_closure() && (holds(types, &ty, &|part| matches!(&part.kind, TyKind::Raw(inner) if types.can_hold_ending_view(inner) && can_name(types, inner, &array))) || (lent(other) && !is_view(&ty) && keeps(&ty)))
                    };
                    if result.as_ref().is_some_and(keeps) || call.arguments().iter().enumerate().any(takes_views) {
                        Needs::Array
                    } else if passes_storage(types, &array) {
                        Needs::Values
                    } else {
                        Needs::Either
                    }
                }
            };
            let needs = if needs == Needs::Array && ends_early(&flow, temp, call, position, &array) { Needs::Values } else { needs };
            let known = found.entry(temp).or_insert(needs);
            *known = needs.max(*known);
        }
    };
    for (call, result) in flow.calls() {
        ask(&call, result);
    }
    found
}

/// True when the copied array lies in a container that a later argument, or the
/// call itself, gets for writing. The storage of the array can be gone when the
/// call reads it.
fn ends_early(flow: &Flow<'_, '_, '_>, temp: u32, call: &Call<'_>, position: usize, array: &Ty) -> bool {
    let types = flow.types();
    if !lies_outside(flow, flow.copied[&temp]) {
        return false;
    }
    let keeps = |ty: &Ty| contains(types, ty, &|ty| match &ty.kind {
        TyKind::Struct(name, args) if name == "Array" => args.iter().any(|element| shares(types, array, element)),
        TyKind::Box(inner) => shares(types, array, inner),
        _ => false,
    });
    let changes = |call: &Call<'_>, but: Option<usize>| {
        let modes = flow.modes(call).unwrap_or_default();
        let mut args = call.arguments().iter().enumerate();
        args.any(|(at, arg)| Some(at) != but && matches!(modes.get(at), Some(Mode::Borrow | Mode::Take)) && keeps(&flow.slots.value_type(arg)))
    };
    let at = |site: &OperandSite| (site.block, if let Position::Statement(at) = site.position { at } else { usize::MAX });
    let stores = |instr: &Instr| matches!(&instr.statement, Statement::Assign { target, .. } | Statement::Adopt { target, .. } if target.base == PlaceBase::Temp(temp));
    let blocks = flow.graph.blocks.iter().enumerate();
    let Some(from) = blocks.flat_map(|(block, node)| node.statements.iter().enumerate().map(move |(at, instr)| ((block, at), instr))).find(|(_, instr)| stores(instr)).map(|(at, _)| at) else {
        return false;
    };
    let to = at(&call.site);
    changes(call, Some(position)) || flow.calls().iter().any(|(other, _)| (from..to).contains(&at(&other.site)) && changes(other, None))
}

/// True when a view, a pointer or a container leads to the array that `value`
/// names.
fn lies_outside(flow: &Flow<'_, '_, '_>, value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(place) => matches!(place.base, PlaceBase::DerefTemp { .. }) || flow.crosses(place),
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => leaves(&flow.slots.value_type(base)) || lies_outside(flow, base),
        ValueKind::Conditional { then_value, else_value, .. } => lies_outside(flow, then_value) || lies_outside(flow, else_value),
        ValueKind::Unary { .. } => true,
        _ => false,
    }
}

/// Gives the calls of `graph` the arrays themselves in place of the copies in
/// `temps`, which nothing names afterwards.
pub(crate) fn pass_arrays(graph: &mut Function, temps: &[u32]) {
    let arrays: BTreeMap<u32, Value> = copied(graph).into_iter().filter(|(temp, _)| temps.contains(temp)).map(|(temp, value)| (temp, value.clone())).collect();
    for &temp in arrays.keys() {
        graph.temps[temp as usize] = Ty::void();
    }
    for instr in graph.blocks.iter_mut().flat_map(|block| &mut block.statements) {
        match &mut instr.statement {
            Statement::Assign { target, .. } | Statement::Adopt { target, .. } if matches!(target.base, PlaceBase::Temp(temp) if arrays.contains_key(&temp)) => {
                instr.statement = Statement::Nop;
            }
            Statement::Assign { value, .. } | Statement::Adopt { value, .. } | Statement::Discard { value } | Statement::MoveOutValue { value } => pass_in(value, &arrays),
            Statement::StorePointer { pointer, value } => {
                pass_in(pointer, &arrays);
                pass_in(value, &arrays);
            }
            Statement::Call { args, .. } => pass_as(args, &arrays),
            _ => {}
        }
    }
    for block in &mut graph.blocks {
        match &mut block.terminator {
            Terminator::Branch { condition: value, .. } | Terminator::Switch { value, .. } | Terminator::Return { value: Some(value), .. } => pass_in(value, &arrays),
            _ => {}
        }
    }
}

fn pass_as(args: &mut [Value], arrays: &BTreeMap<u32, Value>) {
    for arg in args {
        match &arg.kind {
            ValueKind::Temp(temp) if arrays.contains_key(temp) => *arg = arrays[temp].clone(),
            _ => pass_in(arg, arrays),
        }
    }
}

/// [`pass_as`] for the calls inside `value`.
fn pass_in(value: &mut Value, arrays: &BTreeMap<u32, Value>) {
    match &mut value.kind {
        ValueKind::Call { args, .. } => pass_as(args, arrays),
        ValueKind::Member { base: value, .. } | ValueKind::Unary { operand: value, .. } | ValueKind::Cast { value, .. } | ValueKind::Len { value, .. } | ValueKind::IsNaN(value) => pass_in(value, arrays),
        ValueKind::Index { base: one, index: other } | ValueKind::Binary { left: one, right: other, .. } | ValueKind::RawView { pointer: one, length: other, .. } => {
            pass_in(one, arrays);
            pass_in(other, arrays);
        }
        ValueKind::Conditional { condition: one, then_value: two, else_value: three } | ValueKind::SliceView { source: one, lo: two, hi: three, .. } => {
            pass_in(one, arrays);
            pass_in(two, arrays);
            pass_in(three, arrays);
        }
        ValueKind::StructLit { fields, .. } => fields.iter_mut().for_each(|(_, field)| pass_in(field, arrays)),
        ValueKind::ArrayLit { elements, fill } => elements.iter_mut().chain(fill.as_deref_mut()).for_each(|element| pass_in(element, arrays)),
        _ => {}
    }
}
