//! Which bodies write memory that is not their own.

use std::collections::{BTreeMap, BTreeSet};

use super::{leaves, owns, passes_storage, Program, READERS};
use crate::ir::concrete::{self, for_each_operand, ConcreteBody, OperandSite, Position, Slots};
use crate::ir::{Function, Place, PlaceBase, Projection, Statement, TempId, Value, ValueKind};
use crate::ops::{Mode, UnaryOp};
use crate::types::Ty;

/// Functions of the runtime that the compiler calls by name.
const RUNTIME: &[&str] = &["panic", "cl_assert_fail", "cl_cstring_len", "cl_string_len", "cl_string_ptr"];

/// What one body does by itself.
struct Direct {
    /// True when it writes memory in which an array of its caller can lie.
    writes: bool,
    /// The bodies that it calls.
    calls: BTreeSet<usize>,
}

/// Which bodies write memory that is not their own, asked one body at a time.
pub(crate) struct Effects<'e, 'p, 'a> {
    program: &'e Program<'p, 'a>,
    /// True when a body gets the parameter at a position by its address.
    by_pointer: &'e dyn Fn(usize, usize) -> bool,
    direct: BTreeMap<usize, Direct>,
    answers: BTreeMap<usize, bool>,
}

impl<'e, 'p, 'a> Effects<'e, 'p, 'a> {
    pub(crate) fn new(program: &'e Program<'p, 'a>, by_pointer: &'e dyn Fn(usize, usize) -> bool) -> Self {
        Self { program, by_pointer, direct: BTreeMap::new(), answers: BTreeMap::new() }
    }

    /// True when a statement of `graph` that `within` selects writes memory in
    /// which an array that is not a variable of `graph` can lie. `body` is the
    /// prepared form of `graph`.
    pub(super) fn part_writes(&mut self, body: &ConcreteBody, graph: &Function, within: &dyn Fn(usize, Position) -> bool) -> bool {
        let slots = concrete::slots_of(body, self.program.context, graph);
        let mut walk = Walk { effects: self, at: None, body, graph, slots, found: Direct { writes: false, calls: BTreeSet::new() } };
        walk.statements(within);
        let found = walk.found;
        found.writes || found.calls.into_iter().any(|at| self.write(at))
    }

    /// True when the body at `start`, or one that it calls, writes memory in
    /// which an array of its caller can lie.
    pub(crate) fn write(&mut self, start: usize) -> bool {
        let mut seen = BTreeSet::from([start]);
        let mut open = vec![start];
        let mut writes = false;
        while let Some(at) = open.pop() {
            if let Some(&known) = self.answers.get(&at) {
                writes |= known;
            } else {
                let direct = self.direct(at);
                writes |= direct.writes;
                open.extend(direct.calls.iter().copied().filter(|&callee| seen.insert(callee)));
            }
            if writes {
                self.answers.insert(start, true);
                return true;
            }
        }
        self.answers.extend(seen.into_iter().map(|at| (at, false)));
        false
    }

    fn direct(&mut self, at: usize) -> &Direct {
        if !self.direct.contains_key(&at) {
            let found = self.look(at);
            self.direct.insert(at, found);
        }
        &self.direct[&at]
    }

    fn look(&self, at: usize) -> Direct {
        let graph = self.program.graph(at);
        let body = self.program.body(at);
        let slots = concrete::slots_of(body, self.program.context, graph);
        let mut walk = Walk { effects: self, at: Some(at), body, graph, slots, found: Direct { writes: false, calls: BTreeSet::new() } };
        walk.statements(&|_, _| true);
        walk.released();
        walk.found
    }
}

struct Walk<'w, 'p, 'a> {
    effects: &'w Effects<'w, 'p, 'a>,
    /// The number of the body, when it is a function's.
    at: Option<usize>,
    body: &'w ConcreteBody,
    graph: &'w Function,
    slots: Slots<'a, 'w>,
    found: Direct,
}

