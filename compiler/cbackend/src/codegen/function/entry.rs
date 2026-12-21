//! Function and lifted-function prologues, signatures and local declarations.

use std::collections::BTreeSet;

use clc_front::backend::ir::{self, BodyPlan, ConcreteBody, ParameterForm};
use clc_front::backend::types::{Ty, TyKind};

use super::super::types::{declarator, function_declarator};
use super::super::{sanitize_identifier, Emitter, FuncInfo};

/// The C name of a lifted lambda's environment struct, for the enclosing
/// instance `key` (none for a shared emission).
///
/// The instance spelling mirrors the callable and lifted names, so the
/// environment a creation site builds is the one the specialized lifted
/// function expects.
fn env_struct_name(site: usize, key: Option<&str>) -> String {
    match key {
        Some(key) => format!("struct ClEnv_{site}__{key}"),
        None => format!("struct ClEnv_{site}"),
    }
}
use super::super::plan::releases_place;
use super::unread::{frame_bytes, unread_locals};
impl<'a> Emitter<'a> {
    // -- function emission ---------------------------------------------------

    /// Emits one declared function or generic instance from its prepared
    /// body.
    ///
    /// The body carries the lowered graph, the instance's substitution and
    /// symbol key (none for a non-generic function) and the concrete types of
    /// its parameters, return, locals and temporaries.
    pub(in crate::codegen) fn emit_function(&mut self, info: &FuncInfo<'a>, body: &'a ConcreteBody, plan: &'a BodyPlan) {
        self.subst = body.substitution().clone();
        self.instance_key = body.key().map(str::to_owned);
        self.used_names.clear();
        self.local_names.clear();
        self.pointer_params.clear();
        self.scope_actions.clear();
        self.deferred_at.clear();
        self.cleanup_at = None;
        self.rungs.clear();
        self.labels.clear();
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.result_var = None;
        self.reachable.clear();
        self.emitted.clear();
        self.pending_labels.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.cleanup_frames.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.loop_entry.clear();
        self.suppress_output = false;

        let function = &self.ownership.functions()[body.function()];
        self.seed_generated_names(function.temps.len());
        self.function = Some(function);
        self.body = Some(body);
        self.body_plan = Some(plan);
        self.sites = ir::SiteIndex::of(function);
        self.current_module = info.module.clone();
        self.return_ty = body.return_type().clone();
        // A by-value fixed-array return is written into the hidden trailing
        // out-parameter, so the caller's destination is the result variable on
        // every path, with or without a cleanup ladder.
        if plan.hidden_result() {
            self.result_var = Some("__cl_ret".to_owned());
        }

        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        for ((param, form), c_name) in function.params.iter().zip(plan.parameter_forms()).zip(param_names) {
            self.used_names.insert(c_name.clone());
            self.local_names.insert(param.name.clone(), c_name);
            if *form == ParameterForm::ByPointer {
                self.pointer_params.insert(param.name.clone());
            }
        }
        self.name_locals(function);

        self.collect_cleanup(function);
        let has_cleanup = self.scope_actions.values().any(|actions| !actions.is_empty());
        if has_cleanup && !self.return_ty.is_void() {
            self.result_var = Some("__cl_ret".to_owned());
        }
        self.check_stack_frame(function, body, info.decl.name_span);

        let symbol = match body.key() {
            Some(key) => self.instance_symbol(&info.decl.name, key),
            None => self.function_symbol(&info.module, &info.decl.name),
        };
        let signature = self.signature_with_symbol(&info.module, info.decl, &self.subst, Some(plan.parameter_forms()), &symbol);
        // The header and the hoisted declarations belong to the `func` line;
        // the body's statements map their own lines.
        self.emit_line_directive(info.decl.span);
        self.push(&signature);
        self.push("{");
        self.emit_local_declarations(function, body);
        self.emit_structured_body(function, has_cleanup);
        self.emit_closing_return();
        self.push("}");
        self.push("");

        self.function = None;
    }

