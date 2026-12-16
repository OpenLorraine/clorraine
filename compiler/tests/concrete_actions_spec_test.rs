//! Specification tests for concrete action planning.
//!
//! After the concrete bodies are prepared and before any C is written, the
//! front end plans the ownership operations of every body: at each statement,
//! terminator and nested materialization it lists, in order, what runs
//! (evaluate or save, release the old value by recipe, store or transfer,
//! empty the source, release a temporary, or no work). The plan is per
//! concrete instance, so a generic body shared by an owning and a copyable
//! instantiation releases and empties only in the owning one. A recipe says
//! how a value is released (its deleter, its owned fields, its extents, its
//! elements), never whether a release is inserted.
//!
//! The instance group plans one generic body used at `String`, `i32` and
//! `str` and then at `String` again: the owning instance releases its taken
//! parameter once with the built-in string deleter and empties only owning
//! sources, and the copy and view instances neither release nor empty an
//! integer or a view.
//!
//! The replacement group plans stores over a live owner: a stable right side
//! releases the old value first, a right side that reads the target saves the
//! old value through the store, a right side that may reach the old value
//! through a pointer is staged before the release, a transfer between two
//! places that may be the same is guarded by an address comparison, a guarded
//! discard releases only the arm it evaluated, and copy replacements plan no
//! release. Pointer, element, parameter, field and lifted-lambda stores are
//! covered.
//!
//! The recipe group checks owned struct fields in declaration order, nested
//! fixed arrays with their extents, growable arrays with and without element
//! recipes, boxes, and native and foreign deleters with similar spellings.
//!
//! The helper group reads the drop helpers out of the emitted C and checks
//! them against an inventory derived from the program text: with forced
//! helpers every droppable struct and fixed array the program releases has
//! one (generic instances, handle holders, box elements and growable
//! elements included); in the ordinary mode an inline drop follows at most
//! 32 nested fields before it calls a helper, so only deeper nesting gets
//! one; every box has its box helper in both modes; and every struct or
//! array helper is called.
//!
//! The unresolved group plans a hand-built body whose release has no concrete
//! type: planning fails naming the function and the site, and the same body
//! with a resolved type plans. The group holds in debug and release builds.
//!
//! Every planned program in this file is also checked for the plan-wide
//! invariants: one body plan per prepared body, sites in site order each with
//! an entry, save slots numbered from zero within a site, no release or
//! emptying of non-owning storage, and recipes that match the released type.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::diag::Severity;
use clc::ir::actions::{self, ActionPlan, Deleter, HelperFamily, Operation, RecipeId, RecipeKind, Target};
use clc::ir::concrete::{self, for_each_operand, ConcreteBody, OperandSite, Origin, Position};
use clc::ir::{Builder, Function, Place, PlaceBase, Projection, Release, ReleaseTarget, Statement, Terminator, ValueKind};
use clc::own::OwnershipOutput;
use clc::profile::Profile;
use clc::span::Span;
use clc::types::{substitute, Ty, TyKind, TypeTable};

// ---------------------------------------------------------------------------
// The planned program, copied out of the compiler thread.
// ---------------------------------------------------------------------------

/// Where a planned body comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// A non-generic declared function.
    Declared { name: String },
    /// One recorded instance of a generic function.
    Instance { name: String },
    /// A lifted lambda, specialized for an enclosing instance or shared.
    Lifted { site: usize, enclosing: Option<String> },
}

/// A helper family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Family {
    Struct,
    Array,
}

/// A deleter target.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Del {
    /// The built-in string deleter.
    Builtin,
    /// A Clorraine function.
    Native { module: String, name: String },
    /// A foreign function.
    Ffi { name: String },
}

/// How a value is released, resolved from recipe identifiers to a tree.
#[derive(Clone, Debug)]
struct Rec {
    kind: RecKind,
    /// The generated helper's family and key, when one releases the type.
    helper: Option<(Family, String)>,
    /// Whether an inline expression form exists.
    expression: bool,
}

/// The shape of one recipe.
#[derive(Clone, Debug)]
enum RecKind {
    Handle(Del),
    Box(Option<Box<Rec>>),
    Struct { ty: Ty, fields: Vec<(String, Rec)> },
    Fixed { ty: Ty, extents: Vec<usize>, element: Option<Box<Rec>> },
    Growable { ty: Ty, element: Option<Box<Rec>> },
    /// The tree was cut at the depth bound (a recursive type).
    Cut,
}

/// The storage an operation addresses.
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Place(Place),
    Temp(u32),
    Saved(u64),
    Pointee,
}

/// One operation target with its concrete type and ownership, where known.
#[derive(Clone, Debug)]
struct Tgt {
    shape: Shape,
    ty: Option<Ty>,
    owning: Option<bool>,
}

/// One planned operation.
#[derive(Clone, Debug)]
enum Op {
    Release { target: Tgt, recipe: Rec },
    Clear { target: Tgt },
    SaveOld { slot: u64, target: Tgt },
    ReleaseSaved { slot: u64, recipe: Rec },
    Stage { slot: u64 },
    Store { target: Tgt, transfer: bool },
    Compare { target: Tgt, source: Tgt },
    NoWork,
}

impl Op {
    /// True for an operation that releases, empties, saves or stages
    /// ownership: everything except a store and no work.
    fn is_ownership_work(&self) -> bool {
        !matches!(self, Op::Store { .. } | Op::NoWork)
    }

    /// True for an operation that releases storage.
    fn releases(&self) -> bool {
        matches!(self, Op::Release { .. } | Op::ReleaseSaved { .. })
    }
}

/// One planned body.
#[derive(Clone, Debug)]
struct PlannedBody {
    kind: Kind,
    key: Option<String>,
    /// The shared graph the body was prepared from.
    graph: Function,
    /// The sites the body plan lists, in the order it lists them.
    listed: Vec<OperandSite>,
    /// The operations at every statement, terminator and nested
    /// materialization of the graph, and at every listed site.
    ops: BTreeMap<OperandSite, Option<Vec<Op>>>,
}

impl PlannedBody {
    /// The operations at `site`; fails the case when the site has no entry.
    fn at(&self, tag: &str, site: &OperandSite) -> &[Op] {
        match self.ops.get(site) {
            Some(Some(ops)) => ops,
            _ => panic!("{tag}: {:?} has no planned entry at {site:?}", self.kind),
        }
    }

    /// The operations at `site`, or `None` when the site has no entry.
    fn entry(&self, site: &OperandSite) -> Option<&[Op]> {
        self.ops.get(site).and_then(|ops| ops.as_deref())
    }

    /// The root sites of every statement matching `pred`, in graph order.
    fn statements(&self, pred: impl Fn(&Statement) -> bool) -> Vec<OperandSite> {
        let mut found = Vec::new();
        for (block, data) in self.graph.blocks.iter().enumerate() {
            for (index, instr) in data.statements.iter().enumerate() {
                if pred(&instr.statement) {
                    found.push(root(block, Position::Statement(index)));
                }
            }
        }
        found
    }

    /// The one root site of a statement matching `pred`.
    fn statement(&self, tag: &str, what: &str, pred: impl Fn(&Statement) -> bool) -> OperandSite {
        let found = self.statements(pred);
        assert_eq!(found.len(), 1, "{tag}: expected one {what} in {:?}, found {found:?}", self.kind);
        found[0].clone()
    }

    /// The site of the `nth` statement (from zero) that writes the plain
    /// local or parameter `name`.
    fn nth_write(&self, tag: &str, name: &str, nth: usize) -> OperandSite {
        let found = self.statements(|statement| writes(statement).is_some_and(|place| is_named(place, name)));
        found
            .get(nth)
            .cloned()
            .unwrap_or_else(|| panic!("{tag}: {:?} has no write {nth} of {name}; writes: {found:?}", self.kind))
    }

    /// The site of the scope drop of the plain local or parameter `name`.
    fn drop_of(&self, tag: &str, name: &str) -> OperandSite {
        self.statement(tag, &format!("drop of {name}"), |statement| {
            matches!(statement, Statement::Drop { place, .. } if is_named(place, name))
        })
    }

    /// The nested sites of every materialization into a temporary, with the
    /// temporary.
    fn materializations(&self) -> Vec<(OperandSite, u32)> {
        let mut found = Vec::new();
        for_each_operand(&self.graph, |site, value| {
            if let ValueKind::Materialize { temp: Some(temp), .. } = &value.kind {
                found.push((site.clone(), *temp));
            }
        });
        found
    }

    /// Every operation of the body with its site.
    fn all_ops(&self) -> impl Iterator<Item = (&OperandSite, &Op)> {
        self.ops
            .iter()
            .filter_map(|(site, ops)| ops.as_ref().map(|ops| (site, ops)))
            .flat_map(|(site, ops)| ops.iter().map(move |op| (site, op)))
    }
}

/// A program analyzed, prepared and planned on the compiler thread.
#[derive(Clone, Debug)]
struct Planned {
    bodies: Vec<PlannedBody>,
}

impl Planned {
    /// The one declared body named `name`.
    fn declared(&self, tag: &str, name: &str) -> &PlannedBody {
        let found: Vec<&PlannedBody> =
            self.bodies.iter().filter(|body| body.kind == Kind::Declared { name: name.to_owned() }).collect();
        assert_eq!(found.len(), 1, "{tag}: expected one declared body {name}");
        found[0]
    }

    /// The one instance body of `name` keyed `key`.
    fn instance(&self, tag: &str, name: &str, key: &str) -> &PlannedBody {
        let found: Vec<&PlannedBody> = self
            .bodies
            .iter()
            .filter(|body| body.kind == Kind::Instance { name: name.to_owned() } && body.key.as_deref() == Some(key))
            .collect();
        assert_eq!(found.len(), 1, "{tag}: expected one instance {name}<{key}>");
        found[0]
    }
}

/// The site of a statement or terminator itself.
fn root(block: usize, position: Position) -> OperandSite {
    OperandSite { block, position, path: Vec::new() }
}

/// The place a statement stores into, when it stores into one.
fn writes(statement: &Statement) -> Option<&Place> {
    match statement {
        Statement::Assign { target, .. } | Statement::Adopt { target, .. } | Statement::Move { target, .. } => {
            Some(target)
        }
        Statement::Call { result: Some(result), .. } => Some(result),
        _ => None,
    }
}

/// True when `place` is the plain local or parameter `name`.
fn is_named(place: &Place, name: &str) -> bool {
    place.projections.is_empty()
        && matches!(&place.base, PlaceBase::Local(local) | PlaceBase::Param(local) if local == name)
}

/// True when `shape` is the plain local or parameter `name`.
fn shape_is_named(shape: &Shape, name: &str) -> bool {
    matches!(shape, Shape::Place(place) if is_named(place, name))
}

// ---------------------------------------------------------------------------
// Adapting the planner's interface. Every use of the planner's own types is
// in this section.
// ---------------------------------------------------------------------------

/// A recipe reference that may be absent (an element that needs no release).
trait ElementRef {
    fn element(&self) -> Option<RecipeId>;
}

impl ElementRef for RecipeId {
    fn element(&self) -> Option<RecipeId> {
        Some(*self)
    }
}

impl ElementRef for Option<RecipeId> {
    fn element(&self) -> Option<RecipeId> {
        *self
    }
}

