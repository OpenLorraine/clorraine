//! Whether something that runs before a call can end the container of an array.
//!
//! A wrong yes gives the call storage that is freed before the call reads it.
//! So the code lists what proves that the container stays, and every shape that
//! it does not know counts as one that may end it:
//!
//! - the array lies in variables of the function, reached through owners only or
//!   through a loop over the elements of one;
//! - what may end storage gets other variables, and nothing that can lead
//!   anywhere else: no pointer, no view of owners, no function value;
//! - no body that then runs finds storage in another way.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};

use super::effects::{Effects, Ends};
use super::flow::Flow;
use super::{contains, leads_to_owner};
use crate::ir::concrete::{self, Position};
use crate::ir::{Place, PlaceBase, Statement, TempId, Value, ValueKind};
use crate::ops::UnaryOp;
use crate::types::{Ty, TyKind, TypeTable};

/// The place of a statement or a terminator in a body.
pub(super) type At = (usize, Position);

/// True when nothing that runs at `between` can end the storage of `arrays`.
pub(super) fn stay(flow: &Flow<'_, '_, '_>, effects: &mut Effects<'_, '_, '_>, arrays: &[&Value], between: &BTreeSet<At>) -> bool {
    let mut ending = Vec::new();
    for at in between {
        match effects.part_ends(flow.body, flow.graph, &|block, position| (block, position) == *at) {
            Ends::Nothing => {}
            Ends::Given => ending.push(*at),
            Ends::Anything => return false,
        }
    }
    if ending.is_empty() {
        return true;
    }
    let mut holders = Variables::new(flow);
    if !arrays.iter().all(|array| holders.hold(array)) || holders.moved(between) {
        return false;
    }
    let calls = flow.calls();
    ending.into_iter().all(|at| {
        let mut here = calls.iter().filter(|(call, _)| (call.site.block, call.site.position) == at).peekable();
        here.peek().is_some()
            && here.all(|(call, _)| {
                let mut given = Variables::new(flow);
                let known = flow.bound(call.callee).is_none() && call.args.iter().chain(call.receiver).all(|arg| given.give(arg));
                let looped = given.looped || holders.looped;
                known && given.found.iter().all(|given| holders.found.iter().all(|holder| apart(flow, holder, given, looped)))
            })
    })
}

/// True when something that runs at `between` may end the storage of one of the
/// variables `lent`, which belong to the caller. Where they lie is not known, so
/// the types decide: a call gets, or finds, something that can hold one of them.
pub(super) fn may_end(flow: &Flow<'_, '_, '_>, effects: &mut Effects<'_, '_, '_>, lent: &[&PlaceBase], between: &BTreeSet<At>) -> bool {
    let types = flow.types();
    let lent: Vec<Ty> = lent.iter().map(|base| base_type(flow, base)).collect();
    let leads = |ty: &Ty| lent.iter().any(|lent| leads_to_container(types, ty, lent));
    let calls = flow.calls();
    between.iter().any(|at| {
        let here = |block, position| (block, position) == *at;
        !matches!(effects.part_ends(flow.body, flow.graph, &here), Ends::Nothing)
            && (effects.part_finds(flow.body, flow.graph, &here, &leads)
                || calls.iter().filter(|(call, _)| (call.site.block, call.site.position) == *at).any(|(call, _)| {
                    call.args.iter().chain(call.receiver).any(|arg| {
                        let mut given = Variables::new(flow);
                        if given.give(arg) {
                            given.found.iter().any(|base| (given.looped || !own(base)) && leads(&base_type(flow, base)))
                        } else {
                            leads(&flow.slots.value_type(arg))
                        }
                    })
                }))
    })
}

/// True for a variable whose storage belongs to the body itself.
fn own(base: &PlaceBase) -> bool {
    matches!(base, PlaceBase::Local(_) | PlaceBase::Temp(_))
}

/// True when the storage of two variables of the function is never the same.
///
/// The caller may lend one container twice, or a container and a part of it, and
/// the element that a loop names may have moved with its container. Then the
/// types have to tell the two apart.
pub(super) fn apart(flow: &Flow<'_, '_, '_>, one: &PlaceBase, other: &PlaceBase, looped: bool) -> bool {
    one != other && (!looped && (own(one) || own(other)) || !share(flow.types(), &base_type(flow, one), &base_type(flow, other)))
}

