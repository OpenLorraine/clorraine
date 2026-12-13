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
use crate::ir::{
    BlockId, Function, Place, PlaceBase, Projection, Statement, Terminator, Value, ValueKind,
    ValuePiece,
};
use crate::load::Loaded;
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{self, Ty, TyKind, TypeTable};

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

/// Where an operand sits in a shared graph.
///
/// A site names the block, the statement or terminator, and a path: the
/// first step selects one of the statement's root operands in the order
/// [`statement_operands`] or [`terminator_operands`] lists them, and each
/// later step selects a nested operand in the order [`value_children`] lists
/// them. The empty path names a call statement itself. Every instance of a
/// declaration shares the numbering, because the graph is shared.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperandSite {
    /// The block the operand belongs to.
    pub block: BlockId,
    /// The statement or terminator within the block.
    pub position: Position,
    /// The operand's path below that statement or terminator.
    pub path: Vec<u32>,
}

/// A statement or the terminator within one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Position {
    /// The statement at this index.
    Statement(usize),
    /// The block's terminator.
    Terminator,
}

/// The root operands of one statement, in their fixed numbering order.
pub fn statement_operands(statement: &Statement) -> Vec<&Value> {
    match statement {
        Statement::Assign { value, .. }
        | Statement::Adopt { value, .. }
        | Statement::MoveOutValue { value }
        | Statement::Discard { value } => vec![value],
        Statement::StorePointer { pointer, value } => vec![pointer, value],
        Statement::Guards { checks } => checks.iter().collect(),
        Statement::Call { args, receiver, .. } => {
            args.iter().chain(receiver.as_deref()).collect()
        }
        Statement::Move { .. }
        | Statement::MoveOut { .. }
        | Statement::Borrow { .. }
        | Statement::Drop { .. }
        | Statement::ReleaseTemp(_)
        | Statement::Defer { .. }
        | Statement::ScopeEnd { .. }
        | Statement::ScopeExit { .. }
        | Statement::Nop => Vec::new(),
    }
}

/// The root operands of one terminator, in their fixed numbering order.
pub fn terminator_operands(terminator: &Terminator) -> Vec<&Value> {
    match terminator {
        Terminator::Branch { condition, .. } => vec![condition],
        Terminator::Switch { value, arms, .. } => {
            std::iter::once(value).chain(arms.iter().map(|(label, _)| label)).collect()
        }
        Terminator::Return { value, .. } => value.iter().collect(),
        Terminator::Goto(_) | Terminator::Unreachable => Vec::new(),
    }
}

/// The nested operands of one value, in their fixed numbering order.
pub fn value_children(value: &Value) -> Vec<&Value> {
    match &value.kind {
        ValueKind::Call { args, receiver, .. } => args.iter().chain(receiver.as_deref()).collect(),
        ValueKind::Member { base, .. } => vec![base],
        ValueKind::Index { base, index } => vec![base, index],
        ValueKind::Unary { operand, .. } => vec![operand],
        ValueKind::Binary { left, right, .. } => vec![left, right],
        ValueKind::Cast { value, .. } => vec![value],
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => vec![condition, then_value, else_value],
        ValueKind::StructLit { fields, .. } => fields.iter().map(|(_, field)| field).collect(),
        ValueKind::ArrayLit { elements, fill } => elements.iter().chain(fill.as_deref()).collect(),
        ValueKind::Template(pieces) => pieces
            .iter()
            .filter_map(|piece| match piece {
                ValuePiece::Placeholder { value, .. } => Some(value),
                _ => None,
            })
            .collect(),
        ValueKind::Intrinsic { args, .. } => args.iter().collect(),
        ValueKind::Closure { captures, .. } => captures.iter().collect(),
        ValueKind::ClosureCall { callable, args } => {
            std::iter::once(&**callable).chain(args.iter()).collect()
        }
        ValueKind::DiscardThen { effects, value } => vec![effects, value],
        ValueKind::Materialize {
            value,
            value_move_outs,
            ..
        } => std::iter::once(&**value).chain(value_move_outs.iter()).collect(),
        ValueKind::Place(_)
        | ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate
        | ValueKind::Temp(_) => Vec::new(),
    }
}

