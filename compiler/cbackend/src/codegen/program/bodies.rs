//! Function-body dispatch, hook support, the entry stub and lifted emissions.

use std::collections::BTreeSet;

use clc_front::backend::ir::{
    self, CallbackPlan, ConcreteBody, HookPlan, Origin,
};
use clc_front::backend::types::{Ty, TyKind};

use super::super::types::{
    c_type, lambda_name, mangle_module, LambdaPart,
};
use super::super::names::hook_wrapper_symbol;
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Writes every prepared body in the front end's order: user functions
    /// in module and source order, then one body per generic instance, then
    /// the lifted lambdas (once when shared, once per enclosing instance when
    /// the body mentions a parameter).
    pub(in crate::codegen) fn emit_bodies(&mut self) {
        for (body, plan) in self.concrete.iter().zip(self.plans) {
            if matches!(body.origin(), Origin::Lifted { .. }) {
                self.emit_lifted_function(body, plan);
            } else if let Some(decl) = self.origin_function(body.origin()) {
                self.emit_function(decl, body, plan);
            }
        }
    }

    /// The declaration a prepared body comes from; none for a lifted lambda.
    pub(in crate::codegen) fn origin_function(&self, origin: &Origin) -> Option<&'a ir::FunctionDecl> {
        match origin {
            Origin::Declared { module, name } | Origin::Instance { module, name, .. } => {
                let id = ir::FunctionId { module: module.clone(), name: name.clone() };
                self.declarations.functions.get(&id)
            }
            Origin::Lifted { .. } => None,
        }
    }

    /// Writes the callback environment stack, trampolines, and wrappers.
    ///
    /// The stack is a linked list of caller-frame nodes; no heap allocation is
    /// involved. One trampoline is emitted per capturing callback and one
    /// wrapper per hook call site. Both are `static`: they are reached only
    /// through the generated call, never by name from another unit.
    pub(in crate::codegen) fn emit_hook_support(&mut self) {
        let wrappers = self.hooks();
        if wrappers.is_empty() {
            return;
        }
        // The environment-stack support exists for the program's hook
        // lambdas, so each of its items is mapped to the first one's line.
        let first_site = wrappers
            .first()
            .and_then(|wrapper| wrapper.callbacks.first())
            .map(|callback| callback.closure.id);
        let support_line = |emitter: &mut Self| {
            if let Some(site) = first_site {
                emitter.emit_lambda_line_directive(site);
            }
        };
        support_line(self);
        self.push("struct ClHookEnvNode {");
        self.push("    unsigned long id;");
        self.push("    void *env;");
        self.push("    struct ClHookEnvNode *prev;");
        self.push("};");
        support_line(self);
        self.push("static struct ClHookEnvNode *cl_hook_env_top;");
        support_line(self);
        self.push(
            "static void cl_hook_env_push(struct ClHookEnvNode *node, unsigned long id, void *env)",
        );
        self.push("{");
        self.push("    node->id = id;");
        self.push("    node->env = env;");
        self.push("    node->prev = cl_hook_env_top;");
        self.push("    cl_hook_env_top = node;");
        self.push("}");
        support_line(self);
        self.push("static void cl_hook_env_pop(struct ClHookEnvNode *node)");
        self.push("{");
        self.push("    cl_hook_env_top = node->prev;");
        self.push("}");
        support_line(self);
        self.push("static void *cl_hook_env_find(unsigned long id)");
        self.push("{");
        self.push("    struct ClHookEnvNode *node = cl_hook_env_top;");
        self.push("    while (node) {");
        self.push("        if (node->id == id) { return node->env; }");
        self.push("        node = node->prev;");
        self.push("    }");
        self.push("    return 0;");
        self.push("}");
        self.push("");
        let mut emitted_trampolines = BTreeSet::new();
        for wrapper in wrappers {
            for callback in &wrapper.callbacks {
                if !emitted_trampolines.insert(callback.hook_id) {
                    continue;
                }
                self.emit_hook_trampoline(callback);
            }
        }
        for wrapper in wrappers {
            self.emit_hook_wrapper(wrapper);
        }
    }

    /// The C symbol of one callback trampoline.
    pub(super) fn hook_trampoline_symbol(&self, callback: &CallbackPlan) -> String {
        format!("cl_hooktramp_{}", callback.hook_id)
    }

    /// The exact declared signature of one callback trampoline.
    ///
    /// The trampoline is the function pointer the C hook receives, so its
    /// parameters and return use the `ffi` ABI spelling. The accepted
    /// signature set guarantees the lifted lambda's language spelling is
    /// ABI-compatible; on m68k `LONG` and `i32` are distinct C spellings of
    /// the same width, and only the ABI spelling converts to the hook's
    /// function-pointer type without a warning.
    pub(super) fn hook_trampoline_signature(&self, callback: &CallbackPlan) -> String {
        let closure = &callback.closure;
        let params: Vec<String> = closure
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| self.ffi_c_declarator(ty, &format!("a{index}")))
            .collect();
        self.ffi_function_declarator(
            &closure.returns,
            params,
            &self.hook_trampoline_symbol(callback),
        )
    }

    /// Writes the trampoline that finds its environment and calls the lambda.
    pub(super) fn emit_hook_trampoline(&mut self, callback: &CallbackPlan) {
        let signature = self.hook_trampoline_signature(callback);
        let environment = lambda_name(LambdaPart::Environment, callback.hook_id, None);
        let lambda = lambda_name(LambdaPart::Function, callback.hook_id, None);
        self.emit_lambda_line_directive(callback.closure.id);
        self.push(&format!("static {signature}"));
        self.push("{");
        self.push(&format!(
            "    struct {environment} *__env = (struct {environment} *)cl_hook_env_find({});",
            callback.hook_id
        ));
        self.push("    if (!__env) {");
        self.push(
            "        cl_trap(\"E11215\", \"callback invoked after its C hook returned\");",
        );
        self.push("    }");
        let arguments: Vec<String> = callback
            .closure
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                let name = format!("a{index}");
                let language = c_type(&self.substitute(ty), self.types);
                let abi = self.ffi_c_type(ty);
                if language == abi {
                    name
                } else if matches!(ty.kind, TyKind::Func(_)) {
                    // A function-pointer parameter uses the same
                    // `void (*)(void)` intermediate the call boundary uses,
                    // so the strict `-Wcast-function-type` warning stays off.
                    format!("({language})(void (*)(void))({name})")
                } else {
                    format!("({language})({name})")
                }
            })
            .collect();
        let arguments = if arguments.is_empty() {
            "__env".to_owned()
        } else {
            format!("__env, {}", arguments.join(", "))
        };
        if callback.closure.returns.is_void() {
            self.push(&format!("    {lambda}({arguments});"));
        } else {
            let language = c_type(
                &self.substitute(&callback.closure.returns),
                self.types,
            );
            let abi = self.ffi_c_type(&callback.closure.returns);
            let cast = if language == abi {
                String::new()
            } else {
                format!("({abi})")
            };
            self.push(&format!("    return {cast}{lambda}({arguments});"));
        }
        self.push("}");
        self.push("");
    }

    /// The parameter declarations of a hook wrapper.
    ///
    /// The original `ffi` parameters keep their ABI spelling, so the wrapper
    /// forwards exactly what the C prototype expects. Each callback adds one
    /// pointer to its generated environment struct.
    pub(super) fn hook_wrapper_params(&self, wrapper: &HookPlan) -> Vec<String> {
        let mut params: Vec<String> = wrapper
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| self.ffi_c_declarator(ty, &format!("p{index}")))
            .collect();
        for (index, callback) in wrapper.callbacks.iter().enumerate() {
            let environment = lambda_name(LambdaPart::Environment, callback.hook_id, None);
            params.push(format!("struct {environment} *env{index}"));
        }
        params
    }

    /// Writes one wrapper that installs the callback environments and forwards.
    pub(super) fn emit_hook_wrapper(&mut self, wrapper: &HookPlan) {
        let signature =
            self.ffi_function_declarator(&wrapper.returns, self.hook_wrapper_params(wrapper), &hook_wrapper_symbol(wrapper));
        if let Some(callback) = wrapper.callbacks.first() {
            self.emit_lambda_line_directive(callback.closure.id);
        }
        self.push(&format!("static {signature}"));
        self.push("{");
        if !wrapper.returns.is_void() {
            self.push(&format!(
                "    {};",
                self.ffi_c_declarator(&wrapper.returns, "__cl_hook_result")
            ));
        }
        for (index, callback) in wrapper.callbacks.iter().enumerate() {
            self.push(&format!("    struct ClHookEnvNode n{index};"));
            self.push(&format!(
                "    cl_hook_env_push(&n{index}, {}, env{index});",
                callback.hook_id
            ));
        }
        let args: Vec<String> = (0..wrapper.params.len())
            .map(|index| format!("p{index}"))
            .collect();
        let call = format!("{}({})", wrapper.callee, args.join(", "));
        if wrapper.returns.is_void() {
            self.push(&format!("    {call};"));
        } else {
            self.push(&format!("    __cl_hook_result = {call};"));
        }
        for index in (0..wrapper.callbacks.len()).rev() {
            self.push(&format!("    cl_hook_env_pop(&n{index});"));
        }
        if !wrapper.returns.is_void() {
            self.push("    return __cl_hook_result;");
        }
        self.push("}");
        self.push("");
    }

    /// The declaration of a name with an `ffi` ABI return type.
    ///
    /// A function-pointer return nests inside the declarator, exactly as the
    /// language declarator does, so an accepted callback or wrapper signature
    /// cannot produce `ret (*)(args) name(...)`.
    pub(super) fn ffi_function_declarator(&self, returns: &Ty, params: Vec<String>, name: &str) -> String {
        let params = if params.is_empty() {
            vec!["void".to_owned()]
        } else {
            params
        };
        if let TyKind::Func(signature) = &self.substitute(returns).kind {
            let pointer = format!("(*{name}({}))", params.join(", "));
            let nested: Vec<String> = signature
                .params
                .iter()
                .enumerate()
                .map(|(index, param)| self.ffi_c_declarator(&param.ty, &format!("a{index}")))
                .collect();
            return self.ffi_function_declarator(&signature.returns, nested, &pointer);
        }
        format!("{} {name}({})", self.ffi_c_type(returns), params.join(", "))
    }

    /// The declaration of a name with an `ffi` ABI type.
    pub(super) fn ffi_c_declarator(&self, ty: &Ty, name: &str) -> String {
        if let TyKind::Func(signature) = &self.substitute(ty).kind {
            let nested: Vec<String> = signature
                .params
                .iter()
                .enumerate()
                .map(|(index, param)| self.ffi_c_declarator(&param.ty, &format!("a{index}")))
                .collect();
            return self.ffi_function_declarator(
                &signature.returns,
                nested,
                &format!("(*{name})"),
            );
        }
        format!("{} {name}", self.ffi_c_type(ty))
    }

    /// Writes the `int main(void)` stub that runs inits then the user `main`.
    pub(in crate::codegen) fn emit_entry_stub(&mut self) {
        let inits: Vec<String> = self
            .declarations
            .init_order
            .iter()
            .map(|module| format!("    cl_init_{}();", mangle_module(module)))
            .collect();
        let entry = self.declarations.entry.as_ref();
        // The call is always spelled `main`. A function that only an import
        // names `main` then reaches a symbol nothing declares, so the C build
        // fails instead of the program running that function (issue #349).
        let main = entry.map(|entry| self.user_symbol(&entry.function.module, "main"));
        // A module-private function is emitted `static`, so a helper no caller
        // reaches would fail `-Wunused-function`. Referencing each private
        // function once from the entry stub keeps the definition used without
        // a compiler extension. The reference is an address read inside a
        // `sizeof`, which is portable: both GCC and vbcc accept it, whereas a
        // bare `(void)fn;` cast is flagged by vbcc as a no-effect statement.
        let references = self.private_function_references();
        // The entry stub stands for the program's `main` declaration.
        if let Some(entry) = entry {
            self.emit_line_directive(entry.span);
        }
        self.push("int main(void)");
        self.push("{");
        for line in inits {
            self.push(&line);
        }
        for symbol in references {
            self.push(&format!("    if (sizeof(&{symbol})) {{ }}"));
        }
        match main {
            Some(symbol) => self.push(&format!("    return {symbol}();")),
            None => self.push("    return 0;"),
        }
        self.push("}");
        self.push("");
    }

    /// The C symbols of every module-private function and generic instance.
    ///
    /// A generic template is not defined on its own, so only its concrete
    /// instances are referenced. An exported function already has external
    /// linkage and never triggers the unused-function warning.
    pub(super) fn private_function_references(&self) -> Vec<String> {
        let mut symbols: Vec<String> = Vec::new();
        for decl in self.declarations.functions.values() {
            if decl.exported || !decl.type_params.is_empty() {
                continue;
            }
            symbols.push(self.function_symbol(&decl.id));
        }
        for (_, name, key) in self.instance_bodies() {
            symbols.push(self.instance_symbol(name, key));
        }
        for emission in self.lifted_emissions() {
            symbols.push(emission.symbol());
        }
        symbols
    }


    /// The lifted lambda emissions this program needs, in the front end's
    /// order.
    ///
    /// A lifted function in a non-generic declaration, or one whose types never
    /// mention an enclosing parameter, keeps the single shared emission. A
    /// lifted function that mentions a parameter is emitted once per recorded
    /// enclosing specialization; with no recorded instance it is not emitted at
    /// all, because its body cannot be spelled with an unresolved parameter.
    /// The prepared program lists each (site, instance) once, so a site the
    /// loop's speculative pass lowered twice never redefines the environment
    /// struct, the closure typedef, or the lifted function.
    pub(in crate::codegen) fn lifted_emissions(&self) -> Vec<LiftedEmission<'a>> {
        self.concrete
            .iter()
            .filter_map(|body| {
                let Origin::Lifted { site, .. } = body.origin() else {
                    return None;
                };
                let capturing = self
                    .closure(*site)
                    .is_some_and(|closure| !closure.captures.is_empty());
                Some(LiftedEmission {
                    function: &self.ownership.functions()[body.function()],
                    body,
                    site: *site,
                    capturing,
                })
            })
            .collect()
    }
}

/// One lifted lambda emission: the lifted function, its prepared body, its
/// site and whether it captures.
pub(in crate::codegen) struct LiftedEmission<'a> {
    /// The lifted function to write.
    pub(in crate::codegen) function: &'a ir::Function,
    /// The prepared body: the enclosing instance's key and substitution for
    /// a specialization (none for a shared emission) and the concrete types.
    pub(in crate::codegen) body: &'a ConcreteBody,
    /// The lambda site the lifted function came from.
    pub(super) site: usize,
    /// True when the lambda captures at least one binding.
    pub(super) capturing: bool,
}

impl LiftedEmission<'_> {
    /// The C symbol of the lifted function.
    pub(super) fn symbol(&self) -> String {
        lambda_name(LambdaPart::Function, self.site, self.body.key())
    }
}
