//! What a body does with the fixed arrays it is passed.
//!
//! A lend of a duplicable value binds a copy. C passes an array as the address
//! of the caller's storage, so a body that changes such a parameter has to work
//! on a copy of its own, and may not return a view of it. The questions here are
//! which parameters a body changes and which ones a view that it returns may
//! name.
//!
//! The answers follow the views and pointers that the body makes, wherever they
//! are kept, and ignore the order of the statements: a needless yes costs a copy
//! or refuses an odd program, a wrong no lets a write reach the caller or a view
//! outlive its storage.

use std::collections::{BTreeMap, BTreeSet};

use super::concrete::{self, for_each_operand, value_children, ConcreteBody, OperandSite, Position, Slots};
use super::{Function, Place, PlaceBase, Statement, Terminator, Value, ValueKind};
use crate::ops::{Mode, UnaryOp};
use crate::span::Span;
use crate::types::{ClosureSite, Ty, TyKind, TypeTable};

/// True for a parameter type that C passes by address although its lend binds a
/// copy.
pub(crate) fn passes_storage(types: &TypeTable, ty: &Ty) -> bool {
    ty.is_fixed_array() && types.duplicable(ty)
}

/// True for a type whose members or elements lie outside the value itself.
pub(crate) fn leaves(ty: &Ty) -> bool {
    !ty.is_fixed_array() && !matches!(ty.kind, TyKind::Struct(..))
}

/// What one body does with the arrays that belong to its caller.
#[derive(Default)]
pub(crate) struct ArrayUse {
    /// The parameters and captured variables whose storage the body may write
    /// or hands out for writing.
    pub(crate) changed: Vec<PlaceBase>,
    /// The parameters whose storage a returned view may name, each with the
    /// return.
    pub(crate) returned: Vec<(String, Span)>,
}

impl ArrayUse {
    /// True when the body changes its parameter `name`.
    pub(crate) fn changes(&self, name: &str) -> bool {
        self.changed.iter().any(|root| matches!(root, PlaceBase::Param(param) if param == name))
    }

    /// True when a view that the body returns may name its parameter `name`.
    pub(crate) fn returns_view_of(&self, name: &str) -> bool {
        self.returned.iter().any(|(param, _)| param == name)
    }
}

/// The graphs and facts that every body's question reads.
pub(crate) struct Program<'p> {
    pub(crate) functions: &'p [Function],
    pub(crate) closures: &'p BTreeMap<usize, ClosureSite>,
}

/// The use that `body`, whose graph `slots` resolves, makes of its caller's
/// arrays.
pub(crate) fn of(program: &Program<'_>, slots: &Slots<'_, '_>, body: &ConcreteBody) -> ArrayUse {
    let mut flow = Flow { program, slots, held: Vec::new(), through: Vec::new(), addressed: concrete::address_taken_roots(slots.function) };
    while flow.follow() {}
    let mut found = ArrayUse::default();
    flow.changes(&mut found.changed);
    if slots.context.types.can_hold_ending_view(body.return_type()) {
        flow.returns(&mut found.returned);
    }
    found
}

/// Which storage the views and pointers of a body may name.
struct Flow<'f, 'a, 'b> {
    program: &'f Program<'f>,
    slots: &'f Slots<'a, 'b>,
    /// For each variable and temporary, the arrays that what it holds names.
    held: Vec<(PlaceBase, Vec<PlaceBase>)>,
    /// The arrays named by what was stored through a pointer or a view.
    through: Vec<PlaceBase>,
    /// The variables whose address the body takes.
    addressed: Vec<PlaceBase>,
}

/// Adds `more` to `roots`; true when one of them is new.
fn add(roots: &mut Vec<PlaceBase>, more: Vec<PlaceBase>) -> bool {
    let before = roots.len();
    for root in more {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots.len() > before
}

/// The root of the object an expression names.
fn root(value: &Value) -> Option<PlaceBase> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.base.clone()),
        ValueKind::Temp(temp) => Some(PlaceBase::Temp(*temp)),
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => root(base),
        _ => None,
    }
}

