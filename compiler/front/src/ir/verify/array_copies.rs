//! The array parameters that a body has to copy, as the verifier derives them.
//!
//! C passes a fixed array as the address of the caller's storage, and a lend of
//! an array of duplicable elements binds a copy. The plan names the parameters
//! that the body copies when it is entered. This walk follows each path of the
//! body on its own and knows, at every statement, which variables hold a view of
//! which parameter and whether memory outside the body has been written. It
//! reports a parameter without a copy that is written, by its name, through a
//! view or pointer, or by a function that gets one and writes through it, a
//! parameter without a copy that is read after a write to other memory, and a
//! parameter with a copy whose view the body returns.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::{label, Invariant, Violation};
use crate::ir::actions::ActionPlan;
use crate::ir::concrete::{self, statement_operands, terminator_operands, value_children, ConcreteProgram, OperandSite, Origin, Position, Slots};
use crate::ir::{Function, Place, PlaceBase, Projection, Statement, Terminator, Value, ValueKind};
use crate::load::Loaded;
use crate::ops::UnaryOp;
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{is_view, CaptureMode, Ty, TyKind};

/// Checks the copies of every planned body.
pub(super) fn check(loaded: &Loaded, sema: &SemaOutput, ownership: &OwnershipOutput, program: &ConcreteProgram, plan: &ActionPlan) -> Result<(), Violation> {
    let context = concrete::Context { types: &sema.table, lifted: ownership.monomorphization.lifted_specializations(), loaded: Some(loaded) };
    let mut index = BTreeMap::new();
    for (at, body) in program.bodies().iter().enumerate() {
        if let Origin::Declared { module, name } | Origin::Instance { module, name, .. } = body.origin() {
            index.entry((module.as_str(), name.as_str(), body.key().unwrap_or_default().to_owned())).or_insert(at);
        }
    }
    let mut writers: BTreeMap<usize, bool> = BTreeMap::new();
    for (at, (body, planned)) in program.bodies().iter().zip(plan.bodies()).enumerate() {
        let graph = &ownership.functions[body.function()];
        let arrays: BTreeMap<&str, bool> = graph
            .params
            .iter()
            .zip(body.param_types())
            .enumerate()
            .filter(|(_, (_, ty))| ty.is_fixed_array() && sema.table.duplicable(ty))
            .map(|(position, (param, _))| (param.name.as_str(), planned.copied_parameters().contains(&position)))
            .collect();
        if arrays.is_empty() {
            continue;
        }
        let mut walk = Walk { loaded, sema, ownership, program, context: &context, index: &index, writers: &mut writers };
        let slots = concrete::slots_of(body, &context, graph);
        let elementwise = elementwise(graph, &slots);
        let body = Body { at, graph, slots, arrays, elementwise };
        walk.body(&body)?;
    }
    Ok(())
}

/// The body that is walked.
struct Body<'b, 'a> {
    at: usize,
    graph: &'b Function,
    slots: Slots<'a, 'b>,
    /// Each array parameter, with whether the plan copies it.
    arrays: BTreeMap<&'b str, bool>,
    /// The parameters that the body only reads by the element. No view can name
    /// one of them, so nothing but a copy keeps its values.
    elementwise: BTreeSet<String>,
}

/// What is known where a path stands.
#[derive(Clone, Default, PartialEq)]
struct Known {
    /// True once memory outside the body may have been written.
    written: bool,
    /// The parameters that the view or pointer in a variable names.
    views: BTreeMap<String, BTreeSet<String>>,
}

impl Known {
    /// Adds what another path knows; true when something is new.
    fn join(&mut self, other: &Known) -> bool {
        let before = self.clone();
        self.written |= other.written;
        for (variable, names) in &other.views {
            self.views.entry(variable.clone()).or_default().extend(names.iter().cloned());
        }
        *self != before
    }
}

struct Walk<'w, 'a> {
    loaded: &'w Loaded,
    sema: &'w SemaOutput,
    ownership: &'w OwnershipOutput,
    program: &'w ConcreteProgram,
    context: &'w concrete::Context<'a>,
    index: &'w BTreeMap<(&'w str, &'w str, String), usize>,
    writers: &'w mut BTreeMap<usize, bool>,
}

