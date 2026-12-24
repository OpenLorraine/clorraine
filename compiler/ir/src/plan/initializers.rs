//! The plan of one module-level binding's initializer.
//!
//! Each temporary that bears an owner has a stable slot: the binding, the
//! expression that creates it, numbered in source pre-order, and its number
//! within that expression. The plan says what happens to each slot, which
//! operands are evaluated ahead of later ones, and which positions are emptied.

use std::collections::{BTreeMap, HashMap};

use super::{InitMove, RecipeId};
use crate::ops::Mode;
use crate::span::Span;
use crate::types::Ty;

/// One expression of an initializer.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// The expression's concrete type.
    pub ty: Ty,
    /// How a value of the type is released, or `None` when it owns nothing.
    pub release: Option<RecipeId>,
    /// The declared modes of a named call's arguments, receiver first for a
    /// dot call, when the callee is a declared function.
    pub modes: Option<Vec<Mode>>,
}

/// Stable identity of one owner-bearing slot of a module initializer.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId {
    /// The declaring module.
    pub module: String,
    /// The binding whose initializer holds the slot.
    pub global: String,
    /// The expression that creates it, numbered from zero in source
    /// pre-order within the initializer.
    pub occurrence: u32,
    /// Numbered from zero within that expression, in creation order.
    pub slot: u32,
}

/// What the initializer does with the value a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    /// Backing storage the stored value points into; kept for the program and
    /// never released.
    Retained,
    /// Passed to a `take` formal or moved into its consumer; never released by
    /// the initializer.
    Adopted,
    /// An owned temporary the initializer releases exactly once.
    Owned,
}

/// Why a slot exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotOrigin {
    /// The value of an owning expression.
    Binding,
    /// A temporary read through a projection: its remaining fields.
    Residual,
    /// A call argument evaluated into its own slot before the call, in
    /// argument order.
    Pin,
}

/// One owner-bearing slot.
#[derive(Clone, Debug, PartialEq)]
pub struct InitSlot {
    /// Its identity.
    pub id: SlotId,
    /// Why it exists.
    pub origin: SlotOrigin,
    /// What the initializer does with it.
    pub kind: SlotKind,
    /// The expression whose value it holds.
    pub span: Span,
    /// Its concrete type.
    pub ty: Ty,
    /// How it is released: `Some` exactly for an `Owned` slot.
    pub recipe: Option<RecipeId>,
}

/// How a call of an initializer reaches its callee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    /// A declared function, including a dot call of one.
    Named,
    /// A func-typed value: a global, a field, a call result.
    Indirect,
    /// A lambda expression called in place.
    Closure,
}

/// One call of an initializer whose callee has formals.
#[derive(Clone, Debug, PartialEq)]
pub struct InitCall {
    /// The call expression.
    pub span: Span,
    /// The call expression's number in the initializer's source pre-order.
    pub occurrence: u32,
    /// How it reaches its callee.
    pub kind: CallKind,
    /// The leading formals a dot receiver fills: 0 or 1.
    pub receiver_offset: u32,
    /// Every formal's declared mode, in formal order, receiver first.
    pub modes: Vec<Mode>,
    /// The expression each formal receives, in formal order, receiver
    /// first; a receiver spelled as a binding path has none.
    pub arguments: Vec<Option<Span>>,
    /// The formal types, receiver first, with the call's explicit type
    /// arguments applied, where they are known.
    pub formals: Vec<Ty>,
}

/// The emptying of a position an owned slot holds, written right after the
/// binding's store: the stored view keeps that position's storage while the
/// slot's release frees the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitClear {
    /// The slot whose position is emptied.
    pub slot: SlotId,
    /// The emptied position below the slot, spelled `.field` and `[index]`.
    pub path: String,
    /// The conditional arm the emptying runs on, by its arm steps below the
    /// conditional; empty when it always runs.
    pub guard: Vec<u32>,
}

/// An operand the initializer evaluates into a slot of its own before the
/// later operands of its construct, which could observe or change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitPin {
    /// The pinned expression, by its number in source pre-order; `None` for
    /// an operand with no expression of its own (a receiver spelled as a
    /// binding path).
    pub occurrence: Option<u32>,
    /// The owned slot the pinned copy holds: the copy takes over the storage
    /// the operand read, whose positions are emptied. `None` when the
    /// initializer releases nothing the copy holds.
    pub slot: Option<SlotId>,
}

