//! Concrete ownership operations: what every emitted body does with owners.
//!
//! The lowered graph says where values are stored, moved, dropped and
//! released; whether each of those steps releases storage, empties a source,
//! or does nothing depends on the concrete type at the instance being
//! emitted. This module decides that once, before any C is written: for each
//! concrete body it lists, at every statement, terminator and nested
//! materialization with an ownership decision, the ordered operations that
//! run there, and it records how each released type is released.
//!
//! A site with an ownership decision always has an entry. `NoWork` is an
//! explicit answer, distinct from a missing entry: a copy instance of a
//! generic body keeps an entry wherever the owning instance releases or
//! empties, so a missing decision can never pass for a copy.
//!
//! A decision that cannot be made — a release or emptying whose concrete type
//! is still unresolved — is a [`PlanningError`] in every build mode.

mod analysis;
mod checks;
mod conditionals;
mod discards;
mod exits;
mod initializers;
mod lower;
mod moves;
mod pointer_stores;
mod recipes;
mod stores;

use std::collections::BTreeMap;
use std::fmt;

use clc_ir::build::{self, part_group, PartGroup, PartOwner, PartRange};
pub use clc_ir::plan::*;

use crate::ast::Item;
use crate::ir::concrete::{self, ConcreteBody, ConcreteProgram, OperandSite, Position, Slots};
use crate::ir::{Function, Place, Statement, Terminator, ValueKind};
use crate::load::Loaded;
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{self, Ty, TypeTable};

/// An ownership decision that cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanningError {
    /// The function, with its instance key when it has one.
    pub function: String,
    /// The site, when the decision belongs to one.
    pub site: Option<OperandSite>,
    /// What is unresolved.
    pub message: String,
}

impl fmt::Display for PlanningError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.site {
            Some(site) => write!(formatter, "{} at {:?}: {}", self.function, site, self.message),
            None => write!(formatter, "{}: {}", self.function, self.message),
        }
    }
}

impl std::error::Error for PlanningError {}

