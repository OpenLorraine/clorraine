//! Specification tests for the planned ownership operations of stores whose
//! source may alias the destination, owned conditional stores, refills,
//! fixed-array stores and the copy controls of every storage path.
//!
//! Before any C is written the front end plans, for each concrete body, the
//! ordered ownership operations at every statement, terminator and nested
//! materialization. This suite checks the store shapes where the order
//! matters most:
//!
//! - a transfer whose source may be the destination through a run-time index
//!   is guarded by an address comparison before anything is released or
//!   emptied, so a self-transfer keeps its owner;
//! - an owned conditional store saves the old value, stores, and releases the
//!   save; each leaf arm is planned on its own: an arm that names the
//!   destination restores it and empties the duplicate save, an arm that may
//!   be the destination through an address restores it only when the
//!   addresses match, and any other arm transfers and empties only its own
//!   source;
//! - a `take` of part of the destination inside a conditional marks the
//!   consumed range, and the same conditional without the take does not;
//! - a carrier refilled in a loop releases at most its one previous occupant,
//!   before the fill, and an adopting carrier releases nothing;
//! - fixed-array conditionals, self-reading fixed-array stores, fresh
//!   fixed-array call results and copy fixed-array call results;
//! - a pointer store whose right side may read the pointee indirectly saves
//!   the old pointee through the store;
//! - parameter, field, captured and foreign-call paths at integer and view
//!   types plan no release, emptying or save, each paired with an owning
//!   control that does.
//!
//! Every planned program is also checked for the plan-wide invariants: sites
//! listed once in site order each with an entry, no work standing alone, save
//! slots numbered from zero within a site, no release, emptying or save of
//! storage that owns nothing, and conditional arms listed in source order
//! below their conditional.

use std::collections::{BTreeMap, BTreeSet};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::diag::Severity;
use clc::ir::actions::{self, ActionPlan, ArmEntry, Deleter, Operation, RecipeId, RecipeKind, Target};
use clc::ir::concrete::{self, for_each_operand, ConcreteBody, OperandSite, Origin, Position};
use clc::ir::{Function, Place, PlaceBase, Projection, Statement, ValueKind};
use clc::profile::Profile;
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
    /// A lifted lambda.
    Lifted,
}

/// The shape of the recipe a release uses.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Rec {
    /// A handle released by the built-in string deleter.
    BuiltinHandle,
    /// A handle released by any other deleter.
    OtherHandle,
    Box,
    Struct,
    Fixed,
    Growable,
}

/// The storage an operation addresses.
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Place(Place),
    Temp(u32),
    Saved(u64),
    /// The pointee of the value at this operand site.
    Pointee(OperandSite),
}

/// One operation target with its concrete type and ownership, where known.
#[derive(Clone, Debug)]
struct Tgt {
    shape: Shape,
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
    /// True for a release, an emptying or a save: the work a copy never
    /// needs.
    fn is_owner_work(&self) -> bool {
        matches!(self, Op::Release { .. } | Op::ReleaseSaved { .. } | Op::Clear { .. } | Op::SaveOld { .. })
    }

    /// True for an operation that releases storage.
    fn releases(&self) -> bool {
        matches!(self, Op::Release { .. } | Op::ReleaseSaved { .. })
    }
}

/// How a conditional arm is entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Transfer,
    Restore,
    RestoreWhenSameAddress,
}

/// One planned leaf arm of an owned conditional.
#[derive(Clone, Debug)]
struct Arm {
    site: OperandSite,
    entry: Entry,
    ops: Vec<Op>,
}

/// The per-arm plan of one owned conditional.
#[derive(Clone, Debug)]
struct Cond {
    arms: Vec<Arm>,
    consumed_range: bool,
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
    /// The operations at every candidate site and every listed site.
    ops: BTreeMap<OperandSite, Option<Vec<Op>>>,
    /// The conditional plans, keyed by the conditional's own operand site.
    conds: BTreeMap<OperandSite, Cond>,
}

impl PlannedBody {
    /// The operations at `site`; fails the case when the site has no entry.
    fn at(&self, tag: &str, site: &OperandSite) -> &[Op] {
        match self.ops.get(site) {
            Some(Some(ops)) => ops,
            _ => panic!("{tag}: {:?} has no planned entry at {site:?}", self.kind),
        }
    }