    /// Emits one lambda's lifted function body.
    ///
    /// A lifted function has no source declaration, so its symbol comes from the
    /// lambda site and its captures are read through the leading environment
    /// parameter. A capture-less lambda's function takes only the lambda's own
    /// parameters. A lifted function in a generic body is prepared per
    /// enclosing instance when specialized, so its parameter, local, and
    /// return types are the instance's concrete types and its C name carries
    /// the instance key.
    pub(in crate::codegen) fn emit_lifted_function(&mut self, body: &'a ConcreteBody, plan: &'a BodyPlan) {
        let function = &self.ownership.functions()[body.function()];
        let Some(site) = function.lambda_site else {
            return;
        };
        let capturing = self
            .closure(site)
            .is_some_and(|closure| !closure.captures.is_empty());

        // The shared emission has neither a substitution nor an instance key;
        // a specialized emission installs both so every type and closure name
        // resolves to the instance.
        self.subst = body.substitution().clone();
        self.instance_key = body.key().map(str::to_owned);
        self.used_names.clear();
        self.seed_generated_names(function.temps.len());
        self.local_names.clear();
        self.pointer_params.clear();
        self.scope_actions.clear();
        self.deferred_at.clear();
        self.cleanup_at = None;
        self.rungs.clear();
        self.labels.clear();
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.result_var = None;
        self.reachable.clear();
        self.emitted.clear();
        self.pending_labels.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.cleanup_frames.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.loop_entry.clear();
        self.suppress_output = false;

        self.function = Some(function);
        self.body = Some(body);
        self.body_plan = Some(plan);
        self.sites = ir::SiteIndex::of(function);
        self.current_module = function.module.clone();
        self.return_ty = body.return_type().clone();
        // A by-value fixed-array return is written into the hidden trailing
        // out-parameter, so the caller's destination is the result on every
        // path, with or without a cleanup ladder.
        if plan.hidden_result() {
            self.result_var = Some("__cl_ret".to_owned());
        }

        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        for (param, c_name) in function.params.iter().zip(param_names) {
            self.used_names.insert(c_name.clone());
            self.local_names.insert(param.name.clone(), c_name);
        }
        self.name_locals(function);

        self.collect_cleanup(function);
        let has_cleanup = self.scope_actions.values().any(|actions| !actions.is_empty());
        if has_cleanup && !self.return_ty.is_void() {
            self.result_var = Some("__cl_ret".to_owned());
        }

        let symbol = match body.key() {
            Some(key) => format!("cl_lambda_{site}__{key}"),
            None => format!("cl_lambda_{site}"),
        };
        let signature = self.lifted_signature(body, site, capturing, &symbol);
        // The lifted function carries its lambda's span: the ownership stage
        // numbers a capture-less lambda's site on its own, so the site number
        // does not name a semantic lambda site.
        if let Some(span) = function.lambda_span {
            self.emit_line_directive(span);
        }
        self.push(&signature);
        self.push("{");
        self.emit_local_declarations(function, body);
        if capturing {
            // The environment parameter is only read when the body touches a
            // capture, so name it to keep `-Wunused-parameter` quiet.
            self.push("    if (sizeof(&__env)) { }");
        }
        self.emit_structured_body(function, has_cleanup);
        self.emit_closing_return();
        self.push("}");
        self.push("");

        self.function = None;
    }

    /// Gives every local of `function` its C name in the local-name table.
    ///
    /// A source local takes its escaped source spelling and a generated local
    /// (a generated owner) keeps the compiler's spelling; the IR flag tells
    /// them apart, so a source local named like a generated one is still
    /// escaped. A name listed twice (a speculative pass can record one binding
    /// again) is named once. The parameters are named before this runs, so a
    /// local never takes a parameter's spelling.
    pub(in crate::codegen) fn name_locals(&mut self, function: &ir::Function) {
        let mut declared: BTreeSet<String> = BTreeSet::new();
        for local in &function.locals {
            if !declared.insert(local.name.clone()) {
                continue;
            }
            let c_name = if local.generated {
                self.unique_local(&local.name)
            } else {
                self.unique_source_local(&local.name)
            };
            self.local_names.insert(local.name.clone(), c_name);
        }
    }

    /// The C signature of one lifted lambda function.
    ///
    /// A capturing lambda's function takes a leading environment pointer named
    /// `__env`; a capture-less one has only the lambda parameters. The function
    /// is always `static`, because a lifted lambda is reached only through its
    /// value, never by name from another translation unit. The shared
    /// declarator adds the hidden destination for a by-value fixed-array return
    /// and nests a func-typed return, so the lifted function's signature cannot
    /// drift from the value that calls it. The parameter and return types are
    /// the prepared body's, so a specialization takes the instance's concrete
    /// types.
    pub(in crate::codegen) fn lifted_signature(
        &self,
        body: &ConcreteBody,
        site: usize,
        capturing: bool,
        symbol: &str,
    ) -> String {
        let function = &self.ownership.functions()[body.function()];
        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        let params: Vec<String> = body
            .param_types()
            .iter()
            .zip(param_names)
            .map(|(ty, c_name)| declarator(ty, &c_name, self.types))
            .collect();
        let env = capturing.then(|| format!("{} *__env", env_struct_name(site, body.key())));
        let signature = function_declarator(body.return_type(), params, symbol, env, self.types);
        format!("static {signature}")
    }

    /// The declared type of one compiler temporary.
    ///
    /// A temporary's recorded type can still be opaque when a generic body
    /// created it for a value the instance resolves. The prepared body then
    /// names the temporary's own type, resolved from the value that fills it,
    /// so every use agrees with the instance's shape.
    pub(in crate::codegen) fn temp_type(&self, id: ir::TempId, recorded: &Ty) -> Ty {
        let substituted = self.substitute(recorded);
        if !substituted.is_unknown() {
            return substituted;
        }
        self.body
            .and_then(|body| body.temp_types().get(id as usize))
            .cloned()
            .unwrap_or(substituted)
    }

