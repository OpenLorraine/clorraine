//! The plan of a program: what each emitted body and initializer does with the
//! values it owns.
//!
//! A [`BodyPlan`] keeps, per operand site, the ownership operations in the order
//! they run and the forms the emitter spells; an [`InitializerPlan`] does the
//! same for one module-level binding. A release names a recipe, which says how
//! a value of one concrete type is released. The front end decides all of it;
//! the emitter reads it through a [`PlanView`].

use std::collections::BTreeMap;

use crate::concrete::OperandSite;
use crate::graph::{Place, ProgramPoint, TempId};
use crate::types::{self, Ty};

mod calls;
mod checks;
mod closures;
mod conditionals;
mod hooks;
mod initializers;
mod moves;
pub(crate) mod parts;
mod recipes;
mod view;

pub use calls::{CallForm, ClosureForm, LambdaId, PanicForm};
pub use checks::PlannedCheck;
pub use closures::{CaptureKind, CapturePlan, ClosurePlan};
pub use conditionals::{deepest_field, field_work_position, FieldRange};
pub use hooks::{CallbackPlan, HookPlan};
pub use initializers::{
    CallKind, InitCall, InitClear, InitEmptying, InitPin, InitSave, InitSlot, InitializerPlan, Occurrence, Records, SlotId, SlotKind,
    SlotOrigin,
};
pub use moves::{AliasCapture, ConditionalForm, DiscardForm, InitMove, MovePlan, MoveSource, MoveStrategy};
pub use recipes::{Deleter, HelperFamily, HelperKey, Recipe, RecipeId, RecipeKind};
pub use view::{HelperRef, PlanView, RecipeView};

use parts::{part_group, PartEntry, PartGroup, PartOwner, PartRange};

/// The storage one operation addresses.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A place of the graph.
    Place(Place),
    /// A compiler temporary.
    Temp(TempId),
    /// A save slot of the same site.
    Saved(u32),
    /// The storage the operand at this site addresses: the pointee of a
    /// pointer store's address or of a raw read, the statement-local
    /// destination a discarded value without a C expression result is
    /// evaluated into, the storage a struct literal with no place is built
    /// in (at the literal's site) and each of its fields (at the field's
    /// site), or, at a value return's own site, the result the return stores
    /// into.
    Pointee(OperandSite),
}

/// One ownership operation, in the order it runs at its site.
#[derive(Clone, Debug, PartialEq)]
pub enum Operation {
    /// Release the target's value and leave it empty; a release of empty
    /// storage does nothing.
    Release {
        /// The storage released.
        target: Target,
        /// How its value is released.
        recipe: RecipeId,
    },
    /// Empty a source whose value was transferred, without releasing it.
    Clear {
        /// The storage emptied.
        target: Target,
    },
    /// Copy the target's old value into a save slot before the store.
    SaveOld {
        /// The slot, numbered from zero within the site.
        slot: u32,
        /// The storage whose old value is saved.
        target: Target,
    },
    /// Release the old value kept in a save slot.
    ReleaseSaved {
        /// The slot.
        slot: u32,
        /// How its value is released.
        recipe: RecipeId,
    },
    /// Evaluate the new value into a slot before the old value is released.
    Stage {
        /// The slot, numbered from zero within the site.
        slot: u32,
    },
    /// Store the new value into the target.
    Store {
        /// The storage written.
        target: Target,
        /// True when the store takes ownership of the value it stores.
        transfer: bool,
    },
    /// Run the operations that follow only when the two addresses differ.
    /// An equal pair is a store of a value into its own storage: nothing that
    /// follows runs, except that a save slot the following operations would
    /// release is emptied instead, because it repeats the value the
    /// destination still owns.
    CompareAddresses {
        /// The destination.
        target: Target,
        /// The source.
        source: Target,
    },
    /// The site decides ownership, and at this instance nothing is owned.
    NoWork,
}

/// How one concrete formal crosses a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterForm {
    /// The value itself is passed.
    ByValue,
    /// The address of the caller's storage is passed: a `borrow` of a
    /// nullable slot or of a struct that cannot be copied.
    ByPointer,
}

