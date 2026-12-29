//! Array arguments that a later argument of the call may change.
//!
//! The lowering copies such an argument into a temporary at its position, so the
//! call gets the values that the array had there. When the called function hands
//! out a view of the parameter, or its address, the caller's array has to be
//! what they name: then the temporary holds the address of the array instead, and
//! the call gets the array.
//!
//! The array can be gone before the call reads it, when it lies in a container
//! that a later argument grows. A parameter without a mode keeps the copy then,
//! which lives as long as the calling function; `borrow` and `take` name the array
//! itself, and so does every parameter of a call that runs on one path of an
//! expression only, unless the argument is a choice. Released versions did the
//! same.

use std::collections::{BTreeMap, BTreeSet};

use super::effects::Effects;
use super::flow::{self, Call, Flow};
use super::{can_name, contains, holds, holds_pointers, leaves, passes_storage, PassedArrays, Program};
use crate::ir::concrete::{self, for_each_operand, value_children, ConcreteBody, OperandSite, Position};
use crate::ir::{Function, Place, PlaceBase, Statement, TempId, Terminator, Value, ValueKind};
use crate::load::Loaded;
use crate::ops::{Mode, UnaryOp};
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{is_view, Ty, TyKind, TypeTable};

/// Finds the calls of the program that get an array itself.
///
/// The instances of a generic function are asked one by one: what the function
/// that a call reaches does with its parameter can differ.
pub(crate) fn passed(loaded: &Loaded, sema: &SemaOutput, output: &OwnershipOutput) -> PassedArrays {
    let mut found = PassedArrays::default();
    let open: Vec<bool> = output.functions.iter().map(|function| !copied(function).is_empty()).collect();
    let initializers: Vec<(&String, &Function)> = output.initializer_functions.iter().filter(|(_, function)| !copied(function).is_empty()).collect();
    if initializers.is_empty() && !open.contains(&true) {
        return found;
    }
    let Ok(bodies) = concrete::prepare(loaded, sema, output) else {
        return found;
    };
    let context = concrete::Context { types: &sema.table, lifted: output.monomorphization.lifted_specializations(), loaded: Some(loaded) };
    let program = Program::new(&context, &output.functions, &bodies, &sema.closures, &output.deleter_identities);
    let mut effects = Effects::new(&program, &|_, _| true);
    for body in bodies.bodies().iter().filter(|body| open[body.function()]) {
        let temps = arrays(&program, &mut effects, body, &output.functions[body.function()]);
        if !temps.is_empty() {
            found.functions.insert((body.function(), body.key().unwrap_or_default().to_owned()), temps);
        }
    }
    for (module, graph) in initializers {
        let Ok(body) = concrete::prepare_body(&sema.table, graph, &BTreeMap::new(), None) else {
            continue;
        };
        let temps = arrays(&program, &mut effects, &body, graph);
        if !temps.is_empty() {
            found.initializers.insert(module.clone(), temps);
        }
    }
    found
}

