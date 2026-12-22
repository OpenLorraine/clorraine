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
mod site_index;
mod sites;
mod slots;

pub use site_index::SiteIndex;
pub use sites::{
    address_taken_roots,
    for_each_operand, statement_operands, terminator_operands, value_children, OperandSite, Position,
};

use crate::ir::{Function, Statement, ValueKind};
pub(crate) use slots::Slots;
use crate::load::Loaded;
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{self, Ty, TypeTable};

/// Where one concrete body comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A non-generic declared function.
    Declared {
        /// The dotted module the function is declared in.
        module: String,
        /// The declared name.
        name: String,
    },
    /// One recorded instance of a generic function.
    Instance {
        /// The dotted module the generic function is declared in.
        module: String,
        /// The declared name.
        name: String,
        /// The instance's position in the recorded instantiation order.
        ordinal: usize,
    },
    /// A lifted lambda.
    Lifted {
        /// The lambda site the function was lifted from.
        site: usize,
        /// The enclosing instance's symbol key when the lambda is emitted once
        /// per enclosing instance, or `None` for the single shared emission.
        enclosing: Option<String>,
    },
}

/// One emitted function body with its concrete slot types.
#[derive(Clone, Debug)]
pub struct ConcreteBody {
    origin: Origin,
    function: usize,
    key: Option<String>,
    bindings: BTreeMap<String, Ty>,
    substitution: BTreeMap<String, Ty>,
    params: Vec<Ty>,
    ret: Ty,
    locals: Vec<Ty>,
    temps: Vec<Ty>,
    frame_temps: Vec<Ty>,
    frame_bytes: usize,
    operands: BTreeMap<OperandSite, Ty>,
    calls: BTreeMap<OperandSite, Vec<Ty>>,
}

impl ConcreteBody {
    /// Where the body comes from.
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The index of the shared lowered graph in the ownership output's
    /// function list. Every instance of one declaration names the same graph.
    pub fn function(&self) -> usize {
        self.function
    }

    /// The symbol key the emitted body is named with, or `None` for a declared
    /// function and a shared lifted lambda.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// The type argument bound to each type parameter of the declaration.
    pub fn bindings(&self) -> &BTreeMap<String, Ty> {
        &self.bindings
    }

    /// The full substitution the body's types are resolved under: the
    /// declared bindings plus the derived placeholders (an element of a
    /// parameter, for example) the lowering records.
    pub fn substitution(&self) -> &BTreeMap<String, Ty> {
        &self.substitution
    }

    /// The concrete parameter types, in declaration order.
    pub fn param_types(&self) -> &[Ty] {
        &self.params
    }

    /// The concrete return type.
    pub fn return_type(&self) -> &Ty {
        &self.ret
    }

    /// The concrete local types, in the graph's local order.
    pub fn local_types(&self) -> &[Ty] {
        &self.locals
    }

    /// The concrete temporary types, by temporary id.
    ///
    /// A temporary whose recorded type is opaque takes the type of the first
    /// value that fills it, exactly as the C printer declares it; one with no
    /// resolving fill keeps its recorded type.
    pub fn temp_types(&self) -> &[Ty] {
        &self.temps
    }

    /// The types the body's stack frame is sized from: parameters, locals and
    /// temporaries after substitution, before a temporary is refined from its
    /// fill. An opaque temporary contributes nothing, so the frame-size
    /// warning is decided by the same sizes on every instance.
    pub fn frame_types(&self) -> Vec<&Ty> {
        self.params.iter().chain(&self.locals).chain(&self.frame_temps).collect()
    }

    /// The bytes the body's stack frame needs for its [`Self::frame_types`].
    ///
    /// A type whose size is unknown is left out rather than guessed, so it
    /// cannot hide the size of the others.
    pub fn frame_bytes(&self) -> usize {
        self.frame_bytes
    }

    /// The concrete type of an operand whose recorded type stays opaque after
    /// substitution and resolves through its base, its projections or its
    /// fill, or `None` when the substituted recorded type is already the
    /// operand's type.
    pub fn operand_type(&self, site: &OperandSite) -> Option<&Ty> {
        self.operands.get(site)
    }

    /// A resolver for this body's places and values, for the front end's
    /// later ownership stages. The resolved temporaries are the body's own.
    pub(crate) fn slots<'a, 'b>(&'b self, context: &'b Context<'a>, graph: &'b Function) -> Slots<'a, 'b> {
        let temps = graph
            .temps
            .iter()
            .enumerate()
            .map(|(id, _)| (id as crate::ir::TempId, self.temps[id].clone()))
            .collect();
        Slots {
            context,
            function: graph,
            bindings: &self.substitution,
            key: self.key.as_deref(),
            temps,
        }
    }

    /// The concrete type arguments of a call, keyed by the call's site (the
    /// empty path for a call statement), or `None` when the call names none.
    ///
    /// A recorded argument that stays opaque after substitution (a member
    /// read on an element placeholder, for example) is inferred from the
    /// call's concrete argument types against the callee's declared
    /// parameters, so the arguments name the instance the program declares.
    pub fn call_type_args(&self, site: &OperandSite) -> Option<&[Ty]> {
        self.calls.get(site).map(Vec::as_slice)
    }
}

/// Every emitted body of a program, in emission order.
#[derive(Clone, Debug, Default)]
pub struct ConcreteProgram {
    bodies: Vec<ConcreteBody>,
}

impl ConcreteProgram {
    /// The bodies in emission order: declared functions in module and item
    /// order, then generic instances in recorded order, then lifted lambdas.
    pub fn bodies(&self) -> &[ConcreteBody] {
        &self.bodies
    }
}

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
                Some(key),
                types::instance_bindings(&type_param_names(decl), &specialization.args),
                &type_param_names(decl),
            )?);
        }
    }
    Ok(ConcreteProgram { bodies })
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

/// The declared function a call's callee names, seen from `current`.
///
/// A qualified name resolves in its module only. A simple name resolves in
/// the caller's module first, then through the caller's import of that name,
/// and only then to a unique declaration elsewhere; an ambiguous name
/// resolves to nothing. Within a module the first declaration of a name wins.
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
        let frame_temps: Vec<Ty> = function.temps.iter().map(|ty| slots.substitute(ty)).collect();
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
        Ok(ConcreteBody {
            origin,
            function: position,
            key,
            bindings,
            substitution,
            params,
            ret,
            locals,
            temps,
            frame_temps,
            frame_bytes,
            operands,
            calls,
        })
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
