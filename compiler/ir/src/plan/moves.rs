//! How each moving site moves its value.
//!
//! The operations record what a body releases, saves and stores. These facts
//! record how each moving site moves: its source, the storage it empties, any
//! run-time alias capture, and the strategy the emitter spells.

use super::SlotId;
use crate::concrete::OperandSite;
use crate::graph::{Place, PlaceBase, Projection, TempId};

/// One place or target a move reads or empties.
#[derive(Clone, Debug, PartialEq)]
pub enum MoveSource {
    /// A named or temporary place.
    Place(Place),
    /// A compiler temporary.
    Temp(TempId),
    /// Storage addressed through an operand site.
    Pointee(OperandSite),
    /// A projection chain over another source.
    Projection {
        /// The root source.
        base: Box<MoveSource>,
        /// The projection steps, outermost last.
        steps: Vec<Projection>,
    },
}

/// Whether a moving store or read needs a runtime address comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct AliasCapture {
    /// The operand site whose address is captured at run time.
    pub captured: OperandSite,
    /// The storage the captured address may name.
    pub target: MoveSource,
    /// True when the capture names a consumed range of a conditional move.
    pub consumed_range: bool,
}

/// The store form chosen for a moving conditional or raw alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConditionalForm {
    /// A statement-per-arm branch store.
    Branch,
    /// An expression-form ternary or comma store.
    Expression,
    /// A direct call-arm assignment whose destination the caller supplies.
    CallArm,
    /// Save the old value, store, and compare addresses on the raw-alias
    /// path.
    CompareAddresses,
}

/// The move strategy of one moving site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveStrategy {
    /// Transfer directly without a save slot.
    Direct,
    /// The old value is saved in the given slot before the store.
    Saved {
        /// The save slot number within the site.
        slot: u32,
    },
    /// A moving conditional with the chosen form.
    Conditional {
        /// The conditional store form.
        form: ConditionalForm,
    },
    /// An arm-local move whose destination is a literal or another value.
    ArmLocal {
        /// True when the arm destination is a literal.
        literal: bool,
    },
    /// Copy the source and then empty it.
    CopyThenEmpty,
}

/// The move fact at one operand site.
#[derive(Clone, Debug, PartialEq)]
pub struct MovePlan {
    /// The storage the move reads.
    pub source: MoveSource,
    /// The storage the move empties, in order.
    pub empties: Vec<MoveSource>,
    /// The runtime address capture, when the move needs one.
    pub alias: Option<AliasCapture>,
    /// The strategy the emitter spells.
    pub strategy: MoveStrategy,
}

/// How a discarded value is evaluated and emitted at its concrete type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardForm {
    /// An ordinary discarded value with no destination.
    Value,
    /// A statement-local destination for a non-fixed-array value.
    Destination,
    /// A hidden destination for a fixed-array value.
    FixedArrayDestination,
}

/// The move fact at one module-initializer occurrence or slot.
#[derive(Clone, Debug, PartialEq)]
pub struct InitMove {
    /// The initializer occurrence number.
    pub occurrence: u32,
    /// The initializer slot, when the move belongs to one.
    pub slot: Option<SlotId>,
    /// The storage the move reads.
    pub source: MoveSource,
    /// The storage the move empties, in order.
    pub empties: Vec<MoveSource>,
    /// The runtime address capture, when the move needs one.
    pub alias: Option<AliasCapture>,
    /// The strategy the emitter spells.
    pub strategy: MoveStrategy,
}

/// The leaf root of a projection source.
fn source_root(source: &MoveSource) -> &MoveSource {
    match source {
        MoveSource::Projection { base, .. } => source_root(base),
        other => other,
    }
}

impl MoveSource {
    /// True when the source reaches existing storage rather than a fresh
    /// destination marker at `site`.
    pub fn is_storage_at(&self, site: &OperandSite) -> bool {
        match self {
            MoveSource::Place(_) | MoveSource::Temp(_) => true,
            MoveSource::Pointee(found) => found != site,
            MoveSource::Projection { .. } => match source_root(self) {
                MoveSource::Place(_) | MoveSource::Temp(_) => true,
                MoveSource::Pointee(found) => found != site,
                MoveSource::Projection { .. } => unreachable!("a projection root is a leaf"),
            },
        }
    }

    /// True when the source reads a raw pointee.
    pub fn moves_pointee_at(&self, site: &OperandSite) -> bool {
        match self {
            MoveSource::Pointee(found) => found != site,
            MoveSource::Projection { .. } => match source_root(self) {
                MoveSource::Pointee(found) => found != site,
                _ => false,
            },
            _ => false,
        }
    }

    /// True when the source names projected storage.
    pub fn is_projected_place(&self) -> bool {
        match self {
            MoveSource::Projection { .. } => true,
            MoveSource::Place(place) => {
                !place.projections.is_empty()
                    || matches!(place.base, PlaceBase::DerefTemp { .. })
            }
            _ => false,
        }
    }
}

impl MovePlan {
    /// True when the value reads existing storage rooted at a place, a
    /// temporary, a materialized root or a raw pointee.
    pub fn has_storage_root(&self, site: &OperandSite) -> bool {
        self.source.is_storage_at(site)
    }

    /// True when the value is a projection chain rooted at a raw dereference.
    pub fn moves_pointee(&self, site: &OperandSite) -> bool {
        self.source.moves_pointee_at(site)
    }

    /// True when the value names projected storage.
    pub fn is_projected_place(&self) -> bool {
        self.source.is_projected_place()
    }

    /// True when the strategy preserves the old value in a save or staging
    /// slot.
    pub fn is_saved(&self) -> bool {
        matches!(self.strategy, MoveStrategy::Saved { .. })
    }

    /// The conditional store form, when this value is a conditional move.
    pub fn conditional_form(&self) -> Option<ConditionalForm> {
        match self.strategy {
            MoveStrategy::Conditional { form } => Some(form),
            _ => None,
        }
    }
}
