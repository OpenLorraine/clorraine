//! Ownership, moves, initialization, and drop planning.
//!
//! This stage runs after the type stage on a program that already passed name
//! resolution and typing. It lowers each function body into the typed
//! control-flow IR of [`crate::ir`] while checking the ownership rules: a
//! local must be assigned on every path before it is read, a move-only value
//! transfers by move and invalidates its source, partial moves are limited to
//! top-level fields, a live loan blocks a move or a write of its owner, and a
//! view may not escape its origin. The checks use the types the type stage
//! recorded, so the two stages cannot disagree about the type of an
//! expression.
//!
//! A loan is live from its creation until its last use on any path: the walk
//! records the loan events and the liveness pass computes each loan's region
//! over the emitted graph, so a view that is never used again blocks nothing.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{
    Arg, AssignOp, BinaryOp, Block, ConstStmt, ElseBranch, Expr, ExprKind, ForCStmt, ForInStmt,
    ForInit, FuncDecl, IfStmt, IntrinsicArg, Item, LambdaBody, LambdaParam, LetStmt, Mode, Param,
    ScalarType, Stmt, SwitchLabel, SwitchStmt, TemplatePiece, Type, TypeKind, UnaryOp,
};
use crate::borrow::{
    is_elided_view, is_handle_or_aggregate, is_lend_candidate, is_nullable_capable, is_view,
    is_view_like, is_whole_slot_view, LoanKind, Provenance,
};
use crate::diag::{Diagnostic, Diagnostics};
use crate::ffi::{self, UnsafeOp};
use crate::ir::{
    self, BlockId, BranchShape, Builder, LoopKind, Place, Release, Statement, Terminator, Value,
    ValueKind,
};
use crate::load::Loaded;
use crate::sema::SemaOutput;
use crate::span::Span;
use crate::types::{
    resolve_ty_folded, substitute_instance, view_type, CaptureInfo, CaptureMode, Ty, TyKind,
};

pub mod program;

mod array_views;
mod bindings;
mod checker;
mod emission;
mod entry;

mod call;
mod call_check;
mod expr;
mod flow;
mod generics;
mod global_uses;
pub(crate) use generics::lifted_needs_specialization;
mod initializer_lowering;
mod instance_check;
mod liveness;
pub(crate) mod methods;
mod flow_state;
pub(crate) mod lower;
mod loops;
mod place;
mod sequencing;
mod scopes;
pub(crate) use sequencing::for_each_child;
pub use sequencing::OperandClass;
pub(crate) use sequencing::pin_positions;
mod statement_owners;
mod statements;

use flow::{
    Binding, BindingKind, DeferEntry, ExitFrame, FlowState, LiteralViews, PlaceState, PlaceTarget,
    Scope,
};
use statement_owners::{CreatedOwner, PendingRelease};
use liveness::{AccessKind, LoanEvent, LoanEventKind, LoanId, LoanOrigin, LoanOwner, Position};

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod scope_tests;
#[cfg(test)]
mod tests;

use program::{Callee, ProgramInfo, StdlibEffect};
/// Remedy shared by every rejected lend store.
///
/// The `borrow T?` exception covers only the slot's own incoming value. A
/// different lend's value or view is still rejected, while a static view and
/// a newly owned value remain legal.
pub(crate) const LEND_STORE_HELP: &str = "declare the parameter `take` or by value; a `borrow T?` slot may hold its own incoming value, a static view, or a newly owned value";

