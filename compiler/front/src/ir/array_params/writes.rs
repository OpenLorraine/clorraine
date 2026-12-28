//! What a body writes of its caller's storage, by itself and through the
//! functions that it calls.

use super::flow::{add, Call, Flow};
use super::{holds, leaves, Outer, Root, READERS};
use crate::ir::concrete::{self, for_each_operand, OperandSite, Position};
use crate::ir::{call_modes, Place, PlaceBase, Statement, Value, ValueKind};
use crate::ops::{Mode, UnaryOp};
use crate::types::{Ty, TyKind};

impl Flow<'_, '_, '_> {
    /// Collects what the body writes.
    pub(super) fn write(&mut self) {
        let graph = self.graph;
        for (block, node) in graph.blocks.iter().enumerate() {
            for (at, instr) in node.statements.iter().enumerate() {
                match &instr.statement {
                    Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Move { target, .. } => {
                        self.write_place(target);
                    }
                    Statement::StorePointer { pointer, value } => match &pointer.kind {
                        ValueKind::Unary { op: UnaryOp::AddressOf, operand } => self.write_object(operand),
                        _ => {
                            let names = self.names(pointer);
                            self.written(&names, &self.slots.value_type(value));
                        }
                    },
                    Statement::Call { callee, args, receiver, result, .. } => {
                        if let Some(result) = result {
                            self.write_place(result);
                        }
                        let site = OperandSite { block, position: Position::Statement(at), path: Vec::new() };
                        self.write_call(&Call { callee, args, receiver: receiver.as_deref(), site, span: instr.span });
                    }
                    _ => {}
                }
            }
        }
        for_each_operand(graph, |_, value| match &value.kind {
            ValueKind::Unary { op: UnaryOp::PreIncrement | UnaryOp::PreDecrement | UnaryOp::PostIncrement | UnaryOp::PostDecrement, operand } => {
                self.write_object(operand);
            }
            // The address leaves as a number.
            ValueKind::Cast { value: inner, .. } if matches!(self.slots.value_type(inner).kind, TyKind::Raw(_)) && !self.can_name(&self.slots.value_type(value)) => {
                let names = self.names(inner);
                self.written(&names, &Ty::unknown());
            }
            _ => {}
        });
        for call in self.nested_calls() {
            self.write_call(&call);
        }
    }

    /// Records a write of an object of type `ty` to what `names` name.
    pub(super) fn written(&mut self, names: &[Root], ty: &Ty) -> bool {
        let writes = names.iter().filter(|root| match root {
            Root::Array(outer) => self.outer_type(outer).is_none_or(|array| self.overlaps(&array, ty)),
            Root::Behind(_) => true,
        });
        let writes = writes.map(|root| (root.clone(), ty.clone())).collect();
        add(&mut self.found.written, writes)
    }

    fn outer_type(&self, outer: &Outer) -> Option<Ty> {
        match outer {
            Outer::Param(name) => {
                let position = self.graph.params.iter().position(|param| param.name == *name)?;
                Some(self.program.body(self.at).param_types()[position].clone())
            }
            Outer::Captured(_) => None,
        }
    }

    /// True when an object of type `written` can be a part of an array of type
    /// `array`, or hold one. A byte can be a part of anything.
    fn overlaps(&self, array: &Ty, written: &Ty) -> bool {
        let types = self.types();
        let inner = |ty: &Ty| match &ty.kind {
            TyKind::Array { element, .. } if ty.is_fixed_array() => (**element).clone(),
            _ => ty.clone(),
        };
        let element = inner(array);
        self.is_byte(written)
            || holds(types, array, &|part| part.kind == written.kind)
            || holds(types, &element, &|part| part.kind == inner(written).kind)
            || holds(types, written, &|part| part.kind == element.kind)
    }

    fn write_place(&mut self, place: &Place) {
        if matches!(place.base, PlaceBase::DerefTemp { .. }) || self.crosses(place) {
            let names = self.held_by(&place.base);
            self.written(&names, &self.slots.place_type(place));
        } else if let Some(array) = self.array(&place.base) {
            add(&mut self.found.written, vec![(array, Ty::unknown())]);
        }
    }

    fn write_object(&mut self, value: &Value) {
        match &value.kind {
            ValueKind::Place(place) => self.write_place(place),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } if !leaves(&self.slots.value_type(base)) => self.write_object(base),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } | ValueKind::Unary { op: UnaryOp::Deref, operand: base } => {
                let names = self.names(base);
                self.written(&names, &self.slots.value_type(value));
            }
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.write_object(then_value);
                self.write_object(else_value);
            }
            _ => {}
        }
    }

    /// Records what a call writes of what it gets.
    fn write_call(&mut self, call: &Call<'_>) {
        if let Some(site) = call.makes() {
            return self.write_captured(site, call.args);
        }
        if call.callee.starts_with("$cl_t") {
            return;
        }
        let modes = self.modes(call);
        let mode = |at: usize| modes.as_ref().and_then(|modes| modes.get(at).copied());
        let foreign = self.foreign(call.callee);
        for (at, arg) in call.arguments().iter().enumerate() {
            let ty = self.slots.value_type(arg);
            let writable = matches!(mode(at), Some(Mode::Borrow | Mode::Take));
            // A slot that can become null is passed by address, and an `ffi`
            // function gets the array itself.
            if writable && (ty.nullable || (foreign && ty.is_fixed_array())) {
                self.write_object(arg);
            }
            let names = self.names(arg);
            if names.is_empty() {
                continue;
            }
            if let Some(bodies) = self.runs(call) {
                for body in bodies {
                    let used = self.program.of(body);
                    let Some(param) = self.program.graph(body).params.get(at) else {
                        continue;
                    };
                    let behind = Root::Behind(Outer::Param(param.name.clone()));
                    for (_, ty) in used.written.iter().filter(|(root, _)| *root == behind) {
                        self.written(&names, ty);
                    }
                }
                continue;
            }
            // The library reads what it prints.
            if foreign && self.program.context.loaded.and_then(|loaded| loaded.module(&self.graph.module)).is_some_and(|module| module.embedded) && READERS.contains(&call.callee) {
                continue;
            }
            let pointer = matches!(ty.kind, TyKind::Raw(_)) || (!foreign && holds(self.types(), &ty, &|ty| matches!(ty.kind, TyKind::Raw(_))));
            let view = writable && if foreign { ty.is_slice() } else { holds(self.types(), &ty, &|ty| ty.is_slice()) };
            if pointer || view {
                self.written(&names, &Ty::unknown());
            }
        }
    }

    /// Records what the lambda written at `site` writes of what it captured.
    fn write_captured(&mut self, site: usize, args: &[Value]) {
        for (at, arg) in args.iter().enumerate() {
            let captured = self.capture(site, at);
            for used in self.lambda_uses(site) {
                let (Some(used), Some(outer)) = (used, captured.clone()) else {
                    let names = self.passed_names(arg);
                    self.written(&names, &Ty::unknown());
                    continue;
                };
                for (root, ty) in &used.written {
                    if *root == Root::Array(outer.clone()) {
                        // The capture of the array by its address.
                        let names = self.names(arg);
                        self.written(&names, &Ty::unknown());
                    } else if *root == Root::Behind(outer.clone()) {
                        let names = self.behind_capture(arg);
                        self.written(&names, ty);
                    }
                }
            }
        }
    }

    /// What the views in a captured variable name: a variable captured by its
    /// address is the one that holds them.
    fn behind_capture(&self, arg: &Value) -> Vec<Root> {
        match &arg.kind {
            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => {
                let mut roots = self.names(operand);
                add(&mut roots, self.names(arg));
                roots
            }
            _ => self.names(arg),
        }
    }

    /// The parameter modes of a call, one for each argument.
    pub(super) fn modes(&self, call: &Call<'_>) -> Option<Vec<Mode>> {
        let (types, loaded) = (self.slots.context.types, self.slots.context.loaded);
        if let Some(decl) = loaded.and_then(|loaded| concrete::resolve_ffi(loaded, &self.graph.module, call.callee)) {
            return Some(decl.params.iter().map(|param| param.mode).collect());
        }
        // Only the called value decides, which a closure call has first.
        let args = if call.callee == "$cl_closure_call__" { call.args.iter().take(1).cloned().collect() } else { Vec::new() };
        let kind = ValueKind::Call { callee: call.callee.to_owned(), type_args: Vec::new(), args, receiver: call.receiver.cloned().map(Box::new) };
        call_modes(types, loaded, self.graph, &Value::new(Ty::unknown(), kind))
    }

    /// True when `callee` names an `ffi` function.
    fn foreign(&self, callee: &str) -> bool {
        self.slots.context.loaded.is_some_and(|loaded| concrete::names_ffi(loaded, &self.graph.module, callee))
    }
}
