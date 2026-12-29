//! Concrete bodies: every emitted function body with its instance types.
//!
//! A generic declaration is lowered once, and the ownership stage records the
//! type arguments each call instantiates. The C printer has always applied
//! those arguments while it writes a body. This module applies them before
//! emission instead, so the instance-specific facts a body needs exist as
//! front-end data: which bodies are emitted, in which order, with which type
//! bindings, and the concrete type of every parameter, local and compiler
//! temporary.
//!
//! The graphs themselves are shared. An instance refers to the one lowered
//! graph of its declaration by index and stores only its concrete slot types,
//! so a program with many instances of a large generic body does not copy the
//! body once per instance.
//!
//! Preparation runs after a clean full analysis. A slot whose type still
//! names a type parameter after substitution is an internal error: the body
//! could not be emitted with a definite type, and silently treating the slot
//! as a copy would hide a missing release.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::ast::Item;
use crate::ir::{Function, Statement, TempId, ValueKind};
use crate::load::{DeclKind, Loaded};
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{self, Ty, TypeTable};

mod slots;

pub use clc_ir::concrete::{
    address_taken_roots, for_each_operand, statement_operands, terminator_operands, value_children, ConcreteBody, ConcreteProgram,
    OperandSite, Origin, Position, SiteIndex,
};
pub(crate) use slots::Slots;

/// A body that cannot be given definite types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparationError {
    /// The function, with its instance key when it has one.
    pub function: String,
    /// What is unresolved.
    pub message: String,
}

impl fmt::Display for PreparationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.function, self.message)
    }
}

impl std::error::Error for PreparationError {}

/// Prepares every emitted body of a diagnostics-clean program.
///
/// # Errors
///
/// Returns the first body whose parameter, return, local or temporary type
/// still names a type parameter after substitution.
///
/// # Example
///
/// ```ignore
/// let program = concrete::prepare(loaded, sema, ownership)?;
/// for body in program.bodies() {
///     println!("{:?} uses graph {}", body.origin(), body.function());
/// }
/// ```
pub fn prepare(
    loaded: &Loaded,
    sema: &SemaOutput,
    ownership: &OwnershipOutput,
) -> Result<ConcreteProgram, PreparationError> {
    let index = Index::new(loaded, &ownership.functions);
    let context = Context {
        types: &sema.table,
        lifted: ownership.monomorphization.lifted_specializations(),
        loaded: Some(loaded),
    };
    let addresses = |function: usize, key: Option<&str>| ownership.passed_arrays.functions.get(&(function, key.unwrap_or_default().to_owned()));
    let mut bodies = Vec::new();
    for module in loaded.modules.values() {
        for item in &module.items {
            let Item::Func(decl) = item else {
                continue;
            };
            if !decl.type_params.is_empty() {
                continue;
            }
            // A declaration without a lowered body (an `ffi` import) is not
            // emitted, so it has no concrete body.
            let Some(function) = index.body(&module.name, &decl.name) else {
                continue;
            };
            bodies.push(context.body(
                Some(loaded),
                &ownership.functions,
                Origin::Declared {
                    module: module.name.clone(),
                    name: decl.name.clone(),
                },
                function,
                None,
                BTreeMap::new(),
                &[],
                addresses(function, None),
            )?);
        }
    }
    for (ordinal, instance) in ownership.monomorphization.instances().iter().enumerate() {
        let Some((module, decl)) = index.first_declaration(&instance.function) else {
            continue;
        };
        let Some(function) = index.body(module, &decl.name) else {
            continue;
        };
        bodies.push(context.body(
            Some(loaded),
            &ownership.functions,
            Origin::Instance {
                module: module.to_owned(),
                name: decl.name.clone(),
                ordinal,
            },
            function,
            Some(instance_key(&instance.args)),
            types::instance_bindings(&type_param_names(decl), &instance.args),
            &type_param_names(decl),
            addresses(function, Some(&instance_key(&instance.args))),
        )?);
    }
    // A lifted lambda is emitted once when shared and once per recorded
    // enclosing instance when its types mention an enclosing parameter. A
    // loop's speculative pass can record one site twice, so emissions are
    // keyed by site and instance.
    let mut seen: BTreeSet<(usize, Option<String>)> = BTreeSet::new();
    for (position, function) in ownership.functions.iter().enumerate() {
        let Some(site) = function.lambda_site else {
            continue;
        };
        let enclosing = function
            .enclosing
            .as_deref()
            .and_then(|name| index.first_declaration(name))
            .map(|(_, decl)| decl);
        let specialized = enclosing.is_some_and(|decl| {
            crate::own::lifted_needs_specialization(function, decl, &sema.closures)
        });
        if !specialized {
            if seen.insert((site, None)) {
                bodies.push(context.body(
                    Some(loaded),
                    &ownership.functions,
                    Origin::Lifted {
                        site,
                        enclosing: None,
                    },
                    position,
                    None,
                    BTreeMap::new(),
                    &[],
                    addresses(position, None),
                )?);
            }
            continue;
        }
        let Some(decl) = enclosing else {
            continue;
        };
        for specialization in context.lifted {
            if specialization.site != site {
                continue;
            }
            let key = instance_key(&specialization.args);
            if !seen.insert((site, Some(key.clone()))) {
                continue;
            }
            bodies.push(context.body(
                Some(loaded),
                &ownership.functions,
                Origin::Lifted {
                    site,
                    enclosing: Some(key.clone()),
                },
                position,
                Some(key.clone()),
                types::instance_bindings(&type_param_names(decl), &specialization.args),
                &type_param_names(decl),
                addresses(position, Some(&key)),
            )?);
        }
    }
    Ok(clc_ir::build::concrete_program(bodies))
}

