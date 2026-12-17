//! Planned runtime-check rendering.
//!
//! A check statement carries no formula decision in the backend: the concrete
//! planner stores a pure condition (or an explicit omission) in the body plan,
//! and this module prints the standalone trap statement for that condition.

use clc_front::backend::ir::{CheckCode, Value};
use clc_front::backend::span::Span;

impl<'a> super::Emitter<'a> {
    /// Emits one planned runtime check at its statement's source line.
    pub(in crate::codegen) fn emit_check(&mut self, span: Span, code: CheckCode, condition: &Value) {
        self.emit_guards(condition);
        self.emit_line_directive(span);
        let condition_c = self.value(condition);
        self.push(&format!(
            "    if ({condition_c}) cl_trap(\"{}\", \"{}\");",
            code.diagnostic(),
            code.message()
        ));
    }
}