/// One call, as a statement or inside a value.
struct Call<'v> {
    callee: &'v str,
    args: &'v [Value],
    receiver: Option<&'v Value>,
}

impl Flow<'_, '_, '_> {
    /// Follows every store once; true when some variable may name more storage
    /// than before.
    fn follow(&mut self) -> bool {
        let graph = self.slots.function;
        let mut grew = false;
        for instr in graph.blocks.iter().flat_map(|block| &block.statements) {
            match &instr.statement {
                Statement::Assign { target, value } | Statement::Adopt { target, value } => {
                    let names = self.names(value);
                    grew |= self.keep(target, names);
                }
                Statement::Move { target, source } => {
                    let names = self.place_names(source);
                    grew |= self.keep(target, names);
                }
                Statement::StorePointer { pointer, value } => {
                    let names = self.names(value);
                    if let ValueKind::Unary { op: UnaryOp::AddressOf, operand } = &pointer.kind {
                        if let Some(base) = root(operand) {
                            grew |= self.hold(base, names.clone());
                        }
                    }
                    grew |= add(&mut self.through, names);
                }
                Statement::Call { callee, args, receiver, result, .. } => {
                    let call = Call { callee, args, receiver: receiver.as_deref() };
                    if let Some(result) = result {
                        let names = self.result_names(&call, &self.slots.place_type(result));
                        grew |= self.keep(result, names);
                    }
                    grew |= self.pass(&call);
                }
                _ => {}
            }
        }
        let mut calls = Vec::new();
        for_each_operand(graph, |_, value| {
            if let ValueKind::Call { callee, args, receiver, .. } = &value.kind {
                calls.push(Call { callee, args, receiver: receiver.as_deref() });
            }
        });
        for call in &calls {
            grew |= self.pass(call);
        }
        grew
    }

    /// Records that `target` holds what names `names`.
    fn keep(&mut self, target: &Place, names: Vec<PlaceBase>) -> bool {
        if names.is_empty() {
            return false;
        }
        let outside = self.crosses(target) || !matches!(target.base, PlaceBase::Local(_) | PlaceBase::Temp(_));
        let grew = outside && add(&mut self.through, names.clone());
        self.hold(target.base.clone(), names) || grew
    }

    /// Records that the variable `base` holds what names `names`.
    fn hold(&mut self, base: PlaceBase, names: Vec<PlaceBase>) -> bool {
        if names.is_empty() {
            return false;
        }
        match self.held.iter().position(|(known, _)| *known == base) {
            Some(at) => add(&mut self.held[at].1, names),
            None => {
                self.held.push((base, names));
                true
            }
        }
    }

    /// Records what a call can put into a container that it is given.
    fn pass(&mut self, call: &Call<'_>) -> bool {
        let types = self.slots.context.types;
        let mut grew = false;
        for (at, arg) in call.args.iter().enumerate() {
            let ty = self.slots.value_type(arg);
            let container = types.can_hold_ending_view(&ty) && !crate::types::is_view(&ty);
            let Some(base) = root(arg).filter(|_| container) else {
                continue;
            };
            let others: Vec<PlaceBase> = call.args.iter().enumerate().filter(|(other, _)| *other != at).flat_map(|(_, other)| self.passed_names(other)).collect();
            grew |= self.hold(base, others);
        }
        grew
    }

    /// True when `place` lies behind a pointer, a view or a box.
    fn crosses(&self, place: &Place) -> bool {
        (0..place.projections.len()).any(|steps| {
            let before = Place { base: place.base.clone(), projections: place.projections[..steps].to_vec(), ty: Ty::unknown() };
            leaves(&self.slots.place_type(&before))
        })
    }

    /// The arrays that what the variable `base` holds may name.
    fn held_by(&self, base: &PlaceBase) -> Vec<PlaceBase> {
        let base = match base {
            PlaceBase::DerefTemp { temp, .. } => PlaceBase::Temp(*temp),
            // What a lambda captured names storage of the function around it.
            PlaceBase::EnvField { .. } | PlaceBase::Param(_) => return vec![base.clone()],
            _ => base.clone(),
        };
        let mut names = self.held.iter().find(|(known, _)| *known == base).map(|(_, names)| names.clone()).unwrap_or_default();
        if self.addressed.contains(&base) {
            add(&mut names, self.through.clone());
        }
        names
    }

    /// The arrays of the caller that `place` may be a part of.
    fn place_object(&self, place: &Place) -> Vec<PlaceBase> {
        match &place.base {
            PlaceBase::DerefTemp { .. } => self.held_by(&place.base),
            _ if self.crosses(place) => self.held_by(&place.base),
            PlaceBase::Param(_) | PlaceBase::EnvField { .. } => vec![place.base.clone()],
            _ => Vec::new(),
        }
    }

    /// The arrays of the caller that the object an expression names may be a
    /// part of.
    fn object(&self, value: &Value) -> Vec<PlaceBase> {
        match &value.kind {
            ValueKind::Place(place) => self.place_object(place),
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

    /// The arrays that the value read from `place` may name.
    fn place_names(&self, place: &Place) -> Vec<PlaceBase> {
        let root = Place { base: place.base.clone(), projections: Vec::new(), ty: Ty::unknown() };
        // What the caller put into an array or a struct lies outside it.
        let content = matches!(place.base, PlaceBase::Param(_) | PlaceBase::EnvField { .. }) && !leaves(&self.slots.place_type(&root));
        if content || !self.holds_a_name(&self.slots.place_type(place)) {
            return Vec::new();
        }
        self.held_by(&place.base)
    }

    /// The arrays that a view, a pointer or a container `value` may name.
    fn names(&self, value: &Value) -> Vec<PlaceBase> {
        if let ValueKind::Unary { op: UnaryOp::AddressOf, operand } = &value.kind {
            return self.object(operand);
        }
        if !self.holds_a_name(&self.slots.value_type(value)) {
            return Vec::new();
        }
        match &value.kind {
            ValueKind::Place(place) => self.place_names(place),
            ValueKind::Temp(temp) => self.held_by(&PlaceBase::Temp(*temp)),
            ValueKind::SliceView { source, .. } if !leaves(&self.slots.value_type(source)) => self.object(source),
            ValueKind::Call { callee, args, receiver, .. } => {
                self.result_names(&Call { callee, args, receiver: receiver.as_deref() }, &self.slots.value_type(value))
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
        }
    }

    /// True when a value of `ty` can name storage that is not its own.
    fn holds_a_name(&self, ty: &Ty) -> bool {
        let types = self.slots.context.types;
        matches!(ty.kind, TyKind::Closure(_)) || types.can_hold_ending_view(ty) || types.can_hold_pointer(ty)
    }

    /// The arrays that a function may name after it got `arg`.
    fn passed_names(&self, arg: &Value) -> Vec<PlaceBase> {
        let mut roots = self.names(arg);
        if self.slots.value_type(arg).is_fixed_array() {
            add(&mut roots, self.object(arg));
        }
        roots
    }

    /// The arrays that the result of a call, of type `ty`, may name.
    fn result_names(&self, call: &Call<'_>, ty: &Ty) -> Vec<PlaceBase> {
        if !self.holds_a_name(ty) {
            return Vec::new();
        }
        let mut roots = Vec::new();
        for arg in call.args.iter().chain(call.receiver) {
            // A text can only lie in an array of bytes.
            let array = self.slots.value_type(arg);
            if array.is_fixed_array() && matches!(ty.kind, TyKind::Str | TyKind::CString) && !self.holds_bytes(&array) {
                add(&mut roots, self.names(arg));
            } else {
                add(&mut roots, self.passed_names(arg));
            }
        }
        roots
    }

    /// True when an object of type `ty` holds a byte.
    fn holds_bytes(&self, ty: &Ty) -> bool {
        holds(self.slots.context.types, ty, &|ty| matches!(ty.kind, TyKind::Scalar(_)) && self.slots.context.types.size_of(ty) == Some(1))
    }

    /// Collects the arrays whose storage the body may write.
    fn changes(&self, found: &mut Vec<PlaceBase>) {
        let graph = self.slots.function;
        for instr in graph.blocks.iter().flat_map(|block| &block.statements) {
            match &instr.statement {
                Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Move { target, .. } => {
                    add(found, self.place_object(target));
                }
                Statement::StorePointer { pointer, .. } => {
                    add(found, self.names(pointer));
                }
                Statement::Call { callee, args, receiver, result, .. } => {
                    if let Some(result) = result {
                        add(found, self.place_object(result));
                    }
                    self.lent(&Call { callee, args, receiver: receiver.as_deref() }, found);
                }
                _ => {}
            }
        }
        // What a lambda does with a variable it captured is asked there.
        let mut captured: BTreeSet<OperandSite> = BTreeSet::new();
        for_each_operand(graph, |site, value| match &value.kind {
            ValueKind::Unary { op: UnaryOp::AddressOf, operand } if !stores_through(graph, site) && !captured.contains(site) => {
                add(found, self.object(operand));
            }
            ValueKind::Unary { op: UnaryOp::PreIncrement | UnaryOp::PreDecrement | UnaryOp::PostIncrement | UnaryOp::PostDecrement, operand } => {
                add(found, self.object(operand));
            }
            ValueKind::Call { callee, args, receiver, .. } => {
                if callee.starts_with("$cl_closure__") {
                    captured.extend((0..args.len()).map(|at| {
                        let mut capture = site.clone();
                        capture.path.push(at as u32);
                        capture
                    }));
                }
                self.lent(&Call { callee, args, receiver: receiver.as_deref() }, found);
            }
            _ => {}
        });
    }

    /// Collects the arrays that a call gets for writing.
    fn lent(&self, call: &Call<'_>, found: &mut Vec<PlaceBase>) {
        if let Some(site) = call.callee.strip_prefix("$cl_closure__").and_then(|site| site.parse::<usize>().ok()) {
            self.captured(site, call.args, found);
            return;
        }
        let modes = self.modes(call);
        // A closure is the first argument of its own call.
        let args = if call.callee == "$cl_closure_call__" { call.args.get(1..).unwrap_or_default() } else { call.args };
        for (at, arg) in args.iter().enumerate() {
            let ty = self.slots.value_type(arg);
            let mode = modes.as_ref().and_then(|modes| modes.get(at).copied());
            if !matches!(mode, Some(Mode::Borrow | Mode::Take)) {
                continue;
            }
            // A slot that can become null is passed by address, and an `ffi`
            // function gets the array itself.
            if ty.nullable || (ty.is_fixed_array() && self.foreign(call.callee)) {
                add(found, self.object(arg));
            }
            if holds(self.slots.context.types, &ty, &|ty| ty.is_slice()) {
                add(found, self.names(arg));
            }
        }
    }

    /// Collects the captured arrays that the lambda written at `site` changes.
    fn captured(&self, site: usize, args: &[Value], found: &mut Vec<PlaceBase>) {
        let writable = super::writable_captures(self.program.closures, site);
        let names = self.program.closures.get(&site).map(|closure| &closure.captures);
        for (at, arg) in args.iter().enumerate() {
            let stores = names.and_then(|names| names.get(at)).is_none_or(|capture| self.lambda_changes(site, &capture.name));
            if writable.get(at).copied().unwrap_or(true) || stores {
                add(found, self.passed_names(arg));
                add(found, self.object(arg));
            }
        }
    }

    /// True when the lambda written at `site` may write what its captured
    /// variable `name` is or names.
    fn lambda_changes(&self, site: usize, name: &str) -> bool {
        let Some(graph) = self.program.functions.iter().find(|function| function.lambda_site == Some(site)) else {
            return true;
        };
        let slots = Slots { context: self.slots.context, function: graph, bindings: self.slots.bindings, key: self.slots.key, temps: BTreeMap::new() };
        let mut flow = Flow { program: self.program, slots: &slots, held: Vec::new(), through: Vec::new(), addressed: concrete::address_taken_roots(graph) };
        while flow.follow() {}
        let mut changed = Vec::new();
        flow.changes(&mut changed);
        changed.iter().any(|root| matches!(root, PlaceBase::EnvField { field, by_pointer, .. } if field == name && (*by_pointer || self.captures_a_view(site, name))))
    }

    /// True when the lambda written at `site` captures a copy of a view.
    fn captures_a_view(&self, site: usize, name: &str) -> bool {
        self.program.closures.get(&site).is_none_or(|closure| {
            closure.captures.iter().filter(|capture| capture.name == name).any(|capture| self.holds_a_name(&self.slots.substitute(&capture.ty)))
        })
    }

    /// The parameter modes of a call, one for each argument.
    fn modes(&self, call: &Call<'_>) -> Option<Vec<Mode>> {
        if let Some(decl) = self.slots.context.loaded.and_then(|loaded| concrete::resolve_ffi(loaded, &self.slots.function.module, call.callee)) {
            return Some(decl.params.iter().map(|param| param.mode).collect());
        }
        // Only the called value decides, which a closure call has first.
        let args = if call.callee == "$cl_closure_call__" { call.args.iter().take(1).cloned().collect() } else { Vec::new() };
        let kind = ValueKind::Call { callee: call.callee.to_owned(), type_args: Vec::new(), args, receiver: call.receiver.cloned().map(Box::new) };
        super::call_modes(self.slots.context.types, self.slots.context.loaded, self.slots.function, &Value::new(Ty::unknown(), kind))
    }

    /// True when `callee` names an `ffi` function.
    fn foreign(&self, callee: &str) -> bool {
        self.slots.context.loaded.is_some_and(|loaded| concrete::names_ffi(loaded, &self.slots.function.module, callee))
    }

    /// Collects the parameters that a returned view may name.
    fn returns(&self, found: &mut Vec<(String, Span)>) {
        for block in &self.slots.function.blocks {
            if let Terminator::Return { value: Some(value), .. } = &block.terminator {
                for root in self.names(value) {
                    if let PlaceBase::Param(name) = root {
                        found.push((name, block.terminator_span));
                    }
                }
            }
        }
    }
}

/// True for the address operand of a store through a pointer.
fn stores_through(graph: &Function, site: &OperandSite) -> bool {
    let Position::Statement(at) = site.position else {
        return false;
    };
    site.path == [0] && matches!(graph.blocks[site.block].statements[at].statement, Statement::StorePointer { .. })
}

/// True when an object of type `ty`, or a part of it, satisfies `found`.
pub(crate) fn holds(types: &TypeTable, ty: &Ty, found: &dyn Fn(&Ty) -> bool) -> bool {
    // Each type is looked at once: a few nested structs can hold millions of
    // fields.
    let mut seen: std::collections::HashSet<Ty> = std::collections::HashSet::new();
    let mut open = vec![ty.clone()];
    while let Some(ty) = open.pop() {
        if matches!(ty.kind, TyKind::Param(_) | TyKind::Unknown) || found(&ty) {
            return true;
        }
        match &ty.kind {
            TyKind::Array { element, .. } if ty.is_fixed_array() => open.push((**element).clone()),
            TyKind::Struct(name, _) if seen.insert(ty.clone()) => {
                let Some(fields) = types.struct_fields(name) else {
                    return true;
                };
                for (field, _) in fields {
                    match types.instance_field(&ty, field) {
                        Some(ty) => open.push(ty),
                        None => return true,
                    }
                }
            }
            _ => {}
        }
    }
    false
}