/// Plans the ownership operations of every prepared body.
///
/// `forced` releases every droppable struct and fixed array through a
/// generated helper, as `CLORRAINE_FORCE_DROP_HELPERS=1` asks.
///
/// # Errors
///
/// Returns the first decision whose concrete type is unresolved.
///
/// # Example
///
/// ```ignore
/// let program = concrete::prepare(loaded, sema, ownership)?;
/// let plan = actions::plan(loaded, sema, ownership, &program, false)?;
/// assert_eq!(plan.bodies().len(), program.bodies().len());
/// ```
pub fn plan(
    loaded: &Loaded,
    sema: &SemaOutput,
    ownership: &OwnershipOutput,
    program: &ConcreteProgram,
    forced: bool,
) -> Result<ActionPlan, PlanningError> {
    let types = &sema.table;
    let mono = &ownership.monomorphization;
    let context = concrete::Context {
        types,
        lifted: mono.lifted_specializations(),
        loaded: Some(loaded),
    };
    let builder = recipes::Builder {
        types,
        deleters: &ownership.deleter_identities,
    };
    let mut table = builder.table(helper_roots(loaded, ownership, program), forced);
    let mut bodies = Vec::with_capacity(program.bodies().len());
    for body in program.bodies() {
        let graph = &ownership.functions[body.function()];
        let planner = Planner {
            types,
            loaded,
            closures: &sema.closures,
            builder: &builder,
            table: &mut table,
            graph,
            slots: concrete::slots_of(body, &context, graph),
            label: body_label(body, graph),
            sites: BTreeMap::new(),
            discards: BTreeMap::new(),
            checks: BTreeMap::new(),
            results: BTreeMap::new(),
            conditionals: BTreeMap::new(),
            drops: std::collections::BTreeSet::new(),
            address_taken: concrete::address_taken_roots(graph),
            clear_temps: true,
            deferred_error: None,
            field_ranges: Some(Vec::new()),
            site_field_ranges: BTreeMap::new(),
            parts: Vec::new(),
            part_ranges: BTreeMap::new(),
            part_regions: BTreeMap::new(),
        };
        let mut body_plan = planner.plan()?;
        lower::lower_body(graph, body, &mut body_plan, mono.lifted_specializations())?;
        bodies.push(body_plan);
    }
    let planned = initializers::plan(loaded, sema, ownership, &builder, &mut table)?;
    let boxes = sized_recipes(ownership, &builder, &mut table)?;
    let forms = parameter_forms(types, loaded, ownership, program);
    for (body, plan) in program.bodies().iter().zip(&bodies) {
        let graph = &ownership.functions[body.function()];
        for ((param, ty), form) in graph.params.iter().zip(body.param_types()).zip(plan.parameter_forms()) {
            if forms.form(ty, param.mode) != *form {
                return Err(PlanningError {
                    function: body_label(body, graph),
                    site: None,
                    message: format!("parameter '{}' of type {} has no passing form in the program table", param.name, ty.display()),
                });
            }
        }
    }
    let mut initializer_bodies = BTreeMap::new();
    for (module, graph) in &ownership.initializer_functions {
        let body = concrete::prepare_body(types, graph, &BTreeMap::new(), None).map_err(|error| PlanningError {
            function: error.function,
            site: None,
            message: error.message,
        })?;
        let context = concrete::Context {
            types,
            lifted: mono.lifted_specializations(),
            loaded: Some(loaded),
        };
        let planner = Planner {
            types,
            loaded,
            closures: &sema.closures,
            builder: &builder,
            table: &mut table,
            graph,
            slots: concrete::slots_of(&body, &context, graph),
            label: format!("{}::__cl_init", module),
            sites: BTreeMap::new(),
            discards: BTreeMap::new(),
            checks: BTreeMap::new(),
            results: BTreeMap::new(),
            conditionals: BTreeMap::new(),
            drops: std::collections::BTreeSet::new(),
            address_taken: concrete::address_taken_roots(graph),
            clear_temps: true,
            deferred_error: None,
            field_ranges: Some(Vec::new()),
            site_field_ranges: BTreeMap::new(),
            parts: Vec::new(),
            part_ranges: BTreeMap::new(),
            part_regions: BTreeMap::new(),
        };
        let mut body_plan = planner.plan()?;
        lower::lower_body(graph, &body, &mut body_plan, mono.lifted_specializations())?;
        initializer_bodies.insert(module.clone(), body_plan);
    }
    let hooks: Vec<HookPlan> = ownership
        .hook_wrappers
        .iter()
        .map(|wrapper| HookPlan {
            id: wrapper.callbacks[0].hook_id,
            callee: wrapper.callee.clone(),
            params: wrapper.params.clone(),
            modes: wrapper.modes.clone(),
            returns: wrapper.returns.clone(),
            callbacks: wrapper
                .callbacks
                .iter()
                .map(|callback| CallbackPlan {
                    arg: callback.arg,
                    closure: callback.closure.clone(),
                    hook_id: callback.hook_id,
                })
                .collect(),
        })
        .collect();
    let closures: BTreeMap<usize, ClosurePlan> = sema
        .closures
        .iter()
        .map(|(site, closure)| {
            (
                *site,
                ClosurePlan {
                    id: closure.id,
                    params: closure.params.clone(),
                    returns: closure.returns.clone(),
                    captures: closure
                        .captures
                        .iter()
                        .map(|capture| CapturePlan {
                            name: capture.name.clone(),
                            ty: capture.ty.clone(),
                            mode: match capture.mode {
                                crate::types::CaptureMode::Copy => CaptureKind::Copy,
                                crate::types::CaptureMode::ReadOnlyBorrow => CaptureKind::ReadOnlyBorrow,
                                crate::types::CaptureMode::WriteBorrow => CaptureKind::WriteBorrow,
                            },
                        })
                        .collect(),
                    span: sema.lambda_spans.get(site).copied(),
                },
            )
        })
        .collect();
    Ok(build::action_plan(build::ActionPlanParts {
        bodies,
        initializer_bodies,
        initializers: planned.initializers,
        module_releases: planned.modules,
        recipes: table.recipes,
        helpers: table.helpers,
        boxes,
        forms,
        hooks,
        closures,
    }))
}