/// A position of a slot of the init function emptied because a store moved
/// the value there into other storage, whether or not the initializer
/// releases the slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitEmptying {
    /// The expression whose value the slot holds, by its number in source
    /// pre-order.
    pub occurrence: Option<u32>,
    /// The emptied position below the slot, spelled `.field` and `[index]`
    /// (`[?]` for a run-time index); empty for the whole value.
    pub path: String,
    /// The conditional arm the emptying runs on, by its arm steps below the
    /// conditional; empty when it always runs.
    pub guard: Vec<u32>,
}

/// The end of the old value an owned conditional field or element store
/// keeps in a save while its chosen arm moves in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitSave {
    /// How many of the initializer's emptyings run before it.
    pub after: usize,
    /// The field's or element's type.
    pub ty: Ty,
    /// The conditional arm it runs on, by its arm steps below the
    /// conditional; empty when it always runs.
    pub guard: Vec<u32>,
    /// The initializer expression stored through the save, by its number in
    /// source pre-order, when it has one: the conditional a field or element
    /// store moves in, or the arm read that may be the destination itself.
    pub occurrence: Option<u32>,
    /// True when the save is released; false when it is emptied instead,
    /// where an arm reading a position of storage or a whole fixed array may
    /// be the destination itself and the save then repeats the value the
    /// destination keeps.
    pub released: bool,
}

/// The ownership decisions of one module-level binding's initializer.
#[derive(Clone, Debug)]
pub struct InitializerPlan {
    /// The module the binding is declared in.
    pub module: String,
    /// The binding's name.
    pub global: String,
    /// True when the destination keeps view storage, so the values the
    /// initializer owns are retained for the program instead of released.
    pub retains: bool,
    /// True when the initializer's owners are released at the end of the init
    /// function rather than right after its own store.
    pub keeps_owners: bool,
    pub(crate) occurrences: BTreeMap<usize, Occurrence>,
    pub(crate) numbers: HashMap<usize, u32>,
    pub(crate) numbered: BTreeMap<u32, usize>,
    pub(crate) slots: Vec<InitSlot>,
    pub(crate) registered: Vec<SlotId>,
    pub(crate) releases: Vec<SlotId>,
    pub(crate) calls: Vec<InitCall>,
    pub(crate) clears: Vec<InitClear>,
    pub(crate) saves: Vec<InitSave>,
    pub(crate) kept: Vec<InitClear>,
    pub(crate) pins: Vec<InitPin>,
    pub(crate) unpinned: Vec<Option<u32>>,
    pub(crate) bound: Vec<u32>,
    pub(crate) emptyings: Vec<InitEmptying>,
    pub(crate) type_args: Vec<(Span, Vec<Ty>)>,
    pub(crate) moves: BTreeMap<(u32, Option<SlotId>), InitMove>,
}

impl InitializerPlan {
    /// The source pre-order number, the `occurrence` of its slot ids, of the
    /// initializer expression at the address `expression` (the identity the
    /// checker keys its expression records by).
    pub fn occurrence_number(&self, expression: usize) -> Option<u32> {
        self.numbers.get(&expression).copied()
    }

    /// The move fact recorded for an initializer occurrence or owner slot,
    /// when the initializer lowering emitted a move for it.
    pub fn move_at(&self, occurrence: u32, slot: Option<&SlotId>) -> Option<&InitMove> {
        self.moves.get(&(occurrence, slot.cloned()))
    }

