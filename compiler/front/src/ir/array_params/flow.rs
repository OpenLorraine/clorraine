//! Which storage the views and pointers of a body name, wherever they are kept.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::{add, arguments, can_name, holds, holds_pointers, leaves, passes_storage, ArrayUse, Outer, Program, Root};
use crate::ir::concrete::{self, for_each_operand, value_children, ConcreteBody, OperandSite, Position, Slots};
use crate::ir::{Function, Place, PlaceBase, Projection, Statement, TempId, Terminator, Value, ValueKind};
use crate::ops::{Mode, UnaryOp};
use crate::span::Span;
use crate::types::{Ty, TyKind, TypeTable};

/// Which storage the views and pointers of a body may name.
pub(super) struct Flow<'f, 'p, 'a> {
    pub(super) program: &'f Program<'p, 'a>,
    pub(super) body: &'f ConcreteBody,
    pub(super) graph: &'f Function,
    pub(super) slots: Slots<'a, 'f>,
    /// What the values in each variable and temporary name.
    held: Vec<(PlaceBase, Vec<Root>)>,
    /// What the values name that were stored through a pointer into the body's
    /// own variables.
    through: Vec<Root>,
    /// The variables whose address the body takes or that it makes a slice of.
    addressed: Vec<PlaceBase>,
    /// The site of each call inside a value, by the value's address.
    sites: BTreeMap<usize, OperandSite>,
    /// The copies of arrays that stand for their array, each with the array.
    pub(super) copied: BTreeMap<TempId, &'f Value>,
    pub(super) found: ArrayUse,
}

/// Asks one body, with the present answers of those that it calls.
pub(super) fn of(program: &Program<'_, '_>, at: usize) -> ArrayUse {
    let body = program.body(at);
    let mut flow = followed(program, body, program.graph(at), program.passed.map(|passed| passed.of(body)));
    flow.write();
    flow.found
}

/// The body with everything that its views and pointers name. `passed` has the
/// copies that stand for their array; all of them may while that is open.
pub(super) fn followed<'f, 'p, 'a>(program: &'f Program<'p, 'a>, body: &'f ConcreteBody, graph: &'f Function, passed: Option<BTreeSet<TempId>>) -> Flow<'f, 'p, 'a> {
    let mut copied = if passed.as_ref().is_some_and(BTreeSet::is_empty) { BTreeMap::new() } else { arguments::copied(graph) };
    copied.retain(|temp, _| passed.as_ref().is_none_or(|passed| passed.contains(temp)));
    let mut flow = Flow {
        program,
        body,
        graph,
        slots: concrete::slots_of(body, program.context, graph),
        held: Vec::new(),
        through: Vec::new(),
        addressed: shared_variables(graph),
        sites: BTreeMap::new(),
        copied,
        found: ArrayUse::default(),
    };
    for_each_operand(graph, |site, value| {
        if matches!(value.kind, ValueKind::Call { .. }) {
            flow.sites.insert(std::ptr::from_ref(value) as usize, site.clone());
        }
    });
    while flow.follow() {}
    flow
}

/// The place that an expression names; an index may select any element.
pub(super) fn place(value: &Value) -> Option<Place> {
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

/// One call, as a statement or inside a value.
pub(super) struct Call<'v> {
    pub(super) callee: &'v str,
    pub(super) args: &'v [Value],
    pub(super) receiver: Option<&'v Value>,
    pub(super) site: OperandSite,
    pub(super) span: Span,
}

impl<'v> Call<'v> {
    /// The arguments that stand for the parameters: a closure is the first
    /// argument of its own call.
    pub(super) fn arguments(&self) -> &'v [Value] {
        if self.callee == "$cl_closure_call__" { self.args.get(1..).unwrap_or_default() } else { self.args }
    }

    /// The site of the lambda that the call makes.
    pub(super) fn makes(&self) -> Option<usize> {
        self.callee.strip_prefix("$cl_closure__")?.parse().ok()
    }
}