/// The deepest recipe tree copied; deeper levels are cut.
const RECIPE_DEPTH: usize = 24;

/// Copies the recipe `id` of `plan` into a tree.
fn copy_recipe(plan: &ActionPlan, id: RecipeId, depth: usize) -> Rec {
    let recipes = plan.recipes();
    let index = id.index() as usize;
    assert!(index < recipes.len(), "a recipe identifier names a recipe of the plan: {index}");
    let recipe = &recipes[index];
    let helper = recipe.helper.as_ref().map(|helper| {
        let family = match helper.family {
            HelperFamily::Struct { .. } => Family::Struct,
            HelperFamily::Array { .. } => Family::Array,
        };
        (family, helper.key.to_string())
    });
    if depth >= RECIPE_DEPTH {
        return Rec { kind: RecKind::Cut, helper, expression: recipe.expression };
    }
    let element = |element: Option<RecipeId>| element.map(|id| Box::new(copy_recipe(plan, id, depth + 1)));
    #[allow(unreachable_patterns)]
    let kind = match &recipe.kind {
        RecipeKind::Handle { deleter, .. } => RecKind::Handle(match deleter {
            Deleter::Builtin { .. } => Del::Builtin,
            Deleter::Native { module, name, .. } => Del::Native { module: module.to_string(), name: name.to_string() },
            Deleter::Ffi { name, .. } => Del::Ffi { name: name.to_string() },
            other => panic!("a deleter outside the documented kinds: {other:?}"),
        }),
        RecipeKind::Box { element: inner, .. } => RecKind::Box(element(inner.element())),
        RecipeKind::Struct { ty, fields, .. } => RecKind::Struct {
            ty: ty.clone(),
            fields: fields
                .iter()
                .map(|(name, id)| (name.to_string(), copy_recipe(plan, *id, depth + 1)))
                .collect(),
        },
        RecipeKind::FixedArray { ty, extents, element: inner, .. } => RecKind::Fixed {
            ty: ty.clone(),
            extents: extents.iter().map(|extent| *extent as usize).collect(),
            element: element(inner.element()),
        },
        RecipeKind::Growable { ty, element: inner, .. } => {
            RecKind::Growable { ty: ty.clone(), element: element(inner.element()) }
        }
        other => panic!("a recipe outside the documented kinds: {other:?}"),
    };
    Rec { kind, helper, expression: recipe.expression }
}

/// What the copy of one body needs to resolve a target's concrete type.
struct BodyTypes<'a> {
    table: &'a TypeTable,
    body: &'a ConcreteBody,
    graph: &'a Function,
}

impl BodyTypes<'_> {
    /// The concrete type of a place, where it can be stated.
    fn place_type(&self, place: &Place) -> Option<Ty> {
        let slot = if place.projections.is_empty() {
            match &place.base {
                PlaceBase::Local(name) => {
                    self.graph.locals.iter().position(|local| &local.name == name).map(|at| self.body.local_types()[at].clone())
                }
                PlaceBase::Param(name) => {
                    self.graph.params.iter().position(|param| &param.name == name).map(|at| self.body.param_types()[at].clone())
                }
                PlaceBase::Temp(temp) => self.body.temp_types().get(*temp as usize).cloned(),
                _ => None,
            }
        } else {
            None
        };
        let ty = slot.unwrap_or_else(|| substitute(&place.ty, self.body.bindings()));
        known(ty)
    }

    /// Copies one target, resolving its type where it can.
    fn target(&self, target: &Target) -> Tgt {
        #[allow(unreachable_patterns)]
        let (shape, ty) = match target {
            Target::Place(place) => match (&place.base, place.projections.is_empty()) {
                (&PlaceBase::Temp(temp), true) => (Shape::Temp(temp), self.place_type(place)),
                _ => (Shape::Place(place.clone()), self.place_type(place)),
            },
            Target::Temp(temp) => (Shape::Temp(*temp as u32), self.body.temp_types().get(*temp as usize).cloned().and_then(known)),
            Target::Saved(slot) => (Shape::Saved(*slot as u64), None),
            Target::Pointee { .. } => (Shape::Pointee, None),
            other => panic!("a target outside the documented kinds: {other:?}"),
        };
        let owning = ty.as_ref().map(|ty| owning(self.table, ty, 0));
        Tgt { shape, ty, owning }
    }

    /// Copies one operation.
    fn op(&self, plan: &ActionPlan, op: &Operation) -> Op {
        #[allow(unreachable_patterns)]
        match op {
            Operation::Release { target, recipe, .. } => {
                Op::Release { target: self.target(target), recipe: copy_recipe(plan, *recipe, 0) }
            }
            Operation::Clear { target, .. } => Op::Clear { target: self.target(target) },
            Operation::SaveOld { slot, target, .. } => Op::SaveOld { slot: *slot as u64, target: self.target(target) },
            Operation::ReleaseSaved { slot, recipe, .. } => {
                Op::ReleaseSaved { slot: *slot as u64, recipe: copy_recipe(plan, *recipe, 0) }
            }
            Operation::Stage { slot, .. } => Op::Stage { slot: *slot as u64 },
            Operation::Store { target, transfer, .. } => Op::Store { target: self.target(target), transfer: *transfer },
            Operation::CompareAddresses { target, source, .. } => {
                Op::Compare { target: self.target(target), source: self.target(source) }
            }
            Operation::NoWork { .. } => Op::NoWork,
            other => panic!("an operation outside the documented kinds: {other:?}"),
        }
    }
}

/// `ty` when it is concrete: neither unknown nor naming a type parameter.
fn known(ty: Ty) -> Option<Ty> {
    fn open(ty: &Ty) -> bool {
        match &ty.kind {
            TyKind::Param(_) | TyKind::Unknown => true,
            TyKind::Raw(inner) | TyKind::Box(inner) => open(inner),
            TyKind::Struct(_, args) => args.iter().any(open),
            TyKind::Array { element, .. } => open(element),
            _ => false,
        }
    }
    (!open(&ty)).then_some(ty)
}

/// True when a value of `ty` owns storage that must be released: a handle, a
/// box, a fixed array of owning elements, or a struct with an owning field.
/// Views, scalars, raw pointers and callables own nothing.
fn owning(table: &TypeTable, ty: &Ty, depth: usize) -> bool {
    if depth > 64 {
        return true;
    }
    match &ty.kind {
        TyKind::Handle(_) | TyKind::Box(_) => true,
        TyKind::Array { element, extents } => extents.iter().all(Option::is_some) && owning(table, element, depth + 1),
        TyKind::Struct(name, _) => table.struct_fields(name).is_some_and(|fields| {
            fields.iter().any(|(field, _)| {
                table.instance_field(ty, field).is_some_and(|field_ty| owning(table, &field_ty, depth + 1))
            })
        }),
        _ => false,
    }
}

/// Every candidate site of a graph: each statement and terminator, and each
/// nested materialization.
fn candidate_sites(graph: &Function) -> BTreeSet<OperandSite> {
    let mut sites = BTreeSet::new();
    for (block, data) in graph.blocks.iter().enumerate() {
        for index in 0..data.statements.len() {
            sites.insert(root(block, Position::Statement(index)));
        }
        sites.insert(root(block, Position::Terminator));
    }
    for_each_operand(graph, |site, value| {
        if matches!(value.kind, ValueKind::Materialize { .. }) {
            sites.insert(site.clone());
        }
    });
    sites
}

/// Copies one body plan.
fn copy_body_plan(
    plan: &ActionPlan,
    body_plan: &actions::BodyPlan,
    body: &ConcreteBody,
    graph: &Function,
    table: &TypeTable,
) -> PlannedBody {
    #[allow(unreachable_patterns)]
    let kind = match body.origin() {
        Origin::Declared { name, .. } => Kind::Declared { name: name.to_string() },
        Origin::Instance { name, .. } => Kind::Instance { name: name.to_string() },
        Origin::Lifted { site, enclosing, .. } => Kind::Lifted { site: *site, enclosing: enclosing.clone() },
        _ => panic!("a prepared body has an origin outside the documented kinds"),
    };
    let types = BodyTypes { table, body, graph };
    let listed: Vec<OperandSite> = body_plan.sites().into_iter().map(|site| site.clone()).collect();
    let mut sites = candidate_sites(graph);
    sites.extend(listed.iter().cloned());
    let mut ops = BTreeMap::new();
    for site in sites {
        let copied = body_plan.operations(&site).map(|list| {
            let mut copied: Vec<Op> = list.iter().map(|op| types.op(plan, op)).collect();
            // A saved slot has the type of the target saved into it.
            let saved: BTreeMap<u64, Tgt> = copied
                .iter()
                .filter_map(|op: &Op| match op {
                    Op::SaveOld { slot, target } => Some((*slot, target.clone())),
                    _ => None,
                })
                .collect();
            for op in &mut copied {
                let target = match op {
                    Op::Release { target, .. } | Op::Clear { target } | Op::Store { target, .. } => Some(target),
                    _ => None,
                };
                if let Some(target) = target {
                    if let Shape::Saved(slot) = target.shape {
                        if let Some(from) = saved.get(&slot) {
                            target.ty = from.ty.clone();
                            target.owning = from.owning;
                        }
                    }
                }
            }
            copied
        });
        ops.insert(site, copied);
    }
    PlannedBody { kind, key: body.key().map(str::to_owned), graph: graph.clone(), listed, ops }
}

/// Copies a planning failure: the function or initializer, the site, and the
/// message.
fn copy_error(error: &actions::PlanningError) -> (String, Option<OperandSite>, String) {
    (error.function.to_string(), error.site.clone(), error.to_string())
}

/// Analyzes `files`, lets `mutate` change the ownership output, prepares the
/// concrete program and plans it with the given helper mode.
fn plan_with(
    tag: &str,
    files: &[(&str, &str)],
    forced: bool,
    mutate: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
) -> Result<Planned, (String, Option<OperandSite>, String)> {
    let tag = tag.to_owned();
    let files: Vec<SourceFile> =
        files.iter().map(|(path, text)| SourceFile { path: (*path).to_owned(), text: (*text).to_owned() }).collect();
    clc::stack::run_on_compiler_stack(move || {
        let mut analysis = analyze(Profile::Host, files, Mode::Full, true);
        let errors: Vec<String> = analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect();
        assert!(errors.is_empty(), "{tag}: the program must analyze cleanly; errors: {errors:?}");
        {
            let (_, ownership) = analysis.typed.as_mut().unwrap_or_else(|| panic!("{tag}: must type-check"));
            mutate(ownership);
        }
        let (sema, ownership) = analysis.typed.as_ref().expect("a typed program");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership)
            .unwrap_or_else(|error| panic!("{tag}: concrete preparation failed: {error}"));
        let plan = actions::plan(loaded, sema, ownership, &program, forced).map_err(|error| copy_error(&error))?;
        let body_plans = plan.bodies();
        assert_eq!(
            body_plans.len(),
            program.bodies().len(),
            "{tag}: the plan has one body plan per prepared body"
        );
        let bodies = program
            .bodies()
            .iter()
            .zip(body_plans.iter())
            .map(|(body, body_plan)| copy_body_plan(&plan, body_plan, body, &ownership.functions[body.function()], &sema.table))
            .collect();
        Ok(Planned { bodies })
    })
}