/// The passing form of every formal the program can spell: a body's own
/// formals, an indirect call's, and the parameters of a function-pointer or
/// closure type, which no body plan lists.
#[derive(Clone, Debug, Default)]
pub struct ParameterForms {
    /// The type keys of the struct types a `borrow` lends in place.
    pub(crate) lent_in_place: std::collections::BTreeSet<String>,
}

impl ParameterForms {
    /// A table that lends no struct in place, for spelling types outside a
    /// planned program: only a nullable `borrow` is passed by address.
    pub const fn new() -> Self {
        Self {
            lent_in_place: std::collections::BTreeSet::new(),
        }
    }

    /// How a formal of concrete type `ty` and mode `mode` is passed; the same
    /// answer the front end gives for a type the program spells.
    pub fn form(&self, ty: &Ty, mode: crate::ops::Mode) -> ParameterForm {
        crate::build::form_of(ty, mode, |ty| self.lent_in_place.contains(&types::type_key(ty)))
    }
}

/// One step of a scope's cleanup on one exit.
#[derive(Clone, Debug, PartialEq)]
pub enum CleanupStep {
    /// The scope drop planned at this site runs here.
    Drop(OperandSite),
    /// A registered `defer` block runs here.
    Defer {
        /// The registration order the block shares with the scope's drops.
        order: u32,
        /// The deferred body's entry block.
        block: crate::graph::BlockId,
        /// One past the deferred body's last block.
        end: crate::graph::BlockId,
    },
}

/// The cleanup one scope runs when control leaves it on one path: exactly
/// the registrations that path reached, newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitCleanup {
    /// The scope left.
    pub scope: crate::graph::ScopeId,
    /// Where the cleanup begins.
    pub at: ProgramPoint,
    /// The `ScopeExit` or `ScopeEnd` marker that announces it, when one does;
    /// a parameter scope, a switch clause or a C-style loop is left without
    /// one.
    pub marker: Option<OperandSite>,
    /// The reached drops and `defer` runs, in the order they run.
    pub steps: Vec<CleanupStep>,
}

/// When a value return releases the pending result before storing its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupersedeGate {
    /// Always: the return runs inside a `defer` body, or some `defer` body
    /// can leave its block range and so preempt a return anywhere.
    Always,
    /// Only once a return inside a `defer` body has been stored earlier in
    /// the body, in emission order.
    AfterDeferredStore,
}

/// How the chosen leaf arm of an owned conditional reaches the destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmEntry {
    /// The arm's value is stored and the arm's own sources are emptied.
    Transfer,
    /// The arm names the destination itself: the old value held in save
    /// slot 0 is stored back and the save is emptied, so its release does
    /// nothing.
    Restore,
    /// The arm is a projection that may name the destination through another
    /// spelling: when the two addresses are equal the arm restores, and
    /// otherwise it transfers.
    RestoreWhenSameAddress,
}

/// The work of one leaf arm of an owned conditional, which runs only on the
/// path that chose that arm.
#[derive(Clone, Debug, PartialEq)]
pub struct ArmPlan {
    /// The arm's operand site.
    pub arm: OperandSite,
    /// How the arm reaches the destination.
    pub entry: ArmEntry,
    /// The arm's store and the emptying of its sources, in order. A save
    /// slot named here is the one the enclosing site introduced.
    pub operations: Vec<Operation>,
    /// For a struct literal arm, each field's first operation index, then
    /// the count after the last field; empty for any other arm.
    pub fields: Vec<usize>,
    /// The operations of each field of a nested literal the arm stores field
    /// by field, at any depth.
    pub inner: Vec<FieldRange>,
}

/// The per-arm plan of an owned conditional at its operand site, or of a
/// discarded fixed-array conditional evaluated into its statement-local
/// destination.
#[derive(Clone, Debug, PartialEq)]
pub struct ConditionalPlan {
    /// Every leaf arm, nested conditionals flattened, in source order.
    pub arms: Vec<ArmPlan>,
    /// True when a `take` evaluated inside the conditional may consume part
    /// of the saved destination; the consumed range of the save is emptied
    /// before the save is released.
    pub consumed_range: bool,
}