/// Prepares one graph under explicit bindings.
///
/// This is the per-body step [`prepare`] runs, exposed so a graph built by
/// hand can be checked without a source program. `key` is the instance's
/// symbol key, which tags the closure types the instance specializes.
///
/// # Errors
///
/// Returns an error naming the function and the slot when a substituted
/// parameter, return, local or temporary type still names a type parameter.
pub fn prepare_body(
    types: &TypeTable,
    function: &Function,
    bindings: &BTreeMap<String, Ty>,
    key: Option<&str>,
) -> Result<ConcreteBody, PreparationError> {
    let context = Context {
        types,
        lifted: &[],
        loaded: None,
    };
    context.body(
        None,
        std::slice::from_ref(function),
        Origin::Declared {
            module: function.module.clone(),
            name: function.name.clone(),
        },
        0,
        key.map(str::to_owned),
        bindings.clone(),
        &bindings.keys().cloned().collect::<Vec<_>>(),
        None,
    )
}

/// The symbol key of an instance: its type arguments' mangling keys joined
/// with `_`, the spelling the printer names the instance with.
pub(super) fn instance_key(args: &[Ty]) -> String {
    args.iter().map(types::type_key).collect::<Vec<_>>().join("_")
}

/// The type-parameter names of a declaration, in declaration order.
fn type_param_names(decl: &crate::ast::FuncDecl) -> Vec<String> {
    decl.type_params.iter().map(|param| param.name.clone()).collect()
}

/// The concrete type arguments of one call in a body.
///
/// The recorded arguments are substituted. When one stays opaque or still
/// names a type parameter, and the callee resolves to a declared function,
/// the arguments are inferred from the call's concrete argument types against
/// the callee's declared parameter types; an argument the inference cannot
/// bind keeps the substituted list.
fn call_type_args(
    loaded: Option<&Loaded>,
    slots: &Slots<'_, '_>,
    callee: &str,
    type_args: &[Ty],
    args: &[crate::ir::Value],
) -> Vec<Ty> {
    let resolved: Vec<Ty> = type_args.iter().map(|ty| slots.substitute(ty)).collect();
    if !resolved.iter().any(|ty| ty.is_unknown() || ty.is_param()) {
        return resolved;
    }
    let Some(loaded) = loaded else {
        return resolved;
    };
    let Some((module, decl)) = resolve_callee(loaded, &slots.function.module, callee) else {
        return resolved;
    };
    let declared = type_param_names(decl);
    let param_types: Vec<Ty> = decl
        .params
        .iter()
        .map(|param| types::resolve_ty_folded(&param.ty, &declared, slots.context.types, module, loaded))
        .collect();
    let arg_types: Vec<Ty> = args.iter().map(|arg| slots.value_type(arg)).collect();
    crate::sema::call::infer_type_args(&declared, &param_types, &arg_types).unwrap_or(resolved)
}

/// True when a call's callee names an `ffi` function that the caller's module
/// `current` declares or imports, or that a qualified name spells.
///
/// Such a name reaches no function of the program, whatever other modules
/// declare.
pub(crate) fn names_ffi(loaded: &Loaded, current: &str, name: &str) -> bool {
    let declares = |module: &str, simple: &str| loaded.module(module).is_some_and(|module| module.declares_ffi(simple));
    if let Some((module, simple)) = name.rsplit_once('.') {
        return declares(module, simple);
    }
    let Some(module) = loaded.module(current) else { return false };
    let function = module.decl(name).is_some_and(|decl| decl.kind == DeclKind::Func);
    !function && (module.declares_ffi(name) || module.import(name).is_some_and(|binding| declares(&binding.module, &binding.original)))
}