/// True for a type that keeps its values in storage of its own.
fn keeps_storage(ty: &Ty) -> bool {
    matches!(&ty.kind, TyKind::Box(_)) || matches!(&ty.kind, TyKind::Struct(name, _) if name == "Array")
}

/// True when a value of type `whole` can own one of type `part`.
fn holds_part(types: &TypeTable, whole: &Ty, part: &Ty) -> bool {
    contains(types, whole, &|ty| match (&ty.kind, &part.kind) {
        // A row of an array of arrays is an array.
        (TyKind::Array { element: row, extents: all }, TyKind::Array { element, extents }) => row.kind == element.kind && all.ends_with(extents),
        (one, other) => one == other,
    })
}

/// True when values of the two types can own the same storage: one is a part of
/// the other, or both have a container of one type.
fn share(types: &TypeTable, one: &Ty, other: &Ty) -> bool {
    holds_part(types, one, other) || holds_part(types, other, one) || contains(types, one, &|ty| keeps_storage(ty) && holds_part(types, other, ty))
}

/// True when a value of type `ty` can lead to a container that holds a value of
/// type `part`, also through a pointer. One to bytes may name anything.
fn leads_to_container(types: &TypeTable, ty: &Ty, part: &Ty) -> bool {
    let mut seen: HashSet<Ty> = HashSet::new();
    let open = RefCell::new(vec![ty.clone()]);
    loop {
        let Some(ty) = open.borrow_mut().pop() else {
            return false;
        };
        if !seen.insert(ty.clone()) {
            continue;
        }
        let found = contains(types, &ty, &|ty| match &ty.kind {
            TyKind::Raw(inner) => {
                open.borrow_mut().push((**inner).clone());
                matches!(inner.kind, TyKind::Void) || matches!(inner.kind, TyKind::Scalar(_)) && types.size_of(inner) == Some(1)
            }
            TyKind::Param(_) | TyKind::Unknown => true,
            _ => keeps_storage(ty) && holds_part(types, ty, part),
        });
        if found {
            return true;
        }
    }
}

fn base_type(flow: &Flow<'_, '_, '_>, base: &PlaceBase) -> Ty {
    flow.slots.place_type(&Place { base: base.clone(), projections: Vec::new(), ty: Ty::unknown() })
}

/// True for a value that names something outside itself.
fn names_elsewhere(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Str | TyKind::CString | TyKind::StaticStr | TyKind::Raw(_) | TyKind::Closure(_) | TyKind::Func(_) | TyKind::Param(_) | TyKind::Unknown | TyKind::Void => true,
        TyKind::Array { .. } => ty.is_slice(),
        _ => false,
    }
}

/// The variables that values lie in.
struct Variables<'s, 'f, 'p, 'a> {
    flow: &'s Flow<'f, 'p, 'a>,
    found: Vec<PlaceBase>,
    /// The temporaries that were looked at.
    seen: Vec<TempId>,
    /// True when a loop names the element of a variable: the variable may have
    /// changed since.
    looped: bool,
}

impl<'s, 'f, 'p, 'a> Variables<'s, 'f, 'p, 'a> {
    fn new(flow: &'s Flow<'f, 'p, 'a>) -> Self {
        Self { flow, found: Vec::new(), seen: Vec::new(), looped: false }
    }

