//! Shared emission helpers, symbol and local naming, and type resolution.

use std::collections::{BTreeMap, BTreeSet};

use clc_ir::{decls, graph};
use clc_ir::plan::{BodyPlan, ParameterForm};
use clc_ir::profile::Profile;
use clc_ir::span::{FileId, Span};
use clc_ir::types::{is_float_scalar, Ty, TyKind};

use super::Emitter;
use super::ctree::expr::{CExpr, ListForm};
use super::ctree::ident::CIdent;
use super::ctree::item::{CItem, Storage};
use super::ctree::stmt::{CStmt, Line, LineNode};
use super::ctree::ty::CDeclarator;
use super::names::substitute_in;
use super::render::runtime_call;
use super::types::{declared_type, function_type, parameter_type, type_key, EmptyState};
use super::types;

/// The most zeros and brace lists one struct literal spells for the fields it
/// leaves out.
const ZERO_NODES: usize = 256;

impl<'a> Emitter<'a> {
    // -- shared helpers ------------------------------------------------------

    /// Writes a file-scope item.
    pub(super) fn item(&mut self, node: &CItem) {
        self.sink.item(node);
    }

    /// Writes file-scope items in order.
    pub(super) fn items(&mut self, nodes: impl IntoIterator<Item = CItem>) {
        for node in nodes {
            self.item(&node);
        }
    }

    /// Writes a function whose statements `write` adds, and an empty line.
    pub(super) fn define(&mut self, storage: Storage, signature: CDeclarator, write: impl FnOnce(&mut Self)) {
        let body = self.nested(write);
        self.items([CItem::function(storage, signature, body), CItem::blank()]);
    }

    /// Adds a statement to the open body.
    pub(super) fn statement(&mut self, node: CStmt) {
        self.sink.statement(node);
    }

    /// Adds `target = value;` at `indent` columns.
    pub(super) fn assign(&mut self, indent: usize, target: CExpr, value: CExpr) {
        self.statement(CStmt::expression(indent, CExpr::assign(target, value)));
    }

    /// Adds a declaration of `name` with type `ty` and a first value.
    pub(super) fn declare(&mut self, indent: usize, ty: &Ty, name: &CIdent, value: CExpr) {
        let declared = CDeclarator::named(declared_type(ty, self.types), name.clone());
        self.statement(CStmt::declaration(indent, declared, Some(value)));
    }

    /// Adds a call of a function the runtime or C itself defines.
    pub(super) fn call_runtime(&mut self, indent: usize, name: &'static str, arguments: Vec<CExpr>) {
        self.statement(CStmt::expression(indent, runtime_call(name, arguments)));
    }

    /// Adds a block around the statements `write` adds.
    pub(super) fn block(&mut self, indent: usize, write: impl FnOnce(&mut Self)) {
        let body = self.nested(write);
        self.statement(CStmt::block(indent, body));
    }

    /// Adds `if (condition) { … } else { … }`.
    pub(super) fn branch(
        &mut self,
        indent: usize,
        condition: CExpr,
        then: impl FnOnce(&mut Self),
        otherwise: impl FnOnce(&mut Self),
    ) {
        let then_body = self.nested(then);
        let else_body = self.nested(otherwise);
        self.statement(CStmt::branch(indent, condition, then_body, Some(else_body)));
    }

    /// The statements `write` adds, as a body of their own.
    pub(super) fn nested(&mut self, write: impl FnOnce(&mut Self)) -> Vec<CStmt> {
        self.sink.open_list();
        write(self);
        self.sink.close_list()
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
        self.program
            .lifted
            .iter()
            .any(|specialization| {
                specialization.site == site && self.instance_typekey(&specialization.args) == key
            })
    }

    /// True when the profile's null value is the integer constant `0`.
    ///
    /// The hosted-amiga ABI declares `BPTR`, the file/lock handle type, as an
    /// integer, so a pointer constant would not convert to it. The integer
    /// constant is the null value of an integer and of a pointer handle alike.
    /// The freestanding profile keeps the same spelling for consistency with
    /// the provisional ABI. The host profile keeps `NULL`, which the emitted C
    /// and its tests pin.
    pub(crate) fn null_is_integer(&self) -> bool {
        matches!(self.profile, Profile::HostedAmiga | Profile::HostedAmiga13 | Profile::Freestanding)
    }