    /// The conditional plan at `site`; fails the case when there is none.
    fn cond(&self, tag: &str, site: &OperandSite) -> &Cond {
        self.conds
            .get(site)
            .unwrap_or_else(|| panic!("{tag}: {:?} has no conditional plan at {site:?}; plans: {:?}", self.kind, self.conds.keys()))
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

    /// The site of the `nth` statement (from zero) that writes the place
    /// `is_target` accepts.
    fn nth_write(&self, tag: &str, what: &str, nth: usize, is_target: impl Fn(&Place) -> bool) -> OperandSite {
        let found = self.statements(|statement| writes(statement).is_some_and(&is_target));
        found
            .get(nth)
            .cloned()
            .unwrap_or_else(|| panic!("{tag}: {:?} has no write {nth} of {what}; writes: {found:?}", self.kind))
    }

    /// The site of the one pointer store of the body.
    fn pointer_store(&self, tag: &str) -> OperandSite {
        self.statement(tag, "pointer store", |statement| matches!(statement, Statement::StorePointer { .. }))
    }

    /// Every materialization into a carrier: its site, its carrier and
    /// whether the consumer adopts the carried value.
    fn materializations(&self) -> Vec<(OperandSite, Shape, bool)> {
        let mut found = Vec::new();
        for_each_operand(&self.graph, |site, value| {
            if let ValueKind::Materialize { temp, destination, adopting, .. } = &value.kind {
                let carrier = match (destination, temp) {
                    (Some(place), _) => Shape::Place(place.clone()),
                    (None, Some(temp)) => Shape::Temp(*temp),
                    (None, None) => return,
                };
                found.push((site.clone(), carrier, *adopting));
            }
        });
        found
    }

    /// Every operation of the body with its site, including the operations
    /// of conditional arms.
    fn all_ops(&self) -> Vec<(OperandSite, &Op)> {
        let mut all: Vec<(OperandSite, &Op)> = self
            .ops
            .iter()
            .filter_map(|(site, ops)| ops.as_ref().map(|ops| (site, ops)))
            .flat_map(|(site, ops)| ops.iter().map(move |op| (site.clone(), op)))
            .collect();
        for cond in self.conds.values() {
            for arm in &cond.arms {
                all.extend(arm.ops.iter().map(|op| (arm.site.clone(), op)));
            }
        }
        all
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

    /// The one lifted body with a statement matching `pred`.
    fn lifted(&self, tag: &str, what: &str, pred: impl Fn(&Statement) -> bool) -> &PlannedBody {
        let found: Vec<&PlannedBody> = self
            .bodies
            .iter()
            .filter(|body| body.kind == Kind::Lifted && !body.statements(&pred).is_empty())
            .collect();
        assert_eq!(found.len(), 1, "{tag}: expected one lifted body that {what}");
        found[0]
    }
}

/// The site of a statement or terminator itself.
fn root(block: usize, position: Position) -> OperandSite {
    OperandSite { block, position, path: Vec::new() }
}

/// `site` with `steps` appended to its path.
fn below(site: &OperandSite, steps: &[u32]) -> OperandSite {
    let mut path = site.path.clone();
    path.extend_from_slice(steps);
    OperandSite { block: site.block, position: site.position, path }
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

/// True when `shape` is the field `field` of the plain local `name`.
fn shape_is_field(shape: &Shape, name: &str, field: &str) -> bool {
    matches!(shape, Shape::Place(place)
        if matches!(&place.base, PlaceBase::Local(local) if local == name)
            && place.projections == [Projection::Field(field.to_owned())])
}

/// True when `shape` is the pointee of an operand below the root operand
/// `operand` of the statement at `site`.
fn shape_is_pointee_of(shape: &Shape, site: &OperandSite, operand: u32) -> bool {
    matches!(shape, Shape::Pointee(at)
        if at.block == site.block && at.position == site.position && at.path.first() == Some(&operand))
}

// ---------------------------------------------------------------------------
// Adapting the planner's interface. Every use of the planner's own types is
// in this section.
// ---------------------------------------------------------------------------

/// The shape of the recipe `id` of `plan`.
fn copy_recipe(plan: &ActionPlan, id: RecipeId) -> Rec {
    let recipes = plan.recipes();
    let index = id.index() as usize;
    assert!(index < recipes.len(), "a recipe identifier names a recipe of the plan: {index}");
    #[allow(unreachable_patterns)]
    match &recipes[index].kind {
        RecipeKind::Handle { deleter, .. } => match deleter {
            Deleter::Builtin { .. } => Rec::BuiltinHandle,
            _ => Rec::OtherHandle,
        },
        RecipeKind::Box { .. } => Rec::Box,
        RecipeKind::Struct { .. } => Rec::Struct,
        RecipeKind::FixedArray { .. } => Rec::Fixed,
        RecipeKind::Growable { .. } => Rec::Growable,
        other => panic!("a recipe outside the documented kinds: {other:?}"),
    }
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
        known(slot.unwrap_or_else(|| substitute(&place.ty, self.body.bindings())))
    }

    /// Copies one target, resolving its ownership where it can.
    fn target(&self, target: &Target) -> Tgt {
        #[allow(unreachable_patterns)]
        let (shape, ty) = match target {
            Target::Place(place) => match (&place.base, place.projections.is_empty()) {
                (&PlaceBase::Temp(temp), true) => (Shape::Temp(temp), self.place_type(place)),
                _ => (Shape::Place(place.clone()), self.place_type(place)),
            },
            Target::Temp(temp) => (Shape::Temp(*temp as u32), self.body.temp_types().get(*temp as usize).cloned().and_then(known)),
            Target::Saved(slot) => (Shape::Saved(*slot as u64), None),
            Target::Pointee(site) => (Shape::Pointee(site.clone()), None),
            other => panic!("a target outside the documented kinds: {other:?}"),
        };
        let owning = ty.as_ref().map(|ty| owning(self.table, ty, 0));
        Tgt { shape, owning }
    }

    /// Copies one operation.
    fn op(&self, plan: &ActionPlan, op: &Operation) -> Op {
        #[allow(unreachable_patterns)]
        match op {
            Operation::Release { target, recipe, .. } => {
                Op::Release { target: self.target(target), recipe: copy_recipe(plan, *recipe) }
            }
            Operation::Clear { target, .. } => Op::Clear { target: self.target(target) },
            Operation::SaveOld { slot, target, .. } => Op::SaveOld { slot: *slot as u64, target: self.target(target) },
            Operation::ReleaseSaved { slot, recipe, .. } => {
                Op::ReleaseSaved { slot: *slot as u64, recipe: copy_recipe(plan, *recipe) }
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

    /// Copies a list of operations; a saved slot takes the ownership of the
    /// target saved into it, looked up in `saves` as well as in the list.
    fn ops(&self, plan: &ActionPlan, list: &[Operation], saves: &BTreeMap<u64, Tgt>) -> Vec<Op> {
        let mut copied: Vec<Op> = list.iter().map(|op| self.op(plan, op)).collect();
        let mut saved = saves.clone();
        for op in &copied {
            if let Op::SaveOld { slot, target } = op {
                saved.insert(*slot, target.clone());
            }
        }
        for op in &mut copied {
            if let Op::Release { target, .. } | Op::Clear { target } | Op::Store { target, .. } = op {
                if let Shape::Saved(slot) = target.shape {
                    if let Some(from) = saved.get(&slot) {
                        target.owning = from.owning;
                    }
                }
            }
        }
        copied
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
/// nested operand.
fn candidate_sites(graph: &Function) -> BTreeSet<OperandSite> {
    let mut sites = BTreeSet::new();
    for (block, data) in graph.blocks.iter().enumerate() {
        for index in 0..data.statements.len() {
            sites.insert(root(block, Position::Statement(index)));
        }
        sites.insert(root(block, Position::Terminator));
    }
    for_each_operand(graph, |site, _| {
        sites.insert(site.clone());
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
        Origin::Lifted { .. } => Kind::Lifted,
        _ => panic!("a prepared body has an origin outside the documented kinds"),
    };
    let types = BodyTypes { table, body, graph };
    let listed: Vec<OperandSite> = body_plan.sites().into_iter().cloned().collect();
    let mut sites = candidate_sites(graph);
    sites.extend(listed.iter().cloned());
    let mut ops = BTreeMap::new();
    let mut site_saves: BTreeMap<OperandSite, BTreeMap<u64, Tgt>> = BTreeMap::new();
    for site in &sites {
        let copied = body_plan.operations(site).map(|list| types.ops(plan, list, &BTreeMap::new()));
        if let Some(copied) = &copied {
            let saves: BTreeMap<u64, Tgt> = copied
                .iter()
                .filter_map(|op| match op {
                    Op::SaveOld { slot, target } => Some((*slot, target.clone())),
                    _ => None,
                })
                .collect();
            site_saves.insert(site.clone(), saves);
        }
        ops.insert(site.clone(), copied);
    }
    let mut conds = BTreeMap::new();
    for site in &sites {
        let Some(conditional) = body_plan.conditional(site) else { continue };
        // An arm may name the save slot of the statement that encloses it.
        let enclosing = root(site.block, site.position);
        let saves = site_saves.get(&enclosing).cloned().unwrap_or_default();
        let arms = conditional
            .arms
            .iter()
            .map(|arm| {
                #[allow(unreachable_patterns)]
                let entry = match arm.entry {
                    ArmEntry::Transfer => Entry::Transfer,
                    ArmEntry::Restore => Entry::Restore,
                    ArmEntry::RestoreWhenSameAddress => Entry::RestoreWhenSameAddress,
                    ref other => panic!("an arm entry outside the documented kinds: {other:?}"),
                };
                Arm { site: arm.arm.clone(), entry, ops: types.ops(plan, &arm.operations, &saves) }
            })
            .collect();
        conds.insert(site.clone(), Cond { arms, consumed_range: conditional.consumed_range });
    }
    PlannedBody { kind, key: body.key().map(str::to_owned), graph: graph.clone(), listed, ops, conds }
}

/// Analyzes `files`, prepares the concrete program and plans it in the
/// ordinary helper mode, failing the case on any error.
fn plan_files(tag: &str, files: &[(&str, &str)]) -> Planned {
    let tag = tag.to_owned();
    let files: Vec<SourceFile> =
        files.iter().map(|(path, text)| SourceFile { path: (*path).to_owned(), text: (*text).to_owned() }).collect();
    let checked = tag.clone();
    let planned = clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(Profile::Host, files, Mode::Full, true);
        let errors: Vec<String> = analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect();
        assert!(errors.is_empty(), "{tag}: the program must analyze cleanly; errors: {errors:?}");
        let (sema, ownership) = analysis.typed.as_ref().unwrap_or_else(|| panic!("{tag}: must type-check"));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership)
            .unwrap_or_else(|error| panic!("{tag}: concrete preparation failed: {error}"));
        let plan = actions::plan(loaded, sema, ownership, &program, false)
            .unwrap_or_else(|error| panic!("{tag}: planning failed in {} at {:?}: {error}", error.function, error.site));
        let body_plans = plan.bodies();
        assert_eq!(body_plans.len(), program.bodies().len(), "{tag}: the plan has one body plan per prepared body");
        let bodies = program
            .bodies()
            .iter()
            .zip(body_plans.iter())
            .map(|(body, body_plan)| copy_body_plan(&plan, body_plan, body, &ownership.functions[body.function()], &sema.table))
            .collect();
        Planned { bodies }
    });
    check_invariants(&checked, &planned);
    planned
}

/// Plans one host program.
fn plan_program(tag: &str, text: &str) -> Planned {
    plan_files(tag, &[(&format!("{tag}.clo"), text)])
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
            let ops = body.ops.get(site).and_then(|ops| ops.as_deref());
            let ops = ops.unwrap_or_else(|| panic!("{who}: the listed site {site:?} has an entry"));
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
        for (site, cond) in &body.conds {
            assert!(!cond.arms.is_empty(), "{who}: a conditional plan at {site:?} lists its leaf arms");
            assert!(
                cond.arms.windows(2).all(|pair| pair[0].site < pair[1].site),
                "{who}: the arms of the conditional at {site:?} are listed once each, in source order: {cond:?}"
            );
            for arm in &cond.arms {
                let below_site = arm.site.block == site.block
                    && arm.site.position == site.position
                    && arm.site.path.len() > site.path.len()
                    && arm.site.path.starts_with(&site.path)
                    && arm.site.path[site.path.len()..].iter().all(|step| *step == 1 || *step == 2);
                assert!(below_site, "{who}: the arm {:?} extends its conditional's path {site:?} by then or else steps", arm.site);
                for op in &arm.ops {
                    check_operation(&who, &arm.site, op);
                }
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
                assert_eq!(*slot, introduced.len() as u64, "{who}: slots at {site:?} are numbered from zero in order: {ops:?}");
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

/// A release, emptying or save never addresses storage that owns nothing.
fn check_operation(who: &str, site: &OperandSite, op: &Op) {
    if let Op::Release { target, .. } | Op::Clear { target } | Op::SaveOld { target, .. } = op {
        assert_ne!(target.owning, Some(false), "{who}: {op:?} at {site:?} addresses storage that owns nothing");
    }
}

/// The position of the first operation matching `pred`.
fn position(ops: &[Op], pred: impl Fn(&Op) -> bool) -> Option<usize> {
    ops.iter().position(pred)
}

/// Asserts that a body plans no release, emptying or save anywhere, its
/// conditional arms included.
fn assert_no_owner_work(tag: &str, what: &str, body: &PlannedBody) {
    let work: Vec<(OperandSite, &Op)> = body.all_ops().into_iter().filter(|(_, op)| op.is_owner_work()).collect();
    assert!(work.is_empty(), "{tag}: {what} plans no release, emptying or save: {work:?}");
}

// ---------------------------------------------------------------------------
// Stores whose source may be the destination.
// ---------------------------------------------------------------------------

/// Transfers and conditional stores whose source may alias the destination,
/// each with a copy control.
const ALIAS: &str = r#"module spec.stores.alias;

import { String, stringOf } from std.text;

func viaPointer(p: raw String): String {
    return stringOf("p");
}

func viaInt(p: raw i32): i32 {
    return 7;
}

func elementTransfer(i: i32, j: i32): i32 {
    let xs: String[2] = [stringOf("a"), stringOf("b")];
    unsafe {
        let q: raw String = &xs[j];
        xs[i] = *q;
    }
    return i32(len(xs[0]));
}

func elementTransferCopy(i: i32, j: i32): i32 {
    let ys: i32[2] = [1, 2];
    unsafe {
        let r: raw i32 = &ys[j];
        ys[i] = *r;
    }
    return ys[0];
}

func choose(flag: bool): i32 {
    let s: String = stringOf("a");
    let t: String = stringOf("b");
    s = flag ? s : t;
    return i32(len(s));
}

func chooseNested(a: bool, b: bool): i32 {
    let s: String = stringOf("a");
    let t: String = stringOf("b");
    let u: String = stringOf("c");
    s = a ? s : (b ? t : u);
    return i32(len(s));
}

func chooseInt(flag: bool): i32 {
    let n: i32 = 1;
    let m: i32 = 2;
    n = flag ? n : m;
    return n;
}

func chooseView(flag: bool): i32 {
    let v: str = "a";
    let w: str = "bc";
    v = flag ? v : w;
    return i32(len(v));
}

func elementConditional(flag: bool, i: i32, j: i32): i32 {
    let xs: String[2] = [stringOf("a"), stringOf("b")];
    let t: String = stringOf("t");
    unsafe {
        let q: raw String = &xs[j];
        xs[i] = flag ? *q : t;
    }
    return i32(len(xs[0]));
}

func elementConditionalCopy(flag: bool, i: i32, j: i32): i32 {
    let ys: i32[2] = [1, 2];
    let m: i32 = 3;
    unsafe {
        let r: raw i32 = &ys[j];
        ys[i] = flag ? *r : m;
    }
    return ys[0];
}

func pointerConditional(flag: bool): i32 {
    let s: String = stringOf("a");
    let t: String = stringOf("t");
    unsafe {
        let p: raw String = &s;
        let q: raw String = &s;
        *p = flag ? *q : t;
    }
    return i32(len(s));
}

func pointerConditionalCopy(flag: bool): i32 {
    let n: i32 = 1;
    let m: i32 = 2;
    unsafe {
        let p: raw i32 = &n;
        let q: raw i32 = &n;
        *p = flag ? *q : m;
    }
    return n;
}

func dependentPointer(): i32 {
    let s: String = stringOf("a");
    unsafe {
        let p: raw String = &s;
        let q: raw String = p;
        *p = viaPointer(q);
    }
    return i32(len(s));
}

func dependentPointerCopy(): i32 {
    let n: i32 = 1;
    unsafe {
        let p: raw i32 = &n;
        let q: raw i32 = p;
        *p = viaInt(q);
    }
    return n;
}

func main(): i32 {
    return elementTransfer(0, 1) + elementTransferCopy(0, 1) + choose(true) + chooseNested(false, true)
        + chooseInt(true) + chooseView(false) + elementConditional(true, 0, 1) + elementConditionalCopy(true, 0, 1)
        + pointerConditional(true) + pointerConditionalCopy(true) + dependentPointer() + dependentPointerCopy();
}
"#;

/// An element transfer whose source pointer may address the destination
/// element through a run-time index compares the two addresses before it
/// releases or empties anything: the owner is kept when they match, and only
/// distinct addresses empty the source. The same store of an integer element
/// plans no release, emptying or save.
#[test]
fn should_guard_a_runtime_index_transfer_by_address_before_any_release_or_clear() {
    let tag = "alias-element-transfer";
    let planned = plan_program(tag, ALIAS);
    let body = planned.declared(tag, "elementTransfer");
    let site = body.pointer_store(tag);
    let ops = body.at(tag, &site);
    let guard = position(ops, |op| matches!(op, Op::Compare { .. }))
        .unwrap_or_else(|| panic!("{tag}: xs[i] = *q compares the destination and source addresses: {ops:?}"));
    for (at, op) in ops.iter().enumerate() {
        if matches!(op, Op::Release { .. } | Op::ReleaseSaved { .. } | Op::Clear { .. }) {
            assert!(at > guard, "{tag}: {op:?} runs only behind the address guard, never on the equal path: {ops:?}");
        }
    }
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_pointee_of(&target.shape, &site, 0)))
        .unwrap_or_else(|| panic!("{tag}: xs[i] = *q stores into the addressed element: {ops:?}"));
    assert!(matches!(ops[store], Op::Store { transfer: true, .. }), "{tag}: the store transfers the owned element: {ops:?}");
    assert!(
        ops.iter().any(|op| matches!(op, Op::Clear { target } if shape_is_pointee_of(&target.shape, &site, 1))),
        "{tag}: distinct addresses empty the transferred source: {ops:?}"
    );
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Clear { target } if shape_is_pointee_of(&target.shape, &site, 0))),
        "{tag}: the destination itself is never emptied: {ops:?}"
    );
    assert!(ops.iter().filter(|op| op.releases()).count() <= 1, "{tag}: at most one release of the old element: {ops:?}");

    let copy = planned.declared(tag, "elementTransferCopy");
    assert_no_owner_work(tag, "the integer element transfer", copy);
}

/// An owned conditional store whose arm names its destination saves the old
/// value, stores and releases the save. The arm that names the destination
/// restores it and empties the duplicate save, never the destination; the
/// other arm transfers and empties only its own source. A nested conditional
/// is flattened into its three leaf arms in source order. The same store of
/// an integer or a view plans no release, emptying or save.
#[test]
fn should_save_restore_and_transfer_per_arm_for_an_owned_conditional_store() {
    let tag = "alias-choose";
    let planned = plan_program(tag, ALIAS);
    let body = planned.declared(tag, "choose");
    let site = body.nth_write(tag, "s", 1, |place| is_named(place, "s"));
    let ops = body.at(tag, &site);
    let exact = matches!(
        ops,
        [
            Op::SaveOld { slot: 0, target: saved },
            Op::Store { target: stored, transfer: true },
            Op::ReleaseSaved { slot: 0, recipe: Rec::BuiltinHandle },
        ] if shape_is_named(&saved.shape, "s") && shape_is_named(&stored.shape, "s")
    );
    assert!(exact, "{tag}: s = flag ? s : t is exactly save s, transfer into s, release the save: {ops:?}");

    let value = below(&site, &[0]);
    let cond = body.cond(tag, &value);
    let arms: Vec<&OperandSite> = cond.arms.iter().map(|arm| &arm.site).collect();
    assert_eq!(arms, [&below(&value, &[1]), &below(&value, &[2])], "{tag}: two leaf arms in source order: {cond:?}");

    let restore = &cond.arms[0];
    assert_eq!(restore.entry, Entry::Restore, "{tag}: the arm naming the destination restores it: {restore:?}");
    assert!(
        matches!(restore.ops.last(), Some(Op::Clear { target }) if target.shape == Shape::Saved(0)),
        "{tag}: the restoring arm ends by emptying the duplicate save: {:?}",
        restore.ops
    );
    assert!(
        !restore.ops.iter().any(|op| matches!(op, Op::Clear { target } if shape_is_named(&target.shape, "s"))),
        "{tag}: the restoring arm never empties the destination: {:?}",
        restore.ops
    );
    assert!(!restore.ops.iter().any(Op::releases), "{tag}: the restoring arm releases nothing: {:?}", restore.ops);

    let transfer = &cond.arms[1];
    assert_eq!(transfer.entry, Entry::Transfer, "{tag}: the other arm transfers: {transfer:?}");
    assert_arm_clears_only(tag, transfer, "t");

    let body = planned.declared(tag, "chooseNested");
    let site = body.nth_write(tag, "s", 1, |place| is_named(place, "s"));
    let value = below(&site, &[0]);
    let cond = body.cond(tag, &value);
    let arms: Vec<&OperandSite> = cond.arms.iter().map(|arm| &arm.site).collect();
    assert_eq!(
        arms,
        [&below(&value, &[1]), &below(&value, &[2, 1]), &below(&value, &[2, 2])],
        "{tag}: the nested conditional is flattened into three leaf arms in source order: {cond:?}"
    );
    let entries: Vec<Entry> = cond.arms.iter().map(|arm| arm.entry).collect();
    assert_eq!(entries, [Entry::Restore, Entry::Transfer, Entry::Transfer], "{tag}: the nested arm entries: {cond:?}");
    assert!(
        matches!(cond.arms[0].ops.last(), Some(Op::Clear { target }) if target.shape == Shape::Saved(0)),
        "{tag}: the nested restoring arm empties the duplicate save: {:?}",
        cond.arms[0].ops
    );
    assert_arm_clears_only(tag, &cond.arms[1], "t");
    assert_arm_clears_only(tag, &cond.arms[2], "u");

    for name in ["chooseInt", "chooseView"] {
        assert_no_owner_work(tag, name, planned.declared(tag, name));
    }
}

/// Asserts that a transferring arm empties its own source `name` and
/// nothing else.
fn assert_arm_clears_only(tag: &str, arm: &Arm, name: &str) {
    let clears: Vec<&Op> = arm.ops.iter().filter(|op| matches!(op, Op::Clear { .. })).collect();
    assert!(!clears.is_empty(), "{tag}: the arm at {:?} empties its source {name}: {:?}", arm.site, arm.ops);
    for clear in clears {
        assert!(
            matches!(clear, Op::Clear { target } if shape_is_named(&target.shape, name)),
            "{tag}: the arm at {:?} empties only its own source {name}: {:?}",
            arm.site,
            arm.ops
        );
    }
    assert!(!arm.ops.iter().any(Op::releases), "{tag}: a transferring arm releases nothing: {:?}", arm.ops);
}

/// Asserts that the owned conditional pointer store in `name`, whose first
/// arm reads a pointee that may be the destination, saves the old value
/// through the store; that the pointee arm restores only when the addresses
/// match, beginning with the address comparison; that the fresh arm
/// transfers; and that the integer version `copy` plans no owner work.
fn assert_projected_arm(tag: &str, name: &str, copy: &str) {
    let planned = plan_program(tag, ALIAS);
    let body = planned.declared(tag, name);
    let site = body.pointer_store(tag);
    let ops = body.at(tag, &site);
    let save = position(ops, |op| matches!(op, Op::SaveOld { slot: 0, target } if shape_is_pointee_of(&target.shape, &site, 0)));
    let store = position(ops, |op| matches!(op, Op::Store { target, transfer: true } if shape_is_pointee_of(&target.shape, &site, 0)));
    let release = position(ops, |op| matches!(op, Op::ReleaseSaved { slot: 0, .. }));
    let (Some(save), Some(store), Some(release)) = (save, store, release) else {
        panic!("{tag}: {name} saves the old destination, transfers into it and releases the save: {ops:?}")
    };
    assert!(save < store && store < release, "{tag}: {name} saves, stores, then releases the save: {ops:?}");

    let value = below(&site, &[1]);
    let cond = body.cond(tag, &value);
    let arms: Vec<&OperandSite> = cond.arms.iter().map(|arm| &arm.site).collect();
    assert_eq!(arms, [&below(&value, &[1]), &below(&value, &[2])], "{tag}: {name} has two leaf arms in source order");
    let projected = &cond.arms[0];
    assert_eq!(
        projected.entry,
        Entry::RestoreWhenSameAddress,
        "{tag}: {name}'s pointee arm restores only when it is the destination: {projected:?}"
    );
    assert!(
        matches!(projected.ops.first(), Some(Op::Compare { .. })),
        "{tag}: {name}'s pointee arm begins with the address comparison: {:?}",
        projected.ops
    );
    assert_eq!(cond.arms[1].entry, Entry::Transfer, "{tag}: {name}'s fresh arm transfers: {:?}", cond.arms[1]);
    assert_arm_clears_only(tag, &cond.arms[1], "t");

    assert_no_owner_work(tag, copy, planned.declared(tag, copy));
}

/// An owned conditional store into an element selected by a run-time index,
/// whose arm reads another run-time element through a pointer, restores that
/// arm only when the two elements are the same: the arm begins with the
/// address comparison. The integer element store plans no release, emptying
/// or save.
#[test]
fn should_restore_only_when_the_addresses_match_for_a_projected_element_arm() {
    assert_projected_arm("alias-element-arm", "elementConditional", "elementConditionalCopy");
}

/// An owned conditional store through a pointer, whose arm reads through a
/// second pointer to the same owner, restores that arm only when the two
/// addresses match: the arm begins with the address comparison. The integer
/// pointer store plans no release, emptying or save.
#[test]
fn should_restore_only_when_the_addresses_match_for_a_pointer_conditional_arm() {
    assert_projected_arm("alias-pointer-arm", "pointerConditional", "pointerConditionalCopy");
}

/// A pointer store whose right side may read the old pointee through another
/// pointer saves the old pointee, stores, and releases the save, even though
/// the read is indirect: it never releases the pointee before the new value
/// exists, and it does not take the staged form. The same store of an
/// integer plans no release, emptying or save.
#[test]
fn should_save_the_old_pointee_for_a_pointer_store_with_an_indirect_read() {
    let tag = "alias-dependent-pointer";
    let planned = plan_program(tag, ALIAS);
    let body = planned.declared(tag, "dependentPointer");
    let site = body.pointer_store(tag);
    let ops = body.at(tag, &site);
    let save = position(ops, |op| matches!(op, Op::SaveOld { target, .. } if shape_is_pointee_of(&target.shape, &site, 0)))
        .unwrap_or_else(|| panic!("{tag}: *p = viaPointer(q) saves the old pointee: {ops:?}"));
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_pointee_of(&target.shape, &site, 0)))
        .unwrap_or_else(|| panic!("{tag}: *p = viaPointer(q) stores into the pointee: {ops:?}"));
    let released = position(ops, |op| matches!(op, Op::ReleaseSaved { .. }))
        .unwrap_or_else(|| panic!("{tag}: *p = viaPointer(q) releases the save: {ops:?}"));
    assert!(save < store && store < released, "{tag}: save, store, then release the save: {ops:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Release { target, .. } if shape_is_pointee_of(&target.shape, &site, 0))),
        "{tag}: the pointee is never released directly: {ops:?}"
    );
    assert!(!ops.iter().any(|op| matches!(op, Op::Stage { .. })), "{tag}: a pointer store saves rather than stages: {ops:?}");
    assert_eq!(ops.iter().filter(|op| op.releases()).count(), 1, "{tag}: one release in all: {ops:?}");

    assert_no_owner_work(tag, "the integer pointer store", planned.declared(tag, "dependentPointerCopy"));
}

// ---------------------------------------------------------------------------
// Consumed ranges.
// ---------------------------------------------------------------------------

/// Conditional stores whose condition or arm takes part of the destination,
/// with controls that lend or take nothing of it.
const RANGES: &str = r#"module spec.stores.ranges;

import { String, stringOf } from std.text;

struct Pair { a: String; b: String; }

func eat(take s: String): bool {
    return len(s) > 0;
}

func peek(const s: String): bool {
    return len(s) > 0;
}

func mk(): Pair {
    return Pair { a: stringOf("m"), b: stringOf("n") };
}

func withA(take s: String): Pair {
    return Pair { a: s, b: stringOf("w") };
}

func takenInArm(flag: bool): i32 {
    let h: Pair = mk();
    let other: Pair = mk();
    h = flag ? other : withA(take h.a);
    return i32(len(h.b));
}

func takenInNestedCondition(flag: bool): i32 {
    let h: Pair = mk();
    let other: Pair = mk();
    h = flag ? (eat(take h.a) ? mk() : other) : mk();
    return i32(len(h.b));
}

func lentInCondition(): i32 {
    let h: Pair = mk();
    let other: Pair = mk();
    h = peek(h.a) ? mk() : other;
    return i32(len(h.b));
}

func noTake(flag: bool): i32 {
    let h: Pair = mk();
    let other: Pair = mk();
    h = flag ? other : mk();
    return i32(len(h.b));
}

func main(): i32 {
    return takenInArm(true) + takenInNestedCondition(false) + lentInCondition() + noTake(true);
}
"#;

/// The conditional plan of the one store into `h` after its declaration.
fn store_into_h<'a>(tag: &str, body: &'a PlannedBody) -> &'a Cond {
    let site = body.nth_write(tag, "h", 1, |place| is_named(place, "h"));
    body.cond(tag, &below(&site, &[0]))
}

