//! The constructors of plans, recipes and passing forms.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::concrete::OperandSite;
use crate::graph::BlockId;
use crate::ops::Mode;
use crate::plan::parts::{PartGroup, PartRange};
use crate::plan::{
    ActionPlan, BodyPlan, ClosurePlan, ConditionalPlan, DiscardForm, ExitCleanup, FieldRange, HelperFamily, HelperKey, HookPlan, InitCall,
    InitClear, InitEmptying, InitMove, InitPin, InitSave, InitSlot, InitializerPlan, MovePlan, Occurrence, Operation, ParameterForm,
    ParameterForms, PlannedCheck, Recipe, RecipeId, ResultContinuation, SlotId,
};
use crate::span::Span;
use crate::types::{Ty, TyKind};

/// The id of the recipe at `index` of the plan's recipe list.
pub fn recipe_id(index: u32) -> RecipeId {
    RecipeId::new(index)
}

/// The key of the release helper of `family` named with the type key `key`.
pub fn helper_key(family: HelperFamily, key: String) -> HelperKey {
    HelperKey { family, key }
}

/// The passing form of a formal, given which struct types are lent in place.
pub fn form_of(ty: &Ty, mode: Mode, lent_in_place: impl Fn(&Ty) -> bool) -> ParameterForm {
    let pointer = mode == Mode::Borrow
        && (ty.nullable || (matches!(ty.kind, TyKind::Struct(..)) && lent_in_place(ty)));
    if pointer {
        ParameterForm::ByPointer
    } else {
        ParameterForm::ByValue
    }
}

/// The passing forms of a program whose `borrow` lends the struct types with the
/// type keys `lent_in_place` by address.
pub fn parameter_forms(lent_in_place: BTreeSet<String>) -> ParameterForms {
    ParameterForms { lent_in_place }
}

/// Everything the planner decides about one [`BodyPlan`].
#[derive(Clone, Debug)]
pub struct BodyPlanParts {
    /// The operations of each planned site.
    pub sites: BTreeMap<OperandSite, Vec<Operation>>,
    /// The move facts.
    pub moves: BTreeMap<OperandSite, MovePlan>,
    /// The form of each discarded value.
    pub discards: BTreeMap<OperandSite, DiscardForm>,
    /// The sites that read stable storage.
    pub stable_storage: BTreeSet<OperandSite>,
    /// The sites that name storage.
    pub names_storage: BTreeSet<OperandSite>,
    /// The sites that are stable alias sources.
    pub stable_alias_sources: BTreeSet<OperandSite>,
    /// The sites that read their target.
    pub reads_target: BTreeSet<OperandSite>,
    /// The sites whose own value reads the target.
    pub self_reads_target: BTreeSet<OperandSite>,
    /// The sites that read the base of their target.
    pub reads_base: BTreeSet<OperandSite>,
    /// The run-time check decisions.
    pub checks: BTreeMap<OperandSite, PlannedCheck>,
    /// The releases of superseded results.
    pub results: BTreeMap<OperandSite, ResultContinuation>,
    /// The per-arm plans of conditionals.
    pub conditionals: BTreeMap<OperandSite, ConditionalPlan>,
    /// The registrations of scope drops.
    pub drops: BTreeSet<OperandSite>,
    /// The registration each scope drop runs.
    pub registrations: BTreeMap<OperandSite, OperandSite>,
    /// The blocks no path reaches.
    pub unreached: BTreeSet<BlockId>,
    /// The cleanup of each scope exit.
    pub cleanups: Vec<ExitCleanup>,
    /// The passing form of each formal.
    pub parameters: Vec<ParameterForm>,
    /// True when the body returns through a hidden destination.
    pub hidden_result: bool,
    /// The operation ranges of nested literal fields.
    pub field_ranges: BTreeMap<OperandSite, Vec<FieldRange>>,
    /// The operation range of each nested part.
    pub parts: BTreeMap<OperandSite, PartRange>,
    /// The extent each sibling group covers.
    pub part_regions: BTreeMap<PartGroup, (usize, usize)>,
}