/// Where a body stores a value that its caller can find.
#[derive(Clone, Copy, PartialEq)]
enum Holder {
    /// In something that the caller lent.
    Lent,
    /// In a variable of the module, or behind one.
    Module,
    /// Behind another pointer, or in what a lambda captured.
    Other,
}

/// Which arguments of a call reach something.
type Reaches<'r> = &'r dyn Fn(&ArrayUse) -> &[Root];

impl<'f> Flow<'f, '_, '_> {
    /// Follows every store once; true when something may name more than before.
    fn follow(&mut self) -> bool {
        let graph = self.graph;
        let mut grew = false;
        for (block, node) in graph.blocks.iter().enumerate() {
            for (at, instr) in node.statements.iter().enumerate() {
                match &instr.statement {
                    Statement::Assign { target, value } | Statement::Adopt { target, value } => {
                        let names = self.names(value);
                        grew |= self.keep(target, names, &self.slots.value_type(value), instr.span);
                    }
                    Statement::Move { target, source } => {
                        let names = self.place_names(source);
                        grew |= self.keep(target, names, &self.slots.place_type(source), instr.span);
                    }
                    Statement::StorePointer { pointer, value } => {
                        let names = self.names(value);
                        let ty = self.slots.value_type(value);
                        grew |= match &pointer.kind {
                            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => match place(operand) {
                                Some(target) => self.keep(&target, names, &ty, instr.span),
                                None => self.let_out(names, &ty, instr.span, Holder::Other),
                            },
                            _ => match place(pointer).map(|pointer| pointer.base) {
                                Some(base) if self.aims_inside(&base) => add(&mut self.through, names),
                                Some(PlaceBase::Global(_)) => self.let_out(names, &ty, instr.span, Holder::Module),
                                _ => self.let_out(names, &ty, instr.span, Holder::Other),
                            },
                        };
                    }
                    Statement::Call { callee, args, receiver, result, .. } => {
                        let site = OperandSite { block, position: Position::Statement(at), path: Vec::new() };
                        let call = Call { callee, args, receiver: receiver.as_deref(), site, span: instr.span };
                        if let Some(result) = result {
                            let ty = self.slots.place_type(result);
                            let names = self.result_names(&call, &ty);
                            grew |= self.keep(result, names, &ty, instr.span);
                        }
                        grew |= self.pass(&call);
                    }
                    _ => {}
                }
            }
            if let Terminator::Return { value: Some(value), .. } = &node.terminator {
                let names = self.names(value);
                let ty = self.slots.value_type(value);
                grew |= self.leave(&names, &ty, node.terminator_span);
                if holds_pointers(self.types(), &ty) {
                    grew |= add(&mut self.found.exposed, names.clone());
                }
                grew |= add(&mut self.found.returned, names);
            }
        }
        for (call, _) in self.nested_calls() {
            grew |= self.pass(&call);
        }
        grew
    }

    /// The calls inside values, each with the value that it is.
    pub(super) fn nested_calls(&self) -> Vec<(Call<'f>, &'f Value)> {
        let graph = self.graph;
        let mut calls = Vec::new();
        for_each_operand(graph, |site, value| {
            if let ValueKind::Call { callee, args, receiver, .. } = &value.kind {
                calls.push((Call { callee, args, receiver: receiver.as_deref(), site: site.clone(), span: span_of(graph, site) }, value));
            }
        });
        calls
    }

    /// Every call, each with the type of its result when it has one.
    pub(super) fn calls(&self) -> Vec<(Call<'f>, Option<Ty>)> {
        let mut calls = Vec::new();
        for (block, node) in self.graph.blocks.iter().enumerate() {
            for (at, instr) in node.statements.iter().enumerate() {
                if let Statement::Call { callee, args, receiver, result, .. } = &instr.statement {
                    let site = OperandSite { block, position: Position::Statement(at), path: Vec::new() };
                    calls.push((Call { callee, args, receiver: receiver.as_deref(), site, span: instr.span }, result.as_ref().map(|result| self.slots.place_type(result))));
                }
            }
        }
        calls.extend(self.nested_calls().into_iter().map(|(call, value)| (call, Some(self.slots.value_type(value)))));
        calls
    }

