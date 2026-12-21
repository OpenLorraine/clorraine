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
mod calls;
mod checks;
mod closures;
mod conditionals;
mod discards;
mod exits;
mod hooks;
mod initializers;
mod lower;
mod moves;
mod pointer_stores;
mod recipes;
mod stores;
mod temps;
mod view;

use std::collections::BTreeMap;
use std::fmt;

pub use checks::PlannedCheck;
pub use conditionals::{deepest_field, field_work_position, FieldRange};
pub use moves::{AliasCapture, ConditionalForm, DiscardForm, InitMove, MovePlan, MoveSource, MoveStrategy};
pub use calls::{CallForm, ClosureForm};
pub use closures::{CaptureKind, CapturePlan, ClosurePlan};
pub use hooks::{CallbackPlan, HookPlan};
pub use initializers::{CallKind, InitCall, InitClear, InitEmptying, InitPin, InitSave, InitSlot, InitializerPlan, Occurrence, SlotId, SlotKind, SlotOrigin};
pub use recipes::{Deleter, HelperFamily, HelperKey, Recipe, RecipeId, RecipeKind};
pub use view::{HelperRef, OwnedPlan, PlanView, RecipeView};

use crate::ast::Item;
use crate::ir::concrete::{self, ConcreteBody, ConcreteProgram, OperandSite, Position, Slots};
use crate::ir::{Function, Place, Statement, TempId, Terminator, ValueKind};
use crate::load::Loaded;
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{self, Ty, TypeTable};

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
    lent_in_place: std::collections::BTreeSet<String>,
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
    /// answer [`parameter_form`] gives for a type the program spells.
    pub fn form(&self, ty: &Ty, mode: crate::ast::Mode) -> ParameterForm {
        form_of(ty, mode, |ty| self.lent_in_place.contains(&types::type_key(ty)))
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
        block: crate::ir::BlockId,
        /// One past the deferred body's last block.
        end: crate::ir::BlockId,
    },
}

/// The cleanup one scope runs when control leaves it on one path: exactly
/// the registrations that path reached, newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitCleanup {
    /// The scope left.
    pub scope: crate::ir::ScopeId,
    /// Where the cleanup begins.
    pub at: crate::ir::origins::ProgramPoint,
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
    sites: BTreeMap<OperandSite, Vec<Operation>>,
    moves: BTreeMap<OperandSite, MovePlan>,
    discards: BTreeMap<OperandSite, DiscardForm>,
    deferred_fills: std::collections::BTreeSet<OperandSite>,
    stable_storage: std::collections::BTreeSet<OperandSite>,
    names_storage: std::collections::BTreeSet<OperandSite>,
    stable_alias_sources: std::collections::BTreeSet<OperandSite>,
    reads_target: std::collections::BTreeSet<OperandSite>,
    self_reads_target: std::collections::BTreeSet<OperandSite>,
    reads_base: std::collections::BTreeSet<OperandSite>,
    checks: BTreeMap<OperandSite, PlannedCheck>,
    value_checks: BTreeMap<OperandSite, PlannedCheck>,
    len_forms: BTreeMap<OperandSite, crate::ir::LenForm>,
    slice_forms: BTreeMap<OperandSite, crate::ir::SliceForm>,
    text_forms: BTreeMap<OperandSite, crate::ir::TextForm>,
    template_forms: BTreeMap<OperandSite, crate::ir::TextForm>,
    box_allocs: BTreeMap<OperandSite, String>,
    call_forms: BTreeMap<OperandSite, CallForm>,
    closure_forms: BTreeMap<OperandSite, ClosureForm>,
    results: BTreeMap<OperandSite, ResultContinuation>,
    conditionals: BTreeMap<OperandSite, ConditionalPlan>,
    drops: std::collections::BTreeSet<OperandSite>,
    registrations: BTreeMap<OperandSite, OperandSite>,
    unreached: std::collections::BTreeSet<crate::ir::BlockId>,
    hoisted: std::collections::BTreeSet<OperandSite>,
    cleanups: Vec<ExitCleanup>,
    parameters: Vec<ParameterForm>,
    hidden_result: bool,
    field_ranges: BTreeMap<OperandSite, Vec<FieldRange>>,
    parts: BTreeMap<OperandSite, PartRange>,
    part_regions: BTreeMap<PartGroup, (usize, usize)>,
}

