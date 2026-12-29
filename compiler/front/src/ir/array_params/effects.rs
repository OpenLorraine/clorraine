//! Which bodies write memory that is not their own, and which may end some.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::{holds_pointers, leads_to_owner, leaves, owns, passes_storage, Program, READERS};
use crate::ir::concrete::{self, for_each_operand, ConcreteBody, OperandSite, Position, Slots};
use crate::ir::{call_modes, Function, Place, PlaceBase, Projection, Statement, TempId, Value, ValueKind};
use crate::ops::{Mode, UnaryOp};
use crate::types::{Ty, TyKind};

/// What one body does by itself.
#[derive(Default)]
struct Direct {
    /// True when it writes memory in which an array of its caller can lie.
    writes: bool,
    /// True when it may end storage that is not its own: it replaces or moves a
    /// value that owns something there, or calls a function that is not known.
    frees: bool,
    /// True when it may replace or move an owner there. A container that grows
    /// only gives memory back: its elements keep what they own.
    replaces: bool,
    /// How it may find that storage without getting it from its caller: the types
    /// of the pointers that it handles, and of the bindings of the module that lead
    /// somewhere.
    finds: Vec<Ty>,
    /// The types of what a lambda captured and does not copy.
    captured: Vec<Ty>,
    /// True when it calls a function value that is not known.
    unknown: bool,
    /// True when it calls a foreign function of the program.
    foreign: bool,
    /// The bodies that it calls.
    calls: BTreeSet<usize>,
}

impl Direct {
    /// True when the body may find storage that its caller did not give it.
    fn strays(&self) -> bool {
        self.unknown || self.foreign || !self.finds.is_empty()
    }
}

/// What a part of a body may end, beside the variables of the body.
pub(super) enum Ends {
    Nothing,
    /// Storage of what its calls get.
    Given,
    Anything,
}

/// Which bodies write memory that is not their own, asked one body at a time.
pub(crate) struct Effects<'e, 'p, 'a> {
    program: &'e Program<'p, 'a>,
    /// True when a body gets the parameter at a position by its address.
    by_pointer: &'e dyn Fn(usize, usize) -> bool,
    direct: BTreeMap<usize, Direct>,
    writers: BTreeMap<usize, bool>,
    freers: BTreeMap<usize, bool>,
    strayers: BTreeMap<usize, bool>,
    replacers: BTreeMap<usize, bool>,
}

impl<'e, 'p, 'a> Effects<'e, 'p, 'a> {
    pub(crate) fn new(program: &'e Program<'p, 'a>, by_pointer: &'e dyn Fn(usize, usize) -> bool) -> Self {
        Self { program, by_pointer, direct: BTreeMap::new(), writers: BTreeMap::new(), freers: BTreeMap::new(), strayers: BTreeMap::new(), replacers: BTreeMap::new() }
    }

    /// What the statements of `graph` that `within` selects may end. `body` is the
    /// prepared form of `graph`.
    pub(super) fn part_ends(&mut self, body: &ConcreteBody, graph: &Function, within: &dyn Fn(usize, Position) -> bool) -> Ends {
        let slots = concrete::slots_of(body, self.program.context, graph);
        let mut walk = Walk { effects: self, at: None, body, graph, slots, found: Direct::default() };
        walk.statements(within);
        let found = walk.found;
        let ending: Vec<usize> = found.calls.into_iter().filter(|&at| self.free(at)).collect();
        if found.frees || ending.iter().any(|&at| self.stray(at)) {
            Ends::Anything
        } else if ending.is_empty() {
            Ends::Nothing
        } else {
            Ends::Given
        }
    }

    /// True when a statement of `graph` that `within` selects may replace or move
    /// an owner that is not a variable of `graph`.
    pub(super) fn part_replaces(&mut self, body: &ConcreteBody, graph: &Function, within: &dyn Fn(usize, Position) -> bool) -> bool {
        let slots = concrete::slots_of(body, self.program.context, graph);
        let mut walk = Walk { effects: self, at: None, body, graph, slots, found: Direct::default() };
        walk.statements(within);
        let found = walk.found;
        let mut known = std::mem::take(&mut self.replacers);
        let replaces = found.replaces || found.calls.into_iter().any(|at| self.reaches(at, &mut known, |direct| direct.replaces));
        self.replacers = known;
        replaces
    }