/// The `ffi` function a call's callee names, seen from `current`, when
/// [`names_ffi`] says that it names one.
pub(crate) fn resolve_ffi<'l>(loaded: &'l Loaded, current: &str, name: &str) -> Option<&'l crate::ast::FuncSignature> {
    if !names_ffi(loaded, current, name) {
        return None;
    }
    let find = |module: &str, simple: &str| {
        loaded.module(module)?.items.iter().find_map(|item| match item {
            Item::Ffi(block) => block.decls.iter().find(|decl| decl.name == simple),
            _ => None,
        })
    };
    if let Some((module, simple)) = name.rsplit_once('.') {
        return find(module, simple);
    }
    find(current, name).or_else(|| {
        let binding = loaded.module(current)?.import(name)?;
        find(&binding.module, &binding.original)
    })
}

/// The declared function a call's callee names, seen from `current`.
///
/// A qualified name resolves in its module only. A simple name resolves in
/// the caller's module first, then through the caller's import of that name,
/// and only then to a unique declaration elsewhere; an ambiguous name
/// resolves to nothing, and so does one that is an `ffi` function in scope.
/// Within a module the first declaration of a name wins.
pub(crate) fn resolve_callee<'l>(
    loaded: &'l Loaded,
    current: &str,
    name: &str,
) -> Option<(&'l crate::load::Module, &'l crate::ast::FuncDecl)> {
    let find = |module: &str, simple: &str| {
        let module = loaded.module(module)?;
        module.items.iter().find_map(|item| match item {
            Item::Func(decl) if decl.name == simple => Some((module, decl)),
            _ => None,
        })
    };
    if let Some((module, simple)) = name.rsplit_once('.') {
        return find(module, simple);
    }
    if names_ffi(loaded, current, name) {
        return None;
    }
    if let Some(found) = find(current, name) {
        return Some(found);
    }
    if let Some(binding) = loaded.module(current).and_then(|module| module.import(name)) {
        if let Some(found) = find(&binding.module, &binding.original) {
            return Some(found);
        }
    }
    let mut found = None;
    for module in loaded.modules.values() {
        if let Some(candidate) = find(&module.name, name) {
            if found.is_some() {
                return None;
            }
            found = Some(candidate);
        }
    }
    found
}

/// Lookups shared by every body of one program.
struct Index<'a> {
    /// Declared functions by module and name; the first declaration wins.
    declarations: BTreeMap<(String, String), &'a crate::ast::FuncDecl>,
    /// Lowered non-lifted bodies by module and name; the first record wins,
    /// because a loop's speculative pass can lower one body twice.
    bodies: BTreeMap<(String, String), usize>,
}

impl<'a> Index<'a> {
    fn new(loaded: &'a Loaded, functions: &[Function]) -> Self {
        let mut declarations = BTreeMap::new();
        for module in loaded.modules.values() {
            for item in &module.items {
                if let Item::Func(decl) = item {
                    declarations
                        .entry((module.name.clone(), decl.name.clone()))
                        .or_insert(decl);
                }
            }
        }
        let mut bodies = BTreeMap::new();
        for (position, function) in functions.iter().enumerate() {
            if function.lambda_site.is_some() {
                continue;
            }
            bodies
                .entry((function.module.clone(), function.name.clone()))
                .or_insert(position);
        }
        Self {
            declarations,
            bodies,
        }
    }

    /// The lowered body of a declaration.
    fn body(&self, module: &str, name: &str) -> Option<usize> {
        self.bodies
            .get(&(module.to_owned(), name.to_owned()))
            .copied()
    }

    /// The first declaration with a simple name, in module and name order.
    ///
    /// An instance and a lifted lambda record only the simple name of their
    /// declaration, so this is the same lookup the printer uses for them.
    fn first_declaration(&self, name: &str) -> Option<(&str, &'a crate::ast::FuncDecl)> {
        self.declarations
            .iter()
            .find(|((_, simple), _)| simple == name)
            .map(|((module, _), decl)| (module.as_str(), *decl))
    }
}

/// A resolver for the places and values of `body`, whose graph is `graph`, for
/// the front end's later ownership stages. The resolved temporaries are the
/// body's own.
pub(crate) fn slots_of<'a, 'b>(body: &'b ConcreteBody, context: &'b Context<'a>, graph: &'b Function) -> Slots<'a, 'b> {
    let temps = (0..graph.temps.len()).map(|id| (id as crate::ir::TempId, body.temp_types()[id].clone())).collect();
    Slots {
        context,
        function: graph,
        bindings: body.substitution(),
        key: body.key(),
        temps,
    }
}

/// The program facts every body's preparation reads.
pub(crate) struct Context<'a> {
    pub(crate) types: &'a TypeTable,
    pub(crate) lifted: &'a [crate::ir::LiftedSpecialization],
    pub(crate) loaded: Option<&'a Loaded>,
}