/// The variable a place is rooted at, unless it is a parameter or outside the
/// body.
fn variable(base: &PlaceBase) -> Option<String> {
    match base {
        PlaceBase::Local(name) => Some(name.clone()),
        PlaceBase::Temp(temp) => Some(format!("${temp}")),
        _ => None,
    }
}

/// The place that an expression names, with the values that select in it.
fn place(value: &Value) -> Option<Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.clone()),
        ValueKind::Temp(temp) => Some(Place { base: PlaceBase::Temp(*temp), projections: Vec::new(), ty: value.ty.clone() }),
        ValueKind::Member { base, name } => {
            let mut found = place(base)?;
            found.projections.push(Projection::Field(name.clone()));
            found.ty = value.ty.clone();
            Some(found)
        }
        ValueKind::Index { base, .. } => {
            let mut found = place(base)?;
            found.projections.push(Projection::Element(None));
            found.ty = value.ty.clone();
            Some(found)
        }
        _ => None,
    }
}

/// The pointer or view that an object which is no named place lies behind.
fn pointer_of(value: &Value) -> &Value {
    match &value.kind {
        ValueKind::Unary { op: UnaryOp::Deref, operand } => operand,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => pointer_of(base),
        _ => value,
    }
}

impl<'w, 'a> Walk<'w, 'a> {
    fn body(&mut self, body: &Body<'_, 'a>) -> Result<(), Violation> {
        let mut at_entry: BTreeMap<usize, Known> = BTreeMap::from([(body.graph.entry, Known::default())]);
        let mut open = vec![body.graph.entry];
        while let Some(block) = open.pop() {
            let mut known = at_entry[&block].clone();
            let node = &body.graph.blocks[block];
            for (index, instr) in node.statements.iter().enumerate() {
                self.statement(body, &instr.statement, block, index, &mut known).map_err(|()| self.violation(body, format!("block {block} statement {index}")))?;
            }
            self.terminator(body, &node.terminator, block, &mut known).map_err(|()| self.violation(body, format!("block {block} terminator")))?;
            for next in successors(&node.terminator) {
                let grew = match at_entry.get_mut(&next) {
                    Some(before) => before.join(&known),
                    None => at_entry.insert(next, known.clone()).is_none(),
                };
                if grew && !open.contains(&next) {
                    open.push(next);
                }
            }
        }
        Ok(())
    }

    fn violation(&self, body: &Body<'_, '_>, position: String) -> Violation {
        Violation { invariant: Invariant::UncopiedArray, function: label(&self.program.bodies()[body.at]), position }
    }

