//! Calls, panic and callee type queries.


use clc_front::backend::ir::{self, Place, Target, Value, ValueKind};
use clc_front::backend::types::{resolve_ty, substitute_instance, Ty, TyKind};

use super::super::render::escape_c_string;
use super::super::types::declarator;
use super::super::{substitute_in, type_param_names, Emitter};

impl<'a> Emitter<'a> {
    /// Emits a call, a discarded expression statement, or a trap intrinsic.
    pub(in crate::codegen) fn emit_call(
        &mut self,
        span: clc_front::backend::span::Span,
        callee: &str,
        type_args: &[Ty],
        args: &[ir::Value],
        receiver: Option<&ir::Value>,
        result: Option<&Place>,
    ) {
        // `assert` and `panic` are the intrinsics only as free calls; a call
        // with a receiver is a callable field of that name.
        match callee {
            "assert" if receiver.is_none() => {
                self.emit_line_directive(span);
                if let Some(condition) = args.first() {
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!(
                        "    if (!({condition_c})) cl_trap(\"E11213\", \"assertion failed\");"
                    ));
                }
            }
            "panic" if receiver.is_none() => {
                self.emit_line_directive(span);
                self.emit_panic(args.first());
            }
            _ => {
                self.emit_line_directive(span);
                // A callable field's receiver may carry a runtime index, so
                // its guards run before the call exactly like an argument's.
                if let Some(receiver) = receiver {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
                // A by-value fixed-array result is C's hidden out-parameter:
                // the call writes through the caller's destination instead of
                // assigning the (unassignable) array result. A discarded result
                // still needs storage, so it writes into a statement-local
                // destination that the cleanup releases.
                let array_result = match result {
                    Some(place) => self.substitute(&place.ty).is_fixed_array(),
                    None => self
                        .callee_result_type(callee, receiver)
                        .is_some_and(|ty| ty.is_fixed_array()),
                };
                if array_result {
                    if let Some(place) = result {
                        let destination = self.place(place);
                        let call = self.call_with_destination(
                            callee,
                            type_args,
                            args,
                            receiver,
                            &destination,
                        );
                        self.push(&format!("    {call};"));
                    } else if let Some(ty) = self.callee_result_type(callee, receiver) {
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        let call = self.call_with_destination(
                            callee,
                            type_args,
                            args,
                            receiver,
                            &dest,
                        );
                        self.push(&format!("        {call};"));
                        if self.statement_plan().is_some_and(super::super::plan::transfers) {
                            self.emit_planned_release(&dest, self.planned_release_recipe(|target| matches!(target, Target::Pointee(_)), &ty), &ty);
                        }
                        self.push("    }");
                    }
                    return;
                }
                let call = self.call(callee, type_args, args, receiver);
                let prefix = match result {
                    Some(place) => format!("{} = ", self.place(place)),
                    None => String::new(),
                };
                self.push(&format!("    {prefix}{call};"));
            }
        }
    }