/// What the ownership stage hands to the emitter.
pub struct OwnershipOutput {
    /// The lowered control-flow graph of every function body.
    pub functions: Vec<ir::Function>,
    /// The generic instantiation set and copy obligations.
    pub monomorphization: ir::Monomorphization,
    /// Lowered IR bodies for module initializers whose globals are simple
    /// literals, keyed by module name. Other modules still use the legacy
    /// backend initializer lowering.
    pub initializer_functions: BTreeMap<String, ir::Function>,
    /// The lifted site of each module-initializer lambda, keyed by the lambda
    /// node's address.
    ///
    /// A module initializer has no enclosing body, so its capture-less lambdas
    /// are lifted by the synthetic context in [`check`]; the emitter resolves
    /// the initializer's callable through this map.
    pub init_lambdas: BTreeMap<usize, usize>,
    /// The resolved `freedBy` deleter of every handle, keyed by handle name.
    ///
    /// The validator and the emitter read the same identity, so a dotted name
    /// can never be mangled twice and a module-scoped simple name resolves in
    /// the handle's declaring module.
    pub deleter_identities: BTreeMap<String, program::DeleterRef>,
    /// The generated wrappers that install callback environments around a
    /// synchronous C hook call.
    ///
    /// Each wrapper is emitted once and called from the hook call site. The
    /// action planner copies these records into its hook plans, which the
    /// emitter reads to render the declarations, wrapper bodies, and
    /// environment extras.
    pub hook_wrappers: Vec<HookWrapper>,
    /// True when the program's own code handles a pointer to storage that
    /// can hold a view or a pointer, so unsafe code may keep a lent view
    /// through a pointer no call passes. Every call then keeps the owners it
    /// makes until its function returns, and every module initializer keeps
    /// its owners until the init function ends.
    pub launders_view_pointers: bool,
    /// The calls that get an array itself although a later argument has an
    /// effect, because the called function hands out a view of it.
    pub passed_arrays: crate::ir::array_params::PassedArrays,
}

/// One capturing callback of a generated hook wrapper.
#[derive(Clone, Debug)]
pub struct HookCallback {
    /// The callback's argument position in the `ffi` call.
    pub arg: usize,
    /// The capturing closure's ephemeral type.
    pub closure: crate::types::ClosureTy,
    /// The environment-stack id the trampoline looks up.
    pub hook_id: usize,
}

/// A generated wrapper that installs each callback's environment for one call.
///
/// The wrapper has the original `ffi` parameters plus one environment pointer
/// per capturing callback. It pushes a caller-frame node for each environment,
/// calls the original C symbol, and pops the nodes in reverse order.
#[derive(Clone, Debug)]
pub struct HookWrapper {
    /// The generated C symbol.
    pub name: String,
    /// The original `ffi` C symbol the wrapper forwards to.
    pub callee: String,
    /// The original `ffi` parameter types in source order.
    pub params: Vec<Ty>,
    /// The original `ffi` parameter modes in source order.
    pub modes: Vec<crate::ast::Mode>,
    /// The checked result type in ABI terms.
    pub returns: Ty,
    /// The capturing callbacks in argument order.
    pub callbacks: Vec<HookCallback>,
}

pub use entry::check;
pub(in crate::own) use entry::maybe_owns_ty;
pub(in crate::own) use global_uses::{
    collect_global_value_uses, function_identity, take_path_is_view, TakeCallArgument, TakeViewRequirement,
};

/// High bit set on a temporary id that stands for a deferred fill rather
/// than a real compiler temporary.
///
/// A deferred fill is stored in the checker's pending table while lowering;
/// its value is an ordinary `Temp` carrying this tag so the graph never needs
/// a materialization value kind. Settlement replaces the marker with the real
/// temporary or destination place before the function graph leaves the
/// ownership stage.
const PENDING_TEMP_TAG: ir::TempId = 1 << 31;

/// The marker id of a deferred fill carried by `value`, when it is one.
pub(super) fn pending_marker_id(value: &Value) -> Option<ir::TempId> {
    match &value.kind {
        ValueKind::Temp(id) if id & PENDING_TEMP_TAG != 0 => Some(*id),
        _ => None,
    }
}

/// Where one deferred fill lands on its evaluated path.
#[derive(Clone, Debug)]
enum PendingTarget {
    /// A real compiler temporary.
    Temp(ir::TempId),
    /// A named destination place (a generated owner local).
    Place(Place),
}

/// One fill deferred until the path that evaluates its value is known.
#[derive(Clone, Debug)]
struct PendingFill {
    /// The destination the fill stores into.
    target: PendingTarget,
    /// The value evaluated and stored by the fill.
    value: Value,
    /// Source places emptied after the fill on the evaluated path.
    move_outs: Vec<Place>,
    /// Values emptied through their own storage after the fill.
    value_move_outs: Vec<Value>,
    /// True when the consumer adopts the value and the destination release is
    /// suppressed on re-fill.
    adopting: bool,
    /// True once the fill has been emitted into statements. The record stays
    /// available so diagnostics that inspect a cloned pre-settlement value can
    /// still see the destination and backing it names.
    settled: bool,
}

