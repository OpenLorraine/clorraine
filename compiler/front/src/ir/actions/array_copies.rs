//! Which fixed-array parameters a body copies when it is entered.
//!
//! A lend of a duplicable value binds a copy. C passes an array as the address
//! of the caller's storage, so a body that changes such a parameter, or that
//! changes other memory while it can still read the parameter, works on a copy
//! of its own. Every other body reads the caller's storage: no program can tell
//! the difference. The body alone decides, whoever calls it.

use std::collections::{BTreeMap, BTreeSet};

use super::{BodyPlan, ParameterForm};
use crate::ir::array_params::{self, holds, leaves, passes_storage};
use crate::ir::concrete::{self, for_each_operand, ConcreteProgram, OperandSite, Origin, Position, Slots};
use crate::ir::{Function, Place, PlaceBase, Projection, Statement, TempId, Value, ValueKind};
use crate::load::Loaded;
use crate::ops::UnaryOp;
use crate::types::{Ty, TyKind};

/// Functions of the library's `ffi` blocks that only read what they are given.
const READERS: &[&str] = &["cl_write", "cl_write_line", "Write", "cl_string_len", "cl_string_ptr"];

/// Functions of the runtime that the compiler calls by name.
const RUNTIME: &[&str] = &["panic", "cl_assert_fail", "cl_cstring_len", "cl_string_len", "cl_string_ptr"];

/// Records in each plan the parameters that its body copies.
pub(super) fn plan(loaded: &Loaded, context: &concrete::Context<'_>, uses: &array_params::Program<'_>, program: &ConcreteProgram, plans: &mut [BodyPlan]) {
    let copied: Vec<(usize, BTreeSet<usize>)> = {
        let mut effects = Effects::new(loaded, context, uses.functions, program, plans);
        let mut copied = Vec::new();
        for (at, body) in program.bodies().iter().enumerate() {
            let arrays: Vec<usize> = (0..body.param_types().len()).filter(|&position| passes_storage(context.types, &body.param_types()[position])).collect();
            if arrays.is_empty() {
                continue;
            }
            let graph = &uses.functions[body.function()];
            let used = array_params::of(uses, &concrete::slots_of(body, context, graph), body);
            let named = named_parameters(graph);
            let copies = |position: &usize| {
                let name = &graph.params[*position].name;
                // A view that the body returns names the caller's storage.
                !used.returns_view_of(name) && (used.changes(name) || (named.contains(name) && effects.write(at)))
            };
            let found: BTreeSet<usize> = arrays.into_iter().filter(copies).collect();
            if !found.is_empty() {
                copied.push((at, found));
            }
        }
        copied
    };
    for (at, found) in copied {
        plans[at].set_copied_parameters(found);
    }
}

/// The parameters that a body names.
fn named_parameters(graph: &Function) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    for_each_operand(graph, |_, value| {
        if let ValueKind::Place(Place { base: PlaceBase::Param(name), .. }) = &value.kind {
            named.insert(name.clone());
        }
    });
    named
}

/// What one body does by itself.
struct Direct {
    /// True when it writes memory in which an array of its caller can lie.
    writes: bool,
    /// The bodies that it calls.
    calls: BTreeSet<usize>,
}

/// Which bodies write memory that is not their own, asked one body at a time.
struct Effects<'e, 'a> {
    loaded: &'e Loaded,
    context: &'e concrete::Context<'a>,
    graphs: &'e [Function],
    program: &'e ConcreteProgram,
    plans: &'e [BodyPlan],
    /// The bodies by module, name and instance.
    index: BTreeMap<(String, String, String), usize>,
    /// The bodies of each lambda.
    lambdas: BTreeMap<usize, Vec<usize>>,
    direct: BTreeMap<usize, Direct>,
    answers: BTreeMap<usize, bool>,
}

impl<'e, 'a> Effects<'e, 'a> {
    fn new(loaded: &'e Loaded, context: &'e concrete::Context<'a>, graphs: &'e [Function], program: &'e ConcreteProgram, plans: &'e [BodyPlan]) -> Self {
        let mut index = BTreeMap::new();
        let mut lambdas: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (at, body) in program.bodies().iter().enumerate() {
            match body.origin() {
                Origin::Declared { module, name } | Origin::Instance { module, name, .. } => {
                    index.entry((module.clone(), name.clone(), body.key().unwrap_or_default().to_owned())).or_insert(at);
                }
                Origin::Lifted { site, .. } => lambdas.entry(*site).or_default().push(at),
            }
        }
        Self { loaded, context, graphs, program, plans, index, lambdas, direct: BTreeMap::new(), answers: BTreeMap::new() }
    }