/// The release of an abandoned pending result at one value return.
///
/// A `defer` that returns can run after a return has stored its value but
/// before the function exits; the later store supersedes the earlier one,
/// whose owner would otherwise be lost. The release is null-safe, so a
/// result that was never stored releases nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResultContinuation {
    /// How the returned type is released.
    pub recipe: RecipeId,
    /// When the release runs.
    pub gate: SupersedeGate,
}

/// The planned operations of one concrete body.
#[derive(Clone, Debug, Default)]
pub struct BodyPlan {
    pub(crate) sites: BTreeMap<OperandSite, Vec<Operation>>,
    pub(crate) moves: BTreeMap<OperandSite, MovePlan>,
    pub(crate) discards: BTreeMap<OperandSite, DiscardForm>,
    pub(crate) stable_storage: std::collections::BTreeSet<OperandSite>,
    pub(crate) names_storage: std::collections::BTreeSet<OperandSite>,
    pub(crate) stable_alias_sources: std::collections::BTreeSet<OperandSite>,
    pub(crate) reads_target: std::collections::BTreeSet<OperandSite>,
    pub(crate) self_reads_target: std::collections::BTreeSet<OperandSite>,
    pub(crate) reads_base: std::collections::BTreeSet<OperandSite>,
    pub(crate) checks: BTreeMap<OperandSite, PlannedCheck>,
    pub(crate) len_forms: BTreeMap<OperandSite, crate::graph::LenForm>,
    pub(crate) slice_forms: BTreeMap<OperandSite, crate::graph::SliceForm>,
    pub(crate) text_forms: BTreeMap<OperandSite, crate::graph::TextForm>,
    pub(crate) template_forms: BTreeMap<OperandSite, crate::graph::TextForm>,
    pub(crate) template_owned: std::collections::BTreeSet<OperandSite>,
    pub(crate) panic_forms: BTreeMap<OperandSite, PanicForm>,
    pub(crate) box_allocs: BTreeMap<OperandSite, Ty>,
    pub(crate) call_forms: BTreeMap<OperandSite, CallForm>,
    pub(crate) closure_forms: BTreeMap<OperandSite, ClosureForm>,
    pub(crate) results: BTreeMap<OperandSite, ResultContinuation>,
    pub(crate) conditionals: BTreeMap<OperandSite, ConditionalPlan>,
    pub(crate) drops: std::collections::BTreeSet<OperandSite>,
    pub(crate) unreached: std::collections::BTreeSet<crate::graph::BlockId>,
    pub(crate) cleanups: Vec<ExitCleanup>,
    pub(crate) parameters: Vec<ParameterForm>,
    pub(crate) copied: std::collections::BTreeSet<usize>,
    /// The temporaries that hold the address of an array argument.
    pub(crate) passed: std::collections::BTreeSet<TempId>,
    pub(crate) hidden_result: bool,
    pub(crate) field_ranges: BTreeMap<OperandSite, Vec<FieldRange>>,
    pub(crate) parts: BTreeMap<OperandSite, PartRange>,
    pub(crate) part_regions: BTreeMap<PartGroup, (usize, usize)>,
}

impl BodyPlan {
    /// The operations that store or empty the nested value at `site`: a
    /// literal field, an array element or row, or a source a store moves
    /// within a literal, an array or a conditional arm. They are a range of
    /// the operations of the site or arm that plans the enclosing store, in
    /// the order they run there; `None` when no planned store reaches the
    /// value.
    pub fn part(&self, site: &OperandSite) -> Option<&[Operation]> {
        let range = self.parts.get(site)?;
        let operations = match &range.owner {
            PartOwner::Site(owner) => self.sites.get(owner)?.as_slice(),
            PartOwner::Arm(arm) => self.arm(arm)?.operations.as_slice(),
        };
        operations.get(range.start..range.end)
    }

