//! Function and lifted-function prologues, signatures and local declarations.

use std::collections::BTreeSet;

use clc_ir::{concrete, decls, graph};
use clc_ir::concrete::ConcreteBody;
use clc_ir::plan::{BodyPlan, ParameterForm};
use clc_ir::types::{Ty, TyKind};

use super::super::ctree::expr::{CExpr, PrefixToken};
use super::super::ctree::ident::CIdent;
use super::super::ctree::item::Storage;
use super::super::ctree::stmt::CStmt;
use super::super::ctree::ty::CDeclarator;
use super::super::plan::releases_place;
use super::super::types::{declared_type, environment_parameter, function_type};
use super::super::Emitter;
use super::unread::unread_locals;

impl<'a> Emitter<'a> {
    // -- function emission ---------------------------------------------------

    /// Emits one declared function or generic instance from its prepared
    /// body.
    ///
    /// The body carries the lowered graph, the instance's substitution and
    /// symbol key (none for a non-generic function) and the concrete types of
    /// its parameters, return, locals and temporaries.
    pub(in crate::codegen) fn emit_function(&mut self, decl: &'a decls::FunctionDecl, body: &'a ConcreteBody, plan: &'a BodyPlan) {
        let function = &self.program.functions[body.function()];
        let has_cleanup = self.open_prepared_body(function, body, plan, &decl.id.module);
        for (param, form) in function.params.iter().zip(plan.parameter_forms()) {
            if *form == ParameterForm::ByPointer {
                self.pointer_params.insert(param.name.clone());
            }
        }
        self.check_stack_frame(function, body, decl.name_span);

        let symbol = match body.key() {
            Some(key) => self.instance_symbol(&decl.id.name, key),
            None => self.function_symbol(&decl.id),
        };
        let (storage, signature) = self.signature_with_symbol(decl, &self.subst, Some(plan.parameter_forms()), &symbol);
        // The header and the hoisted declarations belong to the `func` line;
        // the body's statements map their own lines.
        self.emit_line_directive(decl.span);
        self.define(storage, signature, |emitter| {
            emitter.emit_local_declarations(function, body);
            emitter.emit_structured_body(function, has_cleanup);
        });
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
        let function = &self.program.functions[body.function()];
        let Some(site) = function.lambda_site else {
            return;
        };
        let capturing = self
            .closure(site)
            .is_some_and(|closure| !closure.captures.is_empty());
        let has_cleanup = self.open_prepared_body(function, body, plan, &function.module);

        let symbol = CIdent::lambda(site, body.key());
        let signature = self.lifted_signature(body, site, capturing, &symbol);
        // The lifted function carries its lambda's span: the ownership stage
        // numbers a capture-less lambda's site on its own, so the site number
        // does not name a semantic lambda site.
        if let Some(span) = function.lambda_span {
            self.emit_line_directive(span);
        }
        self.define(Storage::Static, signature, |emitter| {
            emitter.emit_local_declarations(function, body);
            if capturing {
                // The environment parameter is only read when the body touches a
                // capture, so name it to keep `-Wunused-parameter` quiet.
                emitter.mark_address_used(&CIdent::runtime("__env"));
            }
            emitter.emit_structured_body(function, has_cleanup);
        });
        self.function = None;
    }

    /// Opens the prepared body of `function` and returns whether it has a
    /// cleanup.
    ///
    /// The shared emission has neither a substitution nor an instance key; a
    /// specialized one installs both, so every type and closure name resolves
    /// to the instance.
    fn open_prepared_body(&mut self, function: &'a graph::Function, body: &'a ConcreteBody, plan: &'a BodyPlan, module: &str) -> bool {
        self.open_body(function);
        self.subst = body.substitution().clone();
        self.instance_key = body.key().map(str::to_owned);
        self.body = Some(body);
        self.body_plan = Some(plan);
        self.current_module = module.to_owned();
        self.return_ty = body.return_type().clone();
        // A by-value fixed-array return is written into the hidden trailing
        // out-parameter, so the caller's destination is the result variable on
        // every path, with or without a cleanup ladder.
        if plan.hidden_result() {
            self.result_var = Some(CIdent::runtime("__cl_ret"));
        }
        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        for (param, c_name) in function.params.iter().zip(param_names) {
            self.used_names.insert(c_name.as_str().to_owned());
            self.local_names.insert(param.name.clone(), c_name);
        }
        self.name_locals(function);
        for param in plan.copied_parameters().iter().map(|&at| &function.params[at]) {
            let copy = self.unique_own_parameter(&param.name);
            if let Some(passed) = self.local_names.insert(param.name.clone(), copy) {
                self.copied_params.insert(param.name.clone(), passed);
            }
        }

        self.collect_cleanup(function);
        let has_cleanup = self.has_cleanup();
        if has_cleanup && !self.return_ty.is_void() {
            self.result_var = Some(CIdent::runtime("__cl_ret"));
        }
        has_cleanup
    }