    /// Every move fact the initializer plan holds, in key order.
    pub fn moves(&self) -> std::collections::btree_map::Values<'_, (u32, Option<SlotId>), InitMove> {
        self.moves.values()
    }

    /// Removes a move fact, for a test that corrupts the plan.
    #[doc(hidden)]
    pub fn forget_move(&mut self, occurrence: u32, slot: Option<&SlotId>) -> Option<InitMove> {
        self.moves.remove(&(occurrence, slot.cloned()))
    }

    /// The move facts, for a test that changes one.
    #[doc(hidden)]
    pub fn moves_mut(&mut self) -> &mut BTreeMap<(u32, Option<SlotId>), InitMove> {
        &mut self.moves
    }

    /// The type arguments the call at `call` instantiates its generic callee
    /// with when it writes none; empty for any other call.
    pub fn call_type_args(&self, call: Span) -> &[Ty] {
        self.type_args
            .iter()
            .find(|(span, _)| *span == call)
            .map(|(_, args)| args.as_slice())
            .unwrap_or_default()
    }

    /// How the value of the expression numbered `occurrence` in source
    /// pre-order is released: `None` when it owns nothing, or when the
    /// initializer has no such expression.
    pub fn release_at(&self, occurrence: u32) -> Option<RecipeId> {
        let expression = self.numbered.get(&occurrence)?;
        self.occurrences.get(expression)?.release
    }

    /// Every occurrence the plan holds.
    pub fn occurrences(&self) -> std::collections::btree_map::Values<'_, usize, Occurrence> {
        self.occurrences.values()
    }

    /// Every owner-bearing slot, in creation order.
    pub fn slots(&self) -> &[InitSlot] {
        &self.slots
    }

    /// The `Owned` slots released right after the binding's store, in release
    /// order (newest first); empty when the binding keeps its owners.
    pub fn releases(&self) -> &[SlotId] {
        &self.releases
    }

    /// The releases after the binding's store, for a test that changes them.
    #[doc(hidden)]
    pub fn releases_mut(&mut self) -> &mut Vec<SlotId> {
        &mut self.releases
    }

    /// The slots, for a test that changes what one of them is.
    #[doc(hidden)]
    pub fn slots_mut(&mut self) -> &mut Vec<InitSlot> {
        &mut self.slots
    }

    /// The emptied positions, for a test that removes one.
    #[doc(hidden)]
    pub fn clears_mut(&mut self) -> &mut Vec<InitClear> {
        &mut self.clears
    }

    /// The per-expression records, for a test that changes one.
    #[doc(hidden)]
    pub fn records_mut(&mut self) -> Records<'_> {
        Records {
            occurrences: &mut self.occurrences,
            calls: &mut self.calls,
            pins: &mut self.pins,
            unpinned: &mut self.unpinned,
            emptyings: &mut self.emptyings,
            saves: &mut self.saves,
        }
    }

    /// Every call whose callee has formals, in evaluation order.
    pub fn calls(&self) -> &[InitCall] {
        &self.calls
    }

    /// The `Owned` slots in the order the initializer takes them over.
    pub fn registered(&self) -> &[SlotId] {
        &self.registered
    }

    /// The owned positions of fresh values a view binding's stored value
    /// keeps, read from the binding's own expression (the member and element
    /// chain down to the fresh value): each must be emptied before the
    /// fresh value is released.
    pub fn kept(&self) -> &[InitClear] {
        &self.kept
    }

    /// The positions of owned slots the initializer empties, in the order it
    /// empties them: a source whose value moved into another owned slot, and
    /// a read position a view binding keeps.
    pub fn clears(&self) -> &[InitClear] {
        &self.clears
    }

    /// The save releases of the owned conditional field stores, in order
    /// among the emptyings.
    pub fn saves(&self) -> &[InitSave] {
        &self.saves
    }

    /// The operands evaluated into slots of their own ahead of later
    /// operands, in evaluation order.
    pub fn pins(&self) -> &[InitPin] {
        &self.pins
    }

    /// The owned operands the order rule would pin but leaves in place,
    /// because a copy could not take over everything they hold, by their
    /// numbers in source pre-order.
    pub fn unpinned(&self) -> &[Option<u32>] {
        &self.unpinned
    }

    /// The expressions the walk stores into a local of the init function
    /// at their own position for a reason other than the order rule's pin,
    /// by their numbers in source pre-order: what they read is read there.
    #[doc(hidden)]
    pub fn bound(&self) -> &[u32] {
        &self.bound
    }

    /// Every position of a slot of the init function a store empties because
    /// it moved the value there into other storage, in the order the stores
    /// run: those of owned slots (also among the [`Self::clears`]) and those
    /// of slots the initializer releases nothing of (inside an argument a
    /// `take` formal consumes, storage a view binding keeps). The emptyings
    /// of kept positions after the binding's store are not among them.
    pub fn emptyings(&self) -> &[InitEmptying] {
        &self.emptyings
    }
}

/// The per-expression records of one initializer plan, for a test that
/// changes one.
#[doc(hidden)]
pub struct Records<'r> {
    pub occurrences: &'r mut BTreeMap<usize, Occurrence>,
    pub calls: &'r mut Vec<InitCall>,
    pub pins: &'r mut Vec<InitPin>,
    pub unpinned: &'r mut Vec<Option<u32>>,
    pub emptyings: &'r mut Vec<InitEmptying>,
    pub saves: &'r mut Vec<InitSave>,
}