    fn statement(&mut self, body: &Body<'_, 'a>, statement: &Statement, block: usize, index: usize, known: &mut Known) -> Result<(), ()> {
        // The length of the array decides a bounds check, not its elements.
        if matches!(statement, Statement::Check { .. }) {
            return Ok(());
        }
        let site = OperandSite { block, position: Position::Statement(index), path: Vec::new() };
        let store = matches!(statement, Statement::StorePointer { .. });
        for (at, value) in statement_operands(statement).into_iter().enumerate() {
            let mut site = site.clone();
            site.path.push(at as u32);
            match &value.kind {
                // The destination of the store is no pointer that stays.
                ValueKind::Unary { op: UnaryOp::AddressOf, operand } if store && at == 0 => match place(operand) {
                    Some(target) => self.write(body, Some(&target), known)?,
                    None => {
                        self.changed(body, &self.views(body, pointer_of(operand), known, None))?;
                        known.written = true;
                    }
                },
                _ => self.value(body, value, &site, known)?,
            }
        }
        match statement {
            Statement::Assign { target, value } | Statement::Adopt { target, value } => {
                self.write(body, Some(target), known)?;
                let mut whole = site.clone();
                whole.path.push(0);
                self.fill(body, target, self.views(body, value, known, Some(&whole)), known);
            }
            Statement::Move { target, source } => {
                self.read(body, source, known)?;
                self.write(body, Some(target), known)?;
                let moved = self.views(body, &Value::place(source.clone()), known, None);
                self.fill(body, target, moved, known);
            }
            Statement::StorePointer { pointer, .. } if !matches!(pointer.kind, ValueKind::Unary { op: UnaryOp::AddressOf, .. }) => {
                self.changed(body, &self.views(body, pointer, known, None))?;
                known.written = true;
            }
            Statement::Call { callee, args, receiver, result, .. } => {
                self.call(body, callee, args, receiver.as_deref(), &site, known)?;
                if let Some(result) = result {
                    self.write(body, Some(result), known)?;
                    let views = if is_view(&body.slots.place_type(result)) { self.passed(body, callee, args, known, Some(&site)) } else { BTreeSet::new() };
                    self.fill(body, result, views, known);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn terminator(&mut self, body: &Body<'_, 'a>, terminator: &Terminator, block: usize, known: &mut Known) -> Result<(), ()> {
        for (at, value) in terminator_operands(terminator).into_iter().enumerate() {
            self.value(body, value, &OperandSite { block, position: Position::Terminator, path: vec![at as u32] }, known)?;
        }
        if let Terminator::Return { value: Some(value), .. } = terminator {
            let slice = body.slots.value_type(value).is_slice();
            let site = OperandSite { block, position: Position::Terminator, path: vec![0] };
            if slice && self.views(body, value, known, Some(&site)).iter().any(|name| body.arrays.get(name.as_str()) == Some(&true)) {
                return Err(());
            }
        }
        Ok(())
    }

    /// Follows the evaluation of `value`.
    fn value(&mut self, body: &Body<'_, 'a>, value: &Value, site: &OperandSite, known: &mut Known) -> Result<(), ()> {
        if let ValueKind::Place(place) = &value.kind {
            self.read(body, place, known)?;
        }
        let captures = match &value.kind {
            ValueKind::Call { callee, .. } => callee.strip_prefix("$cl_closure__").and_then(|site| site.parse::<usize>().ok()),
            _ => None,
        };
        for (at, child) in value_children(value).into_iter().enumerate() {
            let mut site = site.clone();
            site.path.push(at as u32);
            match (&child.kind, captures) {
                // The mode of the capture says what the lambda may do with it.
                (ValueKind::Unary { op: UnaryOp::AddressOf, operand }, Some(lambda)) => {
                    let capture = self.sema.closures.get(&lambda).and_then(|closure| closure.captures.get(at));
                    if capture.is_some_and(|capture| capture.mode == CaptureMode::WriteBorrow && self.lambda_stores(lambda, &capture.name)) {
                        self.write(body, place(operand).as_ref(), known)?;
                    }
                }
                _ => self.value(body, child, &site, known)?,
            }
        }
        match &value.kind {
            ValueKind::Unary { op, operand } if op.is_update() => self.write(body, place(operand).as_ref(), known)?,
            ValueKind::Call { callee, args, receiver, .. } => self.call(body, callee, args, receiver.as_deref(), site, known)?,
            _ => {}
        }
        Ok(())
    }

    /// Reports the read of an uncopied parameter after a write elsewhere.
    fn read(&self, body: &Body<'_, '_>, place: &Place, known: &Known) -> Result<(), ()> {
        let uncopied = matches!(&place.base, PlaceBase::Param(name) if body.arrays.get(name.as_str()) == Some(&false) && body.elementwise.contains(name));
        if known.written && uncopied {
            return Err(());
        }
        Ok(())
    }

    /// Follows the call of `callee` once its operands are evaluated.
    fn call(&mut self, body: &Body<'_, 'a>, callee: &str, args: &[Value], receiver: Option<&Value>, site: &OperandSite, known: &mut Known) -> Result<(), ()> {
        if let Some(called) = self.callee(body.at, body.graph, callee, site).filter(|_| receiver.is_none()) {
            for (position, arg) in args.iter().enumerate() {
                if body.slots.value_type(arg).is_slice() && self.stores_through(called, position) {
                    self.changed(body, &self.views(body, arg, known, Some(site)))?;
                }
            }
        }
        known.written |= self.call_writes(body.at, body.graph, callee, receiver.is_some(), site);
        Ok(())
    }

    /// Reports a write to an uncopied parameter through `target`.
    fn write(&mut self, body: &Body<'_, 'a>, target: Option<&Place>, known: &mut Known) -> Result<(), ()> {
        let Some(target) = target else {
            return Ok(());
        };
        let crosses = self.crosses(body, target);
        match (&target.base, crosses) {
            (PlaceBase::Param(name), false) => self.changed(body, &BTreeSet::from([name.clone()]))?,
            // The element that a loop names.
            (PlaceBase::DerefTemp { temp, .. }, _) => {
                let views = known.views.get(&format!("${temp}")).cloned().unwrap_or_default();
                self.changed(body, &views)?;
            }
            (base, true) => {
                let views = variable(base).and_then(|name| known.views.get(&name)).cloned().unwrap_or_default();
                self.changed(body, &views)?;
            }
            _ => {}
        }
        known.written |= writes_outside(&body.slots, target);
        Ok(())
    }

    /// Reports a parameter in `names` that the plan does not copy.
    fn changed(&self, body: &Body<'_, '_>, names: &BTreeSet<String>) -> Result<(), ()> {
        if names.iter().any(|name| body.arrays.get(name.as_str()) == Some(&false)) {
            return Err(());
        }
        Ok(())
    }

    /// Records the views that `target` holds from here on.
    fn fill(&self, body: &Body<'_, '_>, target: &Place, views: BTreeSet<String>, known: &mut Known) {
        let Some(name) = variable(&target.base).filter(|_| !self.crosses(body, target)) else {
            return;
        };
        if target.projections.is_empty() {
            known.views.insert(name, views);
        } else {
            known.views.entry(name).or_default().extend(views);
        }
    }

    /// The parameters that the slice or pointer `value`, which stands at `site`,
    /// names.
    fn views(&self, body: &Body<'_, '_>, value: &Value, known: &Known, site: Option<&OperandSite>) -> BTreeSet<String> {
        let named = |value: &Value| match place(value).filter(|place| !self.crosses(body, place)).map(|place| place.base) {
            Some(PlaceBase::Param(name)) if body.arrays.contains_key(name.as_str()) => BTreeSet::from([name]),
            _ => BTreeSet::new(),
        };
        let ty = body.slots.value_type(value);
        match &value.kind {
            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => named(operand),
            _ if !ty.is_slice() && !matches!(ty.kind, TyKind::Raw(_)) => BTreeSet::new(),
            ValueKind::SliceView { source, .. } if body.slots.value_type(source).is_fixed_array() => named(source),
            ValueKind::SliceView { source, .. } => self.views(body, source, known, None),
            ValueKind::RawView { pointer, .. } => self.views(body, pointer, known, None),
            ValueKind::Conditional { then_value, else_value, .. } => {
                let mut names = self.views(body, then_value, known, None);
                names.extend(self.views(body, else_value, known, None));
                names
            }
            ValueKind::Call { callee, args, .. } => self.passed(body, callee, args, known, site),
            _ => place(value).and_then(|place| variable(&place.base)).and_then(|name| known.views.get(&name)).cloned().unwrap_or_default(),
        }
    }

    /// The parameters that the result of a call names: those that the function
    /// itself returns a view of.
    fn passed(&self, body: &Body<'_, '_>, callee: &str, args: &[Value], known: &Known, site: Option<&OperandSite>) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let Some(called) = site.and_then(|site| self.callee(body.at, body.graph, callee, site)) else {
            return names;
        };
        for (_, arg) in args.iter().enumerate().filter(|(position, _)| self.returns_view_of(called, *position)) {
            names.extend(self.views(body, arg, known, None));
            if let Some(Place { base: PlaceBase::Param(name), .. }) = place(arg).filter(|_| body.slots.value_type(arg).is_fixed_array()) {
                names.insert(name);
            }
        }
        names
    }

    /// The body that a call reaches when the name is a declared function's.
    fn callee(&self, at: usize, graph: &Function, callee: &str, site: &OperandSite) -> Option<usize> {
        let bound = graph.params.iter().any(|param| param.name == callee) || graph.locals.iter().any(|local| local.name == callee);
        let key = self.program.bodies()[at].call_type_args(site).map(concrete::instance_key).unwrap_or_default();
        let (module, decl) = concrete::resolve_callee(self.loaded, &graph.module, callee).filter(|_| !bound)?;
        self.index.get(&(module.name.as_str(), decl.name.as_str(), key)).copied()
    }

    /// True when the body at `at` stores an element through the slice that its
    /// parameter at `position` is.
    fn stores_through(&self, at: usize, position: usize) -> bool {
        let body = &self.program.bodies()[at];
        let graph = &self.ownership.functions[body.function()];
        let slots = concrete::slots_of(body, self.context, graph);
        let Some(param) = graph.params.get(position) else {
            return false;
        };
        stores_to(graph, |target| target.base == PlaceBase::Param(param.name.clone()) && crosses(&slots, target))
    }

    /// True when the body at `at` returns its parameter at `position`, or a part
    /// of it.
    fn returns_view_of(&self, at: usize, position: usize) -> bool {
        let graph = &self.ownership.functions[self.program.bodies()[at].function()];
        let named = |value: &Value| matches!((place(value), graph.params.get(position)), (Some(place), Some(param)) if place.projections.is_empty() && place.base == PlaceBase::Param(param.name.clone()));
        graph.blocks.iter().any(|block| match &block.terminator {
            Terminator::Return { value: Some(value), .. } => named(value) || matches!(&value.kind, ValueKind::SliceView { source, .. } if named(source)),
            _ => false,
        })
    }

    /// True when the lambda written at `site` stores into the array `name` that
    /// it captured by its address.
    fn lambda_stores(&self, site: usize, name: &str) -> bool {
        self.ownership.functions.iter().filter(|graph| graph.lambda_site == Some(site)).any(|graph| {
            stores_to(graph, |target| matches!(&target.base, PlaceBase::EnvField { field, by_pointer: true, .. } if field == name))
        })
    }

    /// True when `place` lies behind a pointer or a view.
    fn crosses(&self, body: &Body<'_, '_>, place: &Place) -> bool {
        crosses(&body.slots, place)
    }

    /// True when the call at `site` writes memory outside its caller.
    fn call_writes(&mut self, at: usize, graph: &Function, callee: &str, receiver: bool, site: &OperandSite) -> bool {
        if receiver || callee.starts_with('$') {
            return receiver;
        }
        if let Some(param) = graph.params.iter().position(|param| param.name == callee) {
            // A lambda is not followed; any function can stand behind a pointer.
            return matches!(self.program.bodies()[at].param_types()[param].kind, TyKind::Func(_));
        }
        if concrete::names_ffi(self.loaded, &graph.module, callee) {
            return self.loaded.module(&graph.module).is_some_and(|module| !module.embedded);
        }
        self.callee(at, graph, callee, site).is_some_and(|callee| self.body_writes(callee))
    }

    /// True when the body at `at`, or one that it calls, writes memory that is
    /// not its own.
    fn body_writes(&mut self, at: usize) -> bool {
        if let Some(&known) = self.writers.get(&at) {
            return known;
        }
        // A cycle of calls can hide a write from this answer, never invent one.
        self.writers.insert(at, false);
        let body = &self.program.bodies()[at];
        let graph = &self.ownership.functions[body.function()];
        let slots = concrete::slots_of(body, self.context, graph);
        let mut writes = false;
        let mut calls: Vec<(OperandSite, String, bool)> = Vec::new();
        for (block, node) in graph.blocks.iter().enumerate() {
            for (index, instr) in node.statements.iter().enumerate() {
                writes |= match &instr.statement {
                    Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Move { target, .. } => writes_outside(&slots, target),
                    Statement::StorePointer { pointer, .. } => match &pointer.kind {
                        ValueKind::Unary { op: UnaryOp::AddressOf, operand } => place(operand).is_none(),
                        _ => true,
                    },
                    Statement::Call { callee, receiver, .. } => {
                        calls.push((OperandSite { block, position: Position::Statement(index), path: Vec::new() }, callee.clone(), receiver.is_some()));
                        false
                    }
                    _ => false,
                };
            }
        }
        concrete::for_each_operand(graph, |site, value| {
            if let ValueKind::Call { callee, receiver, .. } = &value.kind {
                calls.push((site.clone(), callee.clone(), receiver.is_some()));
            }
        });
        writes = writes || calls.into_iter().any(|(site, callee, receiver)| self.call_writes(at, graph, &callee, receiver, &site));
        self.writers.insert(at, writes);
        writes
    }
}

/// True when `place` lies behind a pointer or a view.
fn crosses(slots: &Slots<'_, '_>, place: &Place) -> bool {
    (0..place.projections.len()).any(|steps| {
        let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
        let ty = slots.place_type(&before);
        matches!(ty.kind, TyKind::Raw(_)) || ty.is_slice()
    })
}

/// True when a store to `target` writes an element or an array outside the
/// body.
fn writes_outside(slots: &Slots<'_, '_>, target: &Place) -> bool {
    let element = target.projections.iter().any(|projection| !matches!(projection, Projection::Field(_)));
    crosses(slots, target)
        || match &target.base {
            PlaceBase::Global(_) => element || slots.place_type(target).is_fixed_array(),
            // The element of a loop over a slice.
            PlaceBase::DerefTemp { temp, .. } => slots.function.blocks.iter().flat_map(|block| &block.statements).any(|instr| match &instr.statement {
                Statement::Assign { target, value } if target.base == PlaceBase::Temp(*temp) => match &value.kind {
                    ValueKind::Unary { op: UnaryOp::AddressOf, operand } => place(operand).is_some_and(|element| crosses(slots, &element)),
                    _ => false,
                },
                _ => false,
            }),
            _ => false,
        }
}

/// The parameters that `graph` only names to read one element.
fn elementwise(graph: &Function, slots: &Slots<'_, '_>) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = graph.params.iter().map(|param| param.name.clone()).collect();
    // A place whose element is read or checked is not read as a whole.
    let checks = graph.blocks.iter().flat_map(|block| &block.statements).filter(|instr| matches!(instr.statement, Statement::Check { .. }));
    let mut bases: HashSet<*const Value> = checks.flat_map(|instr| statement_operands(&instr.statement)).map(|value| value as *const Value).collect();
    concrete::for_each_operand(graph, |_, value| {
        if let ValueKind::Member { base, .. } | ValueKind::Index { base, .. } | ValueKind::Len { value: base, .. } = &value.kind {
            bases.insert(&**base);
        }
        let named = match &value.kind {
            ValueKind::SliceView { source, .. } => Some(&**source),
            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => Some(&**operand),
            _ => (!bases.contains(&(value as *const Value)) && slots.value_type(value).is_fixed_array()).then_some(value),
        };
        if let Some(PlaceBase::Param(name)) = named.and_then(place).map(|place| place.base) {
            names.remove(&name);
        }
    });
    names
}

/// True when a statement of `graph` stores to a place that satisfies `found`.
fn stores_to(graph: &Function, found: impl Fn(&Place) -> bool) -> bool {
    graph.blocks.iter().flat_map(|block| &block.statements).any(|instr| match &instr.statement {
        Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Move { target, .. } => found(target),
        _ => false,
    })
}

/// The blocks that can follow a terminator.
fn successors(terminator: &Terminator) -> Vec<usize> {
    match terminator {
        Terminator::Goto(next) => vec![*next],
        Terminator::Branch { on_true, on_false, .. } => vec![*on_true, *on_false],
        Terminator::Switch { arms, default, .. } => arms.iter().map(|(_, next)| *next).chain(std::iter::once(*default)).collect(),
        Terminator::Return { .. } | Terminator::Unreachable => Vec::new(),
    }
}