/// Analyzes, prepares and plans `files`, failing the case on a planning
/// error, and checks the plan-wide invariants.
fn plan_files(tag: &str, files: &[(&str, &str)], forced: bool) -> Planned {
    let planned = plan_with(tag, files, forced, |_| {})
        .unwrap_or_else(|(function, site, message)| panic!("{tag}: planning failed in {function} at {site:?}: {message}"));
    check_invariants(tag, &planned);
    planned
}

/// Plans one host program in the ordinary helper mode.
fn plan_program(tag: &str, text: &str) -> Planned {
    plan_files(tag, &[(&format!("{tag}.clo"), text)], false)
}

// ---------------------------------------------------------------------------
// Plan-wide invariants.
// ---------------------------------------------------------------------------

/// The plan-wide invariants every planned program must keep.
fn check_invariants(tag: &str, planned: &Planned) {
    for body in &planned.bodies {
        let who = format!("{tag}: {:?} {:?}", body.kind, body.key);
        assert!(
            body.listed.windows(2).all(|pair| pair[0] < pair[1]),
            "{who}: the planned sites are listed once each, in site order: {:?}",
            body.listed
        );
        for site in &body.listed {
            assert!(site.block < body.graph.blocks.len(), "{who}: the listed site {site:?} names a block of the graph");
            if let Position::Statement(index) = site.position {
                assert!(
                    index < body.graph.blocks[site.block].statements.len(),
                    "{who}: the listed site {site:?} names a statement of its block"
                );
            }
            let ops = body.entry(site).unwrap_or_else(|| panic!("{who}: the listed site {site:?} has an entry"));
            assert!(!ops.is_empty(), "{who}: an entry at {site:?} is never empty; no work is an explicit operation");
        }
        for (site, ops) in &body.ops {
            let Some(ops) = ops else { continue };
            assert!(body.listed.contains(site), "{who}: the site {site:?} has an entry but is not listed");
            if ops.iter().any(|op| matches!(op, Op::NoWork)) {
                assert_eq!(ops.len(), 1, "{who}: no work stands alone at {site:?}: {ops:?}");
            }
            check_slots(&who, site, ops);
            for op in ops {
                check_operation(&who, site, op);
            }
        }
    }
}

/// Save and stage slots are numbered from zero within a site in the order
/// they are introduced, and every use of a slot follows its introduction.
fn check_slots(who: &str, site: &OperandSite, ops: &[Op]) {
    let mut introduced: Vec<u64> = Vec::new();
    for op in ops {
        match op {
            Op::SaveOld { slot, .. } | Op::Stage { slot } => {
                assert_eq!(
                    *slot,
                    introduced.len() as u64,
                    "{who}: slots at {site:?} are numbered from zero in order: {ops:?}"
                );
                introduced.push(*slot);
            }
            Op::ReleaseSaved { slot, .. } => {
                assert!(introduced.contains(slot), "{who}: a released slot at {site:?} was saved first: {ops:?}");
            }
            _ => {}
        }
        for target in targets(op) {
            if let Shape::Saved(slot) = target.shape {
                assert!(introduced.contains(&slot), "{who}: a saved target at {site:?} was saved first: {ops:?}");
            }
        }
    }
}

/// The targets an operation names.
fn targets(op: &Op) -> Vec<&Tgt> {
    match op {
        Op::Release { target, .. } | Op::Clear { target } | Op::SaveOld { target, .. } | Op::Store { target, .. } => {
            vec![target]
        }
        Op::Compare { target, source } => vec![target, source],
        _ => Vec::new(),
    }
}

/// A release, emptying or save never addresses storage that owns nothing,
/// and a release's recipe matches the released type.
fn check_operation(who: &str, site: &OperandSite, op: &Op) {
    match op {
        Op::Release { target, recipe } => {
            assert_ne!(
                target.owning,
                Some(false),
                "{who}: a release at {site:?} addresses storage that owns nothing: {op:?}"
            );
            if let Some(ty) = &target.ty {
                check_recipe_matches(who, site, ty, recipe);
            }
        }
        Op::Clear { target } | Op::SaveOld { target, .. } => {
            assert_ne!(
                target.owning,
                Some(false),
                "{who}: an emptying or save at {site:?} addresses storage that owns nothing: {op:?}"
            );
        }
        _ => {}
    }
}

/// The recipe that releases a value of `ty` has the shape of `ty`.
fn check_recipe_matches(who: &str, site: &OperandSite, ty: &Ty, recipe: &Rec) {
    let fits = match (&ty.kind, &recipe.kind) {
        (_, RecKind::Cut) => true,
        (TyKind::Handle(_), RecKind::Handle(_)) => true,
        (TyKind::Box(_), RecKind::Box(_)) => true,
        (TyKind::Array { .. }, RecKind::Fixed { ty: recipe_ty, .. }) => recipe_ty.kind == ty.kind,
        (TyKind::Struct(name, _), RecKind::Growable { ty: recipe_ty, .. }) => name == "Array" && recipe_ty.kind == ty.kind,
        (TyKind::Struct(_, _), RecKind::Struct { ty: recipe_ty, .. }) => recipe_ty.kind == ty.kind,
        _ => false,
    };
    assert!(fits, "{who}: the recipe at {site:?} does not describe the released type {}: {recipe:?}", ty.display());
}

/// The position of the first operation matching `pred`.
fn position(ops: &[Op], pred: impl Fn(&Op) -> bool) -> Option<usize> {
    ops.iter().position(pred)
}

/// True when the recipe is a handle released by the built-in string deleter.
fn is_builtin_string(recipe: &Rec) -> bool {
    matches!(recipe.kind, RecKind::Handle(Del::Builtin))
}

// ---------------------------------------------------------------------------
// One generic body used at String, i32 and str, then String again.
// ---------------------------------------------------------------------------

/// A generic body taking `value` and five more `T` sources: an initializing
/// transfer, an assignment over a live owner, two array literals that consume
/// their sources, a projection through a conditional, a lambda whose type
/// depends on `T`, and a separately owned `String` returned out of a struct.
/// `main` instantiates it at `String`, `i32` and `str`, then at `String`
/// again.
const SINK: &str = r#"module spec.actions.sink;

import { String, stringOf } from std.text;

struct Labeled<U> { label: String; extra: U; }

func sink<T>(take value: T, take a: T, take b: T, take c: T, take d: T, take e: T, flag: bool): String {
    let cur: T = a;
    cur = b;
    let pair: T[2] = [cur, c];
    let other: T[2] = [d, e];
    let chosen: T = (flag ? pair : other)[1];
    let dependent: func(T): i32 = (item: T) => 1;
    let held: Labeled<i32> = Labeled<i32> { label: stringOf("label"), extra: dependent(chosen) };
    return held.label;
}

func main(): i32 {
    let x: String = sink<String>(stringOf("v"), stringOf("a"), stringOf("b"), stringOf("c"), stringOf("d"), stringOf("e"), true);
    let y: String = sink<i32>(0, 1, 2, 3, 4, 5, false);
    let z: String = sink<str>("v", "a", "b", "c", "d", "e", true);
    let w: String = sink<String>(stringOf("v"), stringOf("f"), stringOf("g"), stringOf("h"), stringOf("i"), stringOf("j"), false);
    return i32(len(x)) + i32(len(y)) + i32(len(z)) + i32(len(w)) - 20;
}
"#;

/// The instance key of a single-argument instance.
fn key_of(ty: &Ty) -> String {
    clc::backend::types::type_key(ty)
}

/// The `str` view type.
fn str_ty() -> Ty {
    Ty { kind: TyKind::Str, nullable: false }
}

/// The built-in owned `String`.
fn string_ty() -> Ty {
    Ty::handle("String")
}

/// True when the recorded type names a type parameter.
fn mentions_param(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Param(_) => true,
        TyKind::Raw(inner) | TyKind::Box(inner) => mentions_param(inner),
        TyKind::Struct(_, args) => args.iter().any(mentions_param),
        TyKind::Array { element, .. } => mentions_param(element),
        _ => false,
    }
}

/// The sites of the shared graph whose stored, transferred, emptied or
/// dropped storage has a type that depends on `T`.
fn dependent_sites(body: &PlannedBody) -> Vec<OperandSite> {
    let mut sites = body.statements(|statement| match statement {
        Statement::Assign { target, .. } | Statement::Adopt { target, .. } => mentions_param(&target.ty),
        Statement::Move { target, source } => mentions_param(&target.ty) || mentions_param(&source.ty),
        Statement::MoveOut { place } | Statement::Drop { place, .. } => mentions_param(&place.ty),
        Statement::ReleaseTemp(release) => mentions_param(&release.ty),
        _ => false,
    });
    for (site, temp) in body.materializations() {
        if body.graph.temps.get(temp as usize).is_some_and(mentions_param) {
            sites.push(site);
        }
    }
    sites
}

/// The owning instance releases its taken `value` once, at its scope drop,
/// with a handle recipe whose deleter is the built-in string deleter.
#[test]
fn should_release_the_taken_value_once_with_the_builtin_string_deleter_at_the_owning_instance() {
    let tag = "sink-value";
    let planned = plan_program(tag, SINK);
    let body = planned.instance(tag, "sink", &key_of(&string_ty()));
    let site = body.drop_of(tag, "value");
    let ops = body.at(tag, &site);
    let releases: Vec<&Op> = ops.iter().filter(|op| op.releases()).collect();
    assert_eq!(releases.len(), 1, "{tag}: the drop of value releases exactly once: {ops:?}");
    let Op::Release { target, recipe } = releases[0] else {
        panic!("{tag}: the drop of value is a release of the place itself: {ops:?}")
    };
    assert!(shape_is_named(&target.shape, "value"), "{tag}: the release addresses value: {target:?}");
    assert!(is_builtin_string(recipe), "{tag}: value is released by the built-in string deleter: {recipe:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Clear { .. })),
        "{tag}: a scope drop empties nothing else: {ops:?}"
    );

    let total = body
        .all_ops()
        .filter(|(_, op)| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "value")))
        .count();
    assert_eq!(total, 1, "{tag}: value is released exactly once in the whole body");
}

/// The owning instance empties the transferred sources: the initializing
/// transfer empties `a`, and the assignment over the live `cur` releases the
/// old value before the store and empties `b`. Every emptying in that body
/// addresses owning storage.
#[test]
fn should_clear_only_owning_transferred_sources_at_the_owning_instance() {
    let tag = "sink-clears";
    let planned = plan_program(tag, SINK);
    let body = planned.instance(tag, "sink", &key_of(&string_ty()));

    let first = body.nth_write(tag, "cur", 0);
    let ops = body.at(tag, &first);
    assert!(
        ops.iter().any(|op| matches!(op, Op::Clear { target } if shape_is_named(&target.shape, "a"))),
        "{tag}: the initializing transfer empties its source a: {ops:?}"
    );

    let second = body.nth_write(tag, "cur", 1);
    let ops = body.at(tag, &second);
    let release = position(ops, |op| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "cur")));
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_named(&target.shape, "cur")));
    let clear = position(ops, |op| matches!(op, Op::Clear { target } if shape_is_named(&target.shape, "b")));
    let (Some(release), Some(store), Some(_)) = (release, store, clear) else {
        panic!("{tag}: the assignment over cur releases cur, stores cur and empties b: {ops:?}")
    };
    assert!(release < store, "{tag}: the old cur is released before the store: {ops:?}");
    assert!(
        matches!(&ops[store], Op::Store { transfer: true, .. }),
        "{tag}: the store of b into cur is an ownership transfer: {ops:?}"
    );
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Clear { target } if shape_is_named(&target.shape, "cur"))),
        "{tag}: the assignment never empties its own destination: {ops:?}"
    );

    let clears: Vec<(&OperandSite, &Op)> = body.all_ops().filter(|(_, op)| matches!(op, Op::Clear { .. })).collect();
    assert!(!clears.is_empty(), "{tag}: the owning instance empties its transferred sources");
    for (site, op) in clears {
        let Op::Clear { target } = op else { unreachable!() };
        assert_ne!(target.owning, Some(false), "{tag}: an emptying at {site:?} addresses owning storage: {op:?}");
        assert!(
            !shape_is_named(&target.shape, "flag"),
            "{tag}: the copied condition is never emptied: {site:?}"
        );
    }
}

