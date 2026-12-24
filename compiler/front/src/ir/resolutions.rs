//! Records what each written name of the lowered bodies stands for.
//!
//! The lowered graphs name callees and dotted values as the program wrote
//! them. This walk visits every such name once per module and records every
//! declaration it stands for, so the C backend never searches modules or
//! imports. The search order is the checker's: a call reaches the declaration
//! its arguments were checked against.

use std::collections::BTreeMap;

use super::actions::ActionPlan;
use super::concrete::{for_each_operand, ConcreteProgram};
use super::decls::{Callee, Declarations, FfiId, FunctionId, Resolutions, ValueName};
use super::{Function, GlobalId, Statement, Value, ValueKind};
use crate::load::{DeclKind, Loaded};
use crate::own::OwnershipOutput;
use crate::types::TyKind;

/// Fills `declarations.resolutions` with the names of every lowered body, of
/// every module initializer and of the conditions the plan checks.
pub(super) fn collect(
    declarations: &mut Declarations,
    loaded: &Loaded,
    ownership: &OwnershipOutput,
    concrete: &ConcreteProgram,
    plan: &ActionPlan,
) {
    let names = Names::new(declarations, loaded);
    let mut resolved: BTreeMap<String, Resolutions> = BTreeMap::new();
    let functions = ownership.functions.iter().map(|function| (&function.module, function));
    for (module, function) in functions.chain(&ownership.initializer_functions) {
        names.graph(module, function, resolved.entry(module.clone()).or_default());
    }
    let bodies = concrete.bodies().iter().map(|body| &ownership.functions[body.function()].module).zip(plan.bodies());
    for (module, plan) in bodies.chain(plan.initializer_bodies()) {
        let table = resolved.entry(module.clone()).or_default();
        for condition in plan.check_conditions() {
            names.value(module, condition, table);
        }
    }
    declarations.resolutions = resolved;
}

/// The kinds of declaration a called name can reach.
enum Declaration {
    /// A function the program defines.
    Function(FunctionId),
    /// A function an `ffi` block declares.
    Ffi(FfiId),
}

/// The program's declarations indexed for the name searches.
pub(super) struct Names<'a> {
    declarations: &'a Declarations,
    loaded: &'a Loaded,
    /// The functions of each simple name.
    functions: BTreeMap<&'a str, Vec<&'a FunctionId>>,
    /// The `ffi` functions of each simple name.
    ffi: BTreeMap<&'a str, Vec<&'a FfiId>>,
    /// The module-level bindings of each simple name, by module.
    globals: BTreeMap<&'a str, Vec<&'a GlobalId>>,
    /// How many modules declare an enum of each name.
    enums: BTreeMap<&'a str, usize>,
}

impl<'a> Names<'a> {
    /// Indexes the collected declarations by simple name.
    pub(super) fn new(declarations: &'a Declarations, loaded: &'a Loaded) -> Self {
        let mut functions: BTreeMap<&str, Vec<&FunctionId>> = BTreeMap::new();
        for id in declarations.functions.keys() {
            functions.entry(&id.name).or_default().push(id);
        }
        let mut ffi: BTreeMap<&str, Vec<&FfiId>> = BTreeMap::new();
        for id in declarations.ffi_index.keys() {
            ffi.entry(&id.name).or_default().push(id);
        }
        let mut globals: BTreeMap<&str, Vec<&GlobalId>> = BTreeMap::new();
        for id in declarations.globals.keys() {
            globals.entry(&id.name).or_default().push(id);
        }
        let mut enums: BTreeMap<&str, usize> = BTreeMap::new();
        for module in loaded.modules.values() {
            for (name, _) in module.decls.iter().filter(|(_, decl)| matches!(decl.kind, DeclKind::Enum)) {
                *enums.entry(name).or_default() += 1;
            }
        }
        Self { declarations, loaded, functions, ffi, globals, enums }
    }

    /// Records every callee and dotted value of one graph.
    fn graph(&self, module: &str, function: &Function, table: &mut Resolutions) {
        for block in &function.blocks {
            for instr in &block.statements {
                if let Statement::Call { callee, .. } = &instr.statement {
                    self.callee(module, callee, table);
                }
            }
        }
        for_each_operand(function, |_, value| self.name_of(module, value, table));
    }

    /// Records the names of `value` and of its operands.
    fn value(&self, module: &str, value: &Value, table: &mut Resolutions) {
        self.name_of(module, value, table);
        for child in super::concrete::value_children(value) {
            self.value(module, child, table);
        }
    }

    /// Records the name `value` itself carries, when it carries one.
    fn name_of(&self, module: &str, value: &Value, table: &mut Resolutions) {
        match &value.kind {
            ValueKind::Call { callee, .. } => self.callee(module, callee, table),
            ValueKind::Path(segments) => {
                let name = segments.join(".");
                if !table.values.contains_key(&name) {
                    let resolved = self.value_name(module, segments);
                    table.values.insert(name, resolved);
                }
            }
            _ => {}
        }
    }