/// A conditional store whose arm, or whose nested condition, takes part of
/// the destination marks the consumed range, so the taken part is emptied in
/// the save before the save is released. The same conditional that only
/// lends the part, or contains no take at all, marks no range.
#[test]
fn should_mark_the_consumed_range_only_when_a_take_inside_the_conditional_consumes_the_destination() {
    let tag = "ranges";
    let planned = plan_program(tag, RANGES);
    for name in ["takenInArm", "takenInNestedCondition"] {
        let cond = store_into_h(tag, planned.declared(tag, name));
        assert!(cond.consumed_range, "{tag}: {name} takes h.a inside the conditional, so the range is consumed: {cond:?}");
    }
    for name in ["lentInCondition", "noTake"] {
        let cond = store_into_h(tag, planned.declared(tag, name));
        assert!(!cond.consumed_range, "{tag}: {name} consumes nothing of h inside the conditional: {cond:?}");
    }
}

// ---------------------------------------------------------------------------
// Refills.
// ---------------------------------------------------------------------------

/// A carrier refilled on every loop test, and an adopting carrier filled on
/// every loop iteration.
const REFILL: &str = r#"module spec.stores.refill;

import { String, stringOf } from std.text;

struct Pair { a: String; b: String; }

func refilled(n: i32): i32 {
    let i: i32 = 0;
    let total: i32 = 0;
    while (i < n && len(stringOf("x")) > 0) {
        total = total + 1;
        i = i + 1;
    }
    return total;
}