/// One part's index entry, as the verifier reads it.
pub(crate) struct PartEntry<'p> {
    /// The part's operand.
    pub(crate) site: &'p OperandSite,
    /// The list it indexes; `None` when its owner is missing.
    pub(crate) operations: Option<&'p [Operation]>,
    /// The owner: true for a conditional arm, with the arm's or the planned
    /// site's operand.
    pub(crate) owner: (bool, &'p OperandSite),
    /// The enclosing operand its siblings share, or its own operand.
    pub(crate) group: OperandSite,
    /// True when the part is alone in its group: its operand is the site.
    pub(crate) lone: bool,
    /// The first operation index.
    pub(crate) start: usize,
    /// The index after the last operation.
    pub(crate) end: usize,
}

/// Where the operations of one nested part of a store lie.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PartRange {
    /// The planned site, or the conditional arm, whose operations hold them.
    owner: PartOwner,
    /// The first operation index.
    start: usize,
    /// The index after the last operation.
    end: usize,
}

/// The operation list a part's range indexes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PartOwner {
    /// The operations of a planned site.
    Site(OperandSite),
    /// The operations of the conditional arm at this operand site.
    Arm(OperandSite),
}

/// The parts of one list that are siblings: those whose operands share the
/// enclosing operand, or a part whose operand is the site itself, alone.
type PartGroup = (PartOwner, OperandSite, bool);