    /// Opens the body of `function`: forgets what belonged to the body written
    /// before and reserves the names the emitter generates.
    pub(in crate::codegen) fn open_body(&mut self, function: &'a graph::Function) {
        self.used_names.clear();
        self.seed_generated_names(function.temps.len());
        self.local_names.clear();
        self.pointer_params.clear();
        self.copied_params.clear();
        self.stmt_site = None;
        self.store_ops = None;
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
        self.copy_exit = None;
        self.loop_entry.clear();
        self.function = Some(function);
        self.sites = concrete::SiteIndex::of(function);
    }

    /// True when a scope of the open body owns a cleanup.
    pub(in crate::codegen) fn has_cleanup(&self) -> bool {
        self.scope_actions.values().any(|actions| !actions.is_empty())
    }

    /// Gives every local of `function` its C name in the local-name table.
    ///
    /// A source local takes its escaped source spelling and a generated local
    /// (a generated owner) keeps the compiler's spelling; the IR flag tells
    /// them apart, so a source local named like a generated one is still
    /// escaped. A name listed twice (a speculative pass can record one binding
    /// again) is named once. The parameters are named before this runs, so a
    /// local never takes a parameter's spelling.
    pub(in crate::codegen) fn name_locals(&mut self, function: &graph::Function) {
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
        symbol: &CIdent,
    ) -> CDeclarator {
        let function = &self.program.functions[body.function()];
        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        let env = capturing.then(|| environment_parameter(site, body.key()));
        let params = body
            .param_types()
            .iter()
            .zip(param_names)
            .map(|(ty, c_name)| CDeclarator::named(declared_type(ty, self.types), c_name));
        let signature = function_type(body.return_type(), env.into_iter().chain(params).collect(), self.types);
        CDeclarator::named(signature, symbol.clone())
    }

    /// The declared type of one compiler temporary.
    ///
    /// A temporary's recorded type can still be opaque when a generic body
    /// created it for a value the instance resolves. The prepared body then
    /// names the temporary's own type, resolved from the value that fills it,
    /// so every use agrees with the instance's shape.
    pub(in crate::codegen) fn temp_type(&self, id: graph::TempId, recorded: &Ty) -> Ty {
        let substituted = self.substitute(recorded);
        if !substituted.is_unknown() {
            return substituted;
        }
        self.body
            .and_then(|body| body.temp_types().get(id as usize))
            .cloned()
            .unwrap_or(substituted)
    }

    /// True when the temporary `id` holds the address of an array that a call
    /// gets.
    pub(in crate::codegen) fn holds_address(&self, id: graph::TempId) -> bool {
        self.body_plan.is_some_and(|plan| plan.passed_arrays().contains(&id))
    }

    /// The type of what the temporary `id` stores for a value of type `ty`.
    pub(in crate::codegen) fn stored_type(&self, id: graph::TempId, ty: &Ty) -> Ty {
        if self.holds_address(id) { Ty::raw(ty.clone()) } else { ty.clone() }
    }