func adopted(n: i32): i32 {
    let i: i32 = 0;
    while (i < n) {
        let s: String = stringOf("y");
        let p: Pair = Pair { a: s, b: stringOf("z") };
        i = i + 1;
    }
    return i;
}

func main(): i32 {
    return refilled(2) + adopted(2);
}
"#;

/// Asserts the fill `what` of `carrier`: it stores into the carrier, and
/// releases the carrier's previous occupant at most `most` times, each
/// before the store.
fn assert_fill(tag: &str, what: &str, ops: &[Op], carrier: &Shape, most: usize) {
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if target.shape == *carrier))
        .unwrap_or_else(|| panic!("{tag}: {what} fills its carrier {carrier:?}: {ops:?}"));
    let releases: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| matches!(op, Op::Release { target, .. } if target.shape == *carrier))
        .map(|(at, _)| at)
        .collect();
    assert!(releases.len() <= most, "{tag}: {what} releases at most {most} previous occupant(s): {ops:?}");
    assert!(releases.iter().all(|at| *at < store), "{tag}: {what} releases the previous occupant before its fill: {ops:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::ReleaseSaved { .. } | Op::SaveOld { .. })),
        "{tag}: {what} saves nothing: {ops:?}"
    );
}

/// A carrier refilled on every loop test releases at most its one previous
/// occupant, before the fill; a carrier whose consumer adopts the value
/// releases none.
#[test]
fn should_release_at_most_one_previous_occupant_per_refill_and_none_for_an_adopting_carrier() {
    let tag = "refill";
    let planned = plan_program(tag, REFILL);

    let body = planned.declared(tag, "refilled");
    let fills: Vec<(OperandSite, Shape, bool)> =
        body.materializations().into_iter().filter(|(_, _, adopting)| !adopting).collect();
    assert!(!fills.is_empty(), "{tag}: the loop test refills a carrier");
    for (site, carrier, _) in &fills {
        assert_fill(tag, &format!("the refill at {site:?}"), body.at(tag, site), carrier, 1);
    }

    let body = planned.declared(tag, "adopted");
    let fills: Vec<(OperandSite, Shape, bool)> =
        body.materializations().into_iter().filter(|(_, _, adopting)| *adopting).collect();
    assert!(!fills.is_empty(), "{tag}: the struct literal adopts a carried value on every iteration");
    for (site, carrier, _) in &fills {
        assert_fill(tag, &format!("the adopting fill at {site:?}"), body.at(tag, site), carrier, 0);
    }
}