    /// Records that `target` holds a value of `ty` that names `names`.
    fn keep(&mut self, target: &Place, names: Vec<Root>, ty: &Ty, span: Span) -> bool {
        if names.is_empty() {
            return false;
        }
        let own = match &target.base {
            PlaceBase::Local(_) | PlaceBase::Temp(_) => true,
            // A copied array is the body's own, whatever its mode.
            PlaceBase::Param(name) => self.array(&target.base).is_some() || self.graph.params.iter().any(|param| param.name == *name && param.mode != Mode::Borrow),
            PlaceBase::EnvField { by_pointer, .. } => !by_pointer,
            _ => false,
        };
        if own && !self.crosses(target) {
            return self.hold(&target.base, names);
        }
        if self.aims_inside(&target.base) {
            return add(&mut self.through, names);
        }
        // A container that the caller lent also hands out what it holds here.
        let behind = self.held_by(&target.base);
        let holder = match target.base {
            PlaceBase::Global(_) => Holder::Module,
            _ if !behind.is_empty() && behind.iter().all(from_caller) => Holder::Lent,
            _ => Holder::Other,
        };
        let grew = self.hold(&target.base, names.clone());
        self.let_out(names, ty, span, holder) || grew
    }

    /// Records that a value of `ty` that names `names` is stored where the
    /// caller finds it.
    fn let_out(&mut self, names: Vec<Root>, ty: &Ty, span: Span, holder: Holder) -> bool {
        if names.is_empty() {
            return false;
        }
        let mut grew = self.leave(&names, ty, span);
        if holds_pointers(self.types(), ty) {
            grew |= add(&mut self.found.exposed, names.clone());
        }
        self.store_in(holder, names) || grew
    }

    /// Records that what names `names` is stored in what `holder` says.
    fn store_in(&mut self, holder: Holder, names: Vec<Root>) -> bool {
        if holder == Holder::Lent {
            return add(&mut self.found.stored, names);
        }
        let mut grew = add(&mut self.found.outlives, names.clone());
        if holder == Holder::Module {
            grew |= add(&mut self.found.lasting, names.clone());
        }
        add(&mut self.found.hidden, names) || grew
    }

    /// Records the array parameters that a view of `ty` names which leaves the
    /// body.
    fn leave(&mut self, names: &[Root], ty: &Ty, span: Span) -> bool {
        self.types().can_hold_ending_view(ty) && self.leave_as_view(names, span)
    }

    /// [`Self::leave`] for a view that a called function or a lambda makes.
    fn leave_as_view(&mut self, names: &[Root], span: Span) -> bool {
        let params = names.iter().filter_map(|root| match root {
            Root::Array(Outer::Param(name)) => Some((name.clone(), span)),
            _ => None,
        });
        add(&mut self.found.leaving, params.collect())
    }

    /// Records that the variable `base` holds what names `names`.
    fn hold(&mut self, base: &PlaceBase, names: Vec<Root>) -> bool {
        match self.held.iter().position(|(known, _)| known == base) {
            Some(at) => add(&mut self.held[at].1, names),
            None => {
                self.held.push((base.clone(), names));
                true
            }
        }
    }