    /// Every part's range, for the verifier: the part's site, the operation
    /// list its owner holds (`None` when the owner is missing), the owner
    /// (true for a conditional arm, with the arm's or the planned site's
    /// operand), the part's sibling group, and the range.
    #[doc(hidden)]
    pub fn part_ranges(&self) -> impl Iterator<Item = PartEntry<'_>> {
        self.parts.iter().map(|(site, range)| {
            let (operations, owner) = match &range.owner {
                PartOwner::Site(owner) => (self.sites.get(owner).map(Vec::as_slice), (false, owner)),
                PartOwner::Arm(arm) => (self.arm(arm).map(|plan| plan.operations.as_slice()), (true, arm)),
            };
            let (_, group, lone) = part_group(&range.owner, site);
            PartEntry { site, operations, owner, group, lone, start: range.start, end: range.end }
        })
    }

    /// The extent each sibling group of parts covered in its list when the
    /// parts were planned, for the verifier: the owner (as in
    /// [`Self::part_ranges`]), the group, and the extent.
    #[doc(hidden)]
    pub fn part_regions(&self) -> impl Iterator<Item = ((bool, &OperandSite), &OperandSite, bool, usize, usize)> {
        self.part_regions.iter().map(|((owner, group, lone), (start, end))| {
            let owner = match owner {
                PartOwner::Site(site) => (false, site),
                PartOwner::Arm(arm) => (true, arm),
            };
            (owner, group, *lone, *start, *end)
        })
    }

    /// Every site's field ranges, for the verifier.
    #[doc(hidden)]
    pub fn field_range_sites(&self) -> impl Iterator<Item = (&OperandSite, &[FieldRange])> {
        self.field_ranges.iter().map(|(site, ranges)| (site, ranges.as_slice()))
    }

    /// Empties the range of the part at `site`, for a test that corrupts the
    /// part index.
    #[doc(hidden)]
    pub fn empty_part(&mut self, site: &OperandSite) {
        if let Some(range) = self.parts.get_mut(site) {
            range.end = range.start;
        }
    }

    /// Forgets every part, field range and part extent recorded at the
    /// statement or terminator of `site`, for a test that rebuilds a site's
    /// operations without its nested parts.
    #[doc(hidden)]
    pub fn forget_parts_at(&mut self, site: &OperandSite) {
        let at = |known: &OperandSite| known.block == site.block && known.position == site.position;
        self.parts.retain(|known, _| !at(known));
        self.field_ranges.retain(|known, _| !at(known));
        self.part_regions.retain(|(_, group, _), _| !at(group));
    }

    /// The sites of every part, for a test that picks one.
    #[doc(hidden)]
    pub fn part_sites(&self) -> Vec<OperandSite> {
        self.parts.keys().cloned().collect()
    }

    /// The plan of the leaf arm at `site` of a planned conditional.
    pub fn arm(&self, site: &OperandSite) -> Option<&ArmPlan> {
        (0..site.path.len()).rev().find_map(|depth| {
            let conditional = OperandSite {
                block: site.block,
                position: site.position,
                path: site.path[..depth].to_vec(),
            };
            self.conditionals.get(&conditional)?.arms.iter().find(|arm| arm.arm == *site)
        })
    }

    /// The move fact at one operand site, or `None` when the site has no
    /// move obligation.
    pub fn move_plan(&self, site: &OperandSite) -> Option<&MovePlan> {
        self.moves.get(site)
    }

    /// The discard form chosen for the discarded value at `site`, or `None`
    /// when the site is not a discard.
    pub fn discard_form(&self, site: &OperandSite) -> Option<DiscardForm> {
        self.discards.get(site).copied()
    }

    /// Removes a move fact, for a test that corrupts the plan.
    #[doc(hidden)]
    pub fn forget_move(&mut self, site: &OperandSite) -> Option<MovePlan> {
        self.moves.remove(site)
    }

    /// The move facts, for a test that changes one.
    #[doc(hidden)]
    pub fn moves_mut(&mut self) -> &mut BTreeMap<OperandSite, MovePlan> {
        &mut self.moves
    }

    /// True when the value at `site` names stable storage that may be read
    /// again without repeating an effect.
    pub fn is_stable_storage(&self, site: &OperandSite) -> bool {
        self.stable_storage.contains(site)
    }

    /// True when the value at `site` names existing storage.
    pub fn names_storage(&self, site: &OperandSite) -> bool {
        self.names_storage.contains(site)
    }

    /// True when the value at `site` is a stable alias source.
    pub fn is_stable_alias_source(&self, site: &OperandSite) -> bool {
        self.stable_alias_sources.contains(site)
    }

    /// True when the right side at `site` may read the store destination.
    pub fn reads_target(&self, site: &OperandSite) -> bool {
        self.reads_target.contains(site)
    }

    /// True when the right side at `site` names the destination storage.
    pub fn self_reads_target(&self, site: &OperandSite) -> bool {
        self.self_reads_target.contains(site)
    }

    /// True when the right side at `site` reads the destination base.
    pub fn reads_base(&self, site: &OperandSite) -> bool {
        self.reads_base.contains(site)
    }

    /// Removes a discard form, for a test that corrupts the plan.
    #[doc(hidden)]
    pub fn forget_discard_form(&mut self, site: &OperandSite) -> Option<DiscardForm> {
        self.discards.remove(site)
    }

    /// The discard forms, for a test that changes one.
    #[doc(hidden)]
    pub fn discards_mut(&mut self) -> &mut BTreeMap<OperandSite, DiscardForm> {
        &mut self.discards
    }

    /// The operations of each field of a literal the site stores field by
    /// field, nested literals included, at any depth; empty for any other
    /// site.
    pub fn field_ranges(&self, site: &OperandSite) -> &[FieldRange] {
        self.field_ranges.get(site).map(Vec::as_slice).unwrap_or_default()
    }

    /// The effective cleanup of every scope exit, in block and position
    /// order.
    pub fn cleanups(&self) -> &[ExitCleanup] {
        &self.cleanups
    }

    /// How each formal of the body is passed, in declaration order.
    pub fn parameter_forms(&self) -> &[ParameterForm] {
        &self.parameters
    }

    /// The positions of the fixed-array parameters that the body copies when it
    /// is entered. C passes the address of the caller's array for every one;
    /// the body reads the caller's storage for those that are not here.
    pub fn copied_parameters(&self) -> &std::collections::BTreeSet<usize> {
        &self.copied
    }

    /// The temporaries whose stored array a call gets by its own address. Such a
    /// temporary holds the address, and the call reads what it points at; every
    /// other temporary holds a copy.
    pub fn passed_arrays(&self) -> &std::collections::BTreeSet<TempId> {
        &self.passed
    }

    /// True when the body returns a fixed array through a hidden destination
    /// the caller supplies.
    pub fn hidden_result(&self) -> bool {
        self.hidden_result
    }

    /// The release of a superseded pending result at a value return's site,
    /// or `None` when that return never supersedes an owner.
    pub fn result_continuation(&self, site: &OperandSite) -> Option<&ResultContinuation> {
        self.results.get(site)
    }

    /// The per-arm plan of the owned conditional, or of the discarded
    /// fixed-array conditional, at an operand site. The enclosing site's
    /// operations list the store as a whole; the arms say what runs on each
    /// path.
    pub fn conditional(&self, site: &OperandSite) -> Option<&ConditionalPlan> {
        self.conditionals.get(site)
    }

    /// True when `site` is a scope drop's registration, whose release runs
    /// only in the cleanup of the exits that reach it.
    pub fn is_drop(&self, site: &OperandSite) -> bool {
        self.drops.contains(site)
    }

    /// Every operand site with an owned conditional's per-arm plan, in site
    /// order.
    pub fn conditional_sites(&self) -> Vec<&OperandSite> {
        self.conditionals.keys().collect()
    }

    /// True when no path from the entry reaches `block`, nor the entry of the
    /// `defer` body it belongs to: such a block is never written.
    #[doc(hidden)]
    pub fn unreached(&self, block: crate::graph::BlockId) -> bool {
        self.unreached.contains(&block)
    }

    /// Every planned site, in site order.
    pub fn sites(&self) -> Vec<&OperandSite> {
        self.sites.keys().collect()
    }

    /// The operations at one site, or `None` when the site decides nothing.
    pub fn operations(&self, site: &OperandSite) -> Option<&[Operation]> {
        self.sites.get(site).map(Vec::as_slice)
    }

    /// The concrete check decision at a `check` statement site, or `None`
    /// when no check is recorded there.
    pub fn check(&self, site: &OperandSite) -> Option<&PlannedCheck> {
        self.checks.get(site)
    }

    /// Removes a planned check decision, for a test that corrupts the plan.
    #[doc(hidden)]
    pub fn forget_check(&mut self, site: &OperandSite) -> Option<PlannedCheck> {
        self.checks.remove(site)
    }

    /// The planned check decisions, for a test that changes one.
    #[doc(hidden)]
    pub fn checks_mut(&mut self) -> &mut BTreeMap<OperandSite, PlannedCheck> {
        &mut self.checks
    }

    /// The concrete form of a `len` value at `site`, when the shared graph
    /// left it unresolved for a generic instance.
    pub fn len_form(&self, site: &OperandSite) -> Option<crate::graph::LenForm> {
        self.len_forms.get(site).copied()
    }

    /// Records the concrete form of a `len` value at `site`.
    #[doc(hidden)]
    pub fn set_len_form(&mut self, site: OperandSite, form: crate::graph::LenForm) {
        self.len_forms.insert(site, form);
    }

    /// The concrete source form of a `slice` value at `site`, when the shared
    /// graph left it unresolved for a generic instance.
    pub fn slice_form(&self, site: &OperandSite) -> Option<crate::graph::SliceForm> {
        self.slice_forms.get(site).copied()
    }

    /// Records the concrete source form of a `slice` value at `site`.
    #[doc(hidden)]
    pub fn set_slice_form(&mut self, site: OperandSite, form: crate::graph::SliceForm) {
        self.slice_forms.insert(site, form);
    }

    /// The concrete conversion form of a text conversion call at `site`.
    pub fn text_form(&self, site: &OperandSite) -> Option<&crate::graph::TextForm> {
        self.text_forms.get(site)
    }

    /// Records the concrete conversion form of a text call at `site`.
    #[doc(hidden)]
    pub fn set_text_form(&mut self, site: OperandSite, form: crate::graph::TextForm) {
        self.text_forms.insert(site, form);
    }

    /// The concrete part conversion form of a template placeholder at `site`.
    pub fn template_form(&self, site: &OperandSite) -> Option<&crate::graph::TextForm> {
        self.template_forms.get(site)
    }

    /// Records the concrete part conversion form of a template placeholder.
    #[doc(hidden)]
    pub fn set_template_form(&mut self, site: OperandSite, form: crate::graph::TextForm) {
        self.template_forms.insert(site, form);
    }

    /// True when the template placeholder at `site` is an owned copy the
    /// part builder adopts instead of copying again.
    pub fn template_owned(&self, site: &OperandSite) -> bool {
        self.template_owned.contains(site)
    }

    /// Records that a template placeholder is an owned copy.
    #[doc(hidden)]
    pub fn set_template_owned(&mut self, site: OperandSite) {
        self.template_owned.insert(site);
    }

    /// The planned message representation of a generic `panic` call at `site`.
    pub fn panic_form(&self, site: &OperandSite) -> Option<PanicForm> {
        self.panic_forms.get(site).copied()
    }

    /// Records the message representation of a generic `panic` call.
    #[doc(hidden)]
    pub fn set_panic_form(&mut self, site: OperandSite, form: PanicForm) {
        self.panic_forms.insert(site, form);
    }

    /// The element type of the box allocation at `site`, with the body's
    /// substitution applied.
    pub fn box_element(&self, site: &OperandSite) -> Option<&Ty> {
        self.box_allocs.get(site)
    }

    /// The condition of every check the body keeps.
    #[doc(hidden)]
    pub fn check_conditions(&self) -> impl Iterator<Item = &crate::graph::Value> {
        self.checks.values().filter_map(|check| check.condition.as_ref())
    }

    /// Records the positions of the parameters that the body copies.
    #[doc(hidden)]
    pub fn set_copied_parameters(&mut self, copied: std::collections::BTreeSet<usize>) {
        self.copied = copied;
    }

    /// Records the temporaries that hold the address of an array argument.
    #[doc(hidden)]
    pub fn set_passed_arrays(&mut self, passed: std::collections::BTreeSet<TempId>) {
        self.passed = passed;
    }

    /// Records the element type of the box allocation at `site`.
    #[doc(hidden)]
    pub fn set_box_element(&mut self, site: OperandSite, element: Ty) {
        self.box_allocs.insert(site, element);
    }

    /// The planned invocation form of the call at `site`.
    pub fn call_form(&self, site: &OperandSite) -> Option<&CallForm> {
        self.call_forms.get(site)
    }

    /// Records the invocation form of the call at `site`.
    #[doc(hidden)]
    pub fn set_call_form(&mut self, site: OperandSite, form: CallForm) {
        self.call_forms.insert(site, form);
    }

    /// The planned C names of the closure value at `site`.
    pub fn closure_form(&self, site: &OperandSite) -> Option<&ClosureForm> {
        self.closure_forms.get(site)
    }

    /// Records the concrete C names of the closure value at `site`.
    #[doc(hidden)]
    pub fn set_closure_form(&mut self, site: OperandSite, form: ClosureForm) {
        self.closure_forms.insert(site, form);
    }

    /// The superseded-result releases, for a test that removes one.
    #[doc(hidden)]
    pub fn results_mut(&mut self) -> &mut BTreeMap<OperandSite, ResultContinuation> {
        &mut self.results
    }

    /// The owned conditionals' arm plans, for a test that changes one.
    #[doc(hidden)]
    pub fn conditionals_mut(&mut self) -> &mut BTreeMap<OperandSite, ConditionalPlan> {
        &mut self.conditionals
    }

    /// The planned sites, for a test that removes one.
    #[doc(hidden)]
    pub fn sites_mut(&mut self) -> &mut BTreeMap<OperandSite, Vec<Operation>> {
        &mut self.sites
    }

    /// The blocks no path reaches, for a test that marks a reached one.
    #[doc(hidden)]
    pub fn unreached_mut(&mut self) -> &mut std::collections::BTreeSet<crate::graph::BlockId> {
        &mut self.unreached
    }

    /// The exit cleanups, for a test that drops or reorders one.
    #[doc(hidden)]
    pub fn cleanups_mut(&mut self) -> &mut Vec<ExitCleanup> {
        &mut self.cleanups
    }

    /// The operations at one site, for a test that changes one decision.
    #[doc(hidden)]
    pub fn operations_mut(&mut self, site: &OperandSite) -> Option<&mut Vec<Operation>> {
        self.sites.get_mut(site)
    }
}