/// Calls `visit` for every operand of a graph with its site, roots before
/// their children, in block, position and path order.
pub fn for_each_operand<'g>(function: &'g Function, mut visit: impl FnMut(&OperandSite, &'g Value)) {
    fn walk<'g>(
        site: &mut OperandSite,
        value: &'g Value,
        visit: &mut impl FnMut(&OperandSite, &'g Value),
    ) {
        visit(site, value);
        for (index, child) in value_children(value).into_iter().enumerate() {
            site.path.push(index as u32);
            walk(site, child, visit);
            site.path.pop();
        }
    }
    for (block_id, block) in function.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            let mut site = OperandSite {
                block: block_id,
                position: Position::Statement(index),
                path: Vec::new(),
            };
            for (root, value) in statement_operands(&instr.statement).into_iter().enumerate() {
                site.path.push(root as u32);
                walk(&mut site, value, &mut visit);
                site.path.pop();
            }
        }
        let mut site = OperandSite {
            block: block_id,
            position: Position::Terminator,
            path: Vec::new(),
        };
        for (root, value) in terminator_operands(&block.terminator).into_iter().enumerate() {
            site.path.push(root as u32);
            walk(&mut site, value, &mut visit);
            site.path.pop();
        }
    }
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
    pub fn frame_types(&self) -> impl Iterator<Item = &Ty> {
        self.params.iter().chain(&self.locals).chain(&self.frame_temps)
    }

    /// The concrete type of an operand whose recorded type stays opaque after
    /// substitution and resolves through its base, its projections or its
    /// fill, or `None` when the substituted recorded type is already the
    /// operand's type.
    pub fn operand_type(&self, site: &OperandSite) -> Option<&Ty> {
        self.operands.get(site)
    }

    /// The substituted type arguments of a call, keyed by the call's site (the
    /// empty path for a call statement), or `None` when the call names none.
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
    };
    context.body(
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
fn instance_key(args: &[Ty]) -> String {
    args.iter().map(types::type_key).collect::<Vec<_>>().join("_")
}

/// The type-parameter names of a declaration, in declaration order.
fn type_param_names(decl: &crate::ast::FuncDecl) -> Vec<String> {
    decl.type_params.iter().map(|param| param.name.clone()).collect()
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
struct Context<'a> {
    types: &'a TypeTable,
    lifted: &'a [crate::ir::LiftedSpecialization],
}

impl Context<'_> {
    /// Prepares one body of the graph at `position`.
    fn body(
        &self,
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
            if let ValueKind::Call { type_args, .. } = &value.kind {
                if !type_args.is_empty() {
                    calls.insert(site.clone(), type_args.iter().map(|ty| slots.substitute(ty)).collect());
                }
            }
        });
        for (block_id, block) in function.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                if let Statement::Call { type_args, .. } = &instr.statement {
                    if !type_args.is_empty() {
                        calls.insert(
                            OperandSite {
                                block: block_id,
                                position: Position::Statement(index),
                                path: Vec::new(),
                            },
                            type_args.iter().map(|ty| slots.substitute(ty)).collect(),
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
            operands,
            calls,
        })
    }
}

/// The type resolution of one body under one set of bindings.
///
/// The rules follow the printer's: a recorded type is substituted first, and
/// only a type that stays opaque is resolved through its base, its
/// projections, or the value that fills it.
struct Slots<'a, 'b> {
    context: &'b Context<'a>,
    function: &'b Function,
    bindings: &'b BTreeMap<String, Ty>,
    key: Option<&'b str>,
    /// Opaque temporaries resolved from their first resolving fill.
    temps: BTreeMap<crate::ir::TempId, Ty>,
}

impl Slots<'_, '_> {
    /// Applies the bindings and tags closure types with the instance.
    fn substitute(&self, ty: &Ty) -> Ty {
        let substituted = types::substitute(ty, self.bindings);
        match self.key {
            Some(key) => self.tag_closures(substituted, key),
            None => substituted,
        }
    }

    /// Marks every closure type the instance specializes with its key, so a
    /// slot that holds a closure names the specialized callable.
    fn tag_closures(&self, mut ty: Ty, key: &str) -> Ty {
        match &mut ty.kind {
            TyKind::Closure(closure) => {
                if closure.instance.is_none() && self.specializes(closure.id, key) {
                    closure.instance = Some(key.to_owned());
                }
            }
            TyKind::Raw(inner) => **inner = self.tag_closures((**inner).clone(), key),
            TyKind::Array { element, .. } => {
                **element = self.tag_closures((**element).clone(), key);
            }
            TyKind::Struct(_, args) => {
                for arg in args {
                    *arg = self.tag_closures(arg.clone(), key);
                }
            }
            TyKind::Func(signature) => {
                for param in &mut signature.params {
                    param.ty = self.tag_closures(param.ty.clone(), key);
                }
                signature.returns = Box::new(self.tag_closures((*signature.returns).clone(), key));
            }
            _ => {}
        }
        ty
    }

