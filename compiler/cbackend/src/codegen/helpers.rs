//! Shared emission helpers, symbol and local naming, and type resolution.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ast::{Expr, FuncDecl, Type};
use clc_front::backend::ir::{BodyPlan, ParameterForm};
use clc_front::backend::profile::Profile;
use clc_front::backend::span::Span;
use clc_front::backend::types::{resolve_ty, resolve_ty_folded, Ty, TyKind};

use super::{Emitter, FuncInfo};
use super::names::{c_string_body, first_free_spelling, sanitize_identifier, source_c_name, substitute_in, type_param_names};
use super::types::{declarator, function_declarator, mangle_module, type_key};
use super::types;

impl<'a> Emitter<'a> {
    // -- shared helpers ------------------------------------------------------

    /// Appends one line to the output.
    ///
    /// A planning pass suppresses output so the structured emitter can record
    /// the label set without writing a first copy of the body.
    pub(crate) fn push(&mut self, line: &str) {
        if self.suppress_output {
            return;
        }
        self.out.push_str(line);
        self.out.push('\n');
    }

    /// The resolved type of an expression, with any active generic
    /// substitution applied.
    pub(crate) fn expr_type(&self, expr: &Expr) -> Option<Ty> {
        self.sema
            .expr_types()
            .get(&(expr as *const Expr as usize))
            .cloned()
            .map(|ty| self.substitute(&ty))
    }

    /// Applies the active generic substitution to a type and marks closure
    /// types with the active instance specialization.
    pub(crate) fn substitute(&self, ty: &Ty) -> Ty {
        let substituted = substitute_in(ty, &self.subst);
        self.tag_closure_instance(substituted)
    }

    /// Marks every closure type in `ty` with the active instance spelling.
    ///
    /// A closure type created in a generic instance body names its specialized
    /// callable struct, so a local or temporary that holds it matches the
    /// environment and function pointer the creation site builds. A site with
    /// no specialization for the active instance is left alone, so shared
    /// lifted functions and non-generic closures keep their names.
    pub(super) fn tag_closure_instance(&self, ty: Ty) -> Ty {
        let Some(key) = self.instance_key.as_deref() else {
            return ty;
        };
        self.tag_closure_instance_with(ty, key)
    }

    /// The recursive worker of [`Self::tag_closure_instance`].
    pub(super) fn tag_closure_instance_with(&self, mut ty: Ty, key: &str) -> Ty {
        match &mut ty.kind {
            TyKind::Closure(closure) => {
                if closure.instance.is_none() && self.has_lifted_specialization(closure.id, key) {
                    closure.instance = Some(key.to_owned());
                }
            }
            TyKind::Raw(inner) => {
                **inner = self.tag_closure_instance_with((**inner).clone(), key);
            }
            TyKind::Array { element, .. } => {
                **element = self.tag_closure_instance_with((**element).clone(), key);
            }
            TyKind::Struct(_, args) => {
                for arg in args {
                    *arg = self.tag_closure_instance_with(arg.clone(), key);
                }
            }
            TyKind::Func(signature) => {
                for param in &mut signature.params {
                    param.ty = self.tag_closure_instance_with(param.ty.clone(), key);
                }
                signature.returns =
                    Box::new(self.tag_closure_instance_with((*signature.returns).clone(), key));
            }
            _ => {}
        }
        ty
    }

    /// True when the lifted site is emitted for the instance named `key`.
    pub(crate) fn has_lifted_specialization(&self, site: usize, key: &str) -> bool {
        self.ownership
            .lifted_specializations()
            .iter()
            .any(|specialization| {
                specialization.site == site && self.instance_typekey(&specialization.args) == key
            })
    }