    /// True when the body at `start`, or one that it calls, writes memory in
    /// which an array of its caller can lie.
    pub(crate) fn write(&mut self, start: usize) -> bool {
        let mut known = std::mem::take(&mut self.writers);
        let writes = self.reaches(start, &mut known, |direct| direct.writes);
        self.writers = known;
        writes
    }

    /// True when the body at `start`, or one that it calls, may end storage of
    /// its caller.
    fn free(&mut self, start: usize) -> bool {
        let mut known = std::mem::take(&mut self.freers);
        let frees = self.reaches(start, &mut known, |direct| direct.frees);
        self.freers = known;
        frees
    }

    /// True when a call among the statements of `graph` that `within` selects may
    /// find something of a type that `leads`, without getting it from `graph`. What
    /// a foreign function kept of an earlier call is not known here.
    pub(super) fn part_finds(&mut self, body: &ConcreteBody, graph: &Function, within: &dyn Fn(usize, Position) -> bool, leads: &dyn Fn(&Ty) -> bool) -> bool {
        let types = self.program.context.types;
        let slots = concrete::slots_of(body, self.program.context, graph);
        let mut walk = Walk { effects: self, at: None, body, graph, slots, found: Direct::default() };
        walk.statements(within);
        let mut unknown = walk.found.unknown;
        let mut seen = walk.found.calls;
        let mut open: Vec<usize> = seen.iter().copied().collect();
        while let Some(at) = open.pop() {
            let direct = self.direct(at);
            if direct.finds.iter().chain(&direct.captured).any(leads) {
                return true;
            }
            unknown |= direct.unknown;
            open.extend(direct.calls.iter().copied().filter(|&callee| seen.insert(callee)));
        }
        // A function value may be any function of the program.
        unknown && types.global_types().any(leads)
    }

    /// True when the body at `start`, or one that it calls, may find storage
    /// without getting it from its caller.
    fn stray(&mut self, start: usize) -> bool {
        let mut known = std::mem::take(&mut self.strayers);
        let strays = self.reaches(start, &mut known, Direct::strays);
        self.strayers = known;
        strays
    }