/// The planned operations of every emitted body, with the recipes they name.
#[derive(Clone, Debug, Default)]
pub struct ActionPlan {
    pub(crate) bodies: Vec<BodyPlan>,
    pub(crate) initializer_bodies: BTreeMap<String, BodyPlan>,
    pub(crate) initializers: Vec<InitializerPlan>,
    pub(crate) module_releases: Vec<(String, Vec<SlotId>)>,
    pub(crate) recipes: Vec<Recipe>,
    pub(crate) helpers: Vec<HelperKey>,
    pub(crate) boxes: Vec<RecipeId>,
    pub(crate) forms: ParameterForms,
    pub(crate) hooks: Vec<HookPlan>,
    pub(crate) closures: BTreeMap<usize, ClosurePlan>,
}

impl ActionPlan {
    /// The passing form of any formal the program spells, for the formals
    /// no body plan lists: an indirect call's and a function-pointer type's.
    pub fn forms(&self) -> &ParameterForms {
        &self.forms
    }

    /// One body plan per prepared body, in the same order.
    pub fn bodies(&self) -> &[BodyPlan] {
        &self.bodies
    }

    /// The recipes, for a test that changes how a type is released.
    #[doc(hidden)]
    pub fn recipes_mut(&mut self) -> &mut Vec<Recipe> {
        &mut self.recipes
    }