/// The temporaries of `graph` that hold the copy of an array and that a call
/// gets, each with the arrays that it may be a copy of: a choice stores the array
/// that it chose.
pub(crate) fn copied(graph: &Function) -> BTreeMap<TempId, Vec<&Value>> {
    let mut stored: BTreeMap<TempId, Vec<&Value>> = BTreeMap::new();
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
            PlaceBase::Temp(temp) if target.projections.is_empty() && value.ty.is_fixed_array() && names_an_array(value) => {
                stored.entry(temp).or_default().push(value);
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
    let mut reads: BTreeMap<TempId, usize> = BTreeMap::new();
    let mut passed: BTreeMap<TempId, usize> = BTreeMap::new();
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

/// True for the place of an array, or a choice between places.
fn names_an_array(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Index { .. } | ValueKind::Unary { op: UnaryOp::Deref, .. } => true,
        ValueKind::Conditional { then_value, else_value, .. } => names_an_array(then_value) && names_an_array(else_value),
        _ => false,
    }
}

/// The copies of one body that have to be the array itself.
fn arrays(program: &Program<'_, '_>, effects: &mut Effects<'_, '_, '_>, body: &ConcreteBody, graph: &Function) -> BTreeSet<TempId> {
    let flow = flow::followed(program, body, graph, None);
    let guarded = &crate::ir::origins::of(graph).guarded_copies;
    let mut found = BTreeSet::new();
    for (call, result) in flow.calls() {
        for (position, arg) in call.arguments().iter().enumerate() {
            let ValueKind::Temp(temp) = arg.kind else {
                continue;
            };
            let Some(copied) = flow.copied.get(&temp) else {
                continue;
            };
            let ty = flow.slots.value_type(arg);
            // An array of owners is lent, so no copy is wrong for it.
            let owners = !passes_storage(flow.types(), &ty);
            if !owners && !hands_out(&flow, &call, result.as_ref(), position, &ty) {
                continue;
            }
            // A choice with an arm outside this body was copied in every call.
            let chosen = copied.len() > 1 || copied.iter().any(|array| matches!(array.kind, ValueKind::Conditional { .. }));
            let own = !copied.iter().any(|array| lies_outside(&flow, array, &mut Vec::new()));
            let named = (own || !chosen) && (guarded.contains(&temp) || (!owners && matches!(mode(&flow, &call, position), Mode::Borrow | Mode::Take)));
            if named || !ends_early(&flow, effects, temp, copied, &call) {
                found.insert(temp);
            }
        }
    }
    found
}

/// The mode of the parameter that the argument at `position` stands for.
fn mode(flow: &Flow<'_, '_, '_>, call: &Call<'_>, position: usize) -> Mode {
    flow.modes(call).and_then(|modes| modes.get(position).copied()).unwrap_or(Mode::None)
}

/// True when a view of the parameter at `position`, of type `array`, or its
/// address outlives the call.
fn hands_out(flow: &Flow<'_, '_, '_>, call: &Call<'_>, result: Option<&Ty>, position: usize, array: &Ty) -> bool {
    let (program, types) = (flow.program, flow.types());
    if let Some(bodies) = flow.runs(call) {
        return bodies.into_iter().any(|body| {
            let used = program.of(body);
            // A body that changes the parameter hands out its own copy.
            program.graph(body).params.get(position).is_some_and(|param| !used.changes(&param.name) && (used.lets_out(&param.name) || used.exposes(&param.name)))
        });
    }
    // Only the types say what a function that is not known may do.
    let keeps = |ty: &Ty| (types.can_hold_ending_view(ty) || holds_pointers(types, ty)) && can_name(types, ty, array);
    let points = |ty: &Ty| holds(types, ty, &|part| matches!(&part.kind, TyKind::Raw(inner) if types.can_hold_ending_view(inner) && can_name(types, inner, array)));
    let takes_views = |(other, arg): (usize, &Value)| {
        let ty = flow.slots.value_type(arg);
        other != position && !ty.is_closure() && (points(&ty) || (mode(flow, call, other) == Mode::Borrow && !is_view(&ty) && keeps(&ty)))
    };
    result.is_some_and(keeps) || call.arguments().iter().enumerate().any(takes_views)
}

/// True when the array that `temp` was copied from may be gone or moved before
/// `call` is done with it.
fn ends_early(flow: &Flow<'_, '_, '_>, effects: &mut Effects<'_, '_, '_>, temp: TempId, arrays: &[&Value], call: &Call<'_>) -> bool {
    let mut roots = Vec::new();
    let mut outside = false;
    for array in arrays {
        outside |= lies_outside(flow, array, &mut roots);
    }
    let between = between(flow.graph, temp, &call.site);
    let taken = |call: &Call<'_>| {
        call.arguments().iter().enumerate().any(|(at, arg)| {
            mode(flow, call, at) == Mode::Take && !flow.types().duplicable(&flow.slots.value_type(arg)) && (outside || flow::place(arg).is_none_or(|place| roots.contains(&place.base)))
        })
    };
    let covers = |site: &OperandSite| between.contains(&(site.block, site.position));
    if flow.calls().iter().any(|(other, _)| covers(&other.site) && taken(other)) {
        return true;
    }
    let moves = |place: &Place| roots.contains(&place.base);
    let moved = between.iter().any(|&(block, position)| match position {
        Position::Statement(at) => matches!(&flow.graph.blocks[block].statements[at].statement, Statement::Move { source: place, .. } | Statement::MoveOut { place } if moves(place)),
        Position::Terminator => false,
    });
    moved || (outside && !stays_apart(flow, effects, arrays, &between))
}

