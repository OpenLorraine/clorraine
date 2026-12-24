//! The concrete decision of each run-time check.

use crate::graph::{CheckCode, Value};

/// The concrete decision for one `check` statement site.
#[derive(Clone, Debug)]
pub struct PlannedCheck {
    /// The runtime-fault class the shared statement checks.
    pub code: CheckCode,
    /// The pure fault condition, or `None` when the check is omitted.
    pub condition: Option<Value>,
}