    /// The null value of a pointer or handle under the selected profile.
    pub(crate) fn null_constant(&self) -> CExpr {
        if self.null_is_integer() {
            CExpr::integer(0)
        } else {
            CExpr::name(CIdent::runtime("NULL"))
        }
    }

    /// The initializer that puts a value of type `ty` in its empty state under
    /// the selected profile.
    pub(crate) fn empty_value(&self, ty: &Ty) -> CExpr {
        match types::empty_state(ty) {
            EmptyState::Null => self.null_constant(),
            EmptyState::Zeroed => CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]),
            EmptyState::Zero => CExpr::integer(0),
        }
    }

    /// The zeros of the fields a struct literal leaves out, one for each of
    /// `types`.
    ///
    /// They are spelled out where strict C asks for it, up to [`ZERO_NODES`] for
    /// the literal. Past that every field keeps `{0}`: a struct can hold millions
    /// of leaves in a few lines of source.
    pub(super) fn omitted_fields(&self, types: &[Ty]) -> Vec<CExpr> {
        let mut left = ZERO_NODES;
        let spelled: Option<Vec<CExpr>> = types.iter().map(|ty| self.nested_zero(ty, &mut left)).collect();
        spelled.unwrap_or_else(|| types.iter().map(|ty| self.empty_value(ty)).collect())
    }

    /// The zero of a member or element of type `ty` inside a brace list, which
    /// prints at most `left` zeros and brace lists; `None` when it would print
    /// more.
    ///
    /// C reads `{0}` as "all zero" for a whole object, but a strict build warns
    /// about a nested one whose first member is an aggregate (its braces are
    /// missing) or a float with members behind it (they have no initializer).
    /// Those are spelled member by member.
    fn nested_zero(&self, ty: &Ty, left: &mut usize) -> Option<CExpr> {
        *left = left.checked_sub(1)?;
        match &ty.kind {
            TyKind::Array { element, extents } if ty.is_fixed_array() => {
                let part = if extents.len() > 1 { Ty::array((**element).clone(), extents[1..].to_vec()) } else { (**element).clone() };
                if types::is_aggregate(&part) {
                    return Some(CExpr::list(ListForm::Tight, vec![self.nested_zero(&part, left)?]));
                }
            }
            TyKind::Struct(name, _) => {
                let fields = self.declarations.structs.get(name).map(|decl| decl.fields.as_slice()).unwrap_or_default();
                let members: Vec<Ty> = fields.iter().map(|field| self.field_type(ty, &field.name)).collect();
                let form = match members.first() {
                    Some(first) if types::is_aggregate(first) => Some(ListForm::Spaced),
                    Some(first) if members.len() > 1 && types::scalar_of(first).is_some_and(is_float_scalar) => Some(ListForm::Tight),
                    _ => None,
                };
                if let Some(form) = form {
                    let zeros: Option<Vec<CExpr>> = members.iter().map(|member| self.nested_zero(member, left)).collect();
                    return Some(CExpr::list(form, zeros?));
                }
            }
            _ => {}
        }
        Some(self.empty_value(ty))
    }

    /// The source line of the byte at `offset` in `file`, for a `#line`
    /// directive.
    pub(super) fn source_line(&mut self, file: FileId, offset: usize) -> Line {
        let sources = self.program.sources;
        let path = self.line_paths.entry(file).or_insert_with(|| sources.path(file).into());
        Line::new(std::rc::Rc::clone(path), sources.location(file, offset).line)
    }

    /// Writes a `#line` directive for a file-scope construct.
    pub(crate) fn emit_line_directive(&mut self, span: Span) {
        let line = self.source_line(span.file, span.start as usize);
        self.sink.line(LineNode::Item(line));
    }

    /// Writes a `#line` directive for a statement of the open function body.
    ///
    /// Statements lowered from the same source line share the directive the
    /// first one writes.
    pub(crate) fn emit_statement_line(&mut self, span: Span) {
        let line = self.source_line(span.file, span.start as usize);
        self.sink.line(LineNode::Statement(line));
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

    /// The initializer of a module.
    pub(super) fn module_initializer_symbol(&self, module: &str) -> CIdent {
        self.module_initializers.get(module).cloned().unwrap_or_else(|| CIdent::helper(super::ctree::ident::Helper::ModuleInit(module)))
    }

    /// The mangled symbol of a module-level binding.
    pub(crate) fn global_symbol(&self, id: &graph::GlobalId) -> CIdent {
        self.user_symbol(&id.module, &id.name)
    }

    /// The mangled symbol of a user function.
    pub(crate) fn function_symbol(&self, id: &decls::FunctionId) -> CIdent {
        self.user_symbol(&id.module, &id.name)
    }

    /// The C spelling of one user declaration, avoiding reserved symbols.
    ///
    /// The ordinary spelling is `cl_<module>_<name>`. If the runtime shim or a
    /// generated helper already defines that name, the declaration gets a
    /// `__user` suffix; the suffix grows until it also misses every other user
    /// declaration, so two renamed symbols cannot meet. The result is stable
    /// for a given program and does not change any non-colliding spelling. A
    /// declaration that spells an earlier one's name has a name of its own.
    pub(super) fn user_symbol(&self, module: &str, name: &str) -> CIdent {
        if !self.shared_symbols.is_empty() {
            if let Some(symbol) = self.shared_symbols.get(&(module.to_owned(), name.to_owned())) {
                return symbol.clone();
            }
        }
        CIdent::user_symbol(module, name, |base| self.is_reserved_symbol(base), |candidate| self.is_taken_symbol(candidate))
    }

    /// The C name of a local or parameter of the open function.
    pub(crate) fn local_ident(&self, name: &str) -> CIdent {
        self.local_names.get(name).cloned().unwrap_or_else(|| CIdent::generated(name, |_| false))
    }

    /// Picks a unique C name for a local the compiler generates.
    ///
    /// A generated spelling (`__cl_save`, a generated owner `__cl_owned0`) is
    /// fixed by the emitter and never escaped; it only takes a `_<n>` suffix
    /// when the function already uses it.
    pub(crate) fn unique_local(&mut self, name: &str) -> CIdent {
        let local = CIdent::generated(name, |candidate| self.used_names.contains(candidate));
        self.used_names.insert(local.as_str().to_owned());
        local
    }

    /// Picks a unique C name for the function's copy of an array parameter.
    pub(crate) fn unique_own_parameter(&mut self, name: &str) -> CIdent {
        let own = CIdent::own_parameter(name, |candidate| self.used_names.contains(candidate));
        self.used_names.insert(own.as_str().to_owned());
        own
    }

    /// Picks a unique C name for a local the program declared.
    ///
    /// The source name is escaped first, so a name C or the unit's headers
    /// would read differently gets its stable suffix; a shadowing or duplicate
    /// spelling then takes the counter, which steps over keywords and listed
    /// names as well as the function's used names.
    pub(crate) fn unique_source_local(&mut self, name: &str) -> CIdent {
        let local = CIdent::source_local(name, |candidate| self.used_names.contains(candidate));
        self.used_names.insert(local.as_str().to_owned());
        local
    }

    /// Reserves the C names the emitter generates for a function body.
    ///
    /// The generated spellings are fixed strings in the emitted C — the
    /// closure environment, the hoisted result, and the temporaries — so a
    /// source binding that shares one de-duplicates instead of colliding with
    /// it.
    pub(crate) fn seed_generated_names(&mut self, temps: usize) {
        self.used_names.extend(generated_names(temps));
    }

    /// The storage and the signature of a non-generic function.
    pub(super) fn function_signature(&self, decl: &decls::FunctionDecl) -> (Storage, CDeclarator) {
        let symbol = self.function_symbol(&decl.id);
        let forms = self.declared_plan(&decl.id).map(BodyPlan::parameter_forms);
        self.signature_with_symbol(decl, &BTreeMap::new(), forms, &symbol)
    }

    /// The plan of a declared function's prepared body.
    pub(crate) fn declared_plan(&self, id: &decls::FunctionId) -> Option<&'a BodyPlan> {
        let position = *self.declared_bodies.get(id)?;
        self.plans.get(position)
    }

    /// The plan of a generic instance's prepared body, by declared name and
    /// symbol key.
    pub(crate) fn instance_plan(&self, name: &str, key: &str) -> Option<&'a BodyPlan> {
        let position = *self.instance_bodies.get(&(name.to_owned(), key.to_owned()))?;
        self.plans.get(position)
    }

    /// Builds the storage and the C signature of a function.
    ///
    /// `forms` are the planned parameter forms of the function's prepared
    /// body; a declaration with none (it has no lowered body) takes the
    /// program's form for each written parameter.
    pub(super) fn signature_with_symbol(
        &self,
        decl: &decls::FunctionDecl,
        subst: &BTreeMap<String, Ty>,
        forms: Option<&[ParameterForm]>,
        symbol: &CIdent,
    ) -> (Storage, CDeclarator) {
        let storage = if decl.exported { Storage::External } else { Storage::Static };
        let ret = substitute_in(&decl.returns, subst);
        let mut params: Vec<CDeclarator> = Vec::new();
        for (index, (param, c_name)) in decl.params.iter().zip(self.param_c_names(decl)).enumerate() {
            let ty = substitute_in(&param.ty, subst);
            let form = forms
                .and_then(|forms| forms.get(index).copied())
                .unwrap_or_else(|| self.types.forms.form(&ty, param.mode));
            params.push(CDeclarator::named(parameter_type(&ty, form, self.types), c_name));
        }
        (storage, CDeclarator::named(function_type(&ret, params, self.types), symbol.clone()))
    }

    /// The C names of a declaration's parameters, in order.
    ///
    /// A parameter whose written name collides with a module callee carries a
    /// masked IR spelling, so the emitted signature must use the same spelling
    /// as the local-name table and the lowered callee names. The IR function
    /// is found by its declaration: its parameter list is the declaration's in
    /// order, and masking never changes the count. A declaration without an
    /// emitted body keeps its written names.
    pub(super) fn param_c_names(&self, decl: &decls::FunctionDecl) -> Vec<CIdent> {
        let ir_function = self
            .body_graphs
            .get(&decl.id)
            .map(|&at| &self.program.functions[at]);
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
    ) -> Vec<CIdent> {
        // The generated spellings are fixed strings in the emitted C — the
        // closure environment, the hoisted result, and the temporaries — so
        // they are reserved first: a parameter that shares one de-duplicates
        // instead of colliding with it. The reservation is part of this one
        // pure pass, so the signature and the body agree by construction.
        let mut used: BTreeSet<String> = generated_names(temps).collect();
        names
            .map(|name| {
                let local = CIdent::source_local(name, |candidate| used.contains(candidate));
                used.insert(local.as_str().to_owned());
                local
            })
            .collect()
    }

    /// What the called name `name` may stand for in the module being written.
    ///
    /// The front end records every callee of every body, so a name without a
    /// record is a compiler defect and stops the emission.
    pub(crate) fn callee(&self, name: &str) -> &'a decls::Callee {
        self.resolutions()
            .and_then(|names| names.callees.get(name))
            .unwrap_or_else(|| self.unresolved_name(name))
    }

    /// What the dotted value name `name` stands for in the module being
    /// written, when no local shadows its first segment.
    pub(crate) fn value_name(&self, name: &str) -> &'a decls::ValueName {
        self.resolutions()
            .and_then(|names| names.values.get(name))
            .unwrap_or_else(|| self.unresolved_name(name))
    }

    /// What the names of the module being written stand for.
    fn resolutions(&self) -> Option<&'a decls::Resolutions> {
        self.declarations.resolutions.get(&self.current_module)
    }

    /// Stops the emission at a name the front end recorded no meaning for.
    fn unresolved_name(&self, name: &str) -> ! {
        panic!(
            "internal compiler error: no resolution for '{name}' in module '{}'",
            self.current_module
        )
    }

    /// The declared function a called name stands for.
    pub(crate) fn called_function(&self, name: &str) -> Option<&'a decls::FunctionDecl> {
        self.declarations.functions.get(self.callee(name).function.as_ref()?)
    }

    /// The `ffi` function a called name stands for.
    pub(crate) fn called_ffi(&self, name: &str) -> Option<&'a decls::FfiDecl> {
        self.declarations.ffi_function(self.callee(name).ffi.as_ref()?)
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
}

/// The C names every function body reserves for the emitter: the closure
/// environment, the hoisted result and the temporaries.
fn generated_names(temps: usize) -> impl Iterator<Item = String> {
    [CIdent::runtime("__env"), CIdent::runtime("__cl_ret")]
        .into_iter()
        .chain((0..temps).map(CIdent::temp))
        .map(|name| name.as_str().to_owned())
}