/// The [`BodyPlan`] with the given parts; the lowering sets its forms afterwards.
pub fn body_plan(parts: BodyPlanParts) -> BodyPlan {
    let BodyPlanParts { sites, moves, discards, stable_storage, names_storage, stable_alias_sources, reads_target, self_reads_target, reads_base, checks, results, conditionals, drops, registrations, unreached, cleanups, parameters, hidden_result, field_ranges, parts, part_regions } = parts;
    BodyPlan { sites, moves, discards, stable_storage, names_storage, stable_alias_sources, reads_target, self_reads_target, reads_base, checks, results, conditionals, drops, registrations, unreached, cleanups, parameters, hidden_result, field_ranges, parts, part_regions, len_forms: BTreeMap::new(), slice_forms: BTreeMap::new(), text_forms: BTreeMap::new(), template_forms: BTreeMap::new(), template_owned: BTreeSet::new(), panic_forms: BTreeMap::new(), box_allocs: BTreeMap::new(), call_forms: BTreeMap::new(), closure_forms: BTreeMap::new() }
}

/// Everything the planner decides about one [`InitializerPlan`].
#[derive(Clone, Debug)]
pub struct InitializerPlanParts {
    /// The declaring module.
    pub module: String,
    /// The binding's name.
    pub global: String,
    /// True when the destination keeps view storage.
    pub retains: bool,
    /// True when the owners are released at the end of the module's initialization.
    pub keeps_owners: bool,
    /// The record of each expression, by its address.
    pub occurrences: BTreeMap<usize, Occurrence>,
    /// Each expression's number in source pre-order.
    pub numbers: HashMap<usize, u32>,
    /// The expression each number names.
    pub numbered: BTreeMap<u32, usize>,
    /// The owner-bearing slots.
    pub slots: Vec<InitSlot>,
    /// The owned slots in the order they are taken over.
    pub registered: Vec<SlotId>,
    /// The slots released after the binding's store.
    pub releases: Vec<SlotId>,
    /// The calls whose callee has formals.
    pub calls: Vec<InitCall>,
    /// The positions of owned slots that are emptied.
    pub clears: Vec<InitClear>,
    /// The save releases of conditional stores.
    pub saves: Vec<InitSave>,
    /// The positions a view binding keeps.
    pub kept: Vec<InitClear>,
    /// The operands evaluated ahead of later ones.
    pub pins: Vec<InitPin>,
    /// The operands the order rule leaves in place.
    pub unpinned: Vec<Option<u32>>,
    /// The expressions stored into a local for another reason.
    pub bound: Vec<u32>,
    /// Every emptied position.
    pub emptyings: Vec<InitEmptying>,
    /// The inferred type arguments of calls.
    pub type_args: Vec<(Span, Vec<Ty>)>,
    /// The move facts.
    pub moves: BTreeMap<(u32, Option<SlotId>), InitMove>,
}

/// The [`InitializerPlan`] with the given parts.
pub fn initializer_plan(parts: InitializerPlanParts) -> InitializerPlan {
    let InitializerPlanParts { module, global, retains, keeps_owners, occurrences, numbers, numbered, slots, registered, releases, calls, clears, saves, kept, pins, unpinned, bound, emptyings, type_args, moves } = parts;
    InitializerPlan { module, global, retains, keeps_owners, occurrences, numbers, numbered, slots, registered, releases, calls, clears, saves, kept, pins, unpinned, bound, emptyings, type_args, moves }
}

/// Everything the planner decides about one [`ActionPlan`].
#[derive(Clone, Debug)]
pub struct ActionPlanParts {
    /// One plan per prepared body, in the same order.
    pub bodies: Vec<BodyPlan>,
    /// The plan of each module's initializer body.
    pub initializer_bodies: BTreeMap<String, BodyPlan>,
    /// The plan of each module-level binding, in initialization order.
    pub initializers: Vec<InitializerPlan>,
    /// The slots each module releases when its initialization ends.
    pub module_releases: Vec<(String, Vec<SlotId>)>,
    /// Every recipe, in id order.
    pub recipes: Vec<Recipe>,
    /// The generated helpers, structs first.
    pub helpers: Vec<HelperKey>,
    /// The box recipe of every boxed element type.
    pub boxes: Vec<RecipeId>,
    /// The passing form of any formal the program spells.
    pub forms: ParameterForms,
    /// The synchronous FFI hook wrappers.
    pub hooks: Vec<HookPlan>,
    /// The capturing closure sites.
    pub closures: BTreeMap<usize, ClosurePlan>,
}

/// The [`ActionPlan`] with the given parts.
pub fn action_plan(parts: ActionPlanParts) -> ActionPlan {
    let ActionPlanParts { bodies, initializer_bodies, initializers, module_releases, recipes, helpers, boxes, forms, hooks, closures } = parts;
    ActionPlan { bodies, initializer_bodies, initializers, module_releases, recipes, helpers, boxes, forms, hooks, closures }
}