    /// Records what a call puts into the containers that it is lent.
    fn pass(&mut self, call: &Call<'_>) -> bool {
        if let Some(site) = call.makes() {
            return self.pass_captured(site, call);
        }
        let args = call.arguments();
        let mut grew = false;
        if self.runs(call).is_some() {
            for (at, root) in self.reached(call, &|used| &used.hidden) {
                let pointer = matches!(self.slots.value_type(&args[at]).kind, TyKind::Raw(_));
                grew |= if pointer { add(&mut self.found.exposed, vec![root.clone()]) } else { self.leave_as_view(std::slice::from_ref(&root), call.span) };
                grew |= add(&mut self.found.hidden, vec![root]);
            }
            let lasting = self.reached(call, &|used| &used.lasting).into_iter().map(|(_, root)| root).collect();
            grew |= add(&mut self.found.lasting, lasting);
        }
        let container = |arg: &Value| {
            let ty = self.slots.value_type(arg);
            let holder = match &ty.kind {
                TyKind::Closure(_) => false,
                TyKind::Raw(inner) => self.names_things(inner),
                TyKind::Array { element, .. } if ty.is_slice() => self.names_things(element),
                _ => !crate::types::is_view(&ty) && self.names_things(&ty),
            };
            holder.then(|| (place(arg), ty))
        };
        let containers: Vec<(usize, Option<Place>, Ty)> = args.iter().enumerate().filter_map(|(at, arg)| container(arg).map(|(place, ty)| (at, place, ty))).collect();
        if containers.is_empty() || args.len() < 2 {
            return grew;
        }
        let modes = self.modes(call);
        let stored = self.reached(call, &|used| &used.stored);
        for (at, target, ty) in containers {
            let names: Vec<Root> = stored.iter().filter(|(other, _)| *other != at).map(|(_, root)| root.clone()).collect();
            if ty.is_slice() || matches!(ty.kind, TyKind::Raw(_)) {
                grew |= self.store_behind(&args[at], names, call.span);
                continue;
            }
            if modes.as_ref().is_some_and(|modes| modes.get(at) != Some(&Mode::Borrow)) {
                continue;
            }
            grew |= match target {
                Some(target) => self.keep(&target, names, &ty, call.span),
                // A container behind a pointer.
                None => self.let_out(names, &ty, call.span, Holder::Other),
            };
        }
        grew
    }

    /// Records that a view of what `names` name is stored in what the slice or
    /// pointer `target` names.
    fn store_behind(&mut self, target: &Value, names: Vec<Root>, span: Span) -> bool {
        if names.is_empty() {
            return false;
        }
        let behind = self.names(target);
        if behind.is_empty() {
            return add(&mut self.through, names);
        }
        let holder = if behind.iter().all(from_caller) { Holder::Lent } else { Holder::Other };
        let grew = self.leave_as_view(&names, span);
        self.store_in(holder, names) || grew
    }

    /// Records what the lambda written at `site` lets out of what it captured.
    fn pass_captured(&mut self, site: usize, call: &Call<'_>) -> bool {
        let mut grew = false;
        for (at, arg) in call.args.iter().enumerate() {
            let names = self.passed_names(arg);
            let ty = self.slots.value_type(arg);
            for used in self.lambda_uses(site) {
                let captured = self.capture(site, at);
                let lets_out = |roots: &[Root]| roots.iter().any(|root| matches!(root, Root::Array(outer) | Root::Behind(outer) if Some(outer) == captured.as_ref()));
                if captured.is_none() || used.as_ref().is_none_or(|used| lets_out(&used.stored) || lets_out(&used.hidden)) {
                    // The address of a captured array is no pointer that the
                    // program made.
                    let pointer = matches!(ty.kind, TyKind::Raw(_)) && !matches!(arg.kind, ValueKind::Unary { op: UnaryOp::AddressOf, .. });
                    grew |= if pointer { add(&mut self.found.exposed, names.clone()) } else { self.leave_as_view(&names, call.span) };
                    grew |= add(&mut self.found.hidden, names.clone());
                }
            }
        }
        grew
    }

    /// The name of the captured variable at `position` of the lambda at `site`.
    pub(super) fn capture(&self, site: usize, position: usize) -> Option<Outer> {
        let capture = self.program.closures.get(&site)?.captures.get(position)?;
        Some(Outer::Captured(capture.name.clone()))
    }

    /// The uses that the bodies of the lambda at `site` make.
    pub(super) fn lambda_uses(&self, site: usize) -> Vec<Option<Rc<ArrayUse>>> {
        let bodies = self.program.lambda(site);
        if bodies.is_empty() { vec![None] } else { bodies.iter().map(|&body| Some(self.program.of(body))).collect() }
    }

    pub(super) fn types(&self) -> &TypeTable {
        self.slots.context.types
    }