/// Builds, after every body and initializer, the recipes the generated
/// helpers spell: every type released through a helper and the box of every
/// boxed element, whose helper bodies the unit writes whether or not a
/// planned operation names them, then every other type the helper plan
/// sized. Returns the box recipes, one per boxed element.
///
/// # Errors
///
/// A helper or boxed element that holds a handle whose deleter cannot be
/// named is a planning error.
fn sized_recipes(
    ownership: &OwnershipOutput,
    builder: &recipes::Builder<'_>,
    table: &mut recipes::RecipeTable,
) -> Result<Vec<RecipeId>, PlanningError> {
    let helpers: Vec<Ty> = table.sized.iter().filter(|(_, helper)| *helper).map(|(ty, _)| ty.clone()).collect();
    let elements = ownership.monomorphization.boxes().iter().filter(|ty| !types::contains_param(ty) && !ty.is_unknown());
    let mut boxes = Vec::new();
    for (ty, boxed) in helpers.iter().map(|ty| (ty, false)).chain(elements.map(|ty| (ty, true))) {
        let recipe = if boxed { builder.recipe(table, &Ty::boxed(ty.clone())) } else { builder.recipe(table, ty) };
        if let Some(handle) = table.missing_deleter.take() {
            return Err(PlanningError {
                function: format!("the release helper of {}", ty.display()),
                site: None,
                message: format!("the handle {handle} has no deleter to release it with"),
            });
        }
        if let (true, Some(recipe)) = (boxed, recipe) {
            if !boxes.contains(&recipe) {
                boxes.push(recipe);
            }
        }
    }
    let rest: Vec<Ty> = table.sized.iter().filter(|(_, helper)| !*helper).map(|(ty, _)| ty.clone()).collect();
    for ty in &rest {
        builder.recipe(table, ty);
        // A type no operation releases and no helper spells is never
        // written: a deleter it cannot name decides nothing.
        table.missing_deleter = None;
    }
    Ok(boxes)
}

/// The passing-form table of a program: every struct type it declares or
/// instantiates, and every struct type a prepared body's slots mention
/// (through arrays, pointers, boxes, struct arguments and function or
/// closure signatures), that a `borrow` lends in place.
fn parameter_forms(types: &TypeTable, loaded: &Loaded, ownership: &OwnershipOutput, program: &ConcreteProgram) -> ParameterForms {
    let mut structs: BTreeMap<String, Ty> = BTreeMap::new();
    for module in loaded.modules.values() {
        for item in &module.items {
            if let Item::Struct(decl) = item {
                if decl.type_params.is_empty() {
                    collect_structs(&Ty::struct_(decl.name.clone()), &mut structs);
                }
            }
        }
    }
    for instance in ownership.monomorphization.struct_instances() {
        collect_structs(&Ty::struct_with(instance.name.clone(), instance.args.clone()), &mut structs);
    }
    for body in program.bodies() {
        for ty in body.param_types().iter().chain(body.local_types()).chain(body.temp_types()).chain(std::iter::once(body.return_type())) {
            collect_structs(ty, &mut structs);
        }
    }
    build::parameter_forms(structs.into_iter().filter(|(_, ty)| !types.duplicable(ty)).map(|(key, _)| key).collect())
}