    /// True when the body at `start`, or one that it calls, writes memory in
    /// which an array of its caller can lie.
    fn write(&mut self, start: usize) -> bool {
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
        let body = &self.program.bodies()[at];
        let graph = &self.graphs[body.function()];
        let mut walk = Walk { effects: self, at, graph, slots: concrete::slots_of(body, self.context, graph), found: Direct { writes: false, calls: BTreeSet::new() } };
        walk.statements();
        walk.found
    }
}

/// The lambda that a value of `ty` is, when its type says so.
fn lambda_of(ty: &Ty) -> Option<usize> {
    match &ty.kind {
        TyKind::Closure(closure) => Some(closure.id),
        _ => None,
    }
}

struct Walk<'w, 'e, 'a> {
    effects: &'w Effects<'e, 'a>,
    at: usize,
    graph: &'w Function,
    slots: Slots<'a, 'w>,
    found: Direct,
}

impl Walk<'_, '_, '_> {
    fn statements(&mut self) {
        for (block, node) in self.graph.blocks.iter().enumerate() {
            for (at, instr) in node.statements.iter().enumerate() {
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
            ValueKind::Unary { op: UnaryOp::PreIncrement | UnaryOp::PreDecrement | UnaryOp::PostIncrement | UnaryOp::PostDecrement, operand } => {
                self.found.writes |= self.object_outside(operand);
            }
            ValueKind::Call { callee, args, receiver, .. } => self.call(site, callee, args, receiver.is_some()),
            _ => {}
        });
    }

    /// True when a store to `place` can change an array that is not the body's
    /// own. A number or a pointer in a module-level binding or in a struct that
    /// the caller lent is no part of an array.
    fn outside(&self, place: &Place) -> bool {
        let crosses = (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            leaves(&self.slots.place_type(&before))
        });
        let array = || {
            place.projections.iter().any(|projection| !matches!(projection, Projection::Field(_)))
                || holds(self.slots.context.types, &self.slots.place_type(place), &|ty| ty.is_fixed_array())
        };
        crosses
            || match &place.base {
                PlaceBase::Local(_) | PlaceBase::Temp(_) => false,
                PlaceBase::EnvField { by_pointer, .. } => *by_pointer,
                PlaceBase::Global(_) => array(),
                PlaceBase::DerefTemp { temp, .. } => self.names_outside(*temp),
                PlaceBase::Param(name) => {
                    let body = &self.effects.program.bodies()[self.at];
                    let position = self.graph.params.iter().position(|param| param.name == *name);
                    let own = position.is_some_and(|position| {
                        let ty = &body.param_types()[position];
                        let pointer = self.effects.plans[self.at].parameter_forms().get(position) == Some(&ParameterForm::ByPointer);
                        // A parameter that the body changes is a copy.
                        passes_storage(self.slots.context.types, ty) || (!pointer && !ty.is_fixed_array())
                    });
                    !own && array()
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

    /// Counts a call of the lambda at `site`; an unknown function may write.
    fn lambda(&mut self, site: Option<usize>) {
        match site.and_then(|site| self.effects.lambdas.get(&site)) {
            Some(bodies) => self.found.calls.extend(bodies),
            None => self.found.writes = true,
        }
    }

    fn call(&mut self, site: &OperandSite, callee: &str, args: &[Value], receiver: bool) {
        if let Some(lambda) = callee.strip_prefix("$cl_closure__") {
            self.lambda(lambda.parse().ok());
            return;
        }
        if callee == "$cl_closure_call__" {
            let closure = args.first().map(|callable| self.slots.value_type(callable));
            self.lambda(closure.as_ref().and_then(lambda_of));
            return;
        }
        if receiver || callee.starts_with("$cl_hook") {
            self.found.writes = true;
            return;
        }
        let params = self.graph.params.iter().map(|param| (&param.name, &param.ty));
        let bound = params.chain(self.graph.locals.iter().map(|local| (&local.name, &local.ty))).find(|(name, _)| *name == callee);
        if let Some((_, ty)) = bound {
            self.lambda(lambda_of(&self.slots.substitute(ty)));
            return;
        }
        if callee.starts_with('$') || (RUNTIME.contains(&callee) && concrete::resolve_callee(self.effects.loaded, &self.graph.module, callee).is_none()) {
            return;
        }
        if concrete::names_ffi(self.effects.loaded, &self.graph.module, callee) {
            let library = self.effects.loaded.module(&self.graph.module).is_some_and(|module| module.embedded);
            self.found.writes |= !(library && READERS.contains(&callee));
            return;
        }
        let key = self.effects.program.bodies()[self.at].call_type_args(site).map(concrete::instance_key).unwrap_or_default();
        let found = concrete::resolve_callee(self.effects.loaded, &self.graph.module, callee)
            .and_then(|(module, decl)| self.effects.index.get(&(module.name.clone(), decl.name.clone(), key)));
        match found {
            Some(&at) => {
                self.found.calls.insert(at);
            }
            None => self.found.writes = true,
        }
    }
}