/// Checks one function body and lowers it to the typed control-flow IR.
struct FunctionChecker<'a, 'd> {
    /// Program-wide ownership facts.
    program: &'a ProgramInfo<'a>,
    /// The loaded program, for module-aware global resolution.
    loaded: &'a Loaded,
    /// The module the function is declared in.
    module: &'a crate::load::Module,
    /// The types the type stage computed.
    sema: &'a SemaOutput,
    /// Lifted lambda sites of the current module initializer, keyed by the
    /// lambda node's address.
    initializer_lambdas: BTreeMap<usize, usize>,
    /// The function being checked.
    decl: &'a crate::ast::FuncDecl,
    /// The handle whose ordinary deleter this function is, when it is one.
    ///
    /// The deleter's own `take T` parameter must not be dropped at scope exit:
    /// the drop would call this function again. The body is required to release
    /// the parameter explicitly, and the AST check reports a body that does not.
    deleter_handle: Option<String>,
    /// Generic parameter names in scope.
    type_params: Vec<String>,
    /// The declared return type.
    returns: Ty,
    /// Lexical scopes from outermost to innermost.
    scopes: Vec<Scope>,
    /// Every binding declared so far.
    bindings: Vec<Binding>,
    /// The current flow state.
    state: FlowState,
    /// The place-state reports already emitted at each site.
    ///
    /// The site is the binding, the span's start, and the code. The update
    /// paths read a place twice and write it again — the operand walk, the
    /// read check, and the write check — so one site would otherwise repeat
    /// the same state error up to three times; the first report at a site
    /// emits and later reports for the same site are suppressed. Reads of one
    /// site share the span's start even when they select different projections
    /// (an element read also reads its base), so the projections are not part
    /// of the identity; they rank the reports instead, and a later report with
    /// more projections replaces the whole-place one at the same site. The
    /// value is the emitted diagnostic's index and the report's rank.
    state_reports: BTreeMap<(usize, u32, &'static str), (usize, usize)>,
    /// Number of enclosing `unsafe` constructs.
    unsafe_depth: u32,
    /// View-like lend parameters of the function, an elision candidate count.
    elision_candidates: usize,
    /// True when a returned view derives from static storage or a local, so
    /// the elision count should stay silent.
    suppress_elision: bool,
    /// The single view-like lend candidate of the function, when there is
    /// exactly one; the elision postlude compares the return's actual
    /// derivation against it.
    elision_candidate: Option<String>,
    /// True when a view-return candidate's declared type mentions a parameter.
    elision_type_param_candidate: bool,
    /// The view-return candidates' declared types and names.
    elision_candidate_types: Vec<(String, crate::types::Ty)>,
    /// The parameter the returned view derives from, when it is a parameter.
    view_return_source: Option<String>,
    /// The frame-local binding a type-parameter return reads.
    ///
    /// A return typed by a parameter becomes a view only at its view
    /// instances; a local owner returned there is the concrete `E10035`
    /// escape, which the instance audit reports.
    view_return_local_owner: Option<String>,
    /// True when a type-parameter return reads a fresh owned temporary.
    ///
    /// The view has no local name and no parameter source; the instance audit
    /// reports the concrete one-candidate rule when the return is a view.
    view_return_fresh: bool,
    /// True when different returns derive from different parameters.
    view_return_source_mixed: bool,
    /// The parameter and member path of every direct returned view.
    view_return_paths: Vec<(String, Vec<crate::types::PlacePathStep>)>,
    /// True when an observed view return derives from something other than
    /// the single candidate, so the postlude reports `E10036` even though the
    /// candidate count is one.
    return_derivation_mismatch: bool,
    /// Number of enclosing array-literal lowerings whose target is a
    /// view-element array: those elements keep their sources in place, so the
    /// view binding loans or adopts each element's backing instead of moving
    /// it out.
    view_array_literal_depth: u32,
    /// True when the current store destination is a local binding of this
    /// function frame, so a view-element array may adopt an element backing in
    /// this scope. A destination that outlives the frame — a global, a
    /// borrowed parameter slot, or a projected target — keeps the derived
    /// element in place instead.
    view_destination_adopts: bool,
    /// True while lowering an initializer for a view destination.
    ///
    /// A conditional arm storing fresh owned calls into a `str` or view-array
    /// destination binds each backing to a scope owner, so the views copied
    /// into the destination stay valid after the branch joins.
    guarded_view_destination: bool,
    /// Locals initialized by a view-returning call whose argument roots at a
    /// fresh call.
    ///
    /// The generated owner is released on the loop back-edge; a later store of
    /// this local into an outer binding takes the explicit loop-escape check,
    /// which reports at the store that hands the view out.
    call_view_locals: BTreeSet<usize>,
    /// Generated owners whose escape from a loop body the walk has reported.
    ///
    /// The explicit loop-escape check reports at the store that hands the
    /// view out, while the loan graph sees the same escape at the loan's
    /// creation. One escape keeps one report, so the liveness pass withholds
    /// its own report for these owners.
    reported_escape_owners: BTreeSet<usize>,
    /// Where the struct literal currently being evaluated lands, which
    /// decides whether a caller-backed view field may remain: a frame
    /// destination and a return keep it, every other destination keeps
    /// module storage alone.
    literal_views: LiteralViews,
    /// True while the value of a discarded conditional statement is being
    /// checked.
    ///
    /// The statement drops whichever arm it selects, so a struct literal's
    /// field there is a read: nothing stores the value, and the source binding
    /// stays usable afterwards.
    discarded_conditional: bool,
    /// True while a discarded literal's field value is being checked.
    ///
    /// The field is read rather than stored, so an array literal inside it
    /// reads its elements the same way; an array literal that *is* a discarded
    /// arm keeps the ordinary element rules, exactly as the direct statement
    /// spelling does.
    discarded_literal_field: bool,
    /// Number of enclosing discarded conditionals: their arms materialize a
    /// fresh owning result into a statement temporary the guard fills on the
    /// arm's own path, so the statement's release frees exactly the arm that
    /// ran.
    discard_conditional_depth: u32,
    /// The control-flow graph being built.
    builder: Builder,
    /// Type of each compiler-created temporary, by creation order.
    temps: Vec<Ty>,
    /// Deferred materialization fills keyed by their marker temporary id.
    pending_fills: BTreeMap<ir::TempId, PendingFill>,
    /// Next marker suffix for a deferred fill.
    next_pending_fill: u32,
    /// Source span of the construct currently being walked; attached to the IR
    /// statements and terminators it emits.
    current_span: Span,
    /// Open loops and switches, innermost last.
    exits: Vec<ExitFrame>,
    /// Deferred blocks registered by the open scopes, in registration order.
    defer_entries: Vec<DeferEntry<'a>>,
    /// Registrations whose deferred block is currently being checked.
    ///
    /// A deferred block's own return path re-enters the enclosing scope's
    /// cleanup, so without this guard the same block would be checked again
    /// while its first check is still running. Each registration is checked
    /// once per cleanup run and once per exit edge.
    active_defer_checks: BTreeSet<u32>,
    /// The ordered loan event log for the function being checked.
    events: Vec<LoanEvent>,
    /// The next ordinal to hand out in each block's event sequence.
    next_ordinal: BTreeMap<BlockId, usize>,
    /// Stable identity of the persistent loan a view derivation creates.
    ///
    /// A loan is keyed by where it is created, not by allocation order, so the
    /// same derivation gets the same id in a speculative pass and on the
    /// reporting pass. That stability is what lets a loan created in a loop body
    /// or a deferred block be seen at the loop head and after the scope, where
    /// the speculative pass must carry it before the reporting pass records it.
    loan_ids: BTreeMap<LoanOrigin, LoanId>,
    /// The written name of every binding ever declared, by binding index.
    ///
    /// The name table outlives the binding's truncation at a deferred block's
    /// exit, so a diagnostic about a loan whose owner was declared there still
    /// names the owner instead of falling back to `?`.
    binding_names: BTreeMap<usize, String>,
    /// The joined state of every `continue` edge, by its target block.
    ///
    /// A `continue` returns to the loop head (or the `for` step), so its state
    /// must join the loop entry: a loan the edge creates is live at the body
    /// top, in the condition, and after the loop. The target block identifies
    /// the loop, so nested loops do not mix their continue edges.
    continue_states: BTreeMap<BlockId, FlowState>,
    /// The block a currently checked deferred block is anchored to.
    ///
    /// While a deferred block is checked on an exit edge its IR is lowered
    /// against a discarded clone, so the clone's block ids must not leak into
    /// the log. Every event recorded while this is set is placed at `anchor`
    /// block and in the order it is recorded, so the block's own statements run
    /// in order between the edge and the owner releases that follow it.
    defer_anchor: Option<BlockId>,
    /// Next cleanup registration number, shared by bindings and `defer`
    /// entries so a scope's cleanup can interleave them in one reverse order.
    next_registration: u32,
    /// Next name suffix for a compiler-owned temporary local that takes an
    /// unnamed owned call result so the scope cleanup can release it.
    next_owned_temp: u32,
    /// Generated-owner ids whose bindings a rolled-back deferred pass removed.
    ///
    /// A deferred block is checked once per exit edge against a discarded
    /// graph and its binding table range is rolled back afterwards, while the
    /// loan events it recorded stay for the liveness report. The generated
    /// owners it declared are therefore remembered here so the report can
    /// still render their phrase; an id a later binding has since taken is
    /// dropped from the report's set by comparing it against the live table.
    rolled_back_generated: BTreeSet<usize>,
    /// Destination temporaries and released generated owners of the statement
    /// currently being checked, in creation order.
    ///
    /// A value stored into a compiler temporary to be read later in the same
    /// statement owns its storage only until the statement ends. Every
    /// destination materialization whose type needs a drop joins this list, and
    /// the statement's end drains it in reverse creation order. Transfer
    /// temporaries (a take-call result, an aggregate-literal adoption) never
    /// join: their destination already owns the value. A generated owner joins
    /// at its creation position when its full expression turns out not to hand
    /// a lend onward.
    pending_releases: Vec<PendingRelease>,
    /// The generated owners the full expressions being checked created, in
    /// creation order; each full expression owns the entries above the floor
    /// it opened.
    created_owners: Vec<CreatedOwner>,
    /// True while the statement being checked stores a view in a place that
    /// lasts, so the owners it makes stay until the function returns.
    keeps_owners: bool,
    /// True while the arguments of the library's `get` are checked. It takes
    /// its array as a writable lend, because the view it returns can be written,
    /// but it changes nothing itself.
    lends_to_get: bool,
    /// Nesting depth of the operands that are evaluated only conditionally.
    ///
    /// Inside a `&&`/`||` right operand or a `?:` arm, a call's `take`
    /// move-out must not run eagerly: it is carried on the materialized value
    /// and emitted on the evaluated path instead.
    defer_move_outs: u32,
    /// The written names that are the operand of `&` anywhere in the
    /// function body, lambda bodies included.
    ///
    /// A scalar read of such a local is never stable, because any call can
    /// change it through the pointer; the operand classifier reads this set.
    address_taken: BTreeSet<String>,
    /// How many loops so far took the flat label-and-`goto` form; a loop
    /// whose body raises it is flat too.
    flat_loops: usize,
    /// How many lambda bodies enclose the code being lowered.
    lambda_depth: u32,
    /// True while lowering a loop condition whose lowering emits loop-head
    /// statements anyway (a call argument with no C value form, or a
    /// projection of a call result).
    ///
    /// Such a loop already takes the flat label-and-`goto` form, whose head
    /// block reruns before every test, so the condition's pins become head
    /// statements too: every operand then settles in source order, instead of
    /// a deferred per-iteration fill running after a later head statement.
    loop_condition_statements: bool,
    /// True while lowering a loop condition in which an operand with an effect
    /// stands before one whose value a statement stores, so each operand
    /// settles into the loop head at its own position.
    loop_condition_in_order: bool,
    /// True when the last lowered loop condition emitted check-test
    /// statements that the structured loop body prints before the test.
    loop_check_test_statements: bool,
    /// The order pins of a fixed-array literal's leaf elements, in source
    /// order, while the literal and its nested rows are lowered.
    ///
    /// A fixed-array literal is stored element by element after all of its
    /// elements are lowered, so a pin emitted inside one element would run
    /// ahead of an earlier element's unpinned parts; the outermost literal
    /// therefore decides the pins over all its leaves (nested rows flattened)
    /// at once, and each leaf takes its flag in turn.
    literal_leaf_pins: Option<std::collections::VecDeque<bool>>,
    /// True while a loop condition is being lowered.
    ///
    /// A loop condition has its own owned-call materialization and release
    /// plumbing, so the member-receiver bind must not also fire there: the
    /// condition machinery already binds the calls it contains.
    in_loop_condition: bool,
    /// True while a loop test's condition is drained, so a deferred
    /// materialization stays for the planner instead of expanding into a
    /// branch result temporary.
    loop_condition_drain: bool,
    /// True while a `let` or `const` initializer is stored, so a conditional
    /// initializer lowers to explicit branches instead of the assignment
    /// conditional plan.
    in_declaration_initializer: bool,
    /// True while lowering a loop test, whose deferred checks were not
    /// emitted at expression-lowering time and must be written by the branch
    /// settlement pass.
    force_checks: bool,
    /// True while the ownership pass evaluates a loop condition.
    ///
    /// The lowering flag marks the deferred-emission context after the
    /// expression is evaluated; the take-argument check needs the same
    /// context during evaluation.
    in_loop_condition_check: bool,
    /// True while an arm of a conditional that was lowered in an eager context
    /// is being lowered.
    ///
    /// The arm's value travels into a store the enclosing construct emits, so
    /// the store fills the arm's fields itself: a literal inside the arm must
    /// not materialize into its own destination the way a guard operand does.
    /// The flag stays set through nested conditionals, because their arms are
    /// stored by the same construct.
    eager_conditional_arm: bool,
    /// True while the conditional about to be lowered is what a view points
    /// into: an arm that names storage stays that place instead of a copy.
    view_source_conditional: bool,
    /// Which temporaries are destinations the compiler releases at the
    /// statement's end, parallel to `temps`.
    ///
    /// A projection of such a temporary reads storage the release will free,
    /// so no second owner may be bound for it. A transfer temporary is not a
    /// destination: its value travels to a binding that owns it.
    destination_temps: Vec<bool>,
    /// Which temporaries are order-pin snapshots of a lent read, parallel to
    /// `temps`.
    ///
    /// In a generic body such a snapshot copies a place whose type may own at
    /// an instance. The place keeps its value, so the snapshot only reads it:
    /// binding it to an owner of its own would release the caller's value.
    lent_snapshot_temps: Vec<bool>,
    /// True while an order pin is taken for a value whose consumer only lends
    /// it (a call argument that is neither `take` nor `borrow`): a conditional
    /// that selects lent reads is then a snapshot owned by the selected place.
    pin_lends: bool,
    /// False while lowering a deferred block, whose bindings are not kept in
    /// the function's local list, so an owned temporary must not be bound
    /// there.
    materialize_owned_temporaries: bool,
    /// False during a speculative pass, which computes state without reporting.
    /// True while lowering the speculative loop pass, whose IR — and whose
    /// lifted-function records — is discarded and re-lowered by the real pass.
    /// A `defer` registration lowering also reports no diagnostics, but its IR
    /// is emitted, so its records must survive.
    speculative_lowering: bool,
    /// Depth of a structural `len` operand whose concrete form may still fold
    /// to a constant extent, so its inner expression must stay inline and
    /// unevaluated.
    suppress_scalar_settlement: usize,
    /// The inner temporary owners a view temporary's assigned value read
    /// through, retained when a deferred materialization is settled into a
    /// plain statement temporary.
    temp_loan_owners: std::collections::BTreeMap<ir::TempId, std::collections::BTreeSet<ir::TempId>>,
    /// The view backings a value materialized into a plain statement temporary
    /// carries, so a later ownership walk through that temporary still names
    /// the owner storage the views read.
    temp_carried_owners: std::collections::BTreeMap<ir::TempId, std::collections::BTreeSet<super::own::LoanOwner>>,
    report_diagnostics: bool,
    /// True while lowering a `defer` body.
    ///
    /// The body's owners stay in the block's own scope instead of moving to
    /// the function body: the deferred copy runs from every cleanup edge, so a
    /// body-scope release would run once for the whole program rather than
    /// once per execution.
    defer_body: bool,
    /// Next initializer-local slot for a projection root retained by a view
    /// destination.
    next_init_view_root: u32,
    /// True while lowering an initializer whose destination stores a view, so
    /// settled view stores record their owning backing places.
    retain_view_backings: bool,
    /// Owning backing places recorded while settling view stores in an
    /// initializer destination.
    view_retention_places: Vec<ir::Place>,
    /// Alias links from a stored aggregate position to the place it copies,
    /// recorded while lowering an initializer whose destination stores a view.
    /// Later selected view positions resolve through these links to the owning
    /// backing place they borrow.
    view_backing_aliases: Vec<(ir::Place, ir::Place)>,
    /// The later-use duplicability duties this body owes its instances.
    ///
    /// The checker records each maybe-owning store whose source is used again;
    /// the per-instance audit discharges every duty against each recorded
    /// concrete instantiation.
    duplicable_requirements: Vec<ir::RequiresDuplicable>,
    /// Later-use duties already recorded, keyed by the binding and its moved
    /// paths. A later use updates the destinations, the strict flag, and the
    /// reported span instead of adding a second duty.
    recorded_duplicable:
        BTreeMap<(usize, Vec<Vec<crate::types::PlacePathStep>>, u32, u32), usize>,
    /// The source field paths a view loan names.
    ///
    /// A carrier loan is keyed by its owner for liveness, but a write to a
    /// different field of that owner does not invalidate the view. The paths
    /// let the write check skip a conflict only when every loan on the owner
    /// reaches a disjoint member path. An empty entry keeps the whole-owner
    /// judgment.
    loan_source_paths:
        BTreeMap<LoanId, Vec<Vec<crate::types::PlacePathStep>>>,
    /// The borrowed-element move duties this body owes its instances.
    ///
    /// A value-consuming move through a `for (borrow e in xs)` element alias
    /// is the v1 element-move limit once the moved place owns. While the
    /// moved type is still a parameter or unresolved the checker records the
    /// duty; the per-instance audit reports the same limit for the first
    /// owning substitution.
    element_move_requirements: Vec<ir::RequiresElementMove>,
    /// The lend-move duties this body owes its instances.
    ///
    /// A lend moved into an owned position under a still-parameter type is
    /// judged after substitution: the per-instance audit reports `E10034` when
    /// the type argument owns.
    not_lend_requirements: Vec<ir::RequiresNotLend>,
    /// The whole out-slot store duties this body owes its instances.
    ///
    /// A whole store into a `borrow` slot whose declared type still mentions a
    /// type parameter is judged after substitution: a nullable instance
    /// reports `E10034` when the source is a different lend, while a `take`,
    /// static, own-value, or non-nullable substitution keeps the ordinary
    /// rule.
    whole_out_slot_store_requirements: Vec<ir::RequiresWholeOutSlotStore>,
    /// The element-loop iterable duties this body owes its instances.
    ///
    /// A loop over an opaque `T` accepts the declaration because its instance
    /// may be an array; the per-instance audit reports `E10043` when the
    /// substituted sequence or its element cannot be bound.
    iterable_requirements: Vec<ir::RequiresIterable>,
    /// The out-slot place duties this body owes its instances.
    ///
    /// A nullable borrow slot whose declared type still mentions a type
    /// parameter is judged after substitution: the per-instance audit applies
    /// the exact-place rule when the type argument makes the slot nullable.
    out_slot_duties: Vec<ir::RequiresOutSlotPlace>,
    /// The lend-slot store duties this body owes its instances.
    ///
    /// A whole-value store into a lend slot whose declared type still mentions
    /// a type parameter is judged after substitution: the per-instance audit
    /// reports `E10034` when the type argument owns the slot and stays exempt
    /// when the slot is nullable.
    storable_slot_requirements: Vec<ir::RequiresStorableSlot>,
    /// The whole-binding self-assign duties this body owes its instances.
    ///
    /// A self-assign through a lend root whose declared type still mentions a
    /// type parameter is judged after substitution: the per-instance audit
    /// reports the owning or nullable diagnostic, while a duplicable or view
    /// substitution stays accepted.
    self_assign_requirements: Vec<ir::RequiresSelfAssign>,
    /// The opaque-member store duties this body owes its instances.
    ///
    /// A store into a projection the declaration sees through a type parameter
    /// is judged after substitution: a view member accepts the widened value
    /// (and reports the escape when the carrier is returned), while an owned
    /// member keeps the concrete implicit-conversion judgment.
    opaque_store_requirements: Vec<ir::RequiresOpaqueStore>,
    /// The view-return candidate duties this body owes its instances.
    ///
    /// A view return whose candidates include a `borrow T` cannot decide the
    /// elision count until the instance supplies T; the per-instance audit
    /// reports the frozen view-return rule when the substituted candidates are
    /// not exactly the returned parameter.
    view_return_requirements: Vec<ir::RequiresViewReturnCandidates>,
    /// The narrowed-arm duties this body owes its instances.
    ///
    /// A nullable conditional arm at a type-parameter destination is judged
    /// per instance. The declaration records which arms its own flow already
    /// narrowed, so the instance reports only the arms that can still be null.
    conditional_narrowing_requirements: Vec<ir::RequiresConditionalArmNarrowing>,
    /// The `len` operands this body owes its instances.
    ///
    /// A generic `len(x)` can be a scalar at one instance and an array at
    /// another; the declaration records the site and the audit applies the
    /// frozen length surface after substitution.
    len_operand_requirements: Vec<ir::RequiresLenOperand>,
    /// The template placeholders this body owes its instances.
    ///
    /// A placeholder whose type is still a parameter has no formattability or
    /// nullability at the declaration; the instance audit substitutes the
    /// bindings and applies E10500/E10010, judging a conditional's arms
    /// separately.
    template_placeholder_requirements: Vec<ir::RequiresTemplatePlaceholder>,
    /// Template placeholder sites already recorded, so one site owes one duty.
    recorded_template_placeholders: BTreeSet<(u32, u32)>,
    /// Flow narrowing observed at each message that needs an instance type.
    intrinsic_message_narrowing: BTreeMap<crate::sema::IntrinsicMessageSite, bool>,
    /// Take view stores deferred to the call-site summary.
    take_view_requirements: Vec<TakeViewRequirement>,
    /// Take-view sites already recorded, so one store site reports once.
    recorded_take_escapes: BTreeSet<(String, u32, u32)>,
    /// Every normal/dot user-call argument recorded for the summary.
    take_call_arguments: Vec<TakeCallArgument>,
    /// Function declarations used as values, so their call forms are unknown.
    function_value_uses: BTreeSet<String>,
    /// Opaque-store sites already recorded, so one site owes one duty.
    recorded_opaque_stores: BTreeSet<(String, u32, u32)>,
    /// `len` operand sites already recorded, so one site owes one duty.
    recorded_len_operands: BTreeSet<(u32, u32)>,
    /// Move sites already recorded, so one site owes one lend duty.
    recorded_not_lend: BTreeSet<(String, u32, u32)>,
    /// Store spans that already emitted the concrete lend-move report.
    reported_store_spans: BTreeSet<(u32, u32)>,
    /// Whole out-slot store sites already recorded, so one site owes one duty.
    recorded_whole_out_slot_store: BTreeSet<(String, u32, u32)>,
    /// Store sites already recorded, so one site owes one slot duty.
    recorded_storable_slot: BTreeSet<(String, u32, u32)>,
    /// Self-assign sites already recorded, so one site owes one duty.
    recorded_self_assign: BTreeSet<(String, u32, u32)>,
    /// Later-use duties already recorded, keyed by the binding and the
    /// conflicting moved paths, so one moved-place set owes one duty.
    /// Move sites already recorded, so one site owes one element-move duty.
    ///
    /// The speculative loop pass lowers the same body twice, so the site —
    /// the binding and the span — identifies one duty.
    recorded_element_moves: BTreeSet<(usize, u32, u32)>,
    /// The lifted functions of every lambda this function lowers.
    ///
    /// A lambda's body becomes a file-scope `static` C function, so it is
    /// collected here and appended to the program's function list once the
    /// enclosing body is checked.
    lifted: Vec<ir::Function>,
    /// The generated synchronous-hook wrappers this body needs.
    hook_wrappers: Vec<HookWrapper>,
    /// Next lambda-site id for a capture-less lambda, shared with every other
    /// function so one program never names two lifted functions the same.
    next_lifted: &'a mut usize,
    /// Diagnostic sink.
    diagnostics: &'d mut Diagnostics,
}


impl PlaceTarget {
    /// Replaces the projections of a target.
    fn with_projections(self, projections: Vec<ir::Projection>) -> Self {
        match self {
            Self::Local(id, _) => Self::Local(id, projections),
            Self::Global(id, _) => Self::Global(id, projections),
        }
    }
}

/// True when an expression names a place without evaluating a call or literal.
///
/// The structural `len` fold reads no storage, so it can drop a fixed-array
/// place without evaluating anything. A call, index, or literal may have
/// effects or own a temporary, so the fold leaves it to the ordinary lowering.
fn is_pure_place(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Name(_) | ExprKind::Qualified(_) => true,
        ExprKind::Member { base, .. } => is_pure_place(base),
        // A constant-index read evaluates no call of its own; a run-time
        // index may, so it stays out of the structural fold.
        ExprKind::Index { base, index } => {
            is_pure_place(base) && matches!(index.kind, ExprKind::Int(_, _) | ExprKind::Char(_))
        }
        _ => false,
    }
}