    /// The initializer plans, for a test that changes one binding's releases.
    #[doc(hidden)]
    pub fn initializers_mut(&mut self) -> &mut Vec<InitializerPlan> {
        &mut self.initializers
    }

    /// The releases at the end of each module's initialization, for a test
    /// that drops one.
    #[doc(hidden)]
    pub fn module_releases_mut(&mut self) -> &mut Vec<(String, Vec<SlotId>)> {
        &mut self.module_releases
    }

    /// The body plan list, for a test that drops a body's plan.
    #[doc(hidden)]
    pub fn body_list_mut(&mut self) -> &mut Vec<BodyPlan> {
        &mut self.bodies
    }

    /// The body plans, for a test that changes one body's decisions.
    #[doc(hidden)]
    pub fn bodies_mut(&mut self) -> &mut [BodyPlan] {
        &mut self.bodies
    }

    /// The decisions of every module-level initializer, in initialization
    /// order: modules in dependency order, each module's bindings in the order
    /// its initializer runs them.
    pub fn initializers(&self) -> &[InitializerPlan] {
        &self.initializers
    }

    /// The body plan of the IR-lowered initializer of `module`, when the
    /// module has one.
    pub fn initializer_body(&self, module: &str) -> Option<&BodyPlan> {
        self.initializer_bodies.get(module)
    }