impl Context<'_> {
    /// Prepares one body of the graph at `position`. `loaded` resolves the
    /// callees whose type arguments are inferred; a hand-built graph has none.
    #[allow(clippy::too_many_arguments)]
    fn body(
        &self,
        loaded: Option<&Loaded>,
        functions: &[Function],
        origin: Origin,
        position: usize,
        key: Option<String>,
        substitution: BTreeMap<String, Ty>,
        declared: &[String],
        addresses: Option<&BTreeSet<TempId>>,
    ) -> Result<ConcreteBody, PreparationError> {
        let function = &functions[position];
        let bindings: BTreeMap<String, Ty> = substitution
            .iter()
            .filter(|(name, _)| declared.contains(name))
            .map(|(name, ty)| (name.clone(), ty.clone()))
            .collect();
        let slots = Slots {
            context: self,
            function,
            bindings: &substitution,
            key: key.as_deref(),
            temps: BTreeMap::new(),
        };
        let mut slots = slots;
        slots.resolve_temps();
        let params: Vec<Ty> = function
            .params
            .iter()
            .map(|param| slots.substitute(&param.ty))
            .collect();
        let ret = slots.substitute(&function.ret);
        let locals: Vec<Ty> = function
            .locals
            .iter()
            .map(|local| slots.substitute(&local.ty))
            .collect();
        let temps: Vec<Ty> = (0..function.temps.len())
            .map(|id| slots.temp_type(id as crate::ir::TempId))
            .collect();
        // A temporary that holds the address of an array takes a pointer.
        let holds_address = |id: usize| addresses.is_some_and(|addresses| addresses.contains(&(id as TempId)));
        let frame_temps: Vec<Ty> = function.temps.iter().map(|ty| slots.substitute(ty)).enumerate().map(|(id, ty)| if holds_address(id) { Ty::raw(ty) } else { ty }).collect();
        let frame_bytes = summed_bytes(params.iter().chain(&locals).chain(&frame_temps).map(|ty| self.types.size_of(ty)));
        let mut operands = BTreeMap::new();
        let mut calls = BTreeMap::new();
        for_each_operand(function, |site, value| {
            let recorded = slots.substitute(&value.ty);
            if recorded.is_unknown() {
                let resolved = slots.value_type(value);
                if !resolved.is_unknown() {
                    operands.insert(site.clone(), resolved);
                }
            }
            if let ValueKind::Call { callee, type_args, args, .. } = &value.kind {
                if !type_args.is_empty() {
                    calls.insert(site.clone(), call_type_args(loaded, &slots, callee, type_args, args));
                }
            }
        });
        for (block_id, block) in function.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                if let Statement::Call { callee, type_args, args, .. } = &instr.statement {
                    if !type_args.is_empty() {
                        calls.insert(
                            OperandSite {
                                block: block_id,
                                position: Position::Statement(index),
                                path: Vec::new(),
                            },
                            call_type_args(loaded, &slots, callee, type_args, args),
                        );
                    }
                }
            }
        }
        let label = match &key {
            Some(key) => format!("{}::{}<{key}>", function.module, function.name),
            None => format!("{}::{}", function.module, function.name),
        };
        let unresolved = |slot: String, ty: &Ty| {
            if types::contains_param(ty) {
                Err(PreparationError {
                    function: label.clone(),
                    message: format!("{slot} has the unresolved type {}", ty.display()),
                })
            } else {
                Ok(())
            }
        };
        for (param, ty) in function.params.iter().zip(&params) {
            unresolved(format!("parameter '{}'", param.name), ty)?;
        }
        unresolved("the return".to_owned(), &ret)?;
        for (local, ty) in function.locals.iter().zip(&locals) {
            unresolved(format!("local '{}'", local.name), ty)?;
        }
        for (id, ty) in temps.iter().enumerate() {
            unresolved(format!("temporary {id}"), ty)?;
        }
        Ok(clc_ir::build::concrete_body(clc_ir::build::BodyParts {
            origin,
            function: position,
            key,
            bindings,
            substitution,
            params,
            ret,
            locals,
            temps,
            frame_bytes,
            operands,
            calls,
        }))
    }
}

/// The sum of the known sizes, held at the largest `usize`.
fn summed_bytes(sizes: impl IntoIterator<Item = Option<usize>>) -> usize {
    sizes.into_iter().flatten().fold(0, usize::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_with_one_unknown_value_still_counts_the_others() {
        assert_eq!(summed_bytes([Some(2048), None, Some(4)]), 2052);
        assert_eq!(summed_bytes([None, None]), 0);
        assert_eq!(summed_bytes([Some(usize::MAX), Some(1)]), usize::MAX);
    }
}
