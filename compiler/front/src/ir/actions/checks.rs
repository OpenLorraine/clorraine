//! Concrete-instance runtime-check planning.
//!
//! The shared lowered graph records each guarded runtime operation as a
//! `Statement::Check` whose operands are pure and source-ordered. Concrete
//! type facts are substituted per body, so the condition for a check is
//! decided here, once per `ConcreteBody`, and stored in the body plan. The
//! bare decision is `None` until a concrete formula builder owns the type
//! classification; `None` explicitly records that the concrete instance
//! needs no runtime check at that site.

use crate::ir::{CheckCode, CheckOperands};

/// The concrete decision for one `check` statement site.
///
/// `condition` is a pure value; `None` means the concrete instance needs no
/// runtime check (a safe constant, a non-integer operation, or a statically
/// satisfied range).
#[derive(Clone, Debug)]
pub struct PlannedCheck {
    /// The runtime-fault class the shared statement guards.
    pub code: CheckCode,
    /// The pure fault condition, or `None` when the check is omitted.
    pub condition: Option<crate::ir::Value>,
}

/// Plans the concrete check decision for one shared `check` statement.
///
/// The function is the single planning entry point for check sites: concrete
/// formula planning replaces the conservative omitted decision here once the
/// check lowering records its operands.
pub(super) fn plan(code: CheckCode, _operands: &CheckOperands) -> PlannedCheck {
    PlannedCheck {
        code,
        condition: None,
    }
}