// ---------------------------------------------------------------------------
// Reads of the destination through a raw binding.
// ---------------------------------------------------------------------------

/// Element and field stores whose right side reads the destination through a
/// raw pointer, with an integer control and an unrelated destination.
const SELF_READS: &str = r#"module spec.stores.selfreads;

import { String, stringOf } from std.text;

struct Wrap { s: String; }

func mk(): String[2] {
    return [stringOf("a"), stringOf("b")];
}

func elementSelf(): i32 {
    let xs: String[2] = mk();
    unsafe {
        let p: raw String = &xs[1];
        xs[1] = *p;
    }
    return i32(len(xs[1]));
}

func elementSelfCopy(): i32 {
    let ys: i32[2] = [1, 2];
    unsafe {
        let r: raw i32 = &ys[1];
        ys[1] = *r;
    }
    return ys[1];
}

func fieldSelf(): i32 {
    let w: Wrap = Wrap { s: stringOf("w") };
    unsafe {
        let p: raw Wrap = &w;
        w.s = (*p).s;
    }
    return i32(len(w.s));
}

func fieldUnrelated(): i32 {
    let w: Wrap = Wrap { s: stringOf("w") };
    let t: String = stringOf("t");
    unsafe {
        let p: raw Wrap = &w;
        t = (*p).s;
    }
    return i32(len(t));
}