/// The copy and view instances keep an entry at every site where the owning
/// instance decides ownership work for `T`-typed storage, and plan no
/// release, emptying, save, stage or address guard there.
#[test]
fn should_plan_no_release_or_clear_of_integers_or_views_at_the_copy_instances() {
    let tag = "sink-copies";
    let planned = plan_program(tag, SINK);
    let owning = planned.instance(tag, "sink", &key_of(&string_ty()));
    let sites = dependent_sites(owning);
    let decided: Vec<&OperandSite> = sites
        .iter()
        .filter(|site| owning.entry(site).is_some_and(|ops| ops.iter().any(Op::is_ownership_work)))
        .collect();
    assert!(
        decided.len() >= 10,
        "{tag}: the owning instance decides work at the T-typed drops, transfers and fills: {decided:?}"
    );
    for arg in [Ty::i32_ty(), str_ty()] {
        let shown = arg.display();
        let body = planned.instance(tag, "sink", &key_of(&arg));
        for site in &decided {
            let ops = body
                .entry(site)
                .unwrap_or_else(|| panic!("{tag}: sink<{shown}> keeps an entry at the decided site {site:?}"));
            assert!(
                !ops.iter().any(Op::is_ownership_work),
                "{tag}: sink<{shown}> plans no ownership work for T at {site:?}: {ops:?}"
            );
        }
        let value_drop = body.drop_of(tag, "value");
        assert!(
            matches!(body.entry(&value_drop), Some([Op::NoWork])),
            "{tag}: the drop of value at sink<{shown}> is an explicit no-op: {:?}",
            body.entry(&value_drop)
        );
        for (site, op) in body.all_ops() {
            if let Op::Release { target, .. } | Op::Clear { target } | Op::SaveOld { target, .. } = op {
                assert_eq!(
                    target.owning,
                    Some(true),
                    "{tag}: sink<{shown}> releases or empties only storage known to own a value at {site:?}: {op:?}"
                );
            }
        }
    }
}

/// The `String` returned out of the struct is a transferred source in every
/// instance: each instance empties `held.label`, and no instance releases it
/// as a field on its own.
#[test]
fn should_clear_the_returned_field_source_in_every_instance() {
    let tag = "sink-return";
    let planned = plan_program(tag, SINK);
    let label = |shape: &Shape| {
        matches!(shape, Shape::Place(place)
            if matches!(&place.base, PlaceBase::Local(name) if name == "held")
                && place.projections == [Projection::Field("label".to_owned())])
    };
    for arg in [string_ty(), Ty::i32_ty(), str_ty()] {
        let shown = arg.display();
        let body = planned.instance(tag, "sink", &key_of(&arg));
        let clears = body.all_ops().filter(|(_, op)| matches!(op, Op::Clear { target } if label(&target.shape))).count();
        assert!(clears >= 1, "{tag}: sink<{shown}> empties the returned held.label");
        assert!(
            !body.all_ops().any(|(_, op)| matches!(op, Op::Release { target, .. } if label(&target.shape))),
            "{tag}: sink<{shown}> never releases the returned held.label on its own"
        );
        let held_drop = body.drop_of(tag, "held");
        let ops = body.at(tag, &held_drop);
        let releases: Vec<&Op> = ops.iter().filter(|op| op.releases()).collect();
        assert_eq!(releases.len(), 1, "{tag}: sink<{shown}> releases held once at its drop: {ops:?}");
    }
}

/// The lambda whose type depends on `T` lends its parameter, so none of its
/// three specialized bodies releases or empties anything.
#[test]
fn should_release_nothing_in_the_dependent_lambda_bodies() {
    let tag = "sink-lambda";
    let planned = plan_program(tag, SINK);
    let lifted: Vec<&PlannedBody> =
        planned.bodies.iter().filter(|body| matches!(&body.kind, Kind::Lifted { enclosing: Some(_), .. })).collect();
    assert_eq!(lifted.len(), 3, "{tag}: one dependent lambda body per instance of sink");
    for body in lifted {
        let work: Vec<(&OperandSite, &Op)> = body.all_ops().filter(|(_, op)| op.is_ownership_work()).collect();
        assert!(work.is_empty(), "{tag}: {:?} plans no ownership work for a lent parameter: {work:?}", body.kind);
    }
    // Paired control: the enclosing owning instance does release its own
    // taken parameter, so an empty plan cannot satisfy this case.
    let owning = planned.instance(tag, "sink", &key_of(&string_ty()));
    let site = owning.drop_of(tag, "value");
    assert!(
        owning.at(tag, &site).iter().any(|op| matches!(op, Op::Release { .. })),
        "{tag}: the enclosing sink<String> releases its taken value"
    );
}

/// The plan has one body plan per prepared body, so the repeated `String`
/// instantiation shares the first one's plan.
#[test]
fn should_plan_one_body_per_prepared_body() {
    let tag = "sink-bodies";
    let planned = plan_program(tag, SINK);
    let keys: Vec<Option<String>> = planned
        .bodies
        .iter()
        .filter(|body| body.kind == Kind::Instance { name: "sink".to_owned() })
        .map(|body| body.key.clone())
        .collect();
    let expected: Vec<Option<String>> =
        [string_ty(), Ty::i32_ty(), str_ty()].iter().map(|ty| Some(key_of(ty))).collect();
    assert_eq!(keys, expected, "{tag}: three planned instances in discovery order");
    let main = planned.declared(tag, "main");
    for name in ["x", "y", "z", "w"] {
        let site = main.drop_of(tag, name);
        let ops = main.at(tag, &site);
        let releases: Vec<&Op> = ops.iter().filter(|op| op.releases()).collect();
        assert_eq!(releases.len(), 1, "{tag}: main releases its String {name} once at its drop: {ops:?}");
        assert!(
            matches!(releases[0], Op::Release { recipe, .. } if is_builtin_string(recipe)),
            "{tag}: {name} is released by the built-in string deleter: {ops:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Replacement over a live owner.
// ---------------------------------------------------------------------------

/// Stores over live owners through every storage path, with copy controls.
const REPLACE: &str = r#"module spec.actions.replace;

import { String, stringOf } from std.text;

struct Named { name: String; n: i32; }
struct Plain { x: i32; y: i32; }

func dup(const t: String): String {
    return stringOf("d");
}

func viaPointer(p: raw String): String {
    return stringOf("p");
}

func refreshParam(take p: String): i32 {
    p = stringOf("q");
    return i32(len(p));
}

func stable(): i32 {
    let s: String = stringOf("a");
    s = stringOf("b");
    return i32(len(s));
}

func direct(): i32 {
    let s: String = stringOf("a");
    s = dup(s);
    return i32(len(s));
}

func indirect(): i32 {
    let s: String = stringOf("a");
    unsafe {
        let p: raw String = &s;
        s = viaPointer(p);
    }
    return i32(len(s));
}

func pointerStore(): i32 {
    let s: String = stringOf("a");
    unsafe {
        let p: raw String = &s;
        *p = stringOf("b");
    }
    return i32(len(s));
}

func pointerDependent(): i32 {
    let s: String = stringOf("a");
    unsafe {
        let p: raw String = &s;
        *p = dup(*p);
    }
    return i32(len(s));
}

func element(): i32 {
    let xs: String[2] = [stringOf("a"), stringOf("b")];
    xs[1] = stringOf("c");
    return i32(len(xs[1]));
}

func field(): i32 {
    let h: Named = Named { name: stringOf("a"), n: 1 };
    h.name = stringOf("b");
    return i32(len(h.name)) + h.n;
}

func closure(): i32 {
    let f: func(i32): i32 = (n: i32) => {
        let inner: String = stringOf("a");
        inner = stringOf("c");
        return n + i32(len(inner));
    };
    return f(1);
}

func samePlace(): i32 {
    let s: String = stringOf("a");
    unsafe {
        let p: raw String = &s;
        let q: raw String = &s;
        *p = *q;
    }
    return i32(len(s));
}

func copies(): i32 {
    let n: i32 = 1;
    n = 2;
    let v: str = "a";
    v = "b";
    let q: Plain = Plain { x: 1, y: 2 };
    q = Plain { x: 3, y: 4 };
    return n + i32(len(v)) + q.x;
}

func discard(flag: bool): i32 {
    flag ? stringOf("a") : stringOf("b");
    return 0;
}

func main(): i32 {
    return stable() + direct() + indirect() + pointerStore() + pointerDependent() + element() + field() + closure()
        + samePlace() + copies() + discard(true) + refreshParam(stringOf("r"));
}
"#;

/// The site of the one pointer store of a body.
fn pointer_store(tag: &str, body: &PlannedBody) -> OperandSite {
    body.statement(tag, "pointer store", |statement| matches!(statement, Statement::StorePointer { .. }))
}

/// Asserts that the operations at `site` release the old value of the place
/// `is_target` names with the built-in string deleter strictly before the
/// store into it, once, with no save.
fn assert_release_before_store(tag: &str, what: &str, ops: &[Op], is_target: impl Fn(&Shape) -> bool) {
    let releases: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| matches!(op, Op::Release { target, .. } if is_target(&target.shape)))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(releases.len(), 1, "{tag}: {what} releases the old value once: {ops:?}");
    let Op::Release { recipe, .. } = &ops[releases[0]] else { unreachable!() };
    assert!(is_builtin_string(recipe), "{tag}: {what} releases a String by the built-in deleter: {recipe:?}");
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if is_target(&target.shape)))
        .unwrap_or_else(|| panic!("{tag}: {what} stores into the target: {ops:?}"));
    assert!(releases[0] < store, "{tag}: {what} releases the old value before the store: {ops:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::SaveOld { .. } | Op::ReleaseSaved { .. })),
        "{tag}: {what} with an independent right side saves nothing: {ops:?}"
    );
}

/// A replacement whose right side is a fresh value independent of the target
/// releases the old value first and then stores.
#[test]
fn should_release_the_old_value_before_a_stable_replacement() {
    let tag = "replace-stable";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "stable");
    let site = body.nth_write(tag, "s", 1);
    assert_release_before_store(tag, "s = stringOf(\"b\")", body.at(tag, &site), |shape| shape_is_named(shape, "s"));
}

