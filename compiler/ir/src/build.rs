//! How the front end makes the records of this crate.
//!
//! The constructors of graphs, concrete bodies and plans are here, and so is the
//! access to a graph's origin records, which only the front end's own checks
//! read. The methods that fill or change a finished plan are on its types and
//! hidden from the documentation. The C backend names neither: the
//! crate-boundary tests check its sources.

mod concrete;
mod graph;
mod plan;

pub use crate::graph::origins::{
    CallOrigin, DeferRun, Drain, DrainKind, Initializer, Lifetime, LifetimeChange, Origins, Owner, Registration, RetroactiveReleases, Role, ScopeExit,
};
pub use crate::plan::parts::{part_group, PartEntry, PartGroup, PartOwner, PartRange};
pub use concrete::{concrete_body, concrete_program, BodyParts};
pub use graph::{origins_mut, origins_of, Builder};
pub use plan::{
    action_plan, body_plan, form_of, helper_key, initializer_plan, parameter_forms, recipe_id, ActionPlanParts, BodyPlanParts,
    InitializerPlanParts,
};