    /// The empty-state initializer of a type under the selected profile.
    ///
    /// The hosted-amiga ABI declares `BPTR`, the file/lock handle type, as an
    /// integer, so a pointer constant would not convert to it. The integer
    /// constant `0` is the null value for both an integer and a pointer handle,
    /// so the hosted profile replaces the `NULL` empty state with it. The
    /// freestanding profile keeps the same spelling for consistency with the
    /// provisional ABI; every other type keeps its fixed empty state.
    pub(crate) fn empty_state(&self, ty: &Ty) -> String {
        let base = types::empty_state(ty);
        if matches!(self.profile, Profile::HostedAmiga | Profile::HostedAmiga13 | Profile::Freestanding)
            && base == "NULL"
        {
            "0".to_owned()
        } else {
            base
        }
    }

    /// The null literal under the selected profile.
    ///
    /// See [`Self::empty_state`]: the hosted-amiga and freestanding ABIs use the
    /// integer constant `0` as the null spelling. The host profile keeps
    /// `NULL`, which the emitted C and its tests pin.
    pub(crate) fn null_literal(&self) -> &'static str {
        if matches!(self.profile, Profile::HostedAmiga | Profile::HostedAmiga13 | Profile::Freestanding) {
            "0"
        } else {
            "NULL"
        }
    }

    /// The source line a span maps to.
    pub(crate) fn line_of(&self, span: Span) -> u32 {
        self.sources.location(span.file, span.start as usize).line
    }

    /// The logical path a span belongs to.
    pub(crate) fn path_of(&self, span: Span) -> &str {
        self.sources.path(span.file)
    }

    /// Writes a `#line` directive for a construct whose source is known.
    ///
    /// Inside a function body, statements lowered from the same source line
    /// share the directive already written for that line; top-level items and
    /// new lines always emit their own directive.
    pub(crate) fn emit_line_directive(&mut self, span: Span) {
        let line = self.line_of(span);
        if self.statement_line_scope {
            let key = (span.file, line);
            if self.last_statement_line == Some(key) {
                return;
            }
            self.last_statement_line = Some(key);
        }
        let path = c_string_body(self.path_of(span));
        self.push(&format!("#line {line} \"{path}\""));
    }

    /// Resets the statement line memory at the start of a function body walk.
    pub(crate) fn reset_statement_lines(&mut self) {
        self.statement_line_scope = true;
        self.last_statement_line = None;
    }

    /// Ends a function body walk's statement line scope.
    pub(crate) fn end_statement_lines(&mut self) {
        self.statement_line_scope = false;
        self.last_statement_line = None;
    }

    /// Writes the `#line` directive of the hook support a capturing hook
    /// lambda needs: the lambda expression's line.
    ///
    /// `site` is the semantic lambda site a hook callback's closure carries;
    /// every such site records its span.
    pub(crate) fn emit_lambda_line_directive(&mut self, site: usize) {
        if let Some(span) = self.closure(site).and_then(|closure| closure.span) {
            self.emit_line_directive(span);
        }
    }

    /// The mangled symbol of a module-level binding.
    pub(crate) fn global_symbol(&self, module: &str, name: &str) -> String {
        self.user_symbol(module, name)
    }

    /// The mangled symbol of a user function.
    pub(crate) fn function_symbol(&self, module: &str, name: &str) -> String {
        self.user_symbol(module, name)
    }

    /// The C spelling of one user declaration, avoiding reserved symbols.
    ///
    /// The ordinary spelling is `cl_<module>_<name>`. If the runtime shim or a
    /// generated helper already defines that name, the declaration gets a
    /// `__user` suffix; the suffix grows until it also misses every other user
    /// declaration, so two renamed symbols cannot meet. The result is stable
    /// for a given program and does not change any non-colliding spelling.
    pub(super) fn user_symbol(&self, module: &str, name: &str) -> String {
        let base = format!("cl_{}_{}", mangle_module(module), name);
        if !self.is_reserved_symbol(&base) {
            return base;
        }
        let mut candidate = format!("{base}__user");
        while self.is_taken_symbol(&candidate) {
            candidate.push('_');
        }
        candidate
    }

    /// Picks a unique C name for a local the compiler generates.
    ///
    /// A generated spelling (`__cl_save`, a generated owner `__cl_owned0`) is
    /// fixed by the emitter and never escaped; it only takes a `_<n>` suffix
    /// when the function already uses it.
    pub(crate) fn unique_local(&mut self, name: &str) -> String {
        let base = sanitize_identifier(name);
        let candidate = first_free_spelling(base, |candidate| self.used_names.contains(candidate), false);
        self.used_names.insert(candidate.clone());
        candidate
    }

    /// Picks a unique C name for a local the program declared.
    ///
    /// The source name is escaped first, so a name C or the unit's headers
    /// would read differently gets its stable suffix; a shadowing or duplicate
    /// spelling then takes the counter, which steps over keywords and listed
    /// names as well as the function's used names.
    pub(crate) fn unique_source_local(&mut self, name: &str) -> String {
        let base = source_c_name(name);
        let candidate = first_free_spelling(base, |candidate| self.used_names.contains(candidate), true);
        self.used_names.insert(candidate.clone());
        candidate
    }

    /// Reserves the C names the emitter generates for a function body.
    ///
    /// The generated spellings are fixed strings in the emitted C — the
    /// closure environment, the hoisted result, and the temporaries — so a
    /// source binding that shares one de-duplicates instead of colliding with
    /// it.
    pub(crate) fn seed_generated_names(&mut self, temps: usize) {
        self.used_names.insert("__env".to_owned());
        self.used_names.insert("__cl_ret".to_owned());
        for index in 0..temps {
            self.used_names.insert(format!("__cl_tmp{index}"));
        }
    }

    /// The signature of a non-generic function.
    pub(super) fn function_signature(&self, module: &str, decl: &FuncDecl) -> String {
        let symbol = self.function_symbol(module, &decl.name);
        let forms = self.declared_plan(module, &decl.name).map(BodyPlan::parameter_forms);
        self.signature_with_symbol(module, decl, &BTreeMap::new(), forms, &symbol)
    }

    /// The plan of a declared function's prepared body.
    pub(crate) fn declared_plan(&self, module: &str, name: &str) -> Option<&'a BodyPlan> {
        let position = *self.declared_bodies.get(&(module.to_owned(), name.to_owned()))?;
        self.plans.get(position)
    }

    /// The plan of a generic instance's prepared body, by declared name and
    /// symbol key.
    pub(crate) fn instance_plan(&self, name: &str, key: &str) -> Option<&'a BodyPlan> {
        let position = *self.instance_bodies.get(&(name.to_owned(), key.to_owned()))?;
        self.plans.get(position)
    }

    /// Builds a full C function signature.
    ///
    /// `forms` are the planned parameter forms of the function's prepared
    /// body; a declaration with none (it has no lowered body) takes the
    /// program's form for each written parameter.
    pub(super) fn signature_with_symbol(
        &self,
        module: &str,
        decl: &FuncDecl,
        subst: &BTreeMap<String, Ty>,
        forms: Option<&[ParameterForm]>,
        symbol: &str,
    ) -> String {
        let storage = if decl.exported { "" } else { "static " };
        let ret = self.resolve_in_module(module, &decl.returns, &type_param_names(decl));
        let ret = substitute_in(&ret, subst);
        let mut params: Vec<String> = Vec::new();
        let c_names = self.param_c_names(module, decl);
        for (index, param) in decl.params.iter().enumerate() {
            let ty = self.resolve_in_module(module, &param.ty, &type_param_names(decl));
            let ty = substitute_in(&ty, subst);
            let c_name = &c_names[index];
            let form = forms
                .and_then(|forms| forms.get(index).copied())
                .unwrap_or_else(|| self.types.forms.form(&ty, param.mode));
            if form == ParameterForm::ByPointer {
                params.push(declarator(&Ty::raw(ty), c_name, self.types));
            } else {
                params.push(declarator(&ty, c_name, self.types));
            }
        }
        // The shared declarator adds the hidden destination for a by-value
        // fixed-array return and nests a func-typed return in place.
        let signature = function_declarator(&ret, params, symbol, None, self.types);
        format!("{storage}{signature}")
    }

    /// The C names of a declaration's parameters, in order.
    ///
    /// A parameter whose written name collides with a module callee carries a
    /// masked IR spelling, so the emitted signature must use the same spelling
    /// as the local-name table and the lowered callee names. The IR function
    /// is found by its declaration: its parameter list is the declaration's in
    /// order, and masking never changes the count. A declaration without an
    /// emitted body keeps its written names.
    pub(super) fn param_c_names(&self, module: &str, decl: &FuncDecl) -> Vec<String> {
        let ir_function = self
            .body_graphs
            .get(&(module.to_owned(), decl.name.clone()))
            .map(|&at| &self.ownership.functions()[at]);
        match ir_function {
            Some(function) => {
                let names = function.params.iter().map(|param| param.name.as_str());
                self.unique_param_names(function.temps.len(), names)
            }
            None => {
                self.unique_param_names(0, decl.params.iter().map(|param| param.name.as_str()))
            }
        }
    }

    /// The unique C names of a parameter list, in declaration order.
    ///
    /// Each name takes its source spelling, escaped like a local's, and is
    /// then de-duplicated against the names assigned before it, so a masked
    /// spelling (`give#0` becoming `give_0`) can never collide with a
    /// literally-named sibling parameter. The emitted signature, the
    /// local-name table, and the pointer-param keys resolve through this one
    /// pass, so they agree by construction; prototypes, definitions, and lifted
    /// lambdas all spell their parameters here.
    pub(crate) fn unique_param_names<'n>(
        &self,
        temps: usize,
        names: impl Iterator<Item = &'n str>,
    ) -> Vec<String> {
        let mut used: BTreeSet<String> = BTreeSet::new();
        // The generated spellings are fixed strings in the emitted C — the
        // closure environment, the hoisted result, and the temporaries — so
        // they are reserved first: a parameter that shares one de-duplicates
        // instead of colliding with it. The reservation is part of this one
        // pure pass, so the signature and the body agree by construction.
        used.insert("__env".to_owned());
        used.insert("__cl_ret".to_owned());
        for index in 0..temps {
            used.insert(format!("__cl_tmp{index}"));
        }
        let mut resolved: Vec<String> = Vec::new();
        for name in names {
            let candidate = first_free_spelling(source_c_name(name), |candidate| used.contains(candidate), true);
            used.insert(candidate.clone());
            resolved.push(candidate);
        }
        resolved
    }

    /// Resolves a called function name against the emitting module.
    ///
    /// A module-qualified name names its declaration exactly, with or without
    /// an import, and wins over a same-named function of the caller's module;
    /// a qualified name that reaches no function is a func value, an intrinsic,
    /// or a helper, so no simple-name fallback applies. Otherwise the caller's
    /// own module wins, so two modules with a same-named function each call
    /// their own. When the caller declares no such function, a name bound by
    /// one of the caller's imports resolves to that module's function, so an
    /// imported same-named function is not mistaken for ambiguous. Only then is
    /// a unique function of that name elsewhere used; an ambiguous name resolves
    /// to `None` rather than guessing.
    pub(crate) fn resolve_function(&self, name: &str) -> Option<&FuncInfo<'a>> {
        if let Some((module, simple)) = name.rsplit_once('.') {
            return self
                .functions
                .get(&(module.to_owned(), simple.to_owned()));
        }
        if let Some(info) = self
            .functions
            .get(&(self.current_module.clone(), name.to_owned()))
        {
            return Some(info);
        }
        // The caller's import table disambiguates a name declared in more than
        // one module. The binding's local name may be an alias, so the lookup
        // uses the original imported name in the target module.
        if let Some(module) = self.modules.module(&self.current_module) {
            if let Some(binding) = module.import(name) {
                if let Some(info) = self
                    .functions
                    .get(&(binding.module.clone(), binding.original.clone()))
                {
                    return Some(info);
                }
            }
        }
        let mut found: Option<&FuncInfo<'a>> = None;
        for ((_, simple), info) in &self.functions {
            if simple != name {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(info);
        }
        found
    }

    /// Resolves an `ffi` declaration by its call name.
    ///
    /// A module-qualified name resolves in that module only. A simple name
    /// resolves the way a call does: the caller's module first, then an import
    /// binding, and only then a unique declaration elsewhere; an ambiguous
    /// name resolves to `None` rather than guessing another module's function.
    pub(crate) fn ffi_callee_signature(&self, name: &str) -> Option<&'a clc_front::backend::ast::FuncSignature> {
        if let Some((module, simple)) = name.rsplit_once('.') {
            return self
                .ffi_functions
                .get(&(module.to_owned(), simple.to_owned()))
                .copied();
        }
        if let Some(signature) = self
            .ffi_functions
            .get(&(self.current_module.clone(), name.to_owned()))
        {
            return Some(*signature);
        }
        if let Some(module) = self.modules.module(&self.current_module) {
            if let Some(binding) = module.import(name) {
                if let Some(signature) = self
                    .ffi_functions
                    .get(&(binding.module.clone(), binding.original.clone()))
                {
                    return Some(*signature);
                }
            }
        }
        let mut found: Option<&'a clc_front::backend::ast::FuncSignature> = None;
        for ((_, simple), signature) in &self.ffi_functions {
            if simple != name {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(*signature);
        }
        found
    }

    /// True when the caller's module declares the function, or one of its
    /// imports binds the name to a function.
    ///
    /// The scope rule the call resolution follows: a function bound in the
    /// caller's module or by one of its imports is the callee, while a
    /// function of the same simple name elsewhere is not in scope. A guard
    /// that decides between a function and a module-level value of the same
    /// name must not treat `resolve_function`'s unique-function-elsewhere arm
    /// as a binding. An `ffi` signature is in scope the same way.
    pub(crate) fn function_in_scope(&self, name: &str) -> bool {
        if self
            .functions
            .contains_key(&(self.current_module.clone(), name.to_owned()))
        {
            return true;
        }
        if self.ffi_callee_signature(name).is_some() {
            return true;
        }
        self.modules
            .module(&self.current_module)
            .and_then(|module| module.import(name))
            .is_some_and(|binding| {
                self.functions
                    .contains_key(&(binding.module.clone(), binding.original.clone()))
            })
    }

    /// The symbol key of a function instance: its type arguments under the
    /// canonical key scheme, joined with `_`.
    ///
    /// This is the spelling of the prepared bodies' keys, so a closure type
    /// tagged here names the same specialization the prepared instance does.
    pub(super) fn instance_typekey(&self, args: &[Ty]) -> String {
        let keys: Vec<String> = args.iter().map(type_key).collect();
        keys.join("_")
    }

    // -- local type helpers --------------------------------------------------

    /// Resolves a written type in the current generic scope.
    pub(crate) fn resolve_written(&self, ty: &Type) -> Ty {
        let params: Vec<String> = self.subst.keys().cloned().collect();
        let resolved = self.resolve_in_module(&self.current_module, ty, &params);
        self.substitute(&resolved)
    }

    /// Resolves a written type in a named module, folding constant extents.
    ///
    /// The module supplies the constant environment a `const`-sized extent
    /// needs, so this matches the type stage's resolution; a name with no
    /// loaded module (a program that was already rejected) falls back to the
    /// literal-only resolver.
    pub(crate) fn resolve_in_module(
        &self,
        module_name: &str,
        ty: &Type,
        type_params: &[String],
    ) -> Ty {
        match self.modules.module(module_name) {
            Some(module) => {
                resolve_ty_folded(ty, type_params, self.types.table, module, self.modules)
            }
            None => resolve_ty(ty, type_params, self.types.table),
        }
    }
}