    /// Renders a `panic` message for the C runtime.
    ///
    /// The runtime takes a pointer and a length, so no NUL terminator is
    /// required. A string literal's bytes live in static storage and are
    /// passed directly. Every other form is evaluated once into a
    /// block-local of its own type, so the pointer and the length read the
    /// same value and a side-effecting message expression runs once: a `str`
    /// view passes its pointer and length, an owned `String` passes its
    /// handle through the string accessors, and any other type keeps today's
    /// behavior.
    pub(in crate::codegen) fn emit_panic(&mut self, arg: Option<&Value>) {
        let Some(arg) = arg else {
            self.push("    cl_panic((const unsigned char *)\"panic\", (usize)5);");
            return;
        };
        // The message argument may carry runtime guards and a deferred
        // materialization (an element read or an index), so they run first,
        // exactly as they do for a call argument.
        self.emit_guards(arg);
        if let ValueKind::Str(text) = &arg.kind {
            let escaped = escape_c_string(text.as_bytes());
            self.push(&format!(
                "    cl_panic((const unsigned char *){escaped}, (usize){});",
                text.len()
            ));
            return;
        }
        let ty = self.substitute(&arg.ty);
        let local = self.unique_local("__cl_panic_msg");
        let decl = declarator(&ty, &local, self.types);
        let lowered = self.store_text(arg, &ty);
        self.push("    {");
        self.push(&format!("        {decl} = {lowered};"));
        match &ty.kind {
            TyKind::Handle(name) if name == "String" => {
                self.push(&format!(
                    "        cl_panic((const unsigned char *)cl_string_ptr({local}), (usize)cl_string_len({local}));"
                ));
            }
            TyKind::Str | TyKind::StaticStr => {
                self.push(&format!(
                    "        cl_panic((const unsigned char *)({local}).ptr, (usize)(({local}).len));"
                ));
            }
            TyKind::CString | TyKind::Raw(_) => {
                // A C string pointer is NUL-terminated, so its byte length is
                // measured at the call. This keeps the pointer forms printing
                // their text, as they did before the length-based runtime.
                self.push(&format!(
                    "        cl_panic((const unsigned char *)({local}), (usize)cl_cstring_len((const char *)({local})));"
                ));
            }
            _ => {
                self.push(&format!("        cl_panic({local}, (usize)0);"));
            }
        }
        self.push("    }");
    }

    /// The declared parameter modes of a known user or `ffi` function.
    pub(in crate::codegen) fn callee_modes(&self, callee: &str) -> Option<Vec<clc_front::backend::ast::Mode>> {
        if let Some(info) = self.resolve_function(callee) {
            return Some(info.decl.params.iter().map(|param| param.mode).collect());
        }
        self.ffi_callee_signature(callee)
            .map(|signature| signature.params.iter().map(|param| param.mode).collect())
    }

    /// The declared parameter types of a known user or `ffi` function.
    ///
    /// A user signature resolves through the emitter's current generic
    /// substitution, so a call inside a generic body sees the concrete
    /// parameter types. The call-site renderer uses this to widen a `String`
    /// argument to the `str` view a parameter expects.
    pub(in crate::codegen) fn callee_param_types(&self, callee: &str) -> Option<Vec<Ty>> {
        if let Some(info) = self.resolve_function(callee) {
            let names = type_param_names(info.decl);
            return Some(
                info.decl
                    .params
                    .iter()
                    .map(|param| {
                        let ty = self.resolve_in_module(&info.module, &param.ty, &names);
                        substitute_in(&ty, &self.subst)
                    })
                    .collect(),
            );
        }
        self.ffi_callee_signature(callee).map(|signature| {
            signature
                .params
                .iter()
                .map(|param| resolve_ty(&param.ty, &[], self.types.table))
                .collect()
        })
    }

    /// The parameter types of a known user function under the call's type
    /// arguments.
    ///
    /// The call's own type arguments fix the callee's parameters, so the
    /// caller's substitution must not leak into them: the declared parameter
    /// types are resolved fresh and the instance's arguments are applied.
    /// `type_args` are the call's concrete arguments, as the prepared body
    /// resolved them (or, in a module initializer, as its lowering resolved
    /// them). Without type arguments the callee is not generic and
    /// [`Self::callee_param_types`] already carries its signature; an `ffi`
    /// callee has no type parameters and keeps its own signature.
    pub(in crate::codegen) fn instance_param_types(&self, callee: &str, type_args: &[Ty]) -> Option<Vec<Ty>> {
        if type_args.is_empty() {
            return self.callee_param_types(callee);
        }
        let info = self.resolve_function(callee)?;
        let names = type_param_names(info.decl);
        Some(
            info.decl
                .params
                .iter()
                .map(|param| {
                    let ty = self.resolve_in_module(&info.module, &param.ty, &names);
                    substitute_instance(&ty, &names, type_args)
                })
                .collect(),
        )
    }

