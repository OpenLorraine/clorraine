//! Emitter construction, collection and program-fact tables.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ast::{EnumDecl, Expr, Item, Type};
use clc_front::backend::ir;
use clc_front::backend::ir::{BodyPlan, ConcreteBody, ParameterForms, PlanView, SiteIndex};
use clc_front::backend::load::Module;
use clc_front::backend::profile::Profile;
use clc_front::backend::span::Span;
use clc_front::backend::{Lowered, Reports};
use clc_front::backend::types::{resolve_ty, resolve_ty_folded, Ty};

use super::{Emitter, EnumInfo, FuncInfo, GlobalInfo};
use super::names::{
    BUILTIN_MISMATCH_HELP, FIXED_PRELUDE_HELPERS, GENERATED_CLASH_HELP, GENERATED_HELPER_FAMILIES,
    HEADER_DECLARATION_HELP, HEADER_MACRO_HELP, RESERVED_WORD_HELP, RUNTIME_CLASH_HELP,
    c_string_body, is_header_declaration, is_header_macro, is_reserved_word,
    mismatches_builtin,
};
use super::program;
use super::types::{mangle_module, Spelling};
use super::types;

impl<'a> Emitter<'a> {
    /// Collects the program facts the emitter reads repeatedly; the
    /// program's plan names the release helpers whose symbols the unit
    /// reserves.
    pub(super) fn new(
        program: Lowered<'a>,
        concrete: &'a [ConcreteBody],
        plans: &'a [BodyPlan],
        action: Option<PlanView<'a>>,
        forms: &'a ParameterForms,
        profile: Profile,
        reports: Reports<'a>,
    ) -> Self {
        let mut declared_bodies = BTreeMap::new();
        let mut instance_bodies = BTreeMap::new();
        let mut body_graphs = BTreeMap::new();
        for (position, body) in concrete.iter().enumerate() {
            let graph = &program.ownership().functions()[body.function()];
            if graph.lambda_site.is_none() {
                body_graphs.entry((graph.module.clone(), graph.name.clone())).or_insert(body.function());
            }
            match body.origin() {
                ir::Origin::Declared { module, name } => {
                    declared_bodies.entry((module.clone(), name.clone())).or_insert(position);
                }
                ir::Origin::Instance { name, .. } => {
                    instance_bodies
                        .entry((name.clone(), body.key().unwrap_or_default().to_owned()))
                        .or_insert(position);
                }
                ir::Origin::Lifted { .. } => {}
            }
        }
        let mut emitter = Self {
            program,
            modules: program.modules(),
            types: Spelling {
                table: program.types(),
                forms,
            },
            sema: program.sema(),
            ownership: program.ownership(),
            sources: program.sources(),
            profile,
            out: String::new(),
            functions: BTreeMap::new(),
            reserved_symbols: BTreeSet::new(),
            user_symbols: BTreeSet::new(),
            generic_prefixes: BTreeSet::new(),
            generated_symbols: BTreeSet::new(),
            instance_symbols: BTreeMap::new(),
            instance_symbol_set: BTreeSet::new(),
            ffi_functions: BTreeMap::new(),
            current_module: String::new(),
            globals: BTreeMap::new(),
            structs: BTreeMap::new(),
            enums: BTreeMap::new(),
            subst: BTreeMap::new(),
            instance_key: None,
            used_names: BTreeSet::new(),
            function: None,
            concrete,
            plans,
            declared_bodies,
            body_graphs,
            instance_bodies,
            body_plan: None,
            sites: SiteIndex::default(),
            stmt_site: None,
            store_ops: None,
            return_site: None,
            action,
            init_plan: None,
            body: None,
            local_names: BTreeMap::new(),
            init_locals: 0,
            init_templates: 0,
            init_owners: Vec::new(),
            init_move_outs: BTreeMap::new(),
            init_local_occurrences: BTreeMap::new(),
            init_slot_base: 0,
            init_slot_owners: Vec::new(),
            init_store: None,
            init_literal_locals: BTreeSet::new(),
            init_global_literals: Vec::new(),
            init_retain_owners: false,
            init_call_locals: BTreeSet::new(),
            init_select: program::ViewSelect::Whole,
            init_skip_owner_binding: false,
            init_walked_guards: false,
            init_fill_guards_emitted: false,
            init_fill_rows: BTreeSet::new(),
            prefilled_materializations: BTreeSet::new(),
            value_aliases: BTreeMap::new(),
            prefill_branch_depth: 0,
            split_condition_temp: None,
            pointer_params: BTreeSet::new(),
            scope_actions: BTreeMap::new(),
            raw_alias_order: false,
            cleanup_at: None,
            deferred_at: BTreeMap::new(),
            rungs: Vec::new(),
            labels: BTreeMap::new(),
            used_rung_labels: BTreeSet::new(),
            deferred_result_store: false,
            result_var: None,
            return_ty: Ty::void(),
            reachable: BTreeSet::new(),
            emitted: BTreeSet::new(),
            pending_labels: BTreeSet::new(),
            defer_copies: BTreeMap::new(),
            active_defers: Vec::new(),
            cleanup_frames: Vec::new(),
            label_copy: 0,
            copy_region: None,
            loop_entry: BTreeMap::new(),
            suppress_output: false,
            take_capture: Vec::new(),
            move_destination: None,
            reports,
            struct_unit_cache: std::cell::OnceCell::new(),
        };
        emitter.collect();
        emitter
    }