/// The sibling group of the part at `site` in the list `owner` holds.
fn part_group(owner: &PartOwner, site: &OperandSite) -> PartGroup {
    match site.path.split_last() {
        Some((_, parent)) => (owner.clone(), OperandSite { block: site.block, position: site.position, path: parent.to_vec() }, false),
        None => (owner.clone(), site.clone(), true),
    }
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
    pub(crate) fn part_ranges(&self) -> impl Iterator<Item = PartEntry<'_>> {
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
    pub(crate) fn part_regions(&self) -> impl Iterator<Item = ((bool, &OperandSite), &OperandSite, bool, usize, usize)> {
        self.part_regions.iter().map(|((owner, group, lone), (start, end))| {
            let owner = match owner {
                PartOwner::Site(site) => (false, site),
                PartOwner::Arm(arm) => (true, arm),
            };
            (owner, group, *lone, *start, *end)
        })
    }

    /// Every site's field ranges, for the verifier.
    pub(crate) fn field_range_sites(&self) -> impl Iterator<Item = (&OperandSite, &[FieldRange])> {
        self.field_ranges.iter().map(|(site, ranges)| (site, ranges.as_slice()))
    }

    /// Empties the range of the part at `site`, for a test that corrupts the
    /// part index.
    #[cfg(test)]
    pub(crate) fn empty_part(&mut self, site: &OperandSite) {
        if let Some(range) = self.parts.get_mut(site) {
            range.end = range.start;
        }
    }

    /// Forgets every part, field range and part extent recorded at the
    /// statement or terminator of `site`, for a test that rebuilds a site's
    /// operations without its nested parts.
    #[cfg(test)]
    pub(crate) fn forget_parts_at(&mut self, site: &OperandSite) {
        let at = |known: &OperandSite| known.block == site.block && known.position == site.position;
        self.parts.retain(|known, _| !at(known));
        self.field_ranges.retain(|known, _| !at(known));
        self.part_regions.retain(|(_, group, _), _| !at(group));
    }

    /// The sites of every part, for a test that picks one.
    #[cfg(test)]
    pub(crate) fn part_sites(&self) -> Vec<OperandSite> {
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

    /// True when the value at `site` carries a deferred fill in its
    /// projection chain or nested literal.
    pub fn has_deferred_fill(&self, site: &OperandSite) -> bool {
        self.deferred_fills.contains(site)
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

    /// The first registration of the scope drop at `site`: the lowering
    /// repeats a drop's statement at each exit, and every copy names the same
    /// scope and registration order.
    pub fn drop_registration<'s>(&'s self, site: &'s OperandSite) -> &'s OperandSite {
        self.registrations.get(site).unwrap_or(site)
    }

    /// True when no path from the entry reaches `block`, nor the entry of the
    /// `defer` body it belongs to: such a block is never written.
    pub(crate) fn unreached(&self, block: crate::ir::BlockId) -> bool {
        self.unreached.contains(&block)
    }

    /// True when the fill at `site` sits inside an expression and releases
    /// the old value by a statement written before the whole expression,
    /// outer fills first.
    pub fn hoisted_release(&self, site: &OperandSite) -> bool {
        self.hoisted.contains(site)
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

    /// The concrete check decision of one value operand site.
    pub fn value_check(&self, site: &OperandSite) -> Option<&PlannedCheck> {
        self.value_checks.get(site)
    }

    /// The concrete form of a `len` value at `site`, when the shared graph
    /// left it unresolved for a generic instance.
    pub fn len_form(&self, site: &OperandSite) -> Option<crate::ir::LenForm> {
        self.len_forms.get(site).copied()
    }

    /// Records the concrete form of a `len` value at `site`.
    pub(crate) fn set_len_form(&mut self, site: OperandSite, form: crate::ir::LenForm) {
        self.len_forms.insert(site, form);
    }

    /// The concrete source form of a `slice` value at `site`, when the shared
    /// graph left it unresolved for a generic instance.
    pub fn slice_form(&self, site: &OperandSite) -> Option<crate::ir::SliceForm> {
        self.slice_forms.get(site).copied()
    }

    /// Records the concrete source form of a `slice` value at `site`.
    pub(crate) fn set_slice_form(&mut self, site: OperandSite, form: crate::ir::SliceForm) {
        self.slice_forms.insert(site, form);
    }

    /// The concrete conversion form of a text conversion call at `site`.
    pub fn text_form(&self, site: &OperandSite) -> Option<&crate::ir::TextForm> {
        self.text_forms.get(site)
    }

    /// Records the concrete conversion form of a text call at `site`.
    pub(crate) fn set_text_form(&mut self, site: OperandSite, form: crate::ir::TextForm) {
        self.text_forms.insert(site, form);
    }

    /// The concrete part conversion form of a template placeholder at `site`.
    pub fn template_form(&self, site: &OperandSite) -> Option<&crate::ir::TextForm> {
        self.template_forms.get(site)
    }

    /// Records the concrete part conversion form of a template placeholder.
    pub(crate) fn set_template_form(&mut self, site: OperandSite, form: crate::ir::TextForm) {
        self.template_forms.insert(site, form);
    }

    /// The concrete helper symbol of a `boxAlloc` call at `site`.
    pub fn box_alloc_callee(&self, site: &OperandSite) -> Option<&str> {
        self.box_allocs.get(site).map(String::as_str)
    }

    /// Records the concrete helper symbol of a `boxAlloc` call at `site`.
    pub(crate) fn set_box_alloc_callee(&mut self, site: OperandSite, callee: String) {
        self.box_allocs.insert(site, callee);
    }

    /// The planned invocation form of the call at `site`.
    pub fn call_form(&self, site: &OperandSite) -> Option<&CallForm> {
        self.call_forms.get(site)
    }

    /// Records the invocation form of the call at `site`.
    pub(crate) fn set_call_form(&mut self, site: OperandSite, form: CallForm) {
        self.call_forms.insert(site, form);
    }

    /// The planned C names of the closure value at `site`.
    pub fn closure_form(&self, site: &OperandSite) -> Option<&ClosureForm> {
        self.closure_forms.get(site)
    }

    /// Records the concrete C names of the closure value at `site`.
    pub(crate) fn set_closure_form(&mut self, site: OperandSite, form: ClosureForm) {
        self.closure_forms.insert(site, form);
    }

    /// The superseded-result releases, for a test that removes one.
    #[cfg(test)]
    pub(crate) fn results_mut(&mut self) -> &mut BTreeMap<OperandSite, ResultContinuation> {
        &mut self.results
    }

    /// The owned conditionals' arm plans, for a test that changes one.
    #[cfg(test)]
    pub(crate) fn conditionals_mut(&mut self) -> &mut BTreeMap<OperandSite, ConditionalPlan> {
        &mut self.conditionals
    }

    /// The planned sites, for a test that removes one.
    #[cfg(test)]
    pub(crate) fn sites_mut(&mut self) -> &mut BTreeMap<OperandSite, Vec<Operation>> {
        &mut self.sites
    }

    /// The blocks no path reaches, for a test that marks a reached one.
    #[cfg(test)]
    pub(crate) fn unreached_mut(&mut self) -> &mut std::collections::BTreeSet<crate::ir::BlockId> {
        &mut self.unreached
    }

    /// The exit cleanups, for a test that drops or reorders one.
    #[cfg(test)]
    pub(crate) fn cleanups_mut(&mut self) -> &mut Vec<ExitCleanup> {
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
    bodies: Vec<BodyPlan>,
    initializer_bodies: BTreeMap<String, BodyPlan>,
    initializers: Vec<InitializerPlan>,
    module_releases: Vec<(String, Vec<SlotId>)>,
    recipes: Vec<Recipe>,
    helpers: Vec<HelperKey>,
    boxes: Vec<RecipeId>,
    forms: ParameterForms,
    hooks: Vec<HookPlan>,
    closures: BTreeMap<usize, ClosurePlan>,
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
    #[cfg(test)]
    pub(crate) fn recipes_mut(&mut self) -> &mut Vec<Recipe> {
        &mut self.recipes
    }

    /// The initializer plans, for a test that changes one binding's releases.
    #[doc(hidden)]
    pub fn initializers_mut(&mut self) -> &mut Vec<InitializerPlan> {
        &mut self.initializers
    }

    /// The releases at the end of each module's initialization, for a test
    /// that drops one.
    #[cfg(test)]
    pub(crate) fn module_releases_mut(&mut self) -> &mut Vec<(String, Vec<SlotId>)> {
        &mut self.module_releases
    }

    /// The body plan list, for a test that drops a body's plan.
    #[cfg(test)]
    pub(crate) fn body_list_mut(&mut self) -> &mut Vec<BodyPlan> {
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
    pub(crate) fn helper_recipe(&self, key: &HelperKey) -> Option<RecipeId> {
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
            slots: body.slots(&context, graph),
            label: body_label(body, graph),
            sites: BTreeMap::new(),
            discards: BTreeMap::new(),
            checks: BTreeMap::new(),
            value_checks: BTreeMap::new(),
            results: BTreeMap::new(),
            conditionals: BTreeMap::new(),
            drops: std::collections::BTreeSet::new(),
            registrations: BTreeMap::new(),
            address_taken: concrete::address_taken_roots(graph),
            clear_temps: true,
            expression_fills: std::collections::BTreeSet::new(),
            deferred_error: None,
            hoisted: std::collections::BTreeSet::new(),
            unwritten_fills: std::collections::BTreeSet::new(),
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
            slots: body.slots(&context, graph),
            label: format!("{}::__cl_init", module),
            sites: BTreeMap::new(),
            discards: BTreeMap::new(),
            checks: BTreeMap::new(),
            value_checks: BTreeMap::new(),
            results: BTreeMap::new(),
            conditionals: BTreeMap::new(),
            drops: std::collections::BTreeSet::new(),
            registrations: BTreeMap::new(),
            address_taken: concrete::address_taken_roots(graph),
            clear_temps: true,
            expression_fills: std::collections::BTreeSet::new(),
            deferred_error: None,
            hoisted: std::collections::BTreeSet::new(),
            unwritten_fills: std::collections::BTreeSet::new(),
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
            name: wrapper.name.clone(),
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
    Ok(ActionPlan {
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
    })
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
    let mut forms = ParameterForms::new();
    for (key, ty) in structs {
        if !types.duplicable(&ty) {
            forms.lent_in_place.insert(key);
        }
    }
    forms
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
pub fn parameter_form(types: &TypeTable, ty: &Ty, mode: crate::ast::Mode) -> ParameterForm {
    form_of(ty, mode, |ty| !types.duplicable(ty))
}

/// The passing form of a formal, given which struct types are lent in place.
fn form_of(ty: &Ty, mode: crate::ast::Mode, lent_in_place: impl Fn(&Ty) -> bool) -> ParameterForm {
    let pointer = mode == crate::ast::Mode::Borrow
        && (ty.nullable || (matches!(ty.kind, crate::types::TyKind::Struct(..)) && lent_in_place(ty)));
    if pointer {
        ParameterForm::ByPointer
    } else {
        ParameterForm::ByValue
    }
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
    value_checks: BTreeMap<OperandSite, PlannedCheck>,
    results: BTreeMap<OperandSite, ResultContinuation>,
    conditionals: BTreeMap<OperandSite, ConditionalPlan>,
    drops: std::collections::BTreeSet<OperandSite>,
    registrations: BTreeMap<OperandSite, OperandSite>,
    /// The roots whose address the body takes.
    address_taken: Vec<crate::ir::PlaceBase>,
    /// True while every temporary source of a move is emptied, whether or
    /// not the body releases it later: everywhere but a value return without
    /// a result variable, which hands a temporary nothing releases straight
    /// to the caller.
    clear_temps: bool,
    /// The materializations the emitter fills inside an expression, whose
    /// nested work runs before their own release and which save nothing.
    expression_fills: std::collections::BTreeSet<OperandSite>,
    /// The first decision that could not be made where no error can be
    /// returned (a conditional arm's literal fields); reported when the body
    /// is planned.
    deferred_error: Option<PlanningError>,
    /// The expression fills whose release of the old value is written as a
    /// statement before the expression.
    hoisted: std::collections::BTreeSet<OperandSite>,
    /// The fills the emitter never writes: inside an expression of an arm
    /// of a discarded conditional that only runs its arms' guards.
    unwritten_fills: std::collections::BTreeSet<OperandSite>,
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
        self.expression_fills = self.expression_fills();
        let mut value_checks: Vec<(OperandSite, PlannedCheck)> = Vec::new();
        crate::ir::concrete::for_each_operand(graph, |site, value| {
            if let Some(check) = checks::plan_value(site, value, &self.slots, self.types) {
                value_checks.push((site.clone(), check));
            }
        });
        self.value_checks.extend(value_checks);
        let defers = exits::DeferRanges::of(graph);
        let mut first_drops: BTreeMap<(usize, u32), OperandSite> = BTreeMap::new();
        for (block_id, block) in graph.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                let site = OperandSite {
                    block: block_id,
                    position: Position::Statement(index),
                    path: Vec::new(),
                };
                let ops = match &instr.statement {
                    Statement::Drop { place, scope, order } => {
                        self.drops.insert(site.clone());
                        let first = first_drops.entry((*scope, *order)).or_insert_with(|| site.clone()).clone();
                        self.registrations.insert(site.clone(), first);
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
                    Statement::Guards { .. }
                    | Statement::Borrow { .. }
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
        let mut materializations = Vec::new();
        concrete::for_each_operand(graph, |site, value| {
            if matches!(value.kind, ValueKind::Materialize { .. }) {
                materializations.push((site.clone(), value));
            }
        });
        for (site, value) in materializations {
            if self.unwritten_fills.contains(&site) {
                self.entry(site, Vec::new());
                continue;
            }
            let ops = self.plan_materialize(&site, value)?;
            self.entry(site, ops);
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
        Ok(BodyPlan {
            sites: self.sites,
            moves,
            discards: self.discards,
            deferred_fills: aux.deferred_fills,
            stable_storage: aux.stable_storage,
            names_storage: aux.names_storage,
            stable_alias_sources: aux.stable_alias_sources,
            reads_target: aux.reads_target,
            self_reads_target: aux.self_reads_target,
            reads_base: aux.reads_base,
            checks: self.checks,
            value_checks: self.value_checks,
            len_forms: BTreeMap::new(),
            slice_forms: BTreeMap::new(),
            text_forms: BTreeMap::new(),
            template_forms: BTreeMap::new(),
            box_allocs: BTreeMap::new(),
            call_forms: BTreeMap::new(),
            closure_forms: BTreeMap::new(),
            results: self.results,
            conditionals: self.conditionals,
            drops: self.drops,
            registrations: self.registrations,
            unreached: unreached_blocks(graph),
            hoisted: self.hoisted,
            cleanups,
            parameters,
            hidden_result,
            field_ranges: self.site_field_ranges,
            parts: self.part_ranges,
            part_regions: self.part_regions,
        })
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
            ValueKind::Materialize { value: inner, .. }
            | ValueKind::Cast { value: inner, .. }
            | ValueKind::DiscardThen { value: inner, .. } => self.value_param_origin(inner),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.value_param_origin(then_value) || self.value_param_origin(else_value),
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } | ValueKind::Intrinsic { .. } => {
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
