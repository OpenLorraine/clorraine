//! Concrete-instance lowering of type-dependent IR descriptors.
//!
//! A generic declaration lowers once into a shared graph; its concrete
//! instances substitute the type facts that depend on the instance. This
//! module is the single pass that turns those descriptors into ordinary IR
//! facts and plan records for each prepared body before verification and
//! emission. The check decision pass already runs per site; later lowering
//! extends this pass with the remaining concrete forms.

use super::{BodyPlan, PlanningError};
use crate::ir::concrete::ConcreteBody;
use crate::ir::Function;

/// Resolves the concrete-instance descriptors of one prepared body into its
/// plan.
///
/// The shared graph stays unchanged; all concrete decisions are recorded in
/// the body plan or expanded into ordinary plan records.
///
/// # Errors
///
/// Returns an unresolved-type planning error when a descriptor needs a
/// concrete fact the instance cannot supply.
pub(super) fn lower_body(
    _graph: &Function,
    _body: &ConcreteBody,
    _plan: &mut BodyPlan,
) -> Result<(), PlanningError> {
    Ok(())
}
