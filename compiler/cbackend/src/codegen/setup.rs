//! Emitter construction, collection and program-fact tables.

use std::collections::{BTreeMap, BTreeSet};

use clc_ir::{concrete, decls};
use clc_ir::concrete::{ConcreteBody, SiteIndex};
use clc_ir::decls::Program;
use clc_ir::diag::Diagnostics;
use clc_ir::profile::Profile;
use clc_ir::span::Span;
use clc_ir::types::{type_component, Ty};

use super::ctree::ident::{CIdent, CTypeName, Helper};
use super::ctree::item::CItem;
use super::ctree::print;
use super::ctree::sink::Sink;
use super::ctree::stmt::LineNode;
use super::ctree::ty::CType;
use super::Emitter;
use super::names::{
    BUILTIN_MISMATCH_HELP, FIXED_PRELUDE_HELPERS, GENERATED_CLASH_HELP, GENERATED_HELPER_FAMILIES,
    HEADER_DECLARATION_HELP, HEADER_MACRO_HELP, RESERVED_WORD_HELP, RUNTIME_CLASH_HELP,
    is_header_declaration, is_header_macro, is_reserved_word,
    mismatches_builtin,
};
use super::types::Spelling;
use super::types;

impl<'a> Emitter<'a> {
    /// Collects the program facts the emitter reads repeatedly; the
    /// program's plan names the release helpers whose symbols the unit
    /// reserves.
    pub(super) fn new(program: Program<'a>, profile: Profile, diagnostics: &'a mut Diagnostics) -> Self {
        let mut declared_bodies = BTreeMap::new();
        let mut instance_bodies = BTreeMap::new();
        let mut body_graphs = BTreeMap::new();
        for (position, body) in program.bodies.iter().enumerate() {
            let graph = &program.functions[body.function()];
            if graph.lambda_site.is_none() {
                body_graphs.entry(decls::FunctionId { module: graph.module.clone(), name: graph.name.clone() }).or_insert(body.function());
            }
            match body.origin() {
                concrete::Origin::Declared { module, name } => {
                    declared_bodies.entry(decls::FunctionId { module: module.clone(), name: name.clone() }).or_insert(position);
                }
                concrete::Origin::Instance { name, .. } => {
                    instance_bodies
                        .entry((name.clone(), body.key().unwrap_or_default().to_owned()))
                        .or_insert(position);
                }
                concrete::Origin::Lifted { .. } => {}
            }
        }
        let mut emitter = Self {
            declarations: program.declarations,
            types: Spelling { forms: program.plan.forms() },
            program,
            profile,
            sink: Sink::new(print::MAX_NESTING),
            line_paths: BTreeMap::new(),
            reserved_symbols: BTreeSet::new(),
            user_symbols: BTreeSet::new(),
            shared_symbols: BTreeMap::new(),
            module_initializers: BTreeMap::new(),
            generic_prefixes: BTreeSet::new(),
            generated_symbols: BTreeSet::new(),
            instance_symbols: BTreeMap::new(),
            instance_symbol_set: BTreeSet::new(),
            current_module: String::new(),
            subst: BTreeMap::new(),
            instance_key: None,
            used_names: BTreeSet::new(),
            function: None,
            concrete: program.bodies,
            plans: program.plan.bodies(),
            declared_bodies,
            body_graphs,
            instance_bodies,
            body_plan: None,
            sites: SiteIndex::default(),
            stmt_site: None,
            store_ops: None,
            return_site: None,
            body: None,
            module_initializer: false,
            local_names: BTreeMap::new(),
            init_templates: 0,
            pointer_params: BTreeSet::new(),
            copied_params: BTreeMap::new(),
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
            copy_exit: None,
            loop_entry: BTreeMap::new(),
            take_capture: Vec::new(),
            move_destination: None,
            diagnostics,
            struct_unit_cache: std::cell::OnceCell::new(),
        };
        emitter.collect();
        emitter
    }

    /// Reports one warning through the shared diagnostic sink.
    pub(crate) fn warn(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.diagnostics
            .push(clc_ir::diag::Diagnostic::warning(code, message, span));
    }

    /// Builds the per-program symbol sets.
    pub(super) fn collect(&mut self) {
        let functions = self.declarations.functions.keys().map(|id| (&id.module, &id.name));
        let globals = self.declarations.globals.keys().map(|id| (&id.module, &id.name));
        self.user_symbols = functions
            .chain(globals)
            .map(|(module, name)| CIdent::user_symbol(module, name, |_| false, |_| false).as_str().to_owned())
            .collect();
        self.collect_reserved_symbols();
        self.collect_generated_symbols();
        self.assign_instance_symbols();
        self.assign_shared_symbols();
        self.check_ffi_collisions();
    }