/// A right side that reads the target saves the old value, stores, and then
/// releases the save, never the target itself.
#[test]
fn should_save_the_old_value_through_the_store_when_the_right_side_reads_the_target() {
    let tag = "replace-direct";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "direct");
    let site = body.nth_write(tag, "s", 1);
    let ops = body.at(tag, &site);
    let save = position(ops, |op| matches!(op, Op::SaveOld { target, .. } if shape_is_named(&target.shape, "s")))
        .unwrap_or_else(|| panic!("{tag}: s = dup(s) saves the old s: {ops:?}"));
    let Op::SaveOld { slot, .. } = &ops[save] else { unreachable!() };
    assert_eq!(*slot, 0, "{tag}: the first save slot of a site is zero: {ops:?}");
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_named(&target.shape, "s")))
        .unwrap_or_else(|| panic!("{tag}: s = dup(s) stores into s: {ops:?}"));
    let released = position(ops, |op| matches!(op, Op::ReleaseSaved { slot: released, .. } if released == slot))
        .unwrap_or_else(|| panic!("{tag}: s = dup(s) releases the save: {ops:?}"));
    assert!(save < store && store < released, "{tag}: save, store, then release the save: {ops:?}");
    let Op::ReleaseSaved { recipe, .. } = &ops[released] else { unreachable!() };
    assert!(is_builtin_string(recipe), "{tag}: the save is released by the built-in string deleter: {recipe:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "s"))),
        "{tag}: the live s is never released before its new value is computed: {ops:?}"
    );
    assert_eq!(ops.iter().filter(|op| op.releases()).count(), 1, "{tag}: one release in all: {ops:?}");
}

/// A right side that may reach the old value through a pointer is evaluated
/// into a stage before the old value is released, and stored afterwards.
#[test]
fn should_stage_a_right_side_that_may_reach_the_old_value_indirectly() {
    let tag = "replace-indirect";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "indirect");
    let site = body.nth_write(tag, "s", 1);
    let ops = body.at(tag, &site);
    let stage = position(ops, |op| matches!(op, Op::Stage { .. }))
        .unwrap_or_else(|| panic!("{tag}: s = viaPointer(p) stages its right side: {ops:?}"));
    let release = position(ops, |op| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "s")))
        .unwrap_or_else(|| panic!("{tag}: s = viaPointer(p) releases the old s: {ops:?}"));
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_named(&target.shape, "s")))
        .unwrap_or_else(|| panic!("{tag}: s = viaPointer(p) stores into s: {ops:?}"));
    assert!(stage < release && release < store, "{tag}: stage, release, then store: {ops:?}");
    assert_eq!(ops.iter().filter(|op| op.releases()).count(), 1, "{tag}: one release in all: {ops:?}");
}

/// A store through a pointer releases the old pointee exactly once and
/// stores the new value; the release is either before the store or through a
/// save released after it.
#[test]
fn should_release_the_old_pointee_once_for_a_pointer_store() {
    let tag = "replace-pointer";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "pointerStore");
    let site = pointer_store(tag, body);
    let ops = body.at(tag, &site);
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if target.shape == Shape::Pointee))
        .unwrap_or_else(|| panic!("{tag}: *p = stringOf(\"b\") stores into the pointee: {ops:?}"));
    let direct = position(ops, |op| matches!(op, Op::Release { target, .. } if target.shape == Shape::Pointee));
    let saved = position(ops, |op| matches!(op, Op::SaveOld { target, .. } if target.shape == Shape::Pointee));
    let released = position(ops, |op| matches!(op, Op::ReleaseSaved { .. }));
    match (direct, saved, released) {
        (Some(release), None, None) => assert!(release < store, "{tag}: the old pointee is released first: {ops:?}"),
        (None, Some(save), Some(release)) => {
            assert!(save < store && store < release, "{tag}: save, store, then release the save: {ops:?}")
        }
        _ => panic!("{tag}: the old pointee is released exactly once, directly or through one save: {ops:?}"),
    }
    assert_eq!(ops.iter().filter(|op| op.releases()).count(), 1, "{tag}: one release in all: {ops:?}");
    assert!(!ops.iter().any(|op| matches!(op, Op::Clear { .. })), "{tag}: a fresh value has no source: {ops:?}");
}

/// A pointer store whose right side reads the pointee saves the old pointee,
/// stores, and releases the save; it never releases the pointee directly.
#[test]
fn should_save_the_old_pointee_for_a_dependent_pointer_store() {
    let tag = "replace-pointer-dependent";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "pointerDependent");
    let site = pointer_store(tag, body);
    let ops = body.at(tag, &site);
    let save = position(ops, |op| matches!(op, Op::SaveOld { target, .. } if target.shape == Shape::Pointee))
        .unwrap_or_else(|| panic!("{tag}: *p = dup(*p) saves the old pointee: {ops:?}"));
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if target.shape == Shape::Pointee))
        .unwrap_or_else(|| panic!("{tag}: *p = dup(*p) stores into the pointee: {ops:?}"));
    let released = position(ops, |op| matches!(op, Op::ReleaseSaved { .. }))
        .unwrap_or_else(|| panic!("{tag}: *p = dup(*p) releases the save: {ops:?}"));
    assert!(save < store && store < released, "{tag}: save, store, then release the save: {ops:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Release { target, .. } if target.shape == Shape::Pointee)),
        "{tag}: the pointee is never released before its new value is computed: {ops:?}"
    );
}

/// A transfer between two pointers that may address the same owner is
/// guarded by an address comparison: no release, save or emptying runs
/// before the guard, the source is emptied only behind it, and the live
/// owner is never released directly.
#[test]
fn should_guard_a_same_place_transfer_by_address_before_any_release_or_clear() {
    let tag = "replace-same-place";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "samePlace");
    let site = pointer_store(tag, body);
    let ops = body.at(tag, &site);
    let guard = position(ops, |op| matches!(op, Op::Compare { .. }))
        .unwrap_or_else(|| panic!("{tag}: *p = *q compares the two addresses: {ops:?}"));
    for (at, op) in ops.iter().enumerate() {
        if matches!(op, Op::Release { .. } | Op::ReleaseSaved { .. } | Op::SaveOld { .. } | Op::Clear { .. }) {
            assert!(at > guard, "{tag}: {op:?} runs only behind the address guard: {ops:?}");
        }
    }
    assert!(
        ops.iter().any(|op| matches!(op, Op::Clear { target } if target.shape == Shape::Pointee)),
        "{tag}: distinct addresses empty the transferred pointee: {ops:?}"
    );
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Release { target, .. } if target.shape == Shape::Pointee)),
        "{tag}: the live owner is never released directly by a possible self-transfer: {ops:?}"
    );
    assert!(ops.iter().filter(|op| op.releases()).count() <= 1, "{tag}: at most one release: {ops:?}");
}

/// Element, field, taken-parameter and lifted-lambda replacements release the
/// old value before the store.
#[test]
fn should_release_the_old_value_before_element_field_parameter_and_lambda_stores() {
    let tag = "replace-paths";
    let planned = plan_program(tag, REPLACE);

    let body = planned.declared(tag, "element");
    let element = body.statement(tag, "element store", |statement| {
        matches!(writes(statement), Some(place) if place.projections == [Projection::Element(Some(1))])
    });
    let is_element = |shape: &Shape| {
        matches!(shape, Shape::Place(place)
            if matches!(&place.base, PlaceBase::Local(name) if name == "xs")
                && place.projections == [Projection::Element(Some(1))])
    };
    assert_release_before_store(tag, "xs[1] = stringOf(\"c\")", body.at(tag, &element), is_element);

    let body = planned.declared(tag, "field");
    let field = body.statement(tag, "field store", |statement| {
        matches!(writes(statement), Some(place) if place.projections == [Projection::Field("name".to_owned())])
    });
    let is_field = |shape: &Shape| {
        matches!(shape, Shape::Place(place)
            if matches!(&place.base, PlaceBase::Local(name) if name == "h")
                && place.projections == [Projection::Field("name".to_owned())])
    };
    assert_release_before_store(tag, "h.name = stringOf(\"b\")", body.at(tag, &field), is_field);

    let body = planned.declared(tag, "refreshParam");
    let param = body.nth_write(tag, "p", 0);
    assert_release_before_store(tag, "p = stringOf(\"q\")", body.at(tag, &param), |shape| shape_is_named(shape, "p"));

    let lifted: Vec<&PlannedBody> = planned.bodies.iter().filter(|body| matches!(body.kind, Kind::Lifted { .. })).collect();
    assert_eq!(lifted.len(), 1, "{tag}: one lifted lambda");
    let body = lifted[0];
    let refill = body.nth_write(tag, "inner", 1);
    assert_release_before_store(tag, "inner = stringOf(\"c\")", body.at(tag, &refill), |shape| {
        shape_is_named(shape, "inner")
    });
}

/// A discarded conditional of two fresh values fills only the evaluated
/// arm's temporary: each arm releases only its own temporary's previous
/// occupant, once, before its fill, and each temporary is released once
/// after the statement.
#[test]
fn should_release_only_the_chosen_arm_of_a_guarded_discard() {
    let tag = "replace-discard";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "discard");
    let arms = body.materializations();
    assert_eq!(arms.len(), 2, "{tag}: one materialization per arm: {arms:?}");
    let temps: Vec<u32> = arms.iter().map(|(_, temp)| *temp).collect();
    for (site, temp) in &arms {
        let ops = body.at(tag, site);
        for op in ops {
            for target in targets(op) {
                if let Shape::Temp(other) = target.shape {
                    assert_eq!(other, *temp, "{tag}: the arm at {site:?} touches only its own temporary: {ops:?}");
                }
            }
        }
        let releases: Vec<usize> = ops
            .iter()
            .enumerate()
            .filter(|(_, op)| matches!(op, Op::Release { target, .. } if target.shape == Shape::Temp(*temp)))
            .map(|(at, _)| at)
            .collect();
        assert!(releases.len() <= 1, "{tag}: a refill releases at most one occupant: {ops:?}");
        if let Some(store) = position(ops, |op| matches!(op, Op::Store { target, .. } if target.shape == Shape::Temp(*temp))) {
            assert!(releases.iter().all(|at| *at < store), "{tag}: the occupant is released before the fill: {ops:?}");
        }
        assert!(!ops.iter().any(|op| matches!(op, Op::Clear { .. })), "{tag}: a fresh arm has no source: {ops:?}");
    }
    for temp in temps {
        let after: Vec<OperandSite> = body.statements(|statement| {
            matches!(statement, Statement::ReleaseTemp(Release { target: ReleaseTarget::Temp(released), .. }) if *released == temp)
        });
        assert_eq!(after.len(), 1, "{tag}: one statement release of temporary {temp}");
        let ops = body.at(tag, &after[0]);
        let releases: Vec<&Op> = ops.iter().filter(|op| op.releases()).collect();
        assert_eq!(releases.len(), 1, "{tag}: temporary {temp} is released once after the statement: {ops:?}");
        let Op::Release { target, recipe } = releases[0] else {
            panic!("{tag}: the statement release is a release of the temporary: {ops:?}")
        };
        assert_eq!(target.shape, Shape::Temp(temp), "{tag}: the release addresses temporary {temp}");
        assert!(is_builtin_string(recipe), "{tag}: the temporary is a String: {recipe:?}");
    }
}