func main(): i32 {
    return elementSelf() + elementSelfCopy() + fieldSelf() + fieldUnrelated();
}
"#;

/// An element replaced by a raw read of a pointee that may be that element
/// saves the old element and stores, then compares the addresses before it
/// empties the pointee or releases the save, so a self-move keeps its value.
/// The same store of an integer element plans no release, emptying or save.
#[test]
fn should_compare_addresses_before_emptying_a_pointee_that_may_be_the_stored_element() {
    let tag = "selfreads-element";
    let planned = plan_program(tag, SELF_READS);
    let body = planned.declared(tag, "elementSelf");
    let site = body.statement(tag, "store into xs[1]", |statement| match statement {
        Statement::StorePointer { .. } => true,
        _ => writes(statement).is_some_and(|place| {
            matches!(&place.base, PlaceBase::Local(name) if name == "xs") && !place.projections.is_empty()
        }),
    });
    // A pointer store's first root operand addresses the destination; any
    // other store's first root operand is the value read.
    let through_pointer = !body.statements(|statement| matches!(statement, Statement::StorePointer { .. })).is_empty();
    let is_target = |shape: &Shape| match shape {
        Shape::Place(place) => {
            matches!(&place.base, PlaceBase::Local(name) if name == "xs") && place.projections == [Projection::Element(Some(1))]
        }
        _ => through_pointer && shape_is_pointee_of(shape, &site, 0),
    };
    assert_save_compare_then_clear(tag, "xs[1] = *p", body.at(tag, &site), is_target, Rec::BuiltinHandle);

    assert_no_owner_work(tag, "the integer element read through a pointer", planned.declared(tag, "elementSelfCopy"));
}

/// A field replaced by a raw read of the same field through a pointer to its
/// struct, spelled `(*p).s`, saves the old field and stores, then compares
/// the addresses before it empties the source or releases the save. The same
/// read into an unrelated local whose address is never taken keeps a form
/// with no save: the old local is released once before the store.
#[test]
fn should_compare_addresses_for_a_field_read_through_a_pointer_to_its_struct() {
    let tag = "selfreads-field";
    let planned = plan_program(tag, SELF_READS);
    let body = planned.declared(tag, "fieldSelf");
    let site = body.statement(tag, "store into w.s", |statement| {
        matches!(writes(statement), Some(place)
            if matches!(&place.base, PlaceBase::Local(name) if name == "w")
                && place.projections == [Projection::Field("s".to_owned())])
    });
    let is_target = |shape: &Shape| shape_is_field(shape, "w", "s");
    assert_save_compare_then_clear(tag, "w.s = (*p).s", body.at(tag, &site), is_target, Rec::BuiltinHandle);

    let body = planned.declared(tag, "fieldUnrelated");
    let site = body.nth_write(tag, "t", 1, |place| is_named(place, "t"));
    let ops = body.at(tag, &site);
    assert!(
        !ops.iter().any(|op| matches!(op, Op::SaveOld { .. } | Op::ReleaseSaved { .. })),
        "{tag}: t = (*p).s into an unrelated local saves nothing: {ops:?}"
    );
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_named(&target.shape, "t")))
        .unwrap_or_else(|| panic!("{tag}: t = (*p).s stores into t: {ops:?}"));
    let releases: Vec<usize> = ops.iter().enumerate().filter(|(_, op)| op.releases()).map(|(at, _)| at).collect();
    assert_eq!(releases.len(), 1, "{tag}: t = (*p).s releases the old t once: {ops:?}");
    assert!(
        matches!(&ops[releases[0]], Op::Release { target, .. } if shape_is_named(&target.shape, "t")),
        "{tag}: the one release is of the old t: {ops:?}"
    );
    assert!(releases[0] < store, "{tag}: the old t is released before the store: {ops:?}");
}

/// Asserts the save form of a store whose source may be the destination
/// through another spelling: the old value is saved and the new one stored,
/// then the addresses are compared before any emptying and before the one
/// release, which releases the save by `recipe`; the source is emptied
/// behind the comparison, and the destination is never released directly.
fn assert_save_compare_then_clear(tag: &str, what: &str, ops: &[Op], is_target: impl Fn(&Shape) -> bool, recipe: Rec) {
    let save = position(ops, |op| matches!(op, Op::SaveOld { target, .. } if is_target(&target.shape)));
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if is_target(&target.shape)));
    let guard = position(ops, |op| matches!(op, Op::Compare { .. }));
    let (Some(save), Some(store), Some(guard)) = (save, store, guard) else {
        panic!("{tag}: {what} saves the old value, stores into the destination and compares addresses: {ops:?}")
    };
    assert!(save < store && store < guard, "{tag}: {what} saves, stores, then compares addresses: {ops:?}");
    let releases: Vec<usize> = ops.iter().enumerate().filter(|(_, op)| op.releases()).map(|(at, _)| at).collect();
    assert_eq!(releases.len(), 1, "{tag}: {what} releases the old value once: {ops:?}");
    assert!(
        matches!(&ops[releases[0]], Op::ReleaseSaved { recipe: released, .. } if *released == recipe),
        "{tag}: {what}'s one release is of the save, by a {recipe:?} recipe: {ops:?}"
    );
    assert!(guard < releases[0], "{tag}: {what} compares addresses before releasing the save: {ops:?}");
    let source_clears: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| matches!(op, Op::Clear { target } if !is_target(&target.shape) && !matches!(target.shape, Shape::Saved(_))))
        .map(|(at, _)| at)
        .collect();
    assert!(!source_clears.is_empty(), "{tag}: {what} empties its read source: {ops:?}");
    for (at, op) in ops.iter().enumerate() {
        if matches!(op, Op::Clear { .. }) {
            assert!(at > guard, "{tag}: {what} empties nothing before the address comparison, {op:?}: {ops:?}");
        }
    }
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Clear { target } if is_target(&target.shape))),
        "{tag}: {what} never empties its destination: {ops:?}"
    );
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Release { target, .. } if is_target(&target.shape))),
        "{tag}: {what} never releases its destination directly: {ops:?}"
    );
}

// ---------------------------------------------------------------------------
// Fixed arrays.
// ---------------------------------------------------------------------------

/// Fixed-array stores: an owned conditional, an array literal that reads the
/// destination through pointers, a raw read of the destination through an
/// alias, a fresh call result, and copy call results through an ordinary
/// call and a closure call.
const ARRAYS: &str = r#"module spec.stores.arrays;

import { String, stringOf } from std.text;

struct Wrap { xs: String[2]; }
struct WrapInt { xs: i32[2]; }

func c(): bool {
    return true;
}

func mk(): String[2] {
    return [stringOf("a"), stringOf("b")];
}

func mk2(): String[2] {
    return [stringOf("c"), stringOf("d")];
}

func four(n: i32): i32[4] {
    return [n, n, n, n];
}

func conditional(): i32 {
    let a: String[2] = mk();
    a = c() ? mk() : mk2();
    return i32(len(a[0]));
}

func swapped(): i32 {
    let a: String[2] = mk();
    unsafe {
        let p: raw String = &a[1];
        let q: raw String = &a[0];
        a = [*p, *q];
    }
    return i32(len(a[0]));
}