    /// The declared return type of a known user function, with the active
    /// generic substitution applied.
    ///
    /// `None` for an unknown callee or an intrinsic, whose result type the
    /// emitter does not need to name here. The call-site renderer uses this to
    /// learn whether a result is a by-value fixed array, which C lowers through
    /// a hidden destination argument.
    pub(in crate::codegen) fn callee_return_type(&self, callee: &str) -> Option<Ty> {
        self.resolve_function(callee).map(|info| {
            let names = type_param_names(info.decl);
            let ty = self.resolve_in_module(&info.module, &info.decl.returns, &names);
            self.substitute(&ty)
        })
    }

    /// The declared return type of a call whose callee is a value.
    ///
    /// A func-typed local or parameter wins over a same-named module function,
    /// because a binding shadows a module name; the local's signature then
    /// decides whether a fixed-array result needs the hidden destination. A
    /// callable field carries its signature on the receiver value, a lambda
    /// capture through the environment, a module-level func-typed global on
    /// its own symbol, and a callable-bound closure parameter on its two-word
    /// value. Every other callee resolves as a named function.
    pub(in crate::codegen) fn callee_result_type(
        &self,
        callee: &str,
        receiver: Option<&ir::Value>,
    ) -> Option<Ty> {
        if let Some(ty) = self.callee_func_type(callee, receiver) {
            if let TyKind::Func(signature) = &ty.kind {
                return Some((*signature.returns).clone());
            }
        }
        if let Some(ty) = self.closure_param_type(callee) {
            if let TyKind::Closure(closure) = &ty.kind {
                return Some((*closure.returns).clone());
            }
        }
        self.callee_return_type(callee)
    }

    /// The function type of a call whose callee is a func value.
    ///
    /// A callable receiver (a struct field or a call result), a func-typed
    /// local or parameter, a lambda capture, and a module-level func-typed
    /// global all carry the signature the argument renderer needs. A declared
    /// function, an `ffi` function, and an intrinsic yield `None`, so those
    /// calls keep the declared-signature path.
    pub(in crate::codegen) fn callee_func_type(&self, callee: &str, receiver: Option<&ir::Value>) -> Option<Ty> {
        if let Some(receiver) = receiver {
            let ty = self.substitute(&receiver.ty);
            if matches!(ty.kind, TyKind::Func(_)) {
                return Some(ty);
            }
        }
        if let Some(ty) = self.func_value_type(callee) {
            return Some(ty);
        }
        // A module-level func-typed global resolves through its own identity:
        // a qualified or imported spelling names the exact binding, and a
        // bare name is taken only when the current module declares it or a
        // single module does.
        self.func_global_binding(callee).map(|(_, ty)| ty)
    }

    /// The checked type of a func-typed local, parameter, or lambda capture.
    ///
    /// The declaration order mirrors the call-resolution order in the
    /// lowering: a local or parameter shadows a capture, which shadows a
    /// module name. `None` when the name is not a func-typed binding.
    pub(in crate::codegen) fn func_value_type(&self, name: &str) -> Option<Ty> {
        if let Some(function) = self.function {
            let declared = function
                .locals
                .iter()
                .map(|local| (&local.name, &local.ty))
                .chain(
                    function
                        .params
                        .iter()
                        .map(|param| (&param.name, &param.ty)),
                );
            for (local, ty) in declared {
                if local == name
                    || self
                        .local_names
                        .get(local)
                        .is_some_and(|c_name| c_name == name)
                {
                    let ty = self.substitute(ty);
                    return matches!(ty.kind, TyKind::Func(_)).then_some(ty);
                }
            }
        }
        let site = self.function?.lambda_site?;
        let closure = self.sema.closures().get(&site)?;
        let capture = closure
            .captures
            .iter()
            .find(|capture| capture.name == name)?;
        let ty = self.substitute(&capture.ty);
        matches!(ty.kind, TyKind::Func(_)).then_some(ty)
    }

}