    /// True when the lambda site is emitted for the instance named `key`.
    fn specializes(&self, site: usize, key: &str) -> bool {
        self.context
            .lifted
            .iter()
            .any(|specialization| specialization.site == site && instance_key(&specialization.args) == key)
    }

    /// The concrete type of one temporary.
    fn temp_type(&self, id: crate::ir::TempId) -> Ty {
        let recorded = self
            .function
            .temps
            .get(id as usize)
            .cloned()
            .unwrap_or_else(Ty::unknown);
        let substituted = self.substitute(&recorded);
        if !substituted.is_unknown() {
            return substituted;
        }
        self.temps.get(&id).cloned().unwrap_or(substituted)
    }

    /// Resolves the opaque temporaries from the values that fill them, in
    /// block and statement order; the first resolving fill decides.
    fn resolve_temps(&mut self) {
        let function = self.function;
        for block in &function.blocks {
            for instr in &block.statements {
                match &instr.statement {
                    Statement::Assign { target, value } | Statement::Adopt { target, value } => {
                        let filled = self.value_type(value);
                        self.record_fill(target, filled);
                        self.collect_materialized(value);
                    }
                    Statement::Move { target, source } => {
                        let filled = self.place_type(source);
                        self.record_fill(target, filled);
                    }
                    Statement::StorePointer { pointer, value } => {
                        self.collect_materialized(pointer);
                        self.collect_materialized(value);
                    }
                    Statement::Call { args, receiver, .. } => {
                        for arg in args {
                            self.collect_materialized(arg);
                        }
                        if let Some(receiver) = receiver {
                            self.collect_materialized(receiver);
                        }
                    }
                    Statement::Discard { value } => self.collect_materialized(value),
                    Statement::Guards { checks } => {
                        for check in checks {
                            self.collect_materialized(check);
                        }
                    }
                    _ => {}
                }
            }
            match &block.terminator {
                Terminator::Branch { condition, .. } => self.collect_materialized(condition),
                Terminator::Switch { value, arms, .. } => {
                    self.collect_materialized(value);
                    for (label, _) in arms {
                        self.collect_materialized(label);
                    }
                }
                Terminator::Return {
                    value: Some(value), ..
                } => self.collect_materialized(value),
                _ => {}
            }
        }
    }

    /// Records one fill's type for an opaque temporary written whole.
    fn record_fill(&mut self, target: &Place, filled: Ty) {
        let PlaceBase::Temp(id) = &target.base else {
            return;
        };
        if !target.projections.is_empty()
            || !self.substitute(&target.ty).is_unknown()
            || filled.is_unknown()
        {
            return;
        }
        self.temps.entry(*id).or_insert(filled);
    }