func aliased(): i32 {
    let w: Wrap = Wrap { xs: mk() };
    unsafe {
        let p: raw Wrap = &w;
        w.xs = p.xs;
    }
    return i32(len(w.xs[0]));
}

func aliasedCopy(): i32 {
    let w: WrapInt = WrapInt { xs: [1, 2] };
    unsafe {
        let p: raw WrapInt = &w;
        w.xs = p.xs;
    }
    return w.xs[0];
}

func fresh(): i32 {
    let a: String[2] = mk();
    a = mk();
    return i32(len(a[0]));
}

func copies(): i32 {
    let k: i32[4] = four(1);
    let b: i32[4] = four(2);
    b = four(3);
    b = ((n: i32) => four(n))(4);
    k = c() ? four(5) : b;
    return b[0] + k[1];
}

func main(): i32 {
    return conditional() + swapped() + aliased() + aliasedCopy() + fresh() + copies();
}
"#;

/// An owned fixed-array conditional store takes the save form: it saves the
/// old array, transfers the chosen arm, and releases the save, never the
/// live array before the new value exists.
#[test]
fn should_save_the_old_array_for_an_owned_fixed_array_conditional() {
    let tag = "arrays-conditional";
    let planned = plan_program(tag, ARRAYS);
    let body = planned.declared(tag, "conditional");
    let site = body.nth_write(tag, "a", 1, |place| is_named(place, "a"));
    let ops = body.at(tag, &site);
    let save = position(ops, |op| matches!(op, Op::SaveOld { slot: 0, target } if shape_is_named(&target.shape, "a")));
    let store = position(ops, |op| matches!(op, Op::Store { target, transfer: true } if shape_is_named(&target.shape, "a")));
    let release = position(ops, |op| matches!(op, Op::ReleaseSaved { slot: 0, recipe: Rec::Fixed }));
    let (Some(save), Some(store), Some(release)) = (save, store, release) else {
        panic!("{tag}: a = c() ? mk() : mk2() saves a, transfers into a and releases the saved array: {ops:?}")
    };
    assert!(save < store && store < release, "{tag}: save, store, then release the save: {ops:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "a"))),
        "{tag}: the live array is never released directly: {ops:?}"
    );
    assert!(body.conds.contains_key(&below(&site, &[0])), "{tag}: the owned conditional has a per-arm plan");
}

/// An array literal stored over a live fixed array whose elements it may
/// read through pointers is staged first: its elements are evaluated into a
/// stage before the old array is saved, the new value is stored, the stage
/// is emptied, and the saved old array is released once. No address
/// comparison is needed, and the array is never released directly.
#[test]
fn should_stage_an_array_literal_that_may_read_the_destination_before_saving_it() {
    let tag = "arrays-swapped";
    let planned = plan_program(tag, ARRAYS);
    let body = planned.declared(tag, "swapped");
    let site = body.nth_write(tag, "a", 1, |place| is_named(place, "a"));
    let ops = body.at(tag, &site);
    let stage = position(ops, |op| matches!(op, Op::Stage { slot: 0 }));
    let save = position(ops, |op| matches!(op, Op::SaveOld { slot: 1, target } if shape_is_named(&target.shape, "a")));
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_named(&target.shape, "a")));
    let emptied = position(ops, |op| matches!(op, Op::Clear { target } if target.shape == Shape::Saved(0)));
    let release = position(ops, |op| matches!(op, Op::ReleaseSaved { slot: 1, recipe: Rec::Fixed }));
    let (Some(stage), Some(save), Some(store), Some(emptied), Some(release)) = (stage, save, store, emptied, release) else {
        panic!(
            "{tag}: a = [*p, *q] stages the literal, saves the old a, stores into a, empties the stage and releases the saved array: {ops:?}"
        )
    };
    assert!(
        stage < save && save < store && store < emptied && emptied < release,
        "{tag}: stage, save, store, empty the stage, then release the save: {ops:?}"
    );
    assert_eq!(ops.iter().filter(|op| op.releases()).count(), 1, "{tag}: the old array is released once: {ops:?}");
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Compare { .. })),
        "{tag}: a staged literal needs no address comparison: {ops:?}"
    );
    assert!(
        !ops.iter().any(|op| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "a"))),
        "{tag}: the read array is never released directly: {ops:?}"
    );
}

/// A fixed array replaced by a raw read of itself through an alias saves the
/// old array, stores, and compares the source and destination addresses
/// before it empties the read source or releases the save, once: equal
/// addresses keep the moved value, and the array is never released directly.
/// The same store of an integer array plans no release, emptying or save.
#[test]
fn should_compare_addresses_before_releasing_the_save_for_an_aliased_fixed_array_read() {
    let tag = "arrays-aliased";
    let planned = plan_program(tag, ARRAYS);
    let body = planned.declared(tag, "aliased");
    let is_target = |shape: &Shape| shape_is_field(shape, "w", "xs");
    let site = body.statement(tag, "store into w.xs", |statement| {
        matches!(writes(statement), Some(place)
            if matches!(&place.base, PlaceBase::Local(name) if name == "w")
                && place.projections == [Projection::Field("xs".to_owned())])
    });
    let ops = body.at(tag, &site);
    assert_save_compare_then_clear(tag, "w.xs = p.xs", ops, is_target, Rec::Fixed);

    assert_no_owner_work(tag, "the integer array read through an alias", planned.declared(tag, "aliasedCopy"));
}

/// A fresh fixed-array call result stored over a live array is a direct
/// store with no save: the old array is released at most once, before the
/// store into the array itself.
#[test]
fn should_store_a_fresh_fixed_array_call_result_directly_without_a_save() {
    let tag = "arrays-fresh";
    let planned = plan_program(tag, ARRAYS);
    let body = planned.declared(tag, "fresh");
    let site = body.nth_write(tag, "a", 1, |place| is_named(place, "a"));
    let ops = body.at(tag, &site);
    assert!(
        !ops.iter().any(|op| matches!(op, Op::SaveOld { .. } | Op::ReleaseSaved { .. })),
        "{tag}: a = mk() saves nothing: {ops:?}"
    );
    let store = position(ops, |op| matches!(op, Op::Store { target, .. } if shape_is_named(&target.shape, "a")))
        .unwrap_or_else(|| panic!("{tag}: a = mk() stores directly into a: {ops:?}"));
    let releases: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| matches!(op, Op::Release { target, .. } if shape_is_named(&target.shape, "a")))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(releases.len(), 1, "{tag}: the old array is released once: {ops:?}");
    assert!(releases[0] < store, "{tag}: the old array is released before the store: {ops:?}");
    assert!(
        matches!(&ops[releases[0]], Op::Release { recipe: Rec::Fixed, .. }),
        "{tag}: the old array is released by a fixed-array recipe: {ops:?}"
    );
    assert!(!ops.iter().any(|op| matches!(op, Op::Clear { .. })), "{tag}: a fresh result has no source to empty: {ops:?}");
}

/// Integer fixed-array call results, through an ordinary call, a closure
/// call and a conditional, plan no release, emptying or save in the body or
/// in the lifted lambda.
#[test]
fn should_plan_no_release_or_clear_for_copy_fixed_array_call_results() {
    let tag = "arrays-copies";
    let planned = plan_program(tag, ARRAYS);
    let body = planned.declared(tag, "copies");
    let writes_of_b = body.statements(|statement| writes(statement).is_some_and(|place| is_named(place, "b")));
    assert_eq!(writes_of_b.len(), 3, "{tag}: three stores into b: {writes_of_b:?}");
    assert_no_owner_work(tag, "the integer fixed-array stores", body);
    let lifted: Vec<&PlannedBody> = planned.bodies.iter().filter(|body| body.kind == Kind::Lifted).collect();
    assert_eq!(lifted.len(), 1, "{tag}: one lifted lambda");
    assert_no_owner_work(tag, "the lambda returning an integer fixed array", lifted[0]);

    // Paired control: the owned array's fresh store releases, so an empty
    // plan cannot satisfy this case.
    let owned = planned.declared(tag, "fresh");
    assert!(
        owned.all_ops().iter().any(|(_, op)| op.is_owner_work()),
        "{tag}: the owned fixed-array store plans ownership work"
    );
}