    /// Writes the hoisted local declarations, the temporaries, and the result.
    pub(in crate::codegen) fn emit_local_declarations(&mut self, function: &'a graph::Function, body: &'a ConcreteBody) {
        let unread = unread_locals(
            function,
            |site, place| {
                self.planned_only(self.planned(&site).map(|ops| super::super::plan::releases(ops, |target| releases_place(target, place))))
            },
            |ty| clc_ir::types::is_null_shaped(&self.substitute(ty)),
            |ty| self.carries_null_value(ty),
            |place| self.resolved_place_ty(place),
        );
        for (param, ty) in function.params.iter().zip(body.param_types()) {
            if let Some(passed) = self.copied_params.get(&param.name).cloned() {
                let own = CExpr::name(self.local_ident(&param.name));
                let declared = CDeclarator::named(declared_type(ty, self.types), self.local_ident(&param.name));
                self.statement(CStmt::declaration(4, declared, None));
                self.call_runtime(4, "memcpy", vec![own.clone(), CExpr::name(passed), CExpr::size_of(own)]);
            }
        }
        let mut written: BTreeSet<String> = BTreeSet::new();
        for (local, ty) in function.locals.iter().zip(body.local_types()) {
            if !written.insert(local.name.clone()) {
                continue;
            }
            let c_name = self.local_ident(&local.name);
            self.declare(4, ty, &c_name, self.empty_value(ty));
            // A local the emitted code never reads would otherwise fail
            // `-Wunused-but-set-variable` under `-Werror`, because the hoisted
            // declaration initializes it. A `sizeof` test marks the value as
            // deliberately unused without an effect; a read local is
            // unaffected. The test is portable: both the host and m68k GCC
            // accept a bare `(void)` cast, but vbcc reports it as a
            // no-effect statement, so the standard cast is not used here.
            if unread.contains(&local.name) {
                self.mark_used(4, CExpr::name(c_name));
            }
        }
        for (index, ty) in body.temp_types().iter().enumerate() {
            let ty = &self.stored_type(index as graph::TempId, ty);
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
            let empty = if pointer_like { CExpr::integer(0) } else { self.empty_value(ty) };
            let temp = CIdent::temp(index);
            self.declare(4, ty, &temp, empty);
            // A compiler temporary may only be written on a path that never
            // reads it, so mark it deliberately used to keep the emitted C
            // free of `-Wunused-but-set-variable`. A `sizeof` test is used
            // instead of a `(void)` cast because vbcc flags the cast as a
            // no-effect statement.
            self.mark_used(4, CExpr::name(temp));
        }
        if let Some(result) = self.result_var.clone() {
            // A fixed-array result is the hidden out-parameter the caller
            // passed in, so it already exists as a parameter and must not be
            // redeclared as a local. It may go unwritten when every path
            // panics, so it is marked used to keep the emitted C free of
            // `-Wunused-parameter`. Every other result is a hoisted local.
            if self.return_ty.is_fixed_array() {
                self.mark_address_used(&result);
            } else {
                let ret = self.return_ty.clone();
                self.declare(4, &ret, &result, self.empty_value(&ret));
            }
        }
        // Reference every parameter so an unused one does not fail the
        // `-Wunused-parameter` check the emitted C must pass. A `sizeof` test
        // on the parameter's address names it without reading it, which
        // satisfies both the host and m68k GCC and vbcc; the address form also
        // avoids `-Wsizeof-array-argument` for an array parameter. A used
        // parameter is unaffected by the extra statement.
        for param in &function.params {
            self.mark_address_used(&self.local_ident(&param.name));
        }
    }

    /// Adds `if (sizeof(&name)) { }`, which counts as a use of `name` also
    /// when it is an array parameter.
    pub(in crate::codegen) fn mark_address_used(&mut self, name: &CIdent) {
        self.mark_used(4, CExpr::prefix(PrefixToken::AddressOf, CExpr::named(name)));
    }

    /// Reports W10004 when the summed frame of the function is too large.
    ///
    /// The prepared body sums its parameters, locals and temporaries.
    pub(in crate::codegen) fn check_stack_frame(&mut self, function: &'a graph::Function, body: &ConcreteBody, span: clc_ir::span::Span) {
        let limit = self.profile.stack_frame_limit();
        let total = body.frame_bytes();
        if total > limit {
            self.warn(
                "W10004",
                format!("stack frame of '{}' is {total} bytes", function.name),
                span,
            );
        }
    }
}
