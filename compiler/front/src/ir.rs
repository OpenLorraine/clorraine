//! The lowered program: its records, and the front end's work on them.
//!
//! The records are in the IR crate and re-exported here under their usual
//! paths: the graph beside this module's own code, the concrete bodies in
//! [`concrete`], the plans in [`actions`] and the declarations in [`decls`].
//! What makes, checks and plans them is here: the instances a program needs,
//! the types of each emitted body, the planner, and the verifier.

pub mod actions;
pub(crate) mod array_params;
pub mod concrete;
pub mod declarations;
mod initializer_structs;
pub mod verify;
mod modifies;
mod mono;
mod resolutions;

pub use modifies::{arm_may_modify, stored_place, ModifyFacts};
pub(crate) use modifies::{call_modes, writable_captures};
pub use mono::{
    CopyObligation, InstantiationTrip, Monomorphization, RequiresDuplicable,
    RequiresElementMove, RequiresIterable, RequiresNotLend, RequiresOpaqueStore,
    RequiresConditionalArmNarrowing, RequiresLenOperand, RequiresTemplatePlaceholder,
    RequiresViewReturnCandidates, TemplatePlaceholderArm,
    RequiresWholeOutSlotStore, OpaqueFrame, OpaqueSource, RequiresOutSlotPlace,
    RequiresSelfAssign, RequiresStorableSlot,
};

pub use clc_ir::build::Builder;
pub use clc_ir::decls;
pub use clc_ir::decls::{Instance, LiftedSpecialization, StructInstance};
pub use clc_ir::graph::*;

/// Independent ownership origins of a lowered body.
pub mod origins {
    pub use clc_ir::build::{
        origins_of as of, CallOrigin, DeferRun, Drain, DrainKind, Initializer, Lifetime, LifetimeChange, Origins, Owner, Registration,
        RetroactiveReleases, Role, ScopeExit,
    };
    pub use clc_ir::graph::ProgramPoint;
}

#[cfg(test)]
mod tests;