    /// Resolves the temporaries a deferred materialization fills.
    fn collect_materialized(&mut self, value: &Value) {
        if let ValueKind::Materialize {
            temp: Some(temp),
            destination: None,
            value: inner,
            ..
        } = &value.kind
        {
            if self.substitute(&inner.ty).is_unknown() {
                let resolved = self.value_type(inner);
                if !resolved.is_unknown() {
                    self.temps.entry(*temp).or_insert(resolved);
                }
            }
        }
        match &value.kind {
            ValueKind::DiscardThen { effects, value } => {
                self.collect_materialized(effects);
                self.collect_materialized(value);
            }
            ValueKind::Member { base, .. } => self.collect_materialized(base),
            ValueKind::Index { base, index } => {
                self.collect_materialized(base);
                self.collect_materialized(index);
            }
            ValueKind::Unary { operand, .. } => self.collect_materialized(operand),
            ValueKind::Binary { left, right, .. } => {
                self.collect_materialized(left);
                self.collect_materialized(right);
            }
            ValueKind::Cast { value: inner, .. } => self.collect_materialized(inner),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_materialized(condition);
                self.collect_materialized(then_value);
                self.collect_materialized(else_value);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.collect_materialized(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_materialized(element);
                }
                if let Some(fill) = fill {
                    self.collect_materialized(fill);
                }
            }
            ValueKind::Template(pieces) => {
                for piece in pieces {
                    if let ValuePiece::Placeholder { value: inner, .. } = piece {
                        self.collect_materialized(inner);
                    }
                }
            }
            ValueKind::Call { args, receiver, .. } => {
                for arg in args {
                    self.collect_materialized(arg);
                }
                if let Some(receiver) = receiver {
                    self.collect_materialized(receiver);
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.collect_materialized(capture);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.collect_materialized(callable);
                for arg in args {
                    self.collect_materialized(arg);
                }
            }
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.collect_materialized(arg);
                }
            }
            ValueKind::Materialize { value: inner, .. } => self.collect_materialized(inner),
            ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => {}
        }
    }

    /// The declared type of a place's root, before substitution.
    fn base_type(&self, base: &PlaceBase) -> Ty {
        match base {
            PlaceBase::Local(name) => self
                .function
                .locals
                .iter()
                .find(|local| &local.name == name)
                .map(|local| local.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Param(name) => self
                .function
                .params
                .iter()
                .find(|param| &param.name == name)
                .map(|param| param.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Global(id) => self
                .context
                .types
                .global(&id.module, &id.name)
                .cloned()
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Temp(id) => self.temp_type(*id),
            PlaceBase::EnvField { ty, .. } | PlaceBase::DerefTemp { ty, .. } => ty.clone(),
        }
    }

    /// The type a named field selects from `base`, through a raw pointer.
    fn field_type(&self, base: &Ty, field: &str) -> Ty {
        match &base.kind {
            TyKind::Struct(..) => self
                .context
                .types
                .instance_field(base, field)
                .map(|declared| self.substitute(&declared))
                .unwrap_or_else(Ty::unknown),
            TyKind::Raw(inner) => self.field_type(inner, field),
            _ => types::view_member_ty(base, field).unwrap_or_else(Ty::unknown),
        }
    }

    /// The type one projection selects from `current`.
    fn project(&self, current: &Ty, projection: &Projection) -> Ty {
        match projection {
            Projection::Field(field) => self.field_type(current, field),
            Projection::Element(_) | Projection::ElementTemp(_) => types::index_element(current),
        }
    }

    /// The concrete type of a place, resolved through its root and
    /// projections when the recorded type is opaque.
    fn place_type(&self, place: &Place) -> Ty {
        let ty = self.substitute(&place.ty);
        if !ty.is_unknown() {
            return ty;
        }
        let mut current = self.substitute(&self.base_type(&place.base));
        for projection in &place.projections {
            if current.is_unknown() {
                return ty;
            }
            current = self.project(&current, projection);
        }
        if current.is_unknown() {
            ty
        } else {
            current
        }
    }

    /// The concrete type of a value, resolved through its projections when
    /// the recorded type is opaque.
    fn value_type(&self, value: &Value) -> Ty {
        let ty = self.substitute(&value.ty);
        if !ty.is_unknown() {
            return ty;
        }
        let known = |resolved: Ty| if resolved.is_unknown() { ty.clone() } else { resolved };
        match &value.kind {
            ValueKind::Member { base, name } => known(self.field_type(&self.value_type(base), name)),
            ValueKind::Unary {
                op: crate::ast::UnaryOp::AddressOf,
                operand,
            } => self.value_type(operand),
            ValueKind::Unary {
                op: crate::ast::UnaryOp::Deref,
                operand,
            } => match self.value_type(operand).kind {
                TyKind::Raw(inner) => (*inner).clone(),
                _ => ty,
            },
            ValueKind::Index { base, .. } => known(types::index_element(&self.value_type(base))),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.conditional_type(then_value, else_value, ty.clone()),
            ValueKind::Place(place) => {
                let mut resolved = self.substitute(&self.base_type(&place.base));
                for projection in &place.projections {
                    resolved = self.project(&resolved, projection);
                }
                known(resolved)
            }
            ValueKind::Temp(id) => self.temp_type(*id),
            ValueKind::Materialize {
                destination: Some(place),
                ..
            } => self.substitute(&place.ty),
            ValueKind::Materialize {
                temp: Some(temp), ..
            } => self.temp_type(*temp),
            _ => ty,
        }
    }

    /// The type a conditional selects: a `null` arm takes the other arm's
    /// nullable type, two equal arms their type, and an arm that is the
    /// nullable spelling of the other the nullable type.
    fn conditional_type(&self, then_value: &Value, else_value: &Value, opaque: Ty) -> Ty {
        let then_null = matches!(then_value.kind, ValueKind::Null);
        if then_null || matches!(else_value.kind, ValueKind::Null) {
            let other = if then_null { else_value } else { then_value };
            let mut other_ty = self.value_type(other);
            if other_ty.is_unknown() {
                return opaque;
            }
            other_ty.nullable = true;
            return other_ty;
        }
        let then_ty = self.value_type(then_value);
        let else_ty = self.value_type(else_value);
        if then_ty.is_unknown() || else_ty.is_unknown() {
            opaque
        } else if then_ty == else_ty {
            then_ty
        } else if then_ty.kind == else_ty.kind {
            let mut merged = then_ty;
            merged.nullable = merged.nullable || else_ty.nullable;
            merged
        } else {
            opaque
        }
    }
}