    /// True when `place` lies behind a pointer, a view or a handle.
    pub(super) fn crosses(&self, place: &Place) -> bool {
        (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            leaves(&self.slots.place_type(&before))
        })
    }

    /// True when a pointer or a slice in `base` only ever names variables of the
    /// body.
    fn aims_inside(&self, base: &PlaceBase) -> bool {
        let base = match base {
            PlaceBase::DerefTemp { temp, .. } => PlaceBase::Temp(*temp),
            PlaceBase::Local(_) | PlaceBase::Temp(_) => base.clone(),
            _ => return false,
        };
        let mut inside = false;
        for instr in self.graph.blocks.iter().flat_map(|block| &block.statements) {
            let value = match &instr.statement {
                Statement::Assign { target, value } if target.base == base => value,
                Statement::Move { target, .. } if target.base == base => return false,
                _ => continue,
            };
            let (ValueKind::Unary { op: UnaryOp::AddressOf, operand } | ValueKind::SliceView { source: operand, .. }) = &value.kind else {
                return false;
            };
            match place(operand) {
                Some(place) if matches!(place.base, PlaceBase::Local(_) | PlaceBase::Temp(_)) && !self.crosses(&place) => inside = true,
                _ => return false,
            }
        }
        inside
    }

    /// The outer variable that `base` is.
    fn outer(&self, base: &PlaceBase) -> Option<Outer> {
        match base {
            PlaceBase::Param(name) => Some(Outer::Param(name.clone())),
            PlaceBase::EnvField { field, .. } => Some(Outer::Captured(field.clone())),
            _ => None,
        }
    }

    /// The type of a variable.
    fn root_type(&self, base: &PlaceBase) -> Ty {
        self.slots.place_type(&Place { base: base.clone(), projections: Vec::new(), ty: Ty::unknown() })
    }

    /// The array that belongs to the caller, or to the function around a lambda,
    /// when `base` is one.
    pub(super) fn array(&self, base: &PlaceBase) -> Option<Root> {
        let outside = matches!(base, PlaceBase::Param(_) | PlaceBase::EnvField { by_pointer: true, .. });
        let outer = self.outer(base).filter(|_| outside)?;
        passes_storage(self.types(), &self.root_type(base)).then_some(Root::Array(outer))
    }

    /// What the values in the variable `base` name.
    pub(super) fn held_by(&self, base: &PlaceBase) -> Vec<Root> {
        let base = match base {
            PlaceBase::DerefTemp { temp, .. } => &PlaceBase::Temp(*temp),
            _ => base,
        };
        let mut names = self.held.iter().find(|(known, _)| known == base).map(|(_, names)| names.clone()).unwrap_or_default();
        if let Some(outer) = self.outer(base) {
            add(&mut names, vec![Root::Behind(outer)]);
        }
        if self.addressed.contains(base) {
            add(&mut names, self.through.clone());
        }
        names
    }

    /// The arrays that the storage of `place` may be a part of.
    fn place_object(&self, place: &Place) -> Vec<Root> {
        if matches!(place.base, PlaceBase::DerefTemp { .. }) || self.crosses(place) {
            return self.held_by(&place.base);
        }
        if let PlaceBase::Temp(temp) = &place.base {
            return self.copied_object(*temp);
        }
        self.array(&place.base).into_iter().collect()
    }

    /// The arrays that the copy in `temp` stands for, and the copy.
    fn copied_object(&self, temp: TempId) -> Vec<Root> {
        let Some(array) = self.copied.get(&temp) else {
            return Vec::new();
        };
        let mut roots = self.object(array);
        add(&mut roots, vec![Root::Array(Outer::Copy(temp))]);
        roots
    }

    /// The arrays that the object an expression names may be a part of.
    fn object(&self, value: &Value) -> Vec<Root> {
        match &value.kind {
            ValueKind::Place(place) => self.place_object(place),
            ValueKind::Temp(temp) => self.copied_object(*temp),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                if leaves(&self.slots.value_type(base)) {
                    self.names(base)
                } else {
                    self.object(base)
                }
            }
            ValueKind::Unary { op: UnaryOp::Deref, operand } => self.names(operand),
            ValueKind::Conditional { then_value, else_value, .. } => {
                let mut roots = self.object(then_value);
                add(&mut roots, self.object(else_value));
                roots
            }
            _ => Vec::new(),
        }
    }

    /// What the value read from `place` names.
    fn place_names(&self, place: &Place) -> Vec<Root> {
        let ty = self.slots.place_type(place);
        if !self.names_things(&ty) {
            return Vec::new();
        }
        self.nameable(self.held_by(&place.base), &ty)
    }

    /// Those of `names` that a value of type `ty` can name.
    fn nameable(&self, mut names: Vec<Root>, ty: &Ty) -> Vec<Root> {
        names.retain(|root| match root {
            Root::Array(outer) => self.outer_type(outer).is_none_or(|array| can_name(self.types(), ty, &array)),
            Root::Behind(_) => true,
        });
        names
    }

    /// The type of a variable that the body got from outside.
    pub(super) fn outer_type(&self, outer: &Outer) -> Option<Ty> {
        match outer {
            Outer::Param(name) => {
                let position = self.graph.params.iter().position(|param| param.name == *name)?;
                Some(self.body.param_types()[position].clone())
            }
            Outer::Copy(temp) => Some(self.slots.temp_type(*temp)),
            Outer::Captured(name) => {
                let captures = &self.program.closures.get(&self.graph.lambda_site?)?.captures;
                captures.iter().find(|capture| capture.name == *name).map(|capture| self.slots.substitute(&capture.ty))
            }
        }
    }

    /// What a view, a pointer or a container `value` names.
    pub(super) fn names(&self, value: &Value) -> Vec<Root> {
        if let ValueKind::Unary { op: UnaryOp::AddressOf, operand } = &value.kind {
            return self.object(operand);
        }
        let ty = self.slots.value_type(value);
        if !self.names_things(&ty) {
            return Vec::new();
        }
        let names = match &value.kind {
            ValueKind::Place(place) => self.place_names(place),
            ValueKind::Temp(temp) => self.held_by(&PlaceBase::Temp(*temp)),
            ValueKind::SliceView { source, .. } if !leaves(&self.slots.value_type(source)) => self.object(source),
            ValueKind::Call { callee, args, receiver, .. } => {
                let site = self.sites.get(&(std::ptr::from_ref(value) as usize)).cloned().unwrap_or_else(|| OperandSite { block: 0, position: Position::Terminator, path: Vec::new() });
                self.result_names(&Call { callee, args, receiver: receiver.as_deref(), site, span: Span::default() }, &ty)
            }
            ValueKind::Unary { op: UnaryOp::Deref, operand } => {
                let mut roots = self.names(operand);
                add(&mut roots, self.through.clone());
                roots
            }
            _ => {
                let mut roots = Vec::new();
                for child in value_children(value) {
                    add(&mut roots, self.names(child));
                }
                roots
            }
        };
        self.nameable(names, &ty)
    }

    /// True when a value of `ty` can name storage that is not its own. A handle
    /// other than a text can hold anything.
    pub(super) fn names_things(&self, ty: &Ty) -> bool {
        holds(self.types(), ty, &|ty| match &ty.kind {
            TyKind::Str | TyKind::CString | TyKind::Raw(_) | TyKind::Closure(_) | TyKind::Box(_) => true,
            TyKind::Handle(name) => name != "String",
            _ => ty.is_slice(),
        })
    }

    /// What a function may name after it got `arg`.
    pub(super) fn passed_names(&self, arg: &Value) -> Vec<Root> {
        let mut roots = self.names(arg);
        if self.slots.value_type(arg).is_fixed_array() {
            add(&mut roots, self.object(arg));
        }
        roots
    }

    /// The bodies that a call may run; `None` when that is not known.
    pub(super) fn runs(&self, call: &Call<'_>) -> Option<Vec<usize>> {
        if call.receiver.is_some() {
            return None;
        }
        let closure = if call.callee == "$cl_closure_call__" {
            call.args.first().map(|callable| self.slots.value_type(callable))
        } else {
            self.bound(call.callee).map(|(_, ty)| ty)
        };
        if let Some(ty) = closure {
            let bodies = self.program.lambda_bodies(&ty);
            return (!bodies.is_empty()).then(|| bodies.to_vec());
        }
        self.program.callee(self.body, self.graph, call.callee, &call.site).map(|at| vec![at])
    }

    /// The arguments that a call lets reach something, each with what it names.
    /// A function whose body is not known lets everything reach it.
    fn reached(&self, call: &Call<'_>, reaches: Reaches<'_>) -> Vec<(usize, Root)> {
        let args = call.arguments();
        if args.iter().all(|arg| self.passed_names(arg).is_empty()) {
            return Vec::new();
        }
        let known: Option<Vec<_>> = self.runs(call).map(|bodies| bodies.into_iter().map(|at| (at, self.program.of(at))).collect());
        let mut found = Vec::new();
        for (at, arg) in args.iter().enumerate() {
            let mut names = Vec::new();
            match &known {
                Some(uses) => {
                    for (body, used) in uses {
                        let Some(param) = self.program.graph(*body).params.get(at) else {
                            continue;
                        };
                        let outer = Outer::Param(param.name.clone());
                        if reaches(used).contains(&Root::Behind(outer.clone())) {
                            add(&mut names, self.names(arg));
                        }
                        if reaches(used).contains(&Root::Array(outer)) {
                            add(&mut names, self.object(arg));
                        }
                    }
                }
                None => names = self.passed_names(arg),
            }
            found.extend(names.into_iter().map(|root| (at, root)));
        }
        found
    }

    /// What the result of a call, of type `ty`, names.
    fn result_names(&self, call: &Call<'_>, ty: &Ty) -> Vec<Root> {
        if !self.names_things(ty) {
            return Vec::new();
        }
        let mut roots = Vec::new();
        if call.makes().is_some() || call.callee.starts_with("$cl_box") || call.callee.starts_with("$cl_hook") {
            for arg in call.args {
                add(&mut roots, self.passed_names(arg));
            }
            return roots;
        }
        // What a lambda returns may name what it captured.
        if call.callee == "$cl_closure_call__" {
            add(&mut roots, call.args.first().map(|callable| self.names(callable)).unwrap_or_default());
        } else if let Some((base, _)) = self.bound(call.callee) {
            add(&mut roots, self.held_by(&base));
        }
        if let Some(receiver) = call.receiver {
            add(&mut roots, self.names(receiver));
        }
        add(&mut roots, self.reached(call, &|used| &used.returned).into_iter().map(|(_, root)| root).collect());
        self.nameable(roots, ty)
    }

    /// The parameter or the variable of the body that `callee` names, with its
    /// type.
    fn bound(&self, callee: &str) -> Option<(PlaceBase, Ty)> {
        let params = self.graph.params.iter().map(|param| (PlaceBase::Param(param.name.clone()), &param.name, &param.ty));
        let locals = self.graph.locals.iter().map(|local| (PlaceBase::Local(local.name.clone()), &local.name, &local.ty));
        params.chain(locals).find(|(_, name, _)| *name == callee).map(|(base, _, ty)| (base, self.slots.substitute(ty)))
    }
}

/// True for storage that a parameter leads to.
fn from_caller(root: &Root) -> bool {
    matches!(root, Root::Array(Outer::Param(_) | Outer::Copy(_)) | Root::Behind(Outer::Param(_)))
}

/// The variables that something other than their name may reach.
fn shared_variables(graph: &Function) -> Vec<PlaceBase> {
    let mut found = concrete::address_taken_roots(graph);
    for_each_operand(graph, |_, value| {
        if let ValueKind::SliceView { source, .. } = &value.kind {
            add(&mut found, place(source).map(|place| place.base).into_iter().collect());
        }
    });
    found
}

/// The span of the statement or the terminator that `site` lies in.
fn span_of(graph: &Function, site: &OperandSite) -> Span {
    let block = &graph.blocks[site.block];
    match site.position {
        Position::Statement(at) => block.statements[at].span,
        Position::Terminator => block.terminator_span,
    }
}
