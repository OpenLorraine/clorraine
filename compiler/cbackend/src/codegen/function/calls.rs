//! Calls and callee type queries.


use clc_front::backend::ir;
use clc_front::backend::types::{resolve_ty, substitute_instance, Ty, TyKind};

use super::super::{substitute_in, type_param_names, Emitter};

impl<'a> Emitter<'a> {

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