    /// The plan of every module's initializer body, by module.
    #[doc(hidden)]
    pub fn initializer_bodies(&self) -> impl Iterator<Item = (&String, &BodyPlan)> {
        self.initializer_bodies.iter()
    }

    /// The `Owned` slots of the module's initializers that survive their own
    /// store, released when the module's initialization ends, in release
    /// order (newest first across the whole module).
    pub fn module_releases(&self, module: &str) -> &[SlotId] {
        self.module_releases
            .iter()
            .find(|(name, _)| name == module)
            .map(|(_, releases)| releases.as_slice())
            .unwrap_or_default()
    }

    /// Every recipe with its id, in id order.
    pub fn recipe_ids(&self) -> impl Iterator<Item = (RecipeId, &Recipe)> {
        self.recipes.iter().enumerate().map(|(at, recipe)| (RecipeId::new(at as u32), recipe))
    }

    /// Every recipe, indexed by [`RecipeId`].
    pub fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    /// The generated release helpers: structs first, then fixed arrays, each
    /// family in type-key order.
    pub fn helpers(&self) -> &[HelperKey] {
        &self.helpers
    }

    /// The recipe the helper `key` spells.
    #[doc(hidden)]
    pub fn helper_recipe(&self, key: &HelperKey) -> Option<RecipeId> {
        let at = self.recipes.iter().position(|recipe| recipe.helper.as_ref() == Some(key))?;
        Some(RecipeId::new(u32::try_from(at).ok()?))
    }

    /// The box recipe of every boxed element type the program names, whose
    /// allocation and release helpers the unit writes: each releases its
    /// element by the box recipe's element recipe.
    pub fn box_helpers(&self) -> &[RecipeId] {
        &self.boxes
    }

    /// The planned synchronous FFI hook wrappers, in lowering order.
    pub fn hooks(&self) -> &[HookPlan] {
        &self.hooks
    }

    /// The planned capturing closure site `site`, when the program has one.
    pub fn closure(&self, site: usize) -> Option<&ClosurePlan> {
        self.closures.get(&site)
    }
}