impl Walk<'_, '_, '_> {
    /// Looks at the statements that `within` selects by block and position.
    fn statements(&mut self, within: &dyn Fn(usize, Position) -> bool) {
        for (block, node) in self.graph.blocks.iter().enumerate() {
            for (at, instr) in node.statements.iter().enumerate().filter(|(at, _)| within(block, Position::Statement(*at))) {
                match &instr.statement {
                    Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Move { target, .. } => {
                        self.found.writes |= self.outside(target);
                    }
                    Statement::StorePointer { pointer, .. } => {
                        self.found.writes |= match &pointer.kind {
                            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => self.object_outside(operand),
                            _ => true,
                        };
                    }
                    Statement::Call { callee, args, receiver, result, .. } => {
                        self.found.writes |= result.as_ref().is_some_and(|result| self.outside(result));
                        let site = OperandSite { block, position: Position::Statement(at), path: Vec::new() };
                        self.call(&site, callee, args, receiver.is_some());
                    }
                    _ => {}
                }
            }
        }
        let graph = self.graph;
        for_each_operand(graph, |site, value| match &value.kind {
            _ if !within(site.block, site.position) => {}
            ValueKind::Unary { op: UnaryOp::PreIncrement | UnaryOp::PreDecrement | UnaryOp::PostIncrement | UnaryOp::PostDecrement, operand } => {
                self.found.writes |= self.object_outside(operand);
            }
            ValueKind::Call { callee, args, receiver, .. } => self.call(site, callee, args, receiver.is_some()),
            _ => {}
        });
    }

    /// Counts the functions that release what the body owns or stores over.
    fn released(&mut self) {
        let body = self.body;
        let taken = self.graph.params.iter().zip(body.param_types()).filter(|(param, _)| param.mode == Mode::Take).map(|(_, ty)| ty.clone());
        let mut owned: Vec<Ty> = body.local_types().iter().chain(body.temp_types()).cloned().chain(taken).collect();
        for instr in self.graph.blocks.iter().flat_map(|block| &block.statements) {
            match &instr.statement {
                Statement::Assign { target, .. } | Statement::Move { target, .. } => owned.push(self.slots.place_type(target)),
                Statement::StorePointer { value, .. } => owned.push(self.slots.value_type(value)),
                _ => {}
            }
        }
        owned.retain(|ty| !self.slots.context.types.duplicable(ty));
        for ty in owned {
            let (bodies, foreign) = self.effects.program.releases(&ty);
            self.found.calls.extend(bodies);
            self.found.writes |= foreign;
        }
    }

    /// True when a store to `place` can change an array that is not the body's
    /// own, or free it. A number or a pointer in a module-level binding or in a
    /// struct that the caller lent is no part of an array.
    fn outside(&self, place: &Place) -> bool {
        let crosses = (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            leaves(&self.slots.place_type(&before))
        });
        let array = || {
            place.projections.iter().any(|projection| !matches!(projection, Projection::Field(_)))
                || owns(self.slots.context.types, &self.slots.place_type(place), &Ty::is_fixed_array)
        };
        crosses
            || match &place.base {
                PlaceBase::Local(_) | PlaceBase::Temp(_) => false,
                PlaceBase::EnvField { by_pointer, .. } => *by_pointer,
                PlaceBase::Global(_) => array(),
                PlaceBase::DerefTemp { temp, .. } => self.names_outside(*temp),
                PlaceBase::Param(name) => {
                    let Some(position) = self.graph.params.iter().position(|param| param.name == *name) else {
                        return true;
                    };
                    let ty = &self.body.param_types()[position];
                    let pointer = self.at.is_none_or(|at| (self.effects.by_pointer)(at, position));
                    // A parameter that the body changes is a copy. A slot that
                    // can become null may be an element of an array.
                    let own = passes_storage(self.slots.context.types, ty) || (!pointer && !ty.is_fixed_array());
                    !own && (ty.nullable || array())
                }
            }
    }

    /// True when the element that a loop names through `temp` may belong to an
    /// array that is not the body's own.
    fn names_outside(&self, temp: TempId) -> bool {
        let mut fills = 0;
        for instr in self.graph.blocks.iter().flat_map(|block| &block.statements) {
            let Statement::Assign { target, value } = &instr.statement else {
                continue;
            };
            if target.base == PlaceBase::Temp(temp) {
                fills += 1;
                match &value.kind {
                    ValueKind::Unary { op: UnaryOp::AddressOf, operand } if !self.object_outside(operand) => {}
                    _ => return true,
                }
            }
        }
        fills == 0
    }

    /// [`Self::outside`] for the object that an expression names.
    fn object_outside(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => self.outside(place),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => leaves(&self.slots.value_type(base)) || self.object_outside(base),
            ValueKind::Temp(_) => false,
            _ => true,
        }
    }

    /// Counts a call of one of `bodies`; an unknown function may write.
    fn runs(&mut self, bodies: &[usize]) {
        self.found.writes |= bodies.is_empty();
        self.found.calls.extend(bodies);
    }

    fn call(&mut self, site: &OperandSite, callee: &str, args: &[Value], receiver: bool) {
        let program = self.effects.program;
        if let Some(lambda) = callee.strip_prefix("$cl_closure__") {
            self.runs(lambda.parse().map(|site| program.lambda(site)).unwrap_or_default());
            return;
        }
        if callee == "$cl_closure_call__" {
            self.runs(args.first().map(|callable| program.lambda_bodies(&self.slots.value_type(callable))).unwrap_or_default());
            return;
        }
        if receiver || callee.starts_with("$cl_hook") {
            self.found.writes = true;
            return;
        }
        let params = self.graph.params.iter().map(|param| (&param.name, &param.ty));
        let bound = params.chain(self.graph.locals.iter().map(|local| (&local.name, &local.ty))).find(|(name, _)| *name == callee);
        if let Some((_, ty)) = bound {
            self.runs(program.lambda_bodies(&self.slots.substitute(ty)));
            return;
        }
        let Some(loaded) = program.context.loaded else {
            self.found.writes = true;
            return;
        };
        if callee.starts_with('$') || (RUNTIME.contains(&callee) && concrete::resolve_callee(loaded, &self.graph.module, callee).is_none()) {
            return;
        }
        if concrete::names_ffi(loaded, &self.graph.module, callee) {
            let library = loaded.module(&self.graph.module).is_some_and(|module| module.embedded);
            self.found.writes |= !(library && READERS.contains(&callee));
            return;
        }
        match program.callee(self.body, self.graph, callee, site) {
            Some(at) => {
                self.found.calls.insert(at);
            }
            None => self.found.writes = true,
        }
    }
}