/// Every struct type `ty` mentions, by type key.
fn collect_structs(ty: &Ty, found: &mut BTreeMap<String, Ty>) {
    match &ty.kind {
        crate::types::TyKind::Struct(_, args) => {
            let mut plain = ty.clone();
            plain.nullable = false;
            if found.insert(types::type_key(&plain), plain).is_none() {
                for arg in args {
                    collect_structs(arg, found);
                }
            }
        }
        crate::types::TyKind::Raw(inner) | crate::types::TyKind::Box(inner) => collect_structs(inner, found),
        crate::types::TyKind::Array { element, .. } => collect_structs(element, found),
        crate::types::TyKind::Func(signature) => {
            for param in &signature.params {
                collect_structs(&param.ty, found);
            }
            collect_structs(&signature.returns, found);
        }
        crate::types::TyKind::Closure(closure) => {
            for param in &closure.params {
                collect_structs(param, found);
            }
            collect_structs(&closure.returns, found);
        }
        _ => {}
    }
}

/// How a formal of concrete type `ty` and mode `mode` is passed.
///
/// A `borrow` of a nullable slot is an out-slot the callee writes through,
/// and a `borrow` of a struct that cannot be copied is lent in place; both
/// pass the caller's address. Every other formal is passed by value, and a
/// fixed array decays to its address in C either way.
pub fn parameter_form(types: &TypeTable, ty: &Ty, mode: crate::ops::Mode) -> ParameterForm {
    build::form_of(ty, mode, |ty| !types.duplicable(ty))
}

/// The roots the helper plan sizes: every non-generic struct, every struct
/// instance, every boxed element, and the fixed-array slots of every lowered
/// graph (unsubstituted) and every concrete body (substituted).
fn helper_roots(loaded: &Loaded, ownership: &OwnershipOutput, program: &ConcreteProgram) -> Vec<Ty> {
    let mut structs: BTreeMap<String, bool> = BTreeMap::new();
    for module in loaded.modules.values() {
        for item in &module.items {
            if let Item::Struct(decl) = item {
                structs.entry(decl.name.clone()).or_insert(decl.type_params.is_empty());
            }
        }
    }
    let names: Vec<String> = structs
        .into_iter()
        .filter(|(_, plain)| *plain)
        .map(|(name, _)| name)
        .collect();
    let mono = &ownership.monomorphization;
    let instances: Vec<Ty> = mono
        .struct_instances()
        .iter()
        .map(|instance| Ty::struct_with(instance.name.clone(), instance.args.clone()))
        .collect();
    let mut bodies: Vec<(&Function, BTreeMap<String, Ty>)> = ownership
        .functions
        .iter()
        .map(|function| (function, BTreeMap::new()))
        .collect();
    for body in program.bodies() {
        if body.key().is_some() {
            bodies.push((&ownership.functions[body.function()], body.substitution().clone()));
        }
    }
    recipes::roots(&names, &instances, mono.boxes(), &bodies)
}