/// True when nothing that runs at `between` can end the storage of `arrays`:
/// every call that may free something gets other variables than the ones that the
/// arrays lie in, and no pointer leads from one to the other.
fn stays_apart(flow: &Flow<'_, '_, '_>, effects: &mut Effects<'_, '_, '_>, arrays: &[&Value], between: &BTreeSet<(usize, Position)>) -> bool {
    let frees: Vec<(usize, Position)> = between.iter().copied().filter(|at| effects.part_frees(flow.body, flow.graph, &|block, position| (block, position) == *at)).collect();
    if frees.is_empty() {
        return true;
    }
    let mut storage = Sources::new(flow, true);
    if flow.types().global_types().any(|ty| leads_to_owner(flow.types(), ty)) || !arrays.iter().all(|array| storage.path(array)) {
        return false;
    }
    let calls = flow.calls();
    frees.into_iter().all(|at| {
        let mut here = calls.iter().filter(|(call, _)| (call.site.block, call.site.position) == at).peekable();
        here.peek().is_some()
            && here.all(|(call, _)| {
                let mut given = Sources::new(flow, false);
                call.args.iter().chain(call.receiver).all(|arg| given.value(arg)) && !given.found.iter().any(|base| storage.found.contains(base))
            })
    })
}

/// True when a value of type `ty` can lead to something that owns storage and is
/// not its own: a pointer, a lambda, or a view of owners.
fn leads_to_owner(types: &TypeTable, ty: &Ty) -> bool {
    contains(types, ty, &|ty| match &ty.kind {
        TyKind::Raw(inner) => !types.duplicable(inner) || holds_pointers(types, inner) || matches!(inner.kind, TyKind::Param(_) | TyKind::Unknown | TyKind::Void),
        TyKind::Closure(_) | TyKind::Func(_) | TyKind::Param(_) | TyKind::Unknown => true,
        TyKind::Array { element, .. } => ty.is_slice() && !types.duplicable(element),
        _ => false,
    })
}

/// The variables that values come from.
struct Sources<'s, 'f, 'p, 'a> {
    flow: &'s Flow<'f, 'p, 'a>,
    /// True to follow every view to the storage that it names; false to follow
    /// only what can end storage.
    storage: bool,
    seen: Vec<PlaceBase>,
    found: Vec<PlaceBase>,
}

impl<'s, 'f, 'p, 'a> Sources<'s, 'f, 'p, 'a> {
    fn new(flow: &'s Flow<'f, 'p, 'a>, storage: bool) -> Self {
        Self { flow, storage, seen: Vec::new(), found: Vec::new() }
    }

    /// True for a type whose values lead away from the variable that holds them.
    fn leads(&self, ty: &Ty) -> bool {
        let types = self.flow.types();
        leads_to_owner(types, ty) || (self.storage && (holds_pointers(types, ty) || types.can_hold_view(ty)))
    }

    /// Adds the variables that `value` comes from; false when they are not known.
    fn value(&mut self, value: &Value) -> bool {
        let ty = self.flow.slots.value_type(value);
        // A number, or a view that can end nothing.
        if self.flow.types().duplicable(&ty) && !self.leads(&ty) {
            return true;
        }
        self.path(value)
    }