/// Replacing an integer, a view and a struct with no owned field plans no
/// release, save, stage or emptying.
#[test]
fn should_plan_no_release_for_copy_replacements() {
    let tag = "replace-copies";
    let planned = plan_program(tag, REPLACE);
    let body = planned.declared(tag, "copies");
    for name in ["n", "v", "q"] {
        let site = body.nth_write(tag, name, 1);
        if let Some(ops) = body.entry(&site) {
            assert!(
                !ops.iter().any(Op::is_ownership_work),
                "{tag}: replacing the copy {name} plans no ownership work: {ops:?}"
            );
        }
    }
    let work: Vec<(&OperandSite, &Op)> = body.all_ops().filter(|(_, op)| op.is_ownership_work()).collect();
    assert!(work.is_empty(), "{tag}: a body of copies plans no ownership work: {work:?}");
    // Paired control: the same replacement of an owned String releases, so
    // an empty plan cannot satisfy this case.
    let owned = planned.declared(tag, "stable");
    let site = owned.nth_write(tag, "s", 1);
    assert!(
        owned.at(tag, &site).iter().any(|op| matches!(op, Op::Release { .. })),
        "{tag}: replacing an owned String releases the old value"
    );
}

// ---------------------------------------------------------------------------
// Recipes.
// ---------------------------------------------------------------------------

/// Locals of every recipe shape, and a module initializer that consumes one
/// fresh value and lends another.
const RECIPES: &str = r#"module spec.actions.recipes;

import { String, stringOf } from std.text;
import { Array, arrayNew, push, Box, boxNew } from std.mem;

struct Two { first: String; count: i32; second: String; }
struct Plain { x: i32; y: i32; }
struct Outer { inner: Two; grid: String[2][3]; tag: i32; }

func measure(take s: String, const t: String): i32 {
    return i32(len(s)) + i32(len(t));
}

let width: i32 = measure(stringOf("ab"), stringOf("cd"));

func main(): i32 {
    let two: Two = Two { first: stringOf("a"), count: 1, second: stringOf("b") };
    let grid: String[2][3] = [[stringOf("a"), stringOf("b"), stringOf("c")], [stringOf("d"), stringOf("e"), stringOf("f")]];
    let names: Array<String> = arrayNew<String>();
    push<String>(names, stringOf("n"));
    let nums: Array<i32> = arrayNew<i32>();
    push<i32>(nums, 3);
    let boxed: Box<String> = boxNew<String>(stringOf("box"));
    let plain: Plain = Plain { x: 1, y: 2 };
    let outer: Outer = Outer { inner: Two { first: stringOf("g"), count: 2, second: stringOf("h") }, grid: [[stringOf("a"), stringOf("b"), stringOf("c")], [stringOf("d"), stringOf("e"), stringOf("f")]], tag: 3 };
    return two.count + plain.x + outer.tag - 6 + width - 4;
}
"#;

/// The recipe of the single release at the scope drop of `name` in `main`.
fn drop_recipe(tag: &str, planned: &Planned, name: &str) -> Rec {
    let body = planned.declared(tag, "main");
    let site = body.drop_of(tag, name);
    let ops = body.at(tag, &site);
    let releases: Vec<&Op> = ops.iter().filter(|op| op.releases()).collect();
    assert_eq!(releases.len(), 1, "{tag}: the drop of {name} releases once: {ops:?}");
    match releases[0] {
        Op::Release { target, recipe } => {
            assert!(shape_is_named(&target.shape, name), "{tag}: the release addresses {name}: {target:?}");
            recipe.clone()
        }
        other => panic!("{tag}: the drop of {name} releases the place itself: {other:?}"),
    }
}

/// A struct recipe lists exactly its owned fields, in declaration order, each
/// with its own recipe; a plain field is not listed.
#[test]
fn should_list_exactly_the_owned_struct_fields_in_declaration_order() {
    let tag = "recipes-struct";
    let planned = plan_program(tag, RECIPES);
    let recipe = drop_recipe(tag, &planned, "two");
    let RecKind::Struct { ty, fields } = &recipe.kind else {
        panic!("{tag}: Two is released by a struct recipe: {recipe:?}")
    };
    assert_eq!(*ty, Ty::struct_("Two"), "{tag}: the struct recipe's type");
    let names: Vec<&str> = fields.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["first", "second"], "{tag}: only the owned fields, in declaration order");
    for (name, field) in fields {
        assert!(is_builtin_string(field), "{tag}: field {name} is a String: {field:?}");
    }

    let recipe = drop_recipe(tag, &planned, "outer");
    let RecKind::Struct { fields, .. } = &recipe.kind else {
        panic!("{tag}: Outer is released by a struct recipe: {recipe:?}")
    };
    let names: Vec<&str> = fields.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["inner", "grid"], "{tag}: Outer lists its nested struct and array, not its plain tag");
    assert!(
        matches!(&fields[0].1.kind, RecKind::Struct { ty, .. } if *ty == Ty::struct_("Two")),
        "{tag}: the nested struct field uses the Two recipe: {:?}",
        fields[0].1
    );

    let body = planned.declared(tag, "main");
    assert!(
        !body.all_ops().any(|(_, op)| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "plain"))),
        "{tag}: a struct with no owned field is never released"
    );
}

/// Flattens a chain of fixed-array recipes into its extents and leaf.
fn flatten_fixed(recipe: &Rec) -> (Vec<usize>, Option<&Rec>) {
    let mut extents = Vec::new();
    let mut current = recipe;
    loop {
        match &current.kind {
            RecKind::Fixed { extents: level, element, .. } => {
                extents.extend(level.iter().copied());
                match element {
                    Some(element) => current = &**element,
                    None => return (extents, None),
                }
            }
            _ => return (extents, Some(current)),
        }
    }
}

/// A nested fixed array of `String` is released by a fixed-array recipe with
/// its declared type and its extents in declaration order over the string
/// leaf.
#[test]
fn should_describe_a_nested_fixed_array_with_its_extents() {
    let tag = "recipes-fixed";
    let planned = plan_program(tag, RECIPES);
    let recipe = drop_recipe(tag, &planned, "grid");
    let RecKind::Fixed { ty, .. } = &recipe.kind else {
        panic!("{tag}: String[2][3] is released by a fixed-array recipe: {recipe:?}")
    };
    assert_eq!(*ty, Ty::array(string_ty(), vec![Some(2), Some(3)]), "{tag}: the fixed-array recipe's type");
    let (extents, leaf) = flatten_fixed(&recipe);
    assert_eq!(extents, [2, 3], "{tag}: the extents in declaration order");
    assert!(leaf.is_some_and(is_builtin_string), "{tag}: the element is a String: {leaf:?}");
}

/// A growable array of owned elements has an element recipe and no inline
/// expression form; a growable array of integers has no element recipe and
/// has an expression form.
#[test]
fn should_describe_growable_arrays_with_and_without_element_recipes() {
    let tag = "recipes-growable";
    let planned = plan_program(tag, RECIPES);
    let names = drop_recipe(tag, &planned, "names");
    let RecKind::Growable { ty, element } = &names.kind else {
        panic!("{tag}: Array<String> is released by a growable recipe: {names:?}")
    };
    assert_eq!(*ty, Ty::struct_with("Array", vec![string_ty()]), "{tag}: the growable recipe's type");
    assert!(
        element.as_deref().is_some_and(is_builtin_string),
        "{tag}: Array<String> releases each element as a String: {element:?}"
    );
    assert!(!names.expression, "{tag}: owned elements have no inline expression form");

    let nums = drop_recipe(tag, &planned, "nums");
    let RecKind::Growable { ty, element } = &nums.kind else {
        panic!("{tag}: Array<i32> is released by a growable recipe: {nums:?}")
    };
    assert_eq!(*ty, Ty::struct_with("Array", vec![Ty::i32_ty()]), "{tag}: the growable recipe's type");
    assert!(element.is_none(), "{tag}: integer elements need no release: {element:?}");
    assert!(nums.expression, "{tag}: a buffer with no element work has an inline expression form");
}

/// A box is released by a box recipe whose element is the pointee's recipe.
#[test]
fn should_describe_a_box_with_its_element_recipe() {
    let tag = "recipes-box";
    let planned = plan_program(tag, RECIPES);
    let recipe = drop_recipe(tag, &planned, "boxed");
    let RecKind::Box(element) = &recipe.kind else {
        panic!("{tag}: Box<String> is released by a box recipe: {recipe:?}")
    };
    assert!(
        element.as_deref().is_some_and(is_builtin_string),
        "{tag}: the boxed String is released by the built-in deleter: {element:?}"
    );
}

/// A module whose two handles have deleters with similar spellings: one an
/// ordinary Clorraine function, one a foreign function.
const TOK_MODULE: &str = r#"module probe.tok;

export handle Tok freedBy releaseTok;
export handle Raw freedBy release_tok;

ffi probetok {
    func probe_tok_alloc(id: u32): Tok;
    func probe_tok_free(take t: Tok): void;
    func probe_raw_alloc(id: u32): Raw;
    func release_tok(take r: Raw): void;
}

export func tok(id: u32): Tok {
    return probe_tok_alloc(id);
}

export func rawOf(id: u32): Raw {
    return probe_raw_alloc(id);
}

export func releaseTok(take t: Tok): void {
    probe_tok_free(take t);
}
"#;

/// A program that owns one handle of each kind.
const DELETERS: &str = r#"module spec.actions.deleters;

import { Tok, Raw, tok, rawOf } from probe.tok;

func main(): i32 {
    let t: Tok = tok(1);
    let r: Raw = rawOf(2);
    return 0;
}
"#;

/// A handle freed by a Clorraine function and a handle freed by a foreign
/// function with a similar spelling resolve to distinct native and foreign
/// targets.
#[test]
fn should_resolve_native_and_ffi_deleters_with_similar_spellings_to_distinct_targets() {
    let tag = "recipes-deleters";
    let planned = plan_files(tag, &[("main.clo", DELETERS), ("tok.clo", TOK_MODULE)], false);
    let tok = drop_recipe(tag, &planned, "t");
    assert!(
        matches!(&tok.kind, RecKind::Handle(Del::Native { module, name }) if module == "probe.tok" && name == "releaseTok"),
        "{tag}: Tok is released by the native probe.tok.releaseTok: {tok:?}"
    );
    let raw = drop_recipe(tag, &planned, "r");
    assert!(
        matches!(&raw.kind, RecKind::Handle(Del::Ffi { name }) if name == "release_tok"),
        "{tag}: Raw is released by the foreign release_tok: {raw:?}"
    );
}