    /// Adds the variables that own the object which `value` names, or the
    /// elements of the view that `value` makes; false when they are not known.
    fn hold(&mut self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => self.hold_place(place),
            ValueKind::Temp(temp) => self.hold_temp(*temp),
            // A view that is read from storage may name anything.
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => !names_elsewhere(&self.flow.slots.value_type(value)) && self.hold(base),
            ValueKind::SliceView { source: base, .. } | ValueKind::Unary { op: UnaryOp::AddressOf, operand: base } => self.hold(base),
            ValueKind::Conditional { then_value, else_value, .. } => self.hold(then_value) && self.hold(else_value),
            ValueKind::Call { callee, args, .. } => self.hold_elements(callee, args),
            _ => false,
        }
    }

    /// [`Self::hold`] for the slice that `get` of the library makes: it names the
    /// elements of its container.
    fn hold_elements(&mut self, callee: &str, args: &[Value]) -> bool {
        let flow = self.flow;
        let found = flow.program.context.loaded.and_then(|loaded| concrete::resolve_callee(loaded, &flow.graph.module, callee));
        found.is_some_and(|(module, decl)| module.name == "std.mem" && decl.name == "get") && args.first().is_some_and(|container| self.hold(container))
    }

    fn hold_place(&mut self, place: &Place) -> bool {
        let steps = 1..=place.projections.len();
        let part = |steps: usize| Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
        if steps.map(part).any(|part| names_elsewhere(&self.flow.slots.place_type(&part))) {
            return false;
        }
        match &place.base {
            PlaceBase::Temp(temp) => self.hold_temp(*temp),
            PlaceBase::DerefTemp { temp, .. } => {
                self.looped = true;
                !names_elsewhere(&base_type(self.flow, &place.base)) && self.hold_temp(*temp)
            }
            PlaceBase::Local(_) | PlaceBase::Param(_) | PlaceBase::EnvField { .. } => {
                self.found.push(place.base.clone());
                !names_elsewhere(&base_type(self.flow, &place.base))
            }
            PlaceBase::Global(_) => false,
        }
    }

    fn hold_temp(&mut self, temp: TempId) -> bool {
        self.filled(temp, |variables, fill| match fill {
            Fill::Value(value) => variables.hold(value),
            Fill::Call(callee, args) => variables.hold_elements(callee, args),
            // An owner of its own, which ends with the statement.
            Fill::Moved(_) => false,
        })
    }

    /// Adds the variables whose storage a call can end when it gets `value`;
    /// false when they are not known.
    fn give(&mut self, value: &Value) -> bool {
        let types = self.flow.types();
        let ty = self.flow.slots.value_type(value);
        let leads = leads_to_owner(types, &ty);
        if types.duplicable(&ty) && !leads {
            return true;
        }
        match &value.kind {
            // A lambda gets what it captures.
            ValueKind::Call { callee, args, .. } if callee.starts_with("$cl_closure__") => args.iter().all(|arg| self.give(arg)),
            ValueKind::Temp(temp) => self.filled(*temp, |variables, fill| match fill {
                Fill::Value(value) => variables.give(value),
                Fill::Moved(place) => variables.hold_place(place),
                Fill::Call(..) => !leads,
            }),
            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => self.give(operand),
            ValueKind::Conditional { then_value, else_value, .. } => self.give(then_value) && self.give(else_value),
            _ if leads => false,
            ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Index { .. } => self.hold(value),
            // A new value; what the call got is looked at where it runs.
            ValueKind::Call { .. } => true,
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => concrete::value_children(value).into_iter().all(|child| self.give(child)),
            _ => false,
        }
    }

    /// True when `holds` is, for everything that fills `temp`.
    fn filled(&mut self, temp: TempId, holds: impl Fn(&mut Self, Fill<'_>) -> bool) -> bool {
        if self.seen.contains(&temp) {
            return true;
        }
        self.seen.push(temp);
        let mut filled = false;
        for instr in self.flow.graph.blocks.iter().flat_map(|block| &block.statements) {
            let (target, fill) = match &instr.statement {
                Statement::Assign { target, value } | Statement::Adopt { target, value } => (target, Fill::Value(value)),
                Statement::Move { target, source } => (target, Fill::Moved(source)),
                Statement::Call { callee, args, result: Some(target), .. } => (target, Fill::Call(callee, args)),
                _ => continue,
            };
            if target.base != PlaceBase::Temp(temp) {
                continue;
            }
            if !target.projections.is_empty() || !holds(self, fill) {
                return false;
            }
            filled = true;
        }
        filled
    }

    /// True when one of the variables is moved at `between`.
    fn moved(&self, between: &BTreeSet<At>) -> bool {
        between.iter().any(|&(block, position)| match position {
            Position::Statement(at) => match &self.flow.graph.blocks[block].statements[at].statement {
                Statement::Move { source: place, .. } | Statement::MoveOut { place } => self.found.contains(&place.base),
                _ => false,
            },
            Position::Terminator => false,
        })
    }
}

/// What fills a temporary.
enum Fill<'v> {
    Value(&'v Value),
    Moved(&'v Place),
    Call(&'v str, &'v [Value]),
}