    /// Records what a called name may stand for in `module`.
    fn callee(&self, module: &str, name: &str, table: &mut Resolutions) {
        if !table.callees.contains_key(name) {
            let resolved = match (self.func_global(module, name), self.declaration(module, name)) {
                (Some(global), _) => Callee { global: Some(global), ..Callee::default() },
                (None, Some(Declaration::Function(id))) => Callee { function: Some(id), ..Callee::default() },
                (None, Some(Declaration::Ffi(id))) => Callee { ffi: Some(id), ..Callee::default() },
                (None, None) => Callee::default(),
            };
            table.callees.insert(name.to_owned(), resolved);
        }
    }

    /// The function a name stands for in `module`; `None` when it stands for an
    /// `ffi` function or for nothing.
    pub(super) fn function(&self, module: &str, name: &str) -> Option<FunctionId> {
        match self.declaration(module, name)? {
            Declaration::Function(id) => Some(id),
            Declaration::Ffi(_) => None,
        }
    }

    /// The declaration a name stands for in `module`, searched as the checker
    /// searches it.
    ///
    /// A module-qualified name names its declaration exactly, with or without
    /// an import, and a qualified name that reaches none is a function value, an
    /// intrinsic or a helper. Otherwise the module's own declaration wins, then
    /// the one an import binds, under its original name: a function before an
    /// `ffi` function in both. Only then is a unique function of that name
    /// elsewhere taken, and after it a unique `ffi` function; an ambiguous name
    /// stands for none.
    fn declaration(&self, module: &str, name: &str) -> Option<Declaration> {
        if let Some((module, simple)) = name.rsplit_once('.') {
            return self.declared(module, simple);
        }
        let unique = |ids: Option<&Vec<&FunctionId>>| match ids?.as_slice() {
            [only] => Some(Declaration::Function((*only).clone())),
            _ => None,
        };
        let unique_ffi = |ids: Option<&Vec<&FfiId>>| match ids?.as_slice() {
            [only] => Some(Declaration::Ffi((*only).clone())),
            _ => None,
        };
        self.in_scope(module, name).or_else(|| unique(self.functions.get(name))).or_else(|| unique_ffi(self.ffi.get(name)))
    }

    /// The declaration `module` holds under a simple name.
    fn declared(&self, module: &str, name: &str) -> Option<Declaration> {
        let id = FunctionId { module: module.to_owned(), name: name.to_owned() };
        if self.declarations.functions.contains_key(&id) {
            return Some(Declaration::Function(id));
        }
        let id = FfiId { module: module.to_owned(), name: name.to_owned() };
        self.declarations.ffi_index.contains_key(&id).then_some(Declaration::Ffi(id))
    }

    /// The declaration a path names exactly, or a simple name does in the scope
    /// of `module`.
    fn bound(&self, module: &str, name: &str) -> Option<Declaration> {
        match name.rsplit_once('.') {
            Some((module, simple)) => self.declared(module, simple),
            None => self.in_scope(module, name),
        }
    }

    /// The declaration of a simple name that `module` declares or imports.
    fn in_scope(&self, module: &str, name: &str) -> Option<Declaration> {
        self.declared(module, name).or_else(|| {
            let binding = self.loaded.module(module)?.import(name)?;
            self.declared(&binding.module, &binding.original)
        })
    }

    /// The module-level binding of a function type a called name stands for.
    ///
    /// A function or `ffi` function in scope is the callee instead; one that is
    /// only declared elsewhere does not displace the binding. A qualified name
    /// names the binding exactly; a simple one prefers the calling module, and is
    /// taken from another only when a single module declares such a binding.
    fn func_global(&self, module: &str, name: &str) -> Option<GlobalId> {
        if self.bound(module, name).is_some() {
            return None;
        }
        let callable = |id: &GlobalId| self.declarations.globals.get(id).is_some_and(|decl| matches!(decl.ty.kind, TyKind::Func(_)));
        if let Some((module, simple)) = name.rsplit_once('.') {
            let id = GlobalId::new(module, simple);
            return callable(&id).then_some(id);
        }
        let own = GlobalId::new(module, name);
        if callable(&own) {
            return Some(own);
        }
        let mut candidates = self.globals.get(name)?.iter().filter(|id| callable(id));
        let only = candidates.next()?;
        candidates.next().is_none().then(|| (*only).clone())
    }