/// Every struct and fixed-array recipe reachable from a release, with its
/// path for messages.
fn aggregate_recipes(planned: &Planned) -> Vec<(String, Rec)> {
    fn walk(path: String, recipe: &Rec, out: &mut Vec<(String, Rec)>) {
        match &recipe.kind {
            RecKind::Struct { fields, .. } => {
                out.push((path.clone(), recipe.clone()));
                for (name, field) in fields {
                    walk(format!("{path}.{name}"), field, out);
                }
            }
            RecKind::Fixed { element, .. } => {
                out.push((path.clone(), recipe.clone()));
                if let Some(element) = element {
                    walk(format!("{path}[]"), element, out);
                }
            }
            RecKind::Box(Some(element)) | RecKind::Growable { element: Some(element), .. } => {
                walk(format!("{path}*"), element, out)
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for body in &planned.bodies {
        for (site, op) in body.all_ops() {
            if let Op::Release { recipe, .. } | Op::ReleaseSaved { recipe, .. } = op {
                walk(format!("{:?}@{site:?}", body.kind), recipe, &mut out);
            }
        }
    }
    out
}

/// With forced helpers every droppable struct and fixed array is released
/// through a helper, so the small owning struct switches from inline release
/// to its helper.
#[test]
fn should_give_every_struct_and_fixed_array_a_helper_when_forced() {
    let tag = "helpers-every";
    let planned = plan_files(tag, &[("recipes.clo", RECIPES)], true);
    let aggregates = aggregate_recipes(&planned);
    assert!(!aggregates.is_empty(), "{tag}: the program releases structs and fixed arrays");
    for (path, recipe) in &aggregates {
        let family = if matches!(recipe.kind, RecKind::Struct { .. }) { Family::Struct } else { Family::Array };
        assert!(
            matches!(&recipe.helper, Some((helper_family, _)) if *helper_family == family),
            "{tag}: {path} is released through a {family:?} helper when forced: {recipe:?}"
        );
    }
    let two = drop_recipe(tag, &planned, "two");
    assert_eq!(two.helper, Some((Family::Struct, "Two".to_owned())), "{tag}: the forced Two helper");

    // An inline drop follows up to 32 nested fields, so the ordinary mode
    // releases the shallow Two in place.
    let ordinary = plan_files("helpers-inline", &[("recipes.clo", RECIPES)], false);
    let two = drop_recipe("helpers-inline", &ordinary, "two");
    assert_eq!(two.helper, None, "helpers-inline: the ordinary Two is released inline");
}

// ---------------------------------------------------------------------------
// The drop helpers in the emitted C.
// ---------------------------------------------------------------------------

/// How long one compiler run may take.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(120);

/// A scratch directory under the repository's build tree that removes
/// itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the repository root").to_path_buf();
        let path = root.join("build").join("tmp").join(format!("clc-helpers-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Compiles `text` for the host profile in one helper mode with the built
/// `clc` and returns the emitted C.
fn emit_c(tag: &str, text: &str, forced: bool) -> String {
    let scratch = ScratchDir::new(tag);
    let source = scratch.path.join("main.clo");
    let out = scratch.path.join("out.c");
    std::fs::write(&source, text).expect("write the program");
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command.args(["--profile", "host", "-o"]).arg(&out).arg(&source).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    if forced {
        command.env("CLORRAINE_FORCE_DROP_HELPERS", "1");
    } else {
        command.env_remove("CLORRAINE_FORCE_DROP_HELPERS");
    }
    let mut child = command.spawn().unwrap_or_else(|err| panic!("{tag}: cannot start clc: {err}"));
    let deadline = Instant::now() + COMPILE_TIMEOUT;
    while child.try_wait().expect("wait for clc").is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("{tag}: clc did not finish within {COMPILE_TIMEOUT:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().expect("collect clc");
    assert!(output.status.success(), "{tag}: the program compiles:\n{}", String::from_utf8_lossy(&output.stderr));
    std::fs::read_to_string(&out).unwrap_or_else(|err| panic!("{tag}: read the emitted C: {err}"))
}

/// A generated drop-helper family, by the prefix the emitted C gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HelperKind {
    /// A struct helper, `cl_drop__<key>`.
    Struct,
    /// A fixed-array helper, `cl_drop_arr__<key>`.
    Array,
    /// A box helper, `cl_box_drop__<key>`.
    Box,
}

/// The helper prefixes, longest first so a prefix match is unambiguous.
const HELPER_PREFIXES: [(&str, HelperKind); 3] =
    [("cl_drop_arr__", HelperKind::Array), ("cl_box_drop__", HelperKind::Box), ("cl_drop__", HelperKind::Struct)];

/// One helper the emitted C defines: its family, its key split into the
/// type's words (`Labeled__String` gives `Labeled`, `String`), and how often
/// it is called outside its own body.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Helper {
    kind: HelperKind,
    words: Vec<String>,
    name: String,
}

/// The drop helpers `c` defines, each with the number of calls to it from
/// outside its own body.
fn helper_inventory(c: &str) -> Vec<(Helper, usize)> {
    let lines: Vec<&str> = c.lines().collect();
    let mut helpers: Vec<(Helper, usize, usize)> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("static inline ") else { continue };
        if line.trim_end().ends_with(';') {
            continue;
        }
        let Some(name) = rest.split_whitespace().nth(1).and_then(|word| word.split('(').next()) else { continue };
        let Some((prefix, kind)) = HELPER_PREFIXES.iter().find(|(prefix, _)| name.starts_with(prefix)) else { continue };
        let end = (at..lines.len()).find(|&index| lines[index] == "}").unwrap_or(lines.len() - 1);
        let words = name[prefix.len()..].split('_').filter(|word| !word.is_empty()).map(str::to_owned).collect();
        helpers.push((Helper { kind: *kind, words, name: name.to_owned() }, at, end));
    }
    helpers
        .iter()
        .map(|(helper, start, end)| {
            // Calls are uses outside the helper's own body, its definition
            // line and its prototype.
            let call = format!("{}(", helper.name);
            let calls = lines
                .iter()
                .enumerate()
                .filter(|(index, line)| (*index < *start || *index > *end) && !line.starts_with("static inline "))
                .map(|(_, line)| line.matches(call.as_str()).count())
                .sum();
            (helper.clone(), calls)
        })
        .collect()
}

/// An expected helper: its family and the words of the type it releases.
fn expect(kind: HelperKind, words: &[&str]) -> (HelperKind, Vec<String>) {
    (kind, words.iter().map(|word| (*word).to_owned()).collect())
}

/// The families and type words of `inventory`'s helpers of `kinds`, sorted.
fn kinds_and_words(inventory: &[(Helper, usize)], kinds: &[HelperKind]) -> Vec<(HelperKind, Vec<String>)> {
    let mut found: Vec<(HelperKind, Vec<String>)> =
        inventory.iter().filter(|(helper, _)| kinds.contains(&helper.kind)).map(|(helper, _)| (helper.kind, helper.words.clone())).collect();
    found.sort();
    found
}

/// The inventory problems of `c` against the expected struct and array
/// helpers and the expected box helpers: a missing or an extra helper, and a
/// struct or array helper nothing calls.
fn inventory_errors(c: &str, aggregates: &[(HelperKind, Vec<String>)], boxes: &[(HelperKind, Vec<String>)]) -> Vec<String> {
    let inventory = helper_inventory(c);
    let mut errors = Vec::new();
    for (kinds, expected) in [(&[HelperKind::Struct, HelperKind::Array][..], aggregates), (&[HelperKind::Box][..], boxes)] {
        let mut want = expected.to_vec();
        want.sort();
        let got = kinds_and_words(&inventory, kinds);
        for missing in want.iter().filter(|entry| !got.contains(entry)) {
            errors.push(format!("missing helper {missing:?}"));
        }
        for extra in got.iter().filter(|entry| !want.contains(entry)) {
            errors.push(format!("extra helper {extra:?}"));
        }
        if errors.is_empty() && got.len() != want.len() {
            errors.push(format!("helper counts differ: {got:?} and {want:?}"));
        }
    }
    for (helper, calls) in &inventory {
        if helper.kind != HelperKind::Box && *calls == 0 {
            errors.push(format!("{} is defined but never called", helper.name));
        }
    }
    errors
}

/// A program that releases every kind of owner: shallow structs with owned
/// fields, a struct with no owned field, a struct holding a handle, a
/// generic struct at an owning and a copyable instance, a struct holding a
/// growable array, fixed arrays of strings, integers and handle holders, a
/// fixed-array field, and boxes of a string and of a struct.
const INVENTORY: &str = r#"module spec.helpers.inventory;

import { println } from std.io;
import { String, stringOf } from std.text;
import { Array, arrayNew, push, Box, boxNew } from std.mem;

handle Tok freedBy freeTok;

ffi probeinv {
    func probe_tok_new(id: i32): Tok;
    func probe_tok_free(take t: Tok): void;
}

func freeTok(take t: Tok): void {
    probe_tok_free(take t);
}

struct Two { first: String; count: i32; second: String; }
struct Plain { x: i32; y: i32; }
struct Outer { inner: Two; row: String[3]; tag: i32; }
struct Holder { t: Tok; n: i32; }
struct Labeled<U> { label: String; extra: U; }
struct Bag { names: Array<String>; }

func main(): i32 {
    let two: Two = Two { first: stringOf("a"), count: 1, second: stringOf("b") };
    let plain: Plain = Plain { x: 1, y: 2 };
    let outer: Outer = Outer { inner: Two { first: stringOf("g"), count: 2, second: stringOf("h") }, row: [stringOf("r"), stringOf("s"), stringOf("t")], tag: 3 };
    let holder: Holder = Holder { t: probe_tok_new(1), n: 4 };
    let li: Labeled<i32> = Labeled<i32> { label: stringOf("i"), extra: 5 };
    let ls: Labeled<String> = Labeled<String> { label: stringOf("s"), extra: stringOf("x") };
    let pair: String[2] = [stringOf("p"), stringOf("q")];
    let nums: i32[4] = [1, 2, 3, 4];
    let holders: Holder[2] = [Holder { t: probe_tok_new(2), n: 1 }, Holder { t: probe_tok_new(3), n: 2 }];
    let boxed: Box<String> = boxNew<String>(stringOf("box"));
    let boxedTwo: Box<Two> = boxNew<Two>(Two { first: stringOf("c"), count: 3, second: stringOf("d") });
    let bag: Bag = Bag { names: arrayNew<String>() };
    push<String>(bag.names, stringOf("n"));
    println(two.first);
    return plain.x + outer.tag + holder.n + li.extra + nums[0] - 13 + two.count;
}
"#;

/// A program whose owners reach aggregates through a growable array of
/// structs, a fixed-array field, a fixed array of structs and a box of a
/// fixed array.
const GROWABLE: &str = r#"module spec.helpers.growable;

import { String, stringOf } from std.text;
import { Array, arrayNew, push, Box, boxNew } from std.mem;

struct Two { first: String; second: String; }
struct Big { xs: String[8]; }

func big(): Big {
    return Big { xs: [stringOf("a"), stringOf("b"), stringOf("c"), stringOf("d"), stringOf("e"), stringOf("f"), stringOf("g"), stringOf("h")] };
}

func main(): i32 {
    let twos: Array<Two> = arrayNew<Two>();
    push<Two>(twos, Two { first: stringOf("a"), second: stringOf("b") });
    let boxedRow: Box<String[2]> = boxNew<String[2]>([stringOf("c"), stringOf("d")]);
    let bigs: Big[3] = [big(), big(), big()];
    return i32(len(bigs[0].xs[0])) - 1;
}
"#;

/// With forced helpers the emitted C defines exactly one helper for each
/// droppable struct and fixed array the program releases, reached through
/// locals, fields, box elements and growable elements, including both
/// instances of a generic struct and a struct that holds only a handle, and
/// none for a struct or array that owns nothing. Without them, nothing nests
/// past 32 fields, so no struct or array helper is defined. Each box element
/// type has its box helper in both modes, and every struct or array helper
/// is called.
#[test]
fn should_emit_the_helper_inventory_the_program_text_gives_in_both_modes() {
    use HelperKind::{Array, Box, Struct};
    let cases = [
        (
            "helpers-inventory",
            INVENTORY,
            vec![
                expect(Struct, &["Two"]),
                expect(Struct, &["Outer"]),
                expect(Struct, &["Holder"]),
                expect(Struct, &["Labeled", "i32"]),
                expect(Struct, &["Labeled", "String"]),
                expect(Struct, &["Bag"]),
                expect(Array, &["arr2", "String"]),
                expect(Array, &["arr3", "String"]),
                expect(Array, &["arr2", "Holder"]),
            ],
            vec![expect(Box, &["String"]), expect(Box, &["Two"])],
        ),
        (
            "helpers-growable",
            GROWABLE,
            vec![
                expect(Struct, &["Two"]),
                expect(Struct, &["Big"]),
                expect(Array, &["arr8", "String"]),
                expect(Array, &["arr3", "Big"]),
                expect(Array, &["arr2", "String"]),
            ],
            vec![expect(Box, &["arr2", "String"])],
        ),
    ];
    for (tag, text, aggregates, boxes) in cases {
        let forced = emit_c(tag, text, true);
        let errors = inventory_errors(&forced, &aggregates, &boxes);
        assert!(errors.is_empty(), "{tag} (forced helpers): {errors:?}");
        let ordinary = emit_c(tag, text, false);
        let errors = inventory_errors(&ordinary, &[], &boxes);
        assert!(errors.is_empty(), "{tag} (ordinary): {errors:?}");
    }
}

/// A chain of `depth` structs, each holding the next, ending in one string
/// field, released from a local of the outermost.
fn chain(depth: usize) -> String {
    let mut text = format!("module spec.helpers.chain{depth};\nimport {{ String, stringOf }} from std.text;\nstruct C0 {{ s: String; }}\n");
    for level in 1..=depth {
        text.push_str(&format!("struct C{level} {{ inner: C{}; }}\n", level - 1));
    }
    text.push_str("func mk0(): C0 { return C0 { s: stringOf(\"x\") }; }\n");
    for level in 1..=depth {
        text.push_str(&format!("func mk{level}(): C{level} {{ return C{level} {{ inner: mk{}() }}; }}\n", level - 1));
    }
    text.push_str(&format!("func main(): i32 {{\n    let top: C{depth} = mk{depth}();\n    return 0;\n}}\n"));
    text
}

/// In the ordinary mode an inline drop follows at most 32 nested fields
/// before it calls a helper: a chain of 20 needs none, and every helper the
/// chains of 40 and 70 get is one of the chain's structs and is called, and
/// no inline run from the released local or a helper to the next helper's
/// call or the string leaf follows more than 32 nested fields. With forced
/// helpers every struct of the chain has one.
#[test]
fn should_break_only_deep_inline_drops_into_helpers_in_the_ordinary_mode() {
    for depth in [20usize, 40, 70] {
        let tag = format!("helpers-chain-{depth}");
        let text = chain(depth);
        let forced = emit_c(&tag, &text, true);
        let every: Vec<(HelperKind, Vec<String>)> = (0..=depth).map(|level| (HelperKind::Struct, vec![format!("C{level}")])).collect();
        let errors = inventory_errors(&forced, &every, &[]);
        assert!(errors.is_empty(), "{tag} (forced helpers): {errors:?}");

        let ordinary = emit_c(&tag, &text, false);
        let inventory = helper_inventory(&ordinary);
        let mut levels: Vec<usize> = Vec::new();
        for (helper, calls) in &inventory {
            assert_eq!(helper.kind, HelperKind::Struct, "{tag}: only struct helpers: {}", helper.name);
            assert!(*calls > 0, "{tag}: {} is called", helper.name);
            let level = helper.words.first().and_then(|word| word.strip_prefix('C')).and_then(|n| n.parse().ok());
            levels.push(level.unwrap_or_else(|| panic!("{tag}: {} is a chain struct", helper.name)));
        }
        levels.sort_unstable();
        levels.dedup();
        assert_eq!(levels.len(), inventory.len(), "{tag}: one helper per struct: {levels:?}");
        // The released local and each helper start an inline run that ends
        // at the next helper's call or at the string below C0: at most 32
        // nested fields, then the call or the string.
        let mut cuts: Vec<i64> = vec![depth as i64];
        cuts.extend(levels.iter().rev().map(|level| *level as i64));
        cuts.push(-1);
        cuts.dedup();
        for pair in cuts.windows(2) {
            assert!(pair[0] - pair[1] <= 33, "{tag}: an inline run from level {} to {} follows more than 32 nested fields: {levels:?}", pair[0], pair[1]);
        }
        if depth <= 32 {
            assert!(levels.is_empty(), "{tag}: a chain of {depth} is released inline: {levels:?}");
        }
    }
}

/// The inventory check fails when a helper the program text calls for is
/// missing from the emitted C and when the C defines one it does not call
/// for.
#[test]
fn should_reject_a_missing_or_an_extra_helper() {
    use HelperKind::{Array, Box, Struct};
    let tag = "helpers-mutation";
    let c = emit_c(tag, GROWABLE, true);
    let aggregates = [
        expect(Struct, &["Two"]),
        expect(Struct, &["Big"]),
        expect(Array, &["arr8", "String"]),
        expect(Array, &["arr3", "Big"]),
        expect(Array, &["arr2", "String"]),
    ];
    let boxes = [expect(Box, &["arr2", "String"])];
    assert_eq!(inventory_errors(&c, &aggregates, &boxes), Vec::<String>::new(), "{tag}: the real C passes");

    // A dropped helper: the definition of the Big helper renamed away.
    let dropped = c.replacen("static inline int cl_drop__Big(ClBig *__cl_p)\n", "static inline int cl_gone__Big(ClBig *__cl_p)\n", 1);
    assert_ne!(dropped, c, "{tag}: the Big helper definition is found");
    let errors = inventory_errors(&dropped, &aggregates, &boxes);
    assert!(errors.iter().any(|error| error.contains("missing helper") && error.contains("Big")), "{tag}: a dropped helper is reported: {errors:?}");

    // An extra helper: a struct helper for a type the program does not
    // release, defined and called.
    let extra = format!("{c}\nstatic inline int cl_drop__Plain(int *__cl_p)\n{{\n    return *__cl_p;\n}}\nstatic int cl_use_plain(int *p) {{ return cl_drop__Plain(p); }}\n");
    let errors = inventory_errors(&extra, &aggregates, &boxes);
    assert!(errors.iter().any(|error| error.contains("extra helper") && error.contains("Plain")), "{tag}: an extra helper is reported: {errors:?}");

    // A helper nothing calls.
    let unused = format!("{c}\nstatic inline int cl_drop__Lonely(int *__cl_p)\n{{\n    return *__cl_p;\n}}\n");
    let errors = inventory_errors(&unused, &aggregates, &boxes);
    assert!(errors.iter().any(|error| error.contains("cl_drop__Lonely is defined but never called")), "{tag}: an uncalled helper is reported: {errors:?}");
}

// ---------------------------------------------------------------------------
// A release whose concrete type is unresolved.
// ---------------------------------------------------------------------------

/// A program with one empty function the hand-built graphs replace.
const CONTRIVED: &str = r#"module spec.actions.contrived;

func probe_unresolved(): void {
}

func main(): i32 {
    probe_unresolved();
    return 0;
}
"#;

/// The module the contrived program declares.
const CONTRIVED_MODULE: &str = "spec.actions.contrived";

/// Where the hand-built release sits.
#[derive(Clone, Copy, Debug)]
enum ReleaseAt {
    /// A statement release of the temporary.
    Statement,
    /// A release carried by the return.
    Terminator,
}

/// A graph for `probe_unresolved` whose only temporary has type `ty` and is
/// released at `at`.
fn release_graph(ty: Ty, at: ReleaseAt) -> Function {
    let mut builder = Builder::new("probe_unresolved", Vec::new(), Ty::void());
    builder.add_scope(None, false, Span::default());
    let temp = builder.add_temp(ty.clone());
    let release = Release { target: ReleaseTarget::Temp(temp), ty };
    match at {
        ReleaseAt::Statement => {
            builder.emit(Statement::ReleaseTemp(release));
            builder.terminate(Terminator::Return { value: None, releases: Vec::new() });
        }
        ReleaseAt::Terminator => {
            builder.terminate(Terminator::Return { value: None, releases: vec![release] });
        }
    }
    let mut function = builder.finish();
    function.module = CONTRIVED_MODULE.to_owned();
    function
}

/// Plans the contrived program with `probe_unresolved` replaced by `graph`.
fn plan_contrived(tag: &str, graph: Function) -> Result<Planned, (String, Option<OperandSite>, String)> {
    plan_with(tag, &[("contrived.clo", CONTRIVED)], false, move |ownership| {
        let at = ownership
            .functions
            .iter()
            .position(|function| function.name == "probe_unresolved" && function.lambda_site.is_none())
            .expect("the lowered probe_unresolved");
        ownership.functions[at] = graph;
    })
}

/// The site of the hand-built release.
fn release_site(at: ReleaseAt) -> OperandSite {
    match at {
        ReleaseAt::Statement => root(0, Position::Statement(0)),
        ReleaseAt::Terminator => root(0, Position::Terminator),
    }
}

/// Planning a release whose type is unresolved fails naming the function and
/// the site; the same graph with a `String` temporary plans a release by the
/// built-in string deleter at that site.
fn check_unresolved_release(tag: &str, at: ReleaseAt) {
    let site = release_site(at);
    match plan_contrived(tag, release_graph(Ty::unknown(), at)) {
        Ok(planned) => {
            let body = planned.declared(tag, "probe_unresolved");
            panic!(
                "{tag}: a release with an unresolved type must stop planning; planned {:?}",
                body.entry(&site)
            )
        }
        Err((function, error_site, message)) => {
            assert!(function.contains("probe_unresolved"), "{tag}: the error names the function: {function}: {message}");
            assert_eq!(error_site.as_ref(), Some(&site), "{tag}: the error names the site: {message}");
            assert!(message.contains("probe_unresolved"), "{tag}: the message names the function: {message}");
        }
    }

    let planned = plan_contrived(tag, release_graph(string_ty(), at))
        .unwrap_or_else(|(function, site, message)| panic!("{tag}: a resolved release plans: {function} {site:?} {message}"));
    check_invariants(tag, &planned);
    let body = planned.declared(tag, "probe_unresolved");
    let ops = body.at(tag, &site);
    let releases: Vec<&Op> = ops.iter().filter(|op| op.releases()).collect();
    assert_eq!(releases.len(), 1, "{tag}: the resolved temporary is released once: {ops:?}");
    assert!(
        matches!(releases[0], Op::Release { target, recipe } if target.shape == Shape::Temp(0) && is_builtin_string(recipe)),
        "{tag}: the resolved temporary is released by the built-in string deleter: {ops:?}"
    );
}

/// A statement release of a temporary whose type is unresolved stops
/// planning with an error naming the function and the statement.
#[test]
fn should_reject_an_unresolved_statement_release_naming_the_function_and_the_site() {
    check_unresolved_release("unresolved-statement", ReleaseAt::Statement);
}

/// A return-carried release of a temporary whose type is unresolved stops
/// planning with an error naming the function and the terminator.
#[test]
fn should_reject_an_unresolved_return_release_naming_the_function_and_the_site() {
    check_unresolved_release("unresolved-return", ReleaseAt::Terminator);
}