    /// Writes the hoisted local declarations, the temporaries, and the result.
    pub(in crate::codegen) fn emit_local_declarations(&mut self, function: &'a ir::Function, body: &'a ConcreteBody) {
        let unread = unread_locals(
            function,
            |site, place| {
                self.planned_only(self.planned(&site).map(|ops| super::super::plan::releases(ops, |target| releases_place(target, place))))
            },
            |ty| clc_front::backend::types::is_null_shaped(&self.substitute(ty)),
            |ty| self.carries_null_value(ty),
            |place| self.resolved_place_ty(place),
        );
        let mut written: BTreeSet<String> = BTreeSet::new();
        for (local, ty) in function.locals.iter().zip(body.local_types()) {
            if !written.insert(local.name.clone()) {
                continue;
            }
            let c_name = self
                .local_names
                .get(&local.name)
                .cloned()
                .unwrap_or_else(|| sanitize_identifier(&local.name));
            let empty = self.empty_state(ty);
            self.push(&format!("    {} = {};", declarator(ty, &c_name, self.types), empty));
            // A local the emitted code never reads would otherwise fail
            // `-Wunused-but-set-variable` under `-Werror`, because the hoisted
            // declaration initializes it. A `sizeof` test marks the value as
            // deliberately unused without an effect; a read local is
            // unaffected. The test is portable: both the host and m68k GCC
            // accept a bare `(void)` cast, but vbcc reports it as a
            // no-effect statement, so the standard cast is not used here.
            if unread.contains(&local.name) {
                self.push(&format!("    if (sizeof({c_name})) {{ }}"));
            }
        }
        for (index, ty) in body.temp_types().iter().enumerate() {
            // A pointer-like temporary starts at the null pointer constant
            // `0`, so every temporary declaration is one uniform `= 0;` shape;
            // the value is the same null state as `NULL`.
            let pointer_like = matches!(
                ty.kind,
                TyKind::Handle(_)
                    | TyKind::Raw(_)
                    | TyKind::CString
                    | TyKind::Func(_)
            );
            let empty = if pointer_like {
                "0".to_owned()
            } else {
                self.empty_state(ty)
            };
            self.push(&format!(
                "    {} = {};",
                declarator(ty, &format!("__cl_tmp{index}"), self.types),
                empty
            ));
            // A compiler temporary may only be written on a path that never
            // reads it, so mark it deliberately used to keep the emitted C
            // free of `-Wunused-but-set-variable`. A `sizeof` test is used
            // instead of a `(void)` cast because vbcc flags the cast as a
            // no-effect statement.
            self.push(&format!("    if (sizeof(__cl_tmp{index})) {{ }}"));
        }
        if let Some(result) = self.result_var.clone() {
            // A fixed-array result is the hidden out-parameter the caller
            // passed in, so it already exists as a parameter and must not be
            // redeclared as a local. It may go unwritten when every path
            // panics, so it is marked used to keep the emitted C free of
            // `-Wunused-parameter`. Every other result is a hoisted local.
            if self.return_ty.is_fixed_array() {
                self.push("    if (sizeof(&__cl_ret)) { }");
            } else {
                let ret = self.return_ty.clone();
                let empty = self.empty_state(&ret);
                self.push(&format!("    {} = {};", declarator(&ret, &result, self.types), empty));
            }
        }
        // Reference every parameter so an unused one does not fail the
        // `-Wunused-parameter` check the emitted C must pass. A `sizeof` test
        // on the parameter's address names it without reading it, which
        // satisfies both the host and m68k GCC and vbcc; the address form also
        // avoids `-Wsizeof-array-argument` for an array parameter. A used
        // parameter is unaffected by the extra statement.
        for param in &function.params {
            let c_name = self
                .local_names
                .get(&param.name)
                .cloned()
                .unwrap_or_else(|| sanitize_identifier(&param.name));
            self.push(&format!("    if (sizeof(&{c_name})) {{ }}"));
        }
    }

    /// Reports W10004 when the summed frame of the function is too large.
    ///
    /// Every local, parameter, and temporary contributes its exact size, as
    /// the prepared body types the frame; one whose size the type table does
    /// not model is left out rather than guessed, so it cannot hide the rest
    /// of the frame.
    pub(in crate::codegen) fn check_stack_frame(&mut self, function: &'a ir::Function, body: &ConcreteBody, span: clc_front::backend::span::Span) {
        let limit = self.profile.stack_frame_limit();
        let total = frame_bytes(body.frame_types().into_iter().map(|ty| self.types.size_of(ty)));
        if total > limit {
            self.warn(
                "W10004",
                format!("stack frame of '{}' is {total} bytes", function.name),
                span,
            );
        }
    }

}