    /// True when `does` holds for the body at `start` or for one that it calls.
    fn reaches(&mut self, start: usize, known: &mut BTreeMap<usize, bool>, does: fn(&Direct) -> bool) -> bool {
        let mut seen = BTreeSet::from([start]);
        let mut open = vec![start];
        while let Some(at) = open.pop() {
            let found = match known.get(&at) {
                Some(&known) => known,
                None => {
                    let direct = self.direct(at);
                    open.extend(direct.calls.iter().copied().filter(|&callee| seen.insert(callee)));
                    does(direct)
                }
            };
            if found {
                known.insert(start, true);
                return true;
            }
        }
        known.extend(seen.into_iter().map(|at| (at, false)));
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
        let mut walk = Walk { effects: self, at: Some(at), body, graph, slots, found: Direct::default() };
        walk.statements(&|_, _| true);
        walk.released();
        walk.finds();
        // `push` writes its value to a new element, which held nothing.
        walk.found.replaces &= !(graph.module == "std.mem" && graph.name == "push");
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
                        self.ends(target);
                        if let Statement::Move { source, .. } = &instr.statement {
                            self.ends(source);
                        }
                    }
                    Statement::MoveOut { place } => self.ends(place),
                    Statement::MoveOutValue { value } => self.replaces(self.owned(&self.slots.value_type(value))),
                    Statement::StorePointer { pointer, value } => {
                        self.replaces(self.owned(&self.slots.value_type(value)));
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
        self.moved_out(within);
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

    /// Counts an owner that the statements read as a whole from storage that is not
    /// the body's own: it is moved out, and what it owns can end anywhere.
    fn moved_out(&mut self, within: &dyn Fn(usize, Position) -> bool) {
        let graph = self.graph;
        let (types, loaded) = (self.slots.context.types, self.slots.context.loaded);
        // What an operand only reads a part of, or lends.
        let mut stays: HashSet<*const Value> = HashSet::new();
        let lent = |callee: &str, call: &Value, args: &[Value], stays: &mut HashSet<*const Value>| {
            let foreign = loaded.and_then(|loaded| concrete::resolve_ffi(loaded, &graph.module, callee));
            let modes = foreign.map(|decl| decl.params.iter().map(|param| param.mode).collect()).or_else(|| call_modes(types, loaded, graph, call));
            for (at, arg) in args.iter().enumerate() {
                if modes.as_ref().and_then(|modes| modes.get(at)).is_some_and(|mode| *mode != Mode::Take) {
                    stays.insert(arg);
                }
            }
        };
        for instr in graph.blocks.iter().flat_map(|block| &block.statements) {
            if let Statement::Call { callee, args, receiver, .. } = &instr.statement {
                let kind = ValueKind::Call { callee: callee.clone(), type_args: Vec::new(), args: args.clone(), receiver: receiver.clone() };
                lent(callee, &Value::new(Ty::unknown(), kind), args, &mut stays);
            }
        }
        for_each_operand(graph, |site, value| {
            match &value.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } | ValueKind::Len { value: base, .. } | ValueKind::SliceView { source: base, .. } | ValueKind::Unary { op: UnaryOp::AddressOf, operand: base } => {
                    stays.insert(&**base);
                }
                ValueKind::Call { callee, args, .. } => lent(callee, value, args, &mut stays),
                _ => {}
            }
            if within(site.block, site.position) && !stays.contains(&(value as *const Value)) && self.owned(&self.slots.value_type(value)) && self.elsewhere(value) {
                self.replaces(true);
            }
        });
    }

    /// True when `value` names storage that is not the body's own.
    fn elsewhere(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => !self.belongs(&place.base) || self.crosses(place),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => leaves(&self.slots.value_type(base)) || self.elsewhere(base),
            ValueKind::Unary { op: UnaryOp::Deref, .. } => true,
            _ => false,
        }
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
            self.found.frees |= foreign;
            self.found.foreign |= foreign;
        }
    }

    /// True for a body of the library. It reaches its own storage through
    /// pointers, and ends nothing but what it is given.
    fn library(&self) -> bool {
        self.effects.program.context.loaded.and_then(|loaded| loaded.module(&self.graph.module)).is_some_and(|module| module.embedded)
    }

    /// Counts the pointers that a body of the program handles, the bindings of the
    /// module that lead somewhere, and what a lambda captured of its owner.
    fn finds(&mut self) {
        if self.library() {
            return;
        }
        let types = self.slots.context.types;
        let mut finds: HashSet<Ty> = HashSet::new();
        let mut captured: HashSet<Ty> = HashSet::new();
        let mut known: HashSet<Ty> = HashSet::new();
        let mut value_of = |ty: Ty, finds: &mut HashSet<Ty>| {
            if !known.contains(&ty) {
                known.insert(ty.clone());
                if holds_pointers(types, &ty) {
                    finds.insert(ty);
                }
            }
        };
        let mut place_of = |place: &Place, finds: &mut HashSet<Ty>| {
            let part = |steps: usize| self.slots.place_type(&Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() });
            let base = part(0);
            match place.base {
                PlaceBase::Global(_) if leads_to_owner(types, &base) => {
                    finds.insert(base);
                }
                PlaceBase::EnvField { .. } if !types.duplicable(&base) || leads_to_owner(types, &base) => {
                    captured.insert(base);
                }
                _ => {}
            }
            finds.extend((0..place.projections.len()).map(part).filter(|ty| matches!(ty.kind, TyKind::Raw(_))));
            value_of(part(place.projections.len()), finds);
        };
        for instr in self.graph.blocks.iter().flat_map(|block| &block.statements) {
            match &instr.statement {
                Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Call { result: Some(target), .. } if !matches!(target.base, PlaceBase::Temp(_)) => place_of(target, &mut finds),
                Statement::Move { target, source } => {
                    place_of(target, &mut finds);
                    place_of(source, &mut finds);
                }
                Statement::MoveOut { place } => place_of(place, &mut finds),
                _ => {}
            }
        }
        for_each_operand(self.graph, |_, value| match &value.kind {
            ValueKind::Place(place) => place_of(place, &mut finds),
            // The address of something that the body has.
            ValueKind::Unary { op: UnaryOp::AddressOf, .. } => {}
            // The pointer is an operand of its own, unless it is an address that
            // was just taken.
            _ => {
                let ty = self.slots.value_type(value);
                if holds_pointers(types, &ty) {
                    finds.insert(ty);
                }
            }
        });
        self.found.finds.extend(finds);
        self.found.captured.extend(captured);
    }

    /// True for a type whose values own something.
    fn owned(&self, ty: &Ty) -> bool {
        !self.slots.context.types.duplicable(ty)
    }

    /// Counts a value that is replaced in or moved out of `place`.
    fn ends(&mut self, place: &Place) {
        self.replaces((!self.belongs(&place.base) || self.crosses(place)) && self.owned(&self.slots.place_type(place)));
    }

    /// Counts an owner that ends or leaves its place, when there is one.
    fn replaces(&mut self, owner: bool) {
        self.found.frees |= owner;
        self.found.replaces |= owner;
    }

    /// True for a variable whose value the body owns.
    fn belongs(&self, base: &PlaceBase) -> bool {
        match base {
            PlaceBase::Local(_) | PlaceBase::Temp(_) => true,
            PlaceBase::Param(name) => self.graph.params.iter().any(|param| param.name == *name && param.mode == Mode::Take),
            _ => false,
        }
    }

    fn crosses(&self, place: &Place) -> bool {
        (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            leaves(&self.slots.place_type(&before))
        })
    }

    /// True when a store to `place` can change an array that is not the body's
    /// own, or free it. A number or a pointer in a module-level binding or in a
    /// struct that the caller lent is no part of an array.
    fn outside(&self, place: &Place) -> bool {
        let array = || {
            place.projections.iter().any(|projection| !matches!(projection, Projection::Field(_)))
                || owns(self.slots.context.types, &self.slots.place_type(place), &Ty::is_fixed_array)
        };
        self.crosses(place)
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

    /// Counts a call of a function that may do anything.
    fn unknown(&mut self) {
        self.found.writes = true;
        self.found.frees = true;
        self.found.replaces = true;
        self.found.unknown = true;
    }

    /// Counts a call of one of `bodies`.
    fn runs(&mut self, bodies: &[usize]) {
        if bodies.is_empty() {
            self.unknown();
        }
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
        // A volatile write can go to any address.
        if receiver || callee.starts_with("$cl_hook") || callee.starts_with("$cl_runtime__cl_volatile_write") {
            self.unknown();
            return;
        }
        let params = self.graph.params.iter().map(|param| (&param.name, &param.ty));
        let bound = params.chain(self.graph.locals.iter().map(|local| (&local.name, &local.ty))).find(|(name, _)| *name == callee);
        if let Some((_, ty)) = bound {
            self.runs(program.lambda_bodies(&self.slots.substitute(ty)));
            return;
        }
        let Some(loaded) = program.context.loaded else {
            self.unknown();
            return;
        };
        if callee.starts_with('$') || (callee == "panic" && concrete::resolve_callee(loaded, &self.graph.module, callee).is_none()) {
            return;
        }
        if concrete::names_ffi(loaded, &self.graph.module, callee) {
            let library = self.library();
            if !(library && READERS.contains(&callee)) {
                self.found.writes = true;
                self.found.frees = true;
                self.found.replaces |= !library;
                self.found.foreign |= !library;
            }
            return;
        }
        match program.callee(self.body, self.graph, callee, site) {
            Some(at) => {
                self.found.calls.insert(at);
            }
            None => self.unknown(),
        }
    }
}