/// The blocks no path reaches: neither from the entry nor, inside a `defer`
/// body, from the body's own entry.
fn unreached_blocks(graph: &Function) -> std::collections::BTreeSet<crate::ir::BlockId> {
    let mut roots = vec![(graph.entry, None)];
    for block in &graph.blocks {
        for instr in &block.statements {
            if let Statement::Defer { block, end, .. } = &instr.statement {
                roots.push((*block, Some((*block, *end))));
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for (root, range) in roots {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if range.is_some_and(|(start, end)| id < start || id >= end) || !seen.insert(id) {
                continue;
            }
            let Some(block) = graph.blocks.get(id) else {
                continue;
            };
            match &block.terminator {
                Terminator::Goto(target) => stack.push(*target),
                Terminator::Branch { on_true, on_false, .. } => stack.extend([*on_true, *on_false]),
                Terminator::Switch { arms, default, .. } => {
                    stack.extend(arms.iter().map(|(_, target)| *target));
                    stack.push(*default);
                }
                Terminator::Return { .. } | Terminator::Unreachable => {}
            }
        }
    }
    (0..graph.blocks.len()).filter(|id| !seen.contains(id)).collect()
}

/// The name a planning error gives a body.
fn body_label(body: &ConcreteBody, graph: &Function) -> String {
    match body.key() {
        Some(key) => format!("{}::{}<{key}>", graph.module, graph.name),
        None => format!("{}::{}", graph.module, graph.name),
    }
}

/// Plans one concrete body.
struct Planner<'p, 'a, 'b> {
    types: &'a TypeTable,
    /// The loaded program, for resolving a called name to its declaration.
    loaded: &'p Loaded,
    /// The lambda sites, with how each captures its bindings.
    closures: &'p BTreeMap<usize, crate::types::ClosureSite>,
    builder: &'p recipes::Builder<'a>,
    table: &'p mut recipes::RecipeTable,
    graph: &'b Function,
    slots: Slots<'a, 'b>,
    label: String,
    sites: BTreeMap<OperandSite, Vec<Operation>>,
    discards: BTreeMap<OperandSite, DiscardForm>,
    checks: BTreeMap<OperandSite, PlannedCheck>,
    results: BTreeMap<OperandSite, ResultContinuation>,
    conditionals: BTreeMap<OperandSite, ConditionalPlan>,
    drops: std::collections::BTreeSet<OperandSite>,
    /// The roots whose address the body takes.
    address_taken: Vec<crate::ir::PlaceBase>,
    /// True while every temporary source of a move is emptied, whether or
    /// not the body releases it later: everywhere but a value return without
    /// a result variable, which hands a temporary nothing releases straight
    /// to the caller.
    clear_temps: bool,
    /// The first decision that could not be made where no error can be
    /// returned (a conditional arm's literal fields); reported when the body
    /// is planned.
    deferred_error: Option<PlanningError>,
    /// The operations of each field of a literal stored field by field,
    /// recorded against the operations being planned: a site's, or a built
    /// literal arm's; `None` inside an arm that is not built.
    field_ranges: Option<Vec<FieldRange>>,
    /// The recorded field operations of each planned site.
    site_field_ranges: BTreeMap<OperandSite, Vec<FieldRange>>,
    /// The nested parts recorded against the operations being planned (a
    /// site's, or a conditional arm's): each part's operand site and the
    /// range of operations that store or empty it, inner parts first.
    parts: Vec<(OperandSite, usize, usize)>,
    /// Where the operations of every recorded part lie.
    part_ranges: BTreeMap<OperandSite, PartRange>,
    /// The extent of every sibling group of recorded parts.
    part_regions: BTreeMap<PartGroup, (usize, usize)>,
}

impl Planner<'_, '_, '_> {
    /// Plans every site of the body.
    fn plan(mut self) -> Result<BodyPlan, PlanningError> {
        let graph = self.graph;
        let defers = exits::DeferRanges::of(graph);
        for (block_id, block) in graph.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                let site = OperandSite {
                    block: block_id,
                    position: Position::Statement(index),
                    path: Vec::new(),
                };
                let ops = match &instr.statement {
                    Statement::Drop { place, .. } => {
                        self.drops.insert(site.clone());
                        Some(self.plan_drop(&site, place)?)
                    }
                    Statement::ReleaseTemp(release) => Some(self.plan_release(&site, release)?),
                    Statement::Assign { target, value } => self.plan_assign(&site, target, value)?,
                    Statement::Adopt { target, value } => Some(self.plan_adopt(&site, target, value)?),
                    Statement::Move { target, source } => Some(self.plan_move(&site, target, source)?),
                    Statement::MoveOut { place } => Some(self.plan_move_out(&site, place)?),
                    Statement::MoveOutValue { value } => Some(self.plan_move_out_value(&site, value)?),
                    Statement::StorePointer { pointer, value } => Some(self.plan_store_pointer(&site, pointer, value)?),
                    Statement::Call { result, .. } => self.plan_call(&site, result.as_ref())?,
                    Statement::Discard { value } => Some(self.plan_discard(&site, value)?),
                    Statement::Check { code, operands } => {
                        self.checks.insert(site.clone(), checks::plan(*code, operands, &self.slots, self.types));
                        None
                    }
                    Statement::Borrow { .. }
                    | Statement::Defer { .. }
                    | Statement::ScopeEnd { .. }
                    | Statement::ScopeExit { .. }
                    | Statement::Nop => None,
                };
                if let Some(ops) = ops {
                    self.entry(site, ops);
                }
            }
            if let Terminator::Return { value, releases } = &block.terminator {
                let site = OperandSite {
                    block: block_id,
                    position: Position::Terminator,
                    path: Vec::new(),
                };
                let ops = self.plan_return(&site, value.as_ref(), releases)?;
                if value.is_some() {
                    if let Some(continuation) = self.plan_result_continuation(&site, block_id, &defers)? {
                        self.results.insert(site.clone(), continuation);
                    }
                }
                self.entry(site, ops);
            }
        }
        let parameters = graph
            .params
            .iter()
            .map(|param| parameter_form(self.types, &self.slots.substitute(&param.ty), param.mode))
            .collect();
        let hidden_result = self.slots.substitute(&graph.ret).is_fixed_array();
        if let Some(error) = self.deferred_error.take() {
            return Err(error);
        }
        let cleanups = self.plan_cleanups();
        let (moves, aux) = moves::fill(graph, &self.sites, &self.conditionals);
        Ok(build::body_plan(build::BodyPlanParts {
            sites: self.sites,
            moves,
            discards: self.discards,
            stable_storage: aux.stable_storage,
            names_storage: aux.names_storage,
            stable_alias_sources: aux.stable_alias_sources,
            reads_target: aux.reads_target,
            self_reads_target: aux.self_reads_target,
            reads_base: aux.reads_base,
            checks: self.checks,
            results: self.results,
            conditionals: self.conditionals,
            drops: self.drops,
            unreached: unreached_blocks(graph),
            cleanups,
            parameters,
            hidden_result,
            field_ranges: self.site_field_ranges,
            parts: self.part_ranges,
            part_regions: self.part_regions,
        }))
    }

    /// Records one site's operations; an empty list is an explicit `NoWork`.
    fn entry(&mut self, site: OperandSite, mut ops: Vec<Operation>) {
        if ops.is_empty() {
            ops.push(Operation::NoWork);
        }
        let ranges = self.field_ranges.replace(Vec::new()).unwrap_or_default();
        if !ranges.is_empty() {
            self.site_field_ranges.insert(site.clone(), ranges);
        }
        let parts = std::mem::take(&mut self.parts);
        self.keep_parts(parts, &PartOwner::Site(site.clone()));
        self.sites.insert(site, ops);
    }

    /// Records that the operations from `start` to `end` of the list being
    /// planned store or empty the nested value at `site`.
    fn record_part(&mut self, site: &OperandSite, start: usize, end: usize) {
        self.parts.push((site.clone(), start, end));
    }

    /// Keeps the recorded parts against the list that holds them; a part
    /// recorded later (an enclosing one) replaces an earlier one at the same
    /// site. Each sibling group also keeps the extent its parts covered as
    /// they were planned, which the indexed parts must tile.
    fn keep_parts(&mut self, parts: Vec<(OperandSite, usize, usize)>, owner: &PartOwner) {
        for (site, start, end) in parts {
            let region = self.part_regions.entry(part_group(owner, &site)).or_insert((start, end));
            *region = (region.0.min(start), region.1.max(end));
            self.part_ranges.insert(site, PartRange { owner: owner.clone(), start, end });
        }
    }

    /// Starts the operations of a conditional arm: the parts recorded so far
    /// belong to the enclosing list.
    fn begin_arm_parts(&mut self) -> Vec<(OperandSite, usize, usize)> {
        std::mem::take(&mut self.parts)
    }

    /// Ends the operations of the conditional arm at `arm`: its parts are kept
    /// against the arm, and the enclosing list's parts are restored.
    fn end_arm_parts(&mut self, arm: &OperandSite, outer: Vec<(OperandSite, usize, usize)>) {
        let parts = std::mem::replace(&mut self.parts, outer);
        self.keep_parts(parts, &PartOwner::Arm(arm.clone()));
    }

    /// The concrete type of a place.
    fn place_type(&self, place: &Place) -> Ty {
        self.slots.place_type(place)
    }

    /// The concrete type of a value.
    fn value_type(&self, value: &crate::ir::Value) -> Ty {
        self.slots.value_type(value)
    }

    /// True when a value of the concrete type must be released.
    fn owns(&self, ty: &Ty) -> bool {
        recipes::needs_release(self.types, ty)
    }

    /// The recipe that releases a value of `ty`, or `None` when it owns
    /// nothing.
    ///
    /// # Errors
    ///
    /// An unresolved type has no answer: it is a planning error at `site`.
    fn release(&mut self, site: &OperandSite, ty: &Ty) -> Result<Option<RecipeId>, PlanningError> {
        // The `null` literal's own shape owns nothing: it is a legitimate
        // value, not an unresolved obligation.
        if types::is_null_shaped(ty) {
            return Ok(None);
        }
        if ty.is_unknown() || types::contains_param(ty) {
            return Err(self.unresolved(site, ty));
        }
        if !self.owns(ty) {
            return Ok(None);
        }
        let recipe = self.builder.recipe(self.table, ty);
        if let Some(handle) = self.table.missing_deleter.take() {
            return Err(PlanningError {
                function: self.label.clone(),
                site: Some(site.clone()),
                message: format!("the handle {handle} has no deleter to release it with"),
            });
        }
        Ok(recipe)
    }

    /// The recipe for a store, move, emptying or discard decision on a slot
    /// whose recorded type is `recorded`.
    ///
    /// Unlike an explicit release, such a decision accepts a type the
    /// declaration itself left unknown (a value sema could not type, such as
    /// a member of an imported enum): the lowering registered no release for
    /// it, so nothing is owned. A slot reached through a value of a type
    /// parameter (`param_origin`) is still an obligation of the instance, and
    /// an unknown type that substitution produced is still unresolved.
    ///
    /// # Errors
    ///
    /// A type that still names a type parameter, or an unknown type the
    /// declaration had typed or reached through a type parameter, is a
    /// planning error at `site`.
    fn decide(
        &mut self,
        site: &OperandSite,
        recorded: &Ty,
        ty: &Ty,
        param_origin: bool,
    ) -> Result<Option<RecipeId>, PlanningError> {
        if ty.is_unknown()
            && !types::contains_param(ty)
            && recorded.is_unknown()
            && !types::contains_param(recorded)
            && !param_origin
        {
            return Ok(None);
        }
        self.release(site, ty)
    }

    /// True when a store into `target` may read the destination's old value
    /// through a raw pointer: `value` reads a projection through a binding of
    /// raw pointer type (`p.xs` with `p: raw Wrap`), and the destination is
    /// reachable through one — its root's address is taken in the body, it is
    /// itself reached through a raw binding, or it is a global, whose address
    /// any function may hold.
    fn raw_read_may_reach(&self, target: &Place, value: &crate::ir::Value) -> bool {
        self.raw_reachable(&target.base) && self.value_reads_through_raw(value)
    }

    /// True when `target` lies behind a raw pointer (`p.s` with `p: raw P`), so
    /// that any variable whose address was taken may be the same storage.
    fn reached_through_raw(&self, target: &Place) -> bool {
        (0..target.projections.len()).any(|steps| {
            let before = Place { base: target.base.clone(), projections: target.projections[..steps].to_vec(), ty: Ty::unknown() };
            matches!(self.place_type(&before).kind, types::TyKind::Raw(_))
        })
    }

    /// True when storage rooted at `base` may be reached through a raw
    /// pointer: a global, a root whose address the body takes, or a root that
    /// is itself a raw pointer.
    pub(super) fn raw_reachable(&self, base: &crate::ir::PlaceBase) -> bool {
        let root = Place {
            base: base.clone(),
            projections: Vec::new(),
            ty: Ty::unknown(),
        };
        matches!(base, crate::ir::PlaceBase::Global(_))
            || self.address_taken.contains(base)
            || self
                .place_root_type(&root)
                .is_some_and(|ty| matches!(self.slots.substitute(ty).kind, types::TyKind::Raw(_)))
    }

    /// True when a store through `pointer` may read the pointee's old value
    /// through a raw pointer: the pointer names storage outside this frame,
    /// or frame storage a raw pointer can reach.
    fn pointee_raw_read(&self, pointer: &crate::ir::Value, value: &crate::ir::Value) -> bool {
        let reachable = !analysis::pointer_targets_local_storage(pointer)
            || analysis::root_base(pointer).is_none_or(|base| self.raw_reachable(&base));
        reachable && self.value_reads_through_raw(value)
    }

    /// True when `value` reads a projection through a binding of raw pointer
    /// type.
    fn value_reads_through_raw(&self, value: &crate::ir::Value) -> bool {
        analysis::value_reads_with(
            value,
            &|place| {
                !place.projections.is_empty()
                    && self.place_root_type(place).is_some_and(|ty| matches!(self.slots.substitute(ty).kind, types::TyKind::Raw(_)))
            },
            &|_| false,
        )
    }

    /// The type the declaration gave the binding or temporary a place roots
    /// at.
    fn place_root_type<'p>(&'p self, place: &'p Place) -> Option<&'p Ty> {
        match &place.base {
            crate::ir::PlaceBase::Local(name) => self.graph.locals.iter().find(|local| &local.name == name).map(|local| &local.ty),
            crate::ir::PlaceBase::Param(name) => self.graph.params.iter().find(|param| &param.name == name).map(|param| &param.ty),
            crate::ir::PlaceBase::Temp(temp) => self.graph.temps.get(*temp as usize),
            crate::ir::PlaceBase::EnvField { ty, .. } | crate::ir::PlaceBase::DerefTemp { ty, .. } => Some(ty),
            crate::ir::PlaceBase::Global(_) => None,
        }
    }

    /// True when a place is reached through storage the declaration typed
    /// with a type parameter: its root binding or temporary, or a projection
    /// over it.
    fn place_param_origin(&self, place: &Place) -> bool {
        self.place_root_type(place).is_some_and(types::contains_param)
    }

    /// True when a value is read through storage, or a value, the
    /// declaration typed with a type parameter.
    fn value_param_origin(&self, value: &crate::ir::Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => self.place_param_origin(place),
            ValueKind::Temp(temp) => self.graph.temps.get(*temp as usize).is_some_and(types::contains_param),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                types::contains_param(&base.ty) || self.value_param_origin(base)
            }
            ValueKind::Unary { operand, .. } => types::contains_param(&operand.ty) || self.value_param_origin(operand),
            ValueKind::Cast { value: inner, .. } => self.value_param_origin(inner),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.value_param_origin(then_value) || self.value_param_origin(else_value),
            ValueKind::Call { .. } => {
                types::contains_param(&value.ty)
            }
            ValueKind::Len { value: inner, .. } => self.value_param_origin(inner),
            ValueKind::RawView { element, pointer, length, .. } => {
                types::contains_param(element)
                    || self.value_param_origin(pointer)
                    || self.value_param_origin(length)
            }
            ValueKind::SliceView { source, lo, hi, element, .. } => {
                types::contains_param(element)
                    || self.value_param_origin(source)
                    || self.value_param_origin(lo)
                    || self.value_param_origin(hi)
            }
            _ => false,
        }
    }

    /// The error for a decision whose concrete type is unresolved.
    fn unresolved(&self, site: &OperandSite, ty: &Ty) -> PlanningError {
        PlanningError {
            function: self.label.clone(),
            site: Some(site.clone()),
            message: format!("the ownership decision has the unresolved type {}", ty.display()),
        }
    }

    /// The site of the `index`th root operand of the statement at `site`.
    fn operand(site: &OperandSite, path: &[u32]) -> OperandSite {
        OperandSite {
            block: site.block,
            position: site.position,
            path: path.to_vec(),
        }
    }
}
