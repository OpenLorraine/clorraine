//! Independent ownership origins of a lowered body.
//!
//! The graph's `Drop`, `ReleaseTemp` and move-out statements say what the
//! lowering decided to emit. These records say, separately, where each owner
//! was born, which lifetime it was given, where a statement's temporaries were
//! drained, which modes each call's arguments had before their move-outs were
//! generated, and where each scope was left normally. A check of the emitted
//! actions reads them as its own evidence: deleting a release or a move-out
//! from the graph leaves the origin that required it in place.
//!
//! The records live on the builder, so a speculative pass that discards a
//! cloned builder discards its records with it, and a lifted lambda's builder
//! carries its own records.

use crate::ops::Mode;
use super::{BlockId, Place, Release, ScopeId, TempId};
use crate::types::Ty;

/// The position where the next statement of a block would be appended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProgramPoint {
    /// The block.
    pub block: BlockId,
    /// The number of statements the block held when the record was made.
    pub index: usize,
}

/// A storage owner the lowering tracks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    /// A parameter, local or generated binding, by its unique IR name.
    Binding(String),
    /// A compiler temporary.
    Temp(TempId),
}

/// What kind of binding or temporary an owner is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A by-value or `take` parameter.
    Parameter,
    /// A `borrow T?` out-slot parameter, which holds the caller's storage.
    OutSlot,
    /// A local the source declares.
    Local,
    /// A compiler-generated owner (`__cl_owned<N>`).
    Generated,
    /// A statement temporary released when its full expression ends.
    StatementTemp,
}

/// One owner's birth: its identity, type, scope and cleanup order.
#[derive(Clone, Debug, PartialEq)]
pub struct Registration {
    /// The owner.
    pub owner: Owner,
    /// The owner's declared type, as the generic body records it.
    pub ty: Ty,
    /// The scope the owner was registered in, by id.
    pub scope: ScopeId,
    /// The cleanup registration order, shared with `defer` blocks; `0` for a
    /// statement temporary, which is released by its statement's drain and
    /// takes no cleanup registration.
    pub order: u32,
    /// The kind of owner.
    pub role: Role,
    /// True when the lowering expects to release the owner: it may own
    /// storage and is not a borrowed slot or a deleter's own input.
    pub owns: bool,
    /// Where the owner was registered.
    pub at: ProgramPoint,
}

/// The lifetime an owner was moved to after its registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifetime {
    /// Released when the current full expression ends.
    Statement,
    /// Released with the scope of this id.
    Scope(ScopeId),
}

/// One change of an owner's lifetime.
#[derive(Clone, Debug, PartialEq)]
pub struct LifetimeChange {
    /// The owner.
    pub owner: Owner,
    /// The new lifetime.
    pub lifetime: Lifetime,
    /// Where the change was made.
    pub at: ProgramPoint,
}

/// Why a statement's pending releases were emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrainKind {
    /// The full expression ended normally.
    StatementEnd,
    /// An edge left the statement early and carried a copy.
    Edge,
}

/// One emission of pending statement releases, newest first.
#[derive(Clone, Debug)]
pub struct Drain {
    /// Why the releases were emitted.
    pub kind: DrainKind,
    /// The pending-list length below which an enclosing statement's entries
    /// stay; an edge copy releases everything, so its floor is zero.
    pub floor: usize,
    /// The releases, newest first. An entry whose owner's type needs no drop
    /// is listed although the lowering emits nothing for it.
    pub releases: Vec<Release>,
    /// Where the drain was emitted.
    pub at: ProgramPoint,
}

/// One call's argument modes, recorded before its move-outs are generated.
#[derive(Clone, Debug, PartialEq)]
pub struct CallOrigin {
    /// The callee as the lowering names it.
    pub callee: String,
    /// True when the callee is an `ffi` function, whose prototype ignores modes.
    pub ffi: bool,
    /// The declared parameter mode of each written argument, receiver first
    /// for a dot call.
    pub modes: Vec<Mode>,
    /// The mode each argument was lowered with: a `take` of a `String` that
    /// the callee only sees as a view is lowered as a lend.
    pub lowered: Vec<Mode>,
    /// The caller's place each argument reads, when it reads one.
    pub operands: Vec<Option<Place>>,
    /// Where the call was lowered.
    pub at: ProgramPoint,
}

/// One normal exit from a scope: the point where its cleanup starts.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeExit {
    /// The scope left.
    pub scope: ScopeId,
    /// Where its cleanup begins.
    pub at: ProgramPoint,
}

/// One run of a registered `defer` block on a scope's exit.
///
/// The graph registers a deferred block once and emits no statement where it
/// runs; this record names the exit point where the lowering ran it, among
/// the drops that exit emits. A registration the path never reached has no
/// run on that exit.
#[derive(Clone, Debug, PartialEq)]
pub struct DeferRun {
    /// The scope whose cleanup runs the block.
    pub scope: ScopeId,
    /// The registration order of the `defer`, shared with the scope's drops.
    pub order: u32,
    /// Where the block runs.
    pub at: ProgramPoint,
}

/// The owners a `do ... while` condition makes, owed by returns lowered
/// before it.
///
/// The body of a `do ... while` is lowered before its condition, so a return
/// inside the body could not name the condition's temporaries when it was
/// lowered. The condition's owners are added to those returns afterwards; the
/// record keeps both lists, so a check can tell an owner the first trip never
/// made from one a later trip leaves live.
#[derive(Clone, Debug)]
pub struct RetroactiveReleases {
    /// The blocks whose return terminators owe the releases.
    pub returns: Vec<BlockId>,
    /// The condition's releases, newest first.
    pub releases: Vec<Release>,
}

/// The statements that give a `let` or `const` its first value. The local
/// holds nothing before them, so nothing can name what it held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Initializer {
    /// The IR spelling of the local.
    pub local: String,
    /// The position of the first statement.
    pub from: ProgramPoint,
    /// The position after the last statement.
    pub to: ProgramPoint,
}

/// Every origin record of one lowered body.
#[derive(Clone, Debug, Default)]
pub struct Origins {
    /// Owner births, in lowering order.
    pub registrations: Vec<Registration>,
    /// Owner lifetime changes, in lowering order.
    pub lifetimes: Vec<LifetimeChange>,
    /// Pending-release emissions, in lowering order.
    pub drains: Vec<Drain>,
    /// Calls with their argument modes, in lowering order.
    pub calls: Vec<CallOrigin>,
    /// Normal scope exits, in lowering order.
    pub scope_exits: Vec<ScopeExit>,
    /// `do ... while` condition owners added to earlier returns.
    pub retroactive: Vec<RetroactiveReleases>,
    /// Runs of registered `defer` blocks on scope exits, in lowering order.
    pub defer_runs: Vec<DeferRun>,
    /// The temporaries that hold an order-pin snapshot of a lent read: a
    /// second name for a value its place still owns, never an owner.
    pub lent_snapshots: Vec<TempId>,
    /// The temporaries that hold the copy of an array argument of a call that
    /// runs on one path of an expression only.
    pub guarded_copies: Vec<TempId>,
    /// The first values of the declared locals, in lowering order.
    pub initializers: Vec<Initializer>,
}

impl Origins {
    /// True when the statement at `index` of `block` gives `local` its first
    /// value.
    pub fn initializes(&self, local: &str, block: BlockId, index: usize) -> bool {
        let at = ProgramPoint { block, index };
        self.initializers.iter().any(|first| first.local == local && first.from <= at && at < first.to)
    }
}