    /// The first declaration of every `ffi` function, by module and name, with
    /// whether the standard library makes it.
    fn ffi_functions(&self) -> impl Iterator<Item = (&'a decls::FfiDecl, bool)> + 'a {
        let declarations = self.declarations;
        declarations.ffi_index.values().map(move |&at| {
            let decl = &declarations.ffi[at];
            (decl, declarations.module(&decl.id.module).is_some_and(|module| module.embedded))
        })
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
        let mut embedded: BTreeMap<&str, CType> = BTreeMap::new();
        for (decl, library) in self.ffi_functions() {
            if library {
                embedded.insert(&decl.id.name, self.ffi_function_type(decl));
            }
        }
        // The first user module that binds each C function, with its prototype:
        // the unit declares the function once for every module that binds it.
        let mut bound: BTreeMap<&str, (&str, CType)> = BTreeMap::new();
        let mut conflicts = Vec::new();
        for (decl, library) in self.ffi_functions() {
            if library {
                continue;
            }
            let name = decl.id.name.as_str();
            // A clash with the runtime or an embedded module is cured by
            // importing that module; a clash with a symbol the compiler
            // generates for this program is not, so the help names the cause.
            // A keyword the profile's compilers reserve, or a macro its
            // headers define, breaks the emitted prototype, so each is a
            // clash of its own.
            let cause = if let Some(expected) = embedded.get(name) {
                (!expected.same_c(&self.ffi_function_type(decl))).then_some(RUNTIME_CLASH_HELP)
            } else if self.is_module_initializer(name) {
                Some(GENERATED_CLASH_HELP)
            } else if self.reserved_symbols.contains(name) {
                Some(RUNTIME_CLASH_HELP)
            } else if is_reserved_word(name, self.profile) {
                Some(RESERVED_WORD_HELP)
            } else if is_header_macro(name, self.profile) {
                Some(HEADER_MACRO_HELP)
            } else if is_header_declaration(name, self.profile) {
                Some(HEADER_DECLARATION_HELP)
            } else if self.mismatches_builtin(decl) {
                Some(BUILTIN_MISMATCH_HELP)
            } else if self.is_emitted_symbol(name) {
                Some(GENERATED_CLASH_HELP)
            } else {
                None
            };
            if let Some(help) = cause {
                conflicts.push((decl, help.to_owned()));
                continue;
            }
            let declared = self.ffi_function_type(decl).without_typedefs(&|name| self.abi_typedef(name));
            match bound.get(name) {
                Some((first, expected)) if !expected.same_c(&declared) => {
                    let help = format!("module '{first}' binds this C function with another type; bind it once and call it through an exported function of that module");
                    conflicts.push((decl, help));
                }
                Some(_) => {}
                None => {
                    bound.insert(name, (&decl.id.module, declared));
                }
            }
        }
        for (decl, help) in conflicts {
            self.diagnostics.push(
                clc_ir::diag::Diagnostic::error(
                    "E11101",
                    format!("duplicate declaration of '{}' in module '{}'", decl.id.name, decl.id.module),
                    decl.name_span,
                )
                .with_help(help),
            );
        }
    }

    /// The type an `ffi` prototype's typedef stands for on this profile, when
    /// another one stands for the same: every opaque handle is a `void *`, and
    /// some of the ABI's scalars share a type.
    fn abi_typedef(&self, name: &CTypeName) -> Option<CType> {
        let builtin = |name: &'static str| CType::name(CTypeName::builtin(name));
        let hosted = matches!(self.profile, Profile::HostedAmiga | Profile::HostedAmiga13);
        match name.as_str() {
            "BPTR" if hosted => Some(builtin("LONG")),
            "BOOL" => Some(builtin(if hosted { "WORD" } else { "LONG" })),
            "APTR" | "BPTR" | "ClString" => Some(CType::pointer(builtin("void"))),
            other => {
                let opaque = |handle: &&String| CTypeName::nominal(&type_component(handle)).as_str() == other;
                self.declarations.handles.iter().any(|handle| opaque(&handle)).then(|| CType::pointer(builtin("void")))
            }
        }
    }

    /// True when a GCC compile leg of the profile has a built-in function of
    /// the binding's name whose type differs from the binding's prototype.
    pub(super) fn mismatches_builtin(&self, decl: &decls::FfiDecl) -> bool {
        let spelled = |ty: &Ty| print::ty(&self.ffi_ctype(ty), &decl.id.name);
        let returns = spelled(&decl.returns);
        let params: Vec<String> = decl.params.iter().map(|param| spelled(&param.ty)).collect();
        mismatches_builtin(&decl.id.name, &returns, &params, self.profile)
    }

    /// True when `symbol` is the generated initializer `cl_init_<module>` of
    /// one of the program's modules.
    pub(super) fn is_module_initializer(&self, symbol: &str) -> bool {
        self.module_initializers.values().any(|initializer| initializer.as_str() == symbol)
    }

    /// Records the C names the runtime and generated helpers define.
    ///
    /// The shim scan covers its functions, typedefs, globals, and macros. The
    /// generated set adds the initializer of every module and every
    /// embedded-module FFI name, because those bindings are also emitted into
    /// the same unit.
    pub(super) fn collect_reserved_symbols(&mut self) {
        self.reserved_symbols = types::runtime_symbols(&format!(
            "{}{}",
            crate::shim::shim(self.profile),
            crate::shim::shim_suffix(self.profile)
        ));
        for (decl, library) in self.ffi_functions() {
            if library {
                self.reserved_symbols.insert(decl.id.name.clone());
            }
        }
        // Every module keeps the ordinary name of its initializer but one whose
        // path spells an earlier module's in C.
        let mut spelled = BTreeSet::new();
        let shared = |module: &&'a decls::ModuleDecl| !spelled.insert(CIdent::helper(Helper::ModuleInit(&module.name)).as_str().to_owned());
        let (shared, first): (Vec<_>, Vec<_>) = self.declarations.modules.iter().partition(shared);
        for module in first {
            self.add_module_initializer(module, CIdent::helper(Helper::ModuleInit(&module.name)));
        }
        for module in shared {
            let symbol = CIdent::shared_initializer(&module.name, |candidate| self.is_taken_symbol(candidate));
            self.add_module_initializer(module, symbol);
        }
    }

    fn add_module_initializer(&mut self, module: &decls::ModuleDecl, symbol: CIdent) {
        self.reserved_symbols.insert(symbol.as_str().to_owned());
        self.module_initializers.insert(module.name.clone(), symbol);
    }

    /// Names the declarations whose ordinary spelling an earlier one has.
    ///
    /// The first in declaration-record order keeps the name every declaration
    /// has without the clash. The others take the suffix, grown until it misses
    /// the first, each other and every exact set.
    fn assign_shared_symbols(&mut self) {
        let functions = self.declarations.functions.keys().map(|id| (&id.module, &id.name));
        let globals = self.declarations.globals.keys().map(|id| (&id.module, &id.name));
        let mut spelled = BTreeSet::new();
        let mut given = BTreeSet::new();
        for (module, name) in functions.chain(globals) {
            if spelled.insert(CIdent::user_symbol(module, name, |_| false, |_| false).as_str().to_owned()) {
                continue;
            }
            // The first one's name follows from the spelling they share.
            given.insert(self.user_symbol(module, name).as_str().to_owned());
            let symbol = CIdent::user_symbol(module, name, |_| true, |candidate| self.is_taken_symbol(candidate) || given.contains(candidate));
            given.insert(symbol.as_str().to_owned());
            self.shared_symbols.insert((module.clone(), name.clone()), symbol);
        }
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
        let mut assigned: BTreeMap<(String, String), CIdent> = BTreeMap::new();
        let mut taken: BTreeSet<String> = BTreeSet::new();
        for (_, name, key) in self.instance_bodies() {
            let id = (name.to_owned(), key.to_owned());
            if assigned.contains_key(&id) {
                continue;
            }
            let symbol = CIdent::instance_symbol(
                name,
                key,
                |base| self.is_generated_spelling(base) || taken.contains(base),
                |candidate| self.is_taken_symbol(candidate) || taken.contains(candidate),
            );
            taken.insert(symbol.as_str().to_owned());
            assigned.insert(id, symbol);
        }
        self.instance_symbol_set = taken;
        self.instance_symbols = assigned;
    }

    /// The prepared generic instances in recorded order, each with its
    /// declared name and its symbol key.
    pub(crate) fn instance_bodies(&self) -> impl Iterator<Item = (&'a ConcreteBody, &'a str, &'a str)> + 'a {
        self.concrete.iter().filter_map(|body| match body.origin() {
            concrete::Origin::Instance { name, .. } => Some((body, name.as_str(), body.key().unwrap_or_default())),
            _ => None,
        })
    }

    /// The C symbol of one generic function instance.
    ///
    /// Every prototype, definition, call, and reference reads the map built
    /// before emission, so they agree; an instance the map does not hold keeps
    /// the ordinary spelling.
    pub(crate) fn instance_symbol(&self, function: &str, key: &str) -> CIdent {
        self.instance_symbols
            .get(&(function.to_owned(), key.to_owned()))
            .cloned()
            .unwrap_or_else(|| CIdent::instance_symbol(function, key, |_| false, |_| false))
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
            || self.declarations.ffi_index.keys().any(|id| id.name == symbol)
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
        self.item(&CItem::runtime(crate::shim::shim(self.profile)));
        self.emit_typedefs();
        self.emit_enum_typedefs();
        self.emit_type_declarations();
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
        self.sink.finish()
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
                self.sink.end_line();
                self.sink.line(LineNode::Runtime(file));
            }
            self.item(&CItem::runtime(piece.text));
        }
    }

}