// ---------------------------------------------------------------------------
// Copy controls for every storage path.
// ---------------------------------------------------------------------------

/// Parameter and field stores at owning and copy instances, captured stores
/// in lambdas, and foreign calls through the module below.
const PATHS: &str = r#"module spec.stores.paths;

import { String, stringOf } from std.text;
import { Tok, tok, consumeTok, takeInt, viewLen } from probe.paths;

struct Holder<U> { v: U; n: i32; }

func paramPath<T>(take p: T, take q: T): i32 {
    p = q;
    return 0;
}

func fieldPath<T>(take r: T, take w: T): i32 {
    let h: Holder<T> = Holder<T> { v: r, n: 1 };
    h.v = w;
    return h.n;
}

func capturedInt(): i32 {
    let n: i32 = 1;
    ([borrow n] (k: i32) => { n = k; })(3);
    return n;
}

func capturedView(): i32 {
    let v: str = "a";
    ([borrow v] (k: str) => { v = k; })("bc");
    return i32(len(v));
}

func lambdaOwned(): i32 {
    return ((k: i32) => {
        let inner: String = stringOf("a");
        inner = stringOf("z");
        return k + i32(len(inner));
    })(1);
}

func foreign(): i32 {
    let t: Tok = tok(1);
    consumeTok(take t);
    return takeInt(4) + viewLen("abc");
}

func main(): i32 {
    let total: i32 = paramPath<String>(stringOf("p"), stringOf("q")) + paramPath<i32>(1, 2) + paramPath<str>("p", "q");
    total = total + fieldPath<String>(stringOf("r"), stringOf("w")) + fieldPath<i32>(1, 2);
    return total + capturedInt() + capturedView() + lambdaOwned() + foreign();
}
"#;

/// A module whose foreign functions take an integer, lend a view, and take
/// an owned handle.
const PATHS_FFI: &str = r#"module probe.paths;

export handle Tok freedBy releaseTok;

ffi probepaths {
    func probe_tok_alloc(id: u32): Tok;
    func probe_tok_free(take t: Tok): void;
    func probe_take_int(take v: i32): i32;
    func probe_view_len(v: str): i32;
}

export func tok(id: u32): Tok {
    return probe_tok_alloc(id);
}

export func releaseTok(take t: Tok): void {
    probe_tok_free(take t);
}

export func consumeTok(take t: Tok): void {
    probe_tok_free(take t);
}

export func takeInt(n: i32): i32 {
    let m: i32 = n;
    return probe_take_int(take m) + m;
}

export func viewLen(v: str): i32 {
    return probe_view_len(v);
}
"#;

/// Plans the storage-path program.
fn plan_paths(tag: &str) -> Planned {
    plan_files(tag, &[("paths.clo", PATHS), ("probe_paths.clo", PATHS_FFI)])
}

/// The instance key of a single-argument instance.
fn key_of(ty: &Ty) -> String {
    clc::backend::types::type_key(ty)
}

/// A taken parameter replaced from another taken parameter releases the old
/// value and empties the source only at the owning instance; the integer and
/// view instances plan no release, emptying or save.
#[test]
fn should_plan_no_owner_work_for_parameter_stores_at_copy_instances() {
    let tag = "paths-parameter";
    let planned = plan_paths(tag);
    let owning = planned.instance(tag, "paramPath", &key_of(&Ty::handle("String")));
    let site = owning.nth_write(tag, "p", 0, |place| is_named(place, "p"));
    let ops = owning.at(tag, &site);
    assert!(
        ops.iter().any(|op| match op {
            Op::Release { target, .. } | Op::SaveOld { target, .. } => shape_is_named(&target.shape, "p"),
            _ => false,
        }),
        "{tag}: the owning instance releases the old p: {ops:?}"
    );
    assert!(
        ops.iter().any(|op| matches!(op, Op::Clear { target } if shape_is_named(&target.shape, "q"))),
        "{tag}: the owning instance empties the transferred q: {ops:?}"
    );
    for arg in [Ty::i32_ty(), Ty { kind: TyKind::Str, nullable: false }] {
        let body = planned.instance(tag, "paramPath", &key_of(&arg));
        assert_no_owner_work(tag, &format!("paramPath<{}>", arg.display()), body);
    }
}

/// A field replaced from a taken parameter releases the old field and
/// empties the source only at the owning instance; the integer instance
/// plans no release, emptying or save.
#[test]
fn should_plan_no_owner_work_for_field_stores_at_copy_instances() {
    let tag = "paths-field";
    let planned = plan_paths(tag);
    let owning = planned.instance(tag, "fieldPath", &key_of(&Ty::handle("String")));
    let site = owning.statement(tag, "store into h.v", |statement| {
        matches!(writes(statement), Some(place) if place.projections == [Projection::Field("v".to_owned())])
    });
    let ops = owning.at(tag, &site);
    assert!(
        ops.iter().any(|op| match op {
            Op::Release { target, .. } | Op::SaveOld { target, .. } => shape_is_field(&target.shape, "h", "v"),
            _ => false,
        }),
        "{tag}: the owning instance releases the old h.v: {ops:?}"
    );
    assert!(
        ops.iter().any(|op| matches!(op, Op::Clear { target } if shape_is_named(&target.shape, "w"))),
        "{tag}: the owning instance empties the transferred w: {ops:?}"
    );
    let body = planned.instance(tag, "fieldPath", &key_of(&Ty::i32_ty()));
    assert_no_owner_work(tag, "fieldPath<i32>", body);
}

/// A lambda that writes a captured integer or view through its environment
/// plans no release, emptying or save, and neither does its caller; a lambda
/// that replaces its own owned local releases the old value.
#[test]
fn should_plan_no_owner_work_for_captured_copy_stores() {
    let tag = "paths-captured";
    let planned = plan_paths(tag);
    for field in ["n", "v"] {
        let body = planned.lifted(tag, &format!("writes the captured {field}"), |statement| {
            matches!(writes(statement), Some(place) if matches!(&place.base, PlaceBase::EnvField { field: name, .. } if name == field))
        });
        assert_no_owner_work(tag, &format!("the lambda writing the captured {field}"), body);
    }
    for name in ["capturedInt", "capturedView"] {
        assert_no_owner_work(tag, name, planned.declared(tag, name));
    }
    let owned = planned.lifted(tag, "replaces its owned local", |statement| {
        writes(statement).is_some_and(|place| is_named(place, "inner"))
    });
    let site = owned.nth_write(tag, "inner", 1, |place| is_named(place, "inner"));
    assert!(
        owned.at(tag, &site).iter().any(|op| matches!(op,
            Op::Release { target, recipe: Rec::BuiltinHandle } if shape_is_named(&target.shape, "inner"))),
        "{tag}: the lambda's owned String local is released before its replacement"
    );
}

/// Foreign calls that take an integer or lend a view plan no release,
/// emptying or save; a foreign call that takes an owned handle empties the
/// caller's handle after the call.
#[test]
fn should_plan_no_owner_work_for_foreign_calls_with_copy_arguments() {
    let tag = "paths-foreign";
    let planned = plan_paths(tag);
    for name in ["takeInt", "viewLen"] {
        assert_no_owner_work(tag, name, planned.declared(tag, name));
    }
    let owning = planned.declared(tag, "consumeTok");
    let site = owning.statement(tag, "move-out of t", |statement| {
        matches!(statement, Statement::MoveOut { place } if is_named(place, "t"))
    });
    assert!(
        owning.at(tag, &site).iter().any(|op| matches!(op, Op::Clear { target } if shape_is_named(&target.shape, "t"))),
        "{tag}: the taken handle is emptied after the foreign call: {:?}",
        owning.at(tag, &site)
    );
}