    /// [`Self::value`] for the variable that the path `value` starts from.
    fn path(&mut self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => self.variable(&place.base),
            ValueKind::Temp(temp) => self.variable(&PlaceBase::Temp(*temp)),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } | ValueKind::Unary { operand: base, .. } | ValueKind::Cast { value: base, .. } | ValueKind::SliceView { source: base, .. } | ValueKind::RawView { pointer: base, .. } => self.path(base),
            ValueKind::Conditional { then_value, else_value, .. } => self.path(then_value) && self.path(else_value),
            _ => value_children(value).into_iter().all(|child| self.value(child)),
        }
    }

    fn variable(&mut self, base: &PlaceBase) -> bool {
        let base = match base {
            PlaceBase::DerefTemp { temp, .. } => PlaceBase::Temp(*temp),
            base => base.clone(),
        };
        if self.seen.contains(&base) {
            return true;
        }
        self.seen.push(base.clone());
        let leads = self.leads(&self.flow.slots.place_type(&Place { base: base.clone(), projections: Vec::new(), ty: Ty::unknown() }));
        match base {
            PlaceBase::Local(_) | PlaceBase::Param(_) | PlaceBase::Global(_) => self.found.push(base.clone()),
            PlaceBase::Temp(_) => {}
            _ => return false,
        }
        match base {
            PlaceBase::Temp(_) => self.filled(&base),
            _ if !leads => true,
            PlaceBase::Local(_) => self.filled(&base),
            // What the caller's views and pointers name is not known here.
            _ => false,
        }
    }

    /// Follows everything that is stored in the variable `base`.
    fn filled(&mut self, base: &PlaceBase) -> bool {
        let graph = self.flow.graph;
        let mut filled = false;
        for instr in graph.blocks.iter().flat_map(|block| &block.statements) {
            let known = match &instr.statement {
                Statement::Assign { target, value } | Statement::Adopt { target, value } if target.base == *base => self.value(value),
                Statement::Move { target, source } if target.base == *base => self.variable(&source.base),
                Statement::Call { args, receiver, result: Some(result), .. } if result.base == *base => args.iter().chain(receiver.as_deref()).all(|arg| self.value(arg)),
                _ => continue,
            };
            if !known {
                return false;
            }
            filled = true;
        }
        filled
    }
}

/// The statements and terminators that can run after `temp` was filled, up to
/// and with the call at `site`.
fn between(graph: &Function, temp: TempId, site: &OperandSite) -> BTreeSet<(usize, Position)> {
    let fills = |statement: &Statement| matches!(statement, Statement::Assign { target, .. } | Statement::Adopt { target, .. } if target.base == PlaceBase::Temp(temp));
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (block, node) in graph.blocks.iter().enumerate() {
        open.extend(node.statements.iter().position(|instr| fills(&instr.statement)).map(|at| (block, at + 1)));
    }
    let mut found = BTreeSet::new();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    while let Some((block, from)) = open.pop() {
        let node = &graph.blocks[block];
        let mut ends = false;
        for at in from..node.statements.len() {
            found.insert((block, Position::Statement(at)));
            if (site.block, site.position) == (block, Position::Statement(at)) || fills(&node.statements[at].statement) {
                ends = true;
                break;
            }
        }
        if ends {
            continue;
        }
        found.insert((block, Position::Terminator));
        if (site.block, site.position) == (block, Position::Terminator) {
            continue;
        }
        let next: Vec<usize> = match &node.terminator {
            Terminator::Goto(next) => vec![*next],
            Terminator::Branch { on_true, on_false, .. } => vec![*on_true, *on_false],
            Terminator::Switch { arms, default, .. } => arms.iter().map(|(_, block)| *block).chain([*default]).collect(),
            Terminator::Return { .. } | Terminator::Unreachable => Vec::new(),
        };
        open.extend(next.into_iter().filter(|block| seen.insert(*block)).map(|block| (block, 0)));
    }
    found
}

/// True when a view, a pointer or a container leads to the array that `value`
/// names. Adds the variables that `value` starts from to `roots`.
fn lies_outside(flow: &Flow<'_, '_, '_>, value: &Value, roots: &mut Vec<PlaceBase>) -> bool {
    match &value.kind {
        ValueKind::Place(place) => {
            roots.push(place.base.clone());
            matches!(place.base, PlaceBase::DerefTemp { .. }) || flow.crosses(place)
        }
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => lies_outside(flow, base, roots) || leaves(&flow.slots.value_type(base)),
        ValueKind::Conditional { then_value, else_value, .. } => {
            let outside = lies_outside(flow, then_value, roots);
            lies_outside(flow, else_value, roots) || outside
        }
        _ => true,
    }
}