    /// Reports one warning through the shared diagnostic sink.
    pub(crate) fn warn(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.reports
            .push(clc_front::backend::diag::Diagnostic::warning(code, message, span));
    }

    /// Builds the per-program lookup tables.
    pub(super) fn collect(&mut self) {
        let modules: Vec<&'a Module> = self.modules.modules().values().collect();
        for module in modules {
            for item in &module.items {
                match item {
                    Item::Func(decl) => {
                        self.user_symbols.insert(format!(
                            "cl_{}_{}",
                            mangle_module(&module.name),
                            decl.name
                        ));
                        self.functions
                            .entry((module.name.clone(), decl.name.clone()))
                            .or_insert(FuncInfo {
                                module: module.name.clone(),
                                decl,
                            });
                    }
                    Item::Struct(decl) => {
                        self.structs.entry(decl.name.clone()).or_insert(decl);
                    }
                    Item::Enum(decl) => {
                        if !self.enums.contains_key(&decl.name) {
                            let values = self.enum_member_values(module, decl);
                            self.enums.insert(
                                decl.name.clone(),
                                EnumInfo { decl, values },
                            );
                        }
                    }
                    Item::GlobalLet(decl) => {
                        self.record_global(
                            module,
                            &decl.name,
                            Some(&decl.ty),
                            &decl.value,
                            decl.volatile,
                        );
                    }
                    Item::GlobalConst(decl) => {
                        self.record_global(module, &decl.name, Some(&decl.ty), &decl.value, false);
                    }
                    Item::Ffi(block) => {
                        for signature in &block.decls {
                            self.ffi_functions
                                .entry((module.name.clone(), signature.name.clone()))
                                .or_insert(signature);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.collect_reserved_symbols();
        self.collect_generated_symbols();
        self.assign_instance_symbols();
        self.check_ffi_collisions();
    }

    /// Rejects a user `ffi` declaration that would redeclare a runtime symbol
    /// with an incompatible prototype.
    ///
    /// An `ffi` name is a literal C symbol, so it cannot be renamed the way a
    /// user function can. Re-declaring a public stdlib prototype with the same
    /// shape is harmless and allowed; a different shape, a binding to an
    /// internal shim helper, or a name the emitter defines for this program
    /// (a generic instance, a fixed prelude helper, or an emitted Box, zero,
    /// lambda, or hook helper) would make the translation unit fail to
    /// compile. A name the compiling profile's C compilers reserve as a
    /// keyword, or its headers define as a macro of either kind, is rejected
    /// too: the keyword cannot name a function, and the macro would expand
    /// the emitted prototype. Report it at the declaration instead.
    pub(super) fn check_ffi_collisions(&mut self) {
        let mut embedded: BTreeMap<String, String> = BTreeMap::new();
        for ((module, _), signature) in &self.ffi_functions {
            if self
                .modules
                .modules()
                .get(module)
                .is_some_and(|found| found.embedded)
            {
                embedded.insert(signature.name.clone(), self.ffi_signature(signature));
            }
        }
        let mut conflicts = Vec::new();
        for ((module, _), signature) in &self.ffi_functions {
            if self
                .modules
                .modules()
                .get(module)
                .is_none_or(|found| found.embedded)
            {
                continue;
            }
            // A clash with the runtime or an embedded module is cured by
            // importing that module; a clash with a symbol the compiler
            // generates for this program is not, so the help names the cause.
            // A keyword the profile's compilers reserve, or a macro its
            // headers define, breaks the emitted prototype, so each is a
            // clash of its own.
            let cause = if let Some(expected) = embedded.get(&signature.name) {
                (*expected != self.ffi_signature(signature)).then_some(RUNTIME_CLASH_HELP)
            } else if self.is_module_initializer(&signature.name) {
                Some(GENERATED_CLASH_HELP)
            } else if self.reserved_symbols.contains(&signature.name) {
                Some(RUNTIME_CLASH_HELP)
            } else if is_reserved_word(&signature.name, self.profile) {
                Some(RESERVED_WORD_HELP)
            } else if is_header_macro(&signature.name, self.profile) {
                Some(HEADER_MACRO_HELP)
            } else if is_header_declaration(&signature.name, self.profile) {
                Some(HEADER_DECLARATION_HELP)
            } else if self.mismatches_builtin(signature) {
                Some(BUILTIN_MISMATCH_HELP)
            } else if self.is_emitted_symbol(&signature.name) {
                Some(GENERATED_CLASH_HELP)
            } else {
                None
            };
            if let Some(help) = cause {
                conflicts.push((module.clone(), signature.name.clone(), signature.name_span, help));
            }
        }
        for (module, name, span, help) in conflicts {
            self.reports.push(
                clc_front::backend::diag::Diagnostic::error(
                    "E11101",
                    format!("duplicate declaration of '{name}' in module '{module}'"),
                    span,
                )
                .with_help(help),
            );
        }
    }

    /// True when a GCC compile leg of the profile has a built-in function of
    /// the binding's name whose type differs from the binding's prototype.
    pub(super) fn mismatches_builtin(&self, signature: &clc_front::backend::ast::FuncSignature) -> bool {
        let returns = self.ffi_c_type(&resolve_ty(&signature.returns, &[], self.types.table));
        let params: Vec<String> = signature
            .params
            .iter()
            .map(|param| self.ffi_c_type(&resolve_ty(&param.ty, &[], self.types.table)))
            .collect();
        mismatches_builtin(&signature.name, &returns, &params, self.profile)
    }

    /// True when `symbol` is the generated initializer `cl_init_<module>` of
    /// one of the program's modules.
    pub(super) fn is_module_initializer(&self, symbol: &str) -> bool {
        self.modules
            .modules()
            .values()
            .any(|module| symbol == format!("cl_init_{}", mangle_module(&module.name)))
    }

    /// Records the C names the runtime and generated helpers define.
    ///
    /// The shim scan covers its functions, typedefs, globals, and macros. The
    /// generated set adds every `cl_init_<module>` initializer and every
    /// embedded-module FFI name, because those bindings are also emitted into
    /// the same unit.
    pub(super) fn collect_reserved_symbols(&mut self) {
        self.reserved_symbols = types::runtime_symbols(&format!(
            "{}{}",
            crate::shim::shim(self.profile),
            crate::shim::shim_suffix(self.profile)
        ));
        for module in self.modules.modules().values() {
            self.reserved_symbols
                .insert(format!("cl_init_{}", mangle_module(&module.name)));
        }
        for ((module, _), signature) in &self.ffi_functions {
            if self
                .modules
                .modules()
                .get(module)
                .is_some_and(|found| found.embedded)
            {
                self.reserved_symbols.insert(signature.name.clone());
            }
        }
    }

    /// Records the emitter's own symbols for this program, before emission.
    ///
    /// The instance families come from every declared generic function; the
    /// exact helper set comes from what the program will emit.
    pub(super) fn collect_generated_symbols(&mut self) {
        self.generic_prefixes = self
            .functions
            .values()
            .filter(|info| !info.decl.type_params.is_empty())
            .map(|info| format!("cl_{}__", info.decl.name))
            .collect();
        self.generated_symbols = self.generated_helper_symbols();
    }

    /// Assigns every generic instance its C symbol, in monomorphization order.
    ///
    /// An instance keeps the `cl_<function>__<key>` spelling unless that
    /// spelling enters a helper family, is a runtime or fixed prelude name, is
    /// an emitted helper, or was already given to an earlier instance (a
    /// generic struct's key holds `__`, so `get<Holder<i32>>` and
    /// `get__Holder<i32>` spell one symbol). Such an instance takes the
    /// `__user` suffix, grown with `_` until it misses every exact set. The
    /// order is the ownership stage's discovery order, so the result is
    /// stable for a given program.
    pub(super) fn assign_instance_symbols(&mut self) {
        let mut assigned: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut taken: BTreeSet<String> = BTreeSet::new();
        for (_, name, key) in self.instance_bodies() {
            let id = (name.to_owned(), key.to_owned());
            if assigned.contains_key(&id) {
                continue;
            }
            let base = format!("cl_{}__{}", id.0, id.1);
            let symbol = if self.is_generated_spelling(&base) || taken.contains(&base) {
                let mut candidate = format!("{base}__user");
                while self.is_taken_symbol(&candidate) || taken.contains(&candidate) {
                    candidate.push('_');
                }
                candidate
            } else {
                base
            };
            taken.insert(symbol.clone());
            assigned.insert(id, symbol);
        }
        self.instance_symbol_set = taken;
        self.instance_symbols = assigned;
    }

    /// The prepared generic instances in recorded order, each with its
    /// declared name and its symbol key.
    pub(crate) fn instance_bodies(&self) -> impl Iterator<Item = (&'a ConcreteBody, &'a str, &'a str)> + 'a {
        self.concrete.iter().filter_map(|body| match body.origin() {
            ir::Origin::Instance { name, .. } => Some((body, name.as_str(), body.key().unwrap_or_default())),
            _ => None,
        })
    }

    /// The C symbol of one generic function instance.
    ///
    /// Every prototype, definition, call, and reference reads the map built
    /// before emission, so they agree; an instance the map does not hold keeps
    /// the ordinary spelling.
    pub(crate) fn instance_symbol(&self, function: &str, key: &str) -> String {
        self.instance_symbols
            .get(&(function.to_owned(), key.to_owned()))
            .cloned()
            .unwrap_or_else(|| format!("cl_{function}__{key}"))
    }

    /// True when a spelling belongs to the runtime, a fixed prelude helper, an
    /// emitted helper, or one of the generated helper families.
    ///
    /// The families cover the Box, zero, lambda, and hook helpers whatever the
    /// program emits, so a generic named `box_alloc` or `lambda_0` never
    /// meets a helper that only a later change to the program would add.
    pub(super) fn is_generated_spelling(&self, symbol: &str) -> bool {
        self.reserved_symbols.contains(symbol)
            || FIXED_PRELUDE_HELPERS.contains(&symbol)
            || self.generated_symbols.contains(symbol)
            || GENERATED_HELPER_FAMILIES
                .iter()
                .any(|family| symbol.starts_with(family))
    }

    /// True when an unsuffixed user spelling must take the `__user` suffix.
    ///
    /// It does when it belongs to the runtime or a generated helper, or when
    /// it enters a declared generic function's instance family and so could
    /// meet one of its instances.
    pub(super) fn is_reserved_symbol(&self, symbol: &str) -> bool {
        self.is_generated_spelling(symbol)
            || self
                .generic_prefixes
                .iter()
                .any(|prefix| symbol.starts_with(prefix.as_str()))
    }

    /// True when a renamed candidate is already taken.
    ///
    /// Only exact sets can take a candidate: the runtime set, the other user
    /// spellings, the `ffi` names, the fixed and emitted helpers, and the
    /// instance symbols. A family prefix is not checked here, so the suffix
    /// loop always ends, and a candidate equal to a real helper moves on
    /// (`module box; func alloc` spells the runtime's `cl_box_alloc`, and its
    /// candidate `cl_box_alloc__user` is the Box helper of a boxed struct
    /// named `user`).
    pub(super) fn is_taken_symbol(&self, symbol: &str) -> bool {
        self.is_emitted_symbol(symbol)
            || self.user_symbols.contains(symbol)
            || self
                .ffi_functions
                .values()
                .any(|signature| signature.name == symbol)
    }

    /// True for an exact symbol the unit defines apart from the user's own
    /// declarations: a runtime name, a fixed prelude helper, an emitted
    /// helper, or a generic instance.
    ///
    /// An `ffi` literal cannot be renamed, so one that spells such a symbol is
    /// rejected; a family prefix alone does not count, so a helper spelling
    /// the program does not emit stays legal.
    pub(super) fn is_emitted_symbol(&self, symbol: &str) -> bool {
        self.reserved_symbols.contains(symbol)
            || FIXED_PRELUDE_HELPERS.contains(&symbol)
            || self.generated_symbols.contains(symbol)
            || self.instance_symbol_set.contains(symbol)
    }
    /// The folded value of every member of `decl`, in declaration order.
    ///
    /// The sequence is folded with the declaring module's folder. The checker
    /// already rejected a non-constant or out-of-range member; the literal
    /// fallback keeps emission total if it is reached through a diagnostic
    /// path.
    pub(super) fn enum_member_values(&self, module: &Module, decl: &EnumDecl) -> Vec<(String, i128)> {
        let mut folder = self.program.consts(module);
        if let Some(values) = folder.enum_member_values(&decl.name) {
            return values;
        }
        let mut next: i128 = 0;
        decl.members
            .iter()
            .map(|member| {
                let value = member
                    .value
                    .as_ref()
                    .and_then(clc_front::backend::types::int_literal_value)
                    .unwrap_or(next);
                next = value + 1;
                (member.name.clone(), value)
            })
            .collect()
    }

    pub(super) fn record_global(
        &mut self,
        module: &Module,
        name: &str,
        declared: Option<&Type>,
        init: &'a Expr,
        volatile: bool,
    ) {
        self.user_symbols.insert(format!(
            "cl_{}_{}",
            mangle_module(&module.name),
            name
        ));
        let ty = declared
            .map(|ty| resolve_ty_folded(ty, &[], self.types.table, module, self.modules))
            .or_else(|| self.expr_type(init))
            .unwrap_or_else(Ty::unknown);
        self.globals
            .entry(ir::GlobalId::new(&module.name, name))
            .or_insert(GlobalInfo {
                module: module.name.clone(),
                name: name.to_owned(),
                ty,
                volatile,
            });
    }

    /// Runs the emission phases in order.
    ///
    /// Every emitted typedef precedes its uses: the fixed-width and handle
    /// typedefs come first, the enum typedefs and struct forward typedefs
    /// follow, the slice typedefs name element typedefs declared above, and
    /// the struct definitions, closure environments, prototypes, and bodies
    /// come after every type they name.
    pub(super) fn run(mut self) -> String {
        self.report_generic_collisions();
        self.emit_header();
        self.out.push_str(crate::shim::shim(self.profile));
        self.emit_typedefs();
        self.emit_enum_typedefs();
        self.emit_struct_forward_typedefs();
        self.emit_slice_typedefs();
        self.emit_struct_definitions();
        self.emit_row_slice_typedefs();
        self.emit_closure_declarations();
        self.emit_prototypes();
        self.emit_box_helpers();
        self.emit_globals();
        self.emit_init_functions();
        self.emit_bodies();
        self.emit_hook_support();
        self.emit_entry_stub();
        // The 2.0+ Workbench/icon/expansion shim follows the user program so
        // its headers' macros cannot rewrite user identifiers.
        self.emit_shim_suffix();
        self.out
    }

    /// Appends the profile's runtime suffix, each runtime file starting with
    /// its own `#line 1 "compiler/runtime/<file>"`.
    ///
    /// The suffix follows the program, so without a directive its lines would
    /// be attributed to the last source line the program mapped. A separator
    /// between files is written before the next file's directive, so every
    /// file's lines are counted from its own first line.
    pub(super) fn emit_shim_suffix(&mut self) {
        for piece in crate::shim::shim_suffix_pieces(self.profile) {
            if let Some(file) = piece.file {
                if !self.out.is_empty() && !self.out.ends_with('\n') {
                    self.out.push('\n');
                }
                let path = c_string_body(&format!("compiler/runtime/{file}"));
                self.out.push_str(&format!("#line 1 \"{path}\"\n"));
            }
            self.out.push_str(piece.text);
        }
    }

}