    /// What a dotted name in a value position stands for in `module`.
    ///
    /// An enum name wins over everything, a full or aliased one first. A
    /// function is a value only when it is not generic. A module-level binding
    /// is found last, and never in place of an `ffi` function the module
    /// declares or imports: that one's name is written as it stands.
    fn value_name(&self, module: &str, segments: &[String]) -> ValueName {
        let Some((first, rest)) = segments.split_first() else {
            return ValueName::Unresolved;
        };
        let (first, rest) = match self.enum_path(module, segments) {
            // The program's types tell enums apart by name only, so a name
            // that several modules declare has no answer: one module's values
            // would meet the other's in a comparison. The member stays a name
            // nothing declares, and the C build fails instead of the program
            // reading a plausible wrong value.
            Some((name, _)) if self.enums.get(name.as_str()) != Some(&1) => return ValueName::Unresolved,
            Some((name, member)) => (name, std::slice::from_ref(member)),
            None => (first, rest),
        };
        if let Some(decl) = self.declarations.enums.get(first) {
            let member = rest.join(".");
            let value = decl.members.iter().find(|(name, _)| *name == member).map(|(_, value)| *value);
            return ValueName::Enum { name: first.clone(), value };
        }
        let path = segments.join(".");
        if let Some(id) = self.function(module, &path) {
            if self.declarations.functions[&id].type_params.is_empty() {
                return ValueName::Function(id);
            }
        }
        if matches!(self.bound(module, &path), Some(Declaration::Ffi(_))) {
            return ValueName::Unresolved;
        }
        match self.global_path(module, segments) {
            Some((id, fields)) => ValueName::Global { id, fields },
            None => ValueName::Unresolved,
        }
    }

    /// The declared name and the member of an enum member written with its
    /// module (`lib.Color.Red`) or through an import alias of the enum.
    fn enum_path<'s>(&'s self, module: &str, segments: &'s [String]) -> Option<(&'s String, &'s String)> {
        let (member, path) = segments.split_last()?;
        let (name, qualifier) = path.split_last()?;
        let declares = |module: &str, name: &str| {
            self.loaded.module(module).and_then(|module| module.decl(name)).is_some_and(|decl| matches!(decl.kind, DeclKind::Enum))
        };
        if qualifier.is_empty() {
            let module = self.loaded.module(module).filter(|module| module.decl(name).is_none())?;
            let binding = module.import(name).filter(|binding| binding.original != *name)?;
            declares(&binding.module, &binding.original).then_some((&binding.original, member))
        } else {
            declares(&qualifier.join("."), name).then_some((name, member))
        }
    }

    /// The module-level binding a dotted name reaches, with the fields after
    /// it.
    ///
    /// The leading segments may spell the declaring module; the longest such
    /// prefix wins, also over a binding named like the first segment. A simple
    /// head prefers the reading module and is taken from another only when a
    /// single module declares it.
    fn global_path(&self, module: &str, segments: &[String]) -> Option<(GlobalId, Vec<String>)> {
        for split in (1..segments.len()).rev() {
            let id = GlobalId::new(segments[..split].join("."), &segments[split]);
            if self.declarations.globals.contains_key(&id) {
                return Some((id, segments[split + 1..].to_vec()));
            }
        }
        let (first, rest) = segments.split_first()?;
        let own = GlobalId::new(module, first);
        if self.declarations.globals.contains_key(&own) {
            return Some((own, rest.to_vec()));
        }
        match self.globals.get(first.as_str())?.as_slice() {
            [only] => Some(((*only).clone(), rest.to_vec())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::decls::GlobalDecl;
    use crate::types::Ty;

    /// Records with one integer binding per `(module, name)`.
    fn bindings(ids: &[(&str, &str)]) -> Declarations {
        let mut declarations = Declarations::default();
        for (module, name) in ids {
            declarations.globals.insert(GlobalId::new(*module, *name), GlobalDecl { ty: Ty::i32_ty(), volatile: false });
        }
        declarations
    }

    /// What the dotted `name` stands for in module `m`, as `module.name|fields`.
    fn global(declarations: &Declarations, name: &str) -> Option<String> {
        let loaded = Loaded { modules: BTreeMap::new() };
        let segments: Vec<String> = name.split('.').map(str::to_owned).collect();
        match Names::new(declarations, &loaded).value_name("m", &segments) {
            ValueName::Global { id, fields } => Some(format!("{}.{}|{}", id.module, id.name, fields.join("."))),
            ValueName::Unresolved => None,
            other => panic!("a binding or nothing, not {other:?}"),
        }
    }

    /// The lowering turns most reads of a binding into places, so few names
    /// reach this search; its order is still the one the emitted C follows.
    #[test]
    fn a_binding_is_searched_by_its_longest_module_then_here_then_everywhere() {
        let declarations = bindings(&[("a", "b"), ("a.b", "c"), ("m", "a"), ("m", "x"), ("n", "x"), ("n", "only"), ("p", "two"), ("q", "two")]);
        assert_eq!(global(&declarations, "a.b.c.d").as_deref(), Some("a.b.c|d"), "the longest module prefix");
        assert_eq!(global(&declarations, "a.b.z").as_deref(), Some("a.b|z"), "a module wins over a binding of its name");
        assert_eq!(global(&declarations, "a.z").as_deref(), Some("m.a|z"), "the reading module's binding and its field");
        assert_eq!(global(&declarations, "x").as_deref(), Some("m.x|"), "the reading module's before another's");
        assert_eq!(global(&declarations, "only.f").as_deref(), Some("n.only|f"), "the only one elsewhere");
        assert_eq!(global(&declarations, "two"), None, "one of two is not guessed");
        assert_eq!(global(&declarations, "none"), None);
    }
}
