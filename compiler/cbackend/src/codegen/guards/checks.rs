//! Division, bounds and float-to-integer guard statements and trap expressions.
//!
//! The concrete fault formulas come from the shared front-end check builders;
//! this module only renders them for module-initializer lowering, which has no
//! prepared body plan yet.

use clc_front::backend::ir::Value;
use clc_front::backend::types::Ty;

use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Emits the integer division and modulo guard.
    pub(in crate::codegen) fn emit_division_guard(&mut self, left: &Value, right: &Value) {
        if let Some(condition) = self.division_guard_condition(left, right) {
            self.push(&format!(
                "    if ({condition}) cl_trap(\"E11210\", \"integer division by zero\");"
            ));
        }
    }

    /// The condition under which an integer division or modulo aborts.
    pub(super) fn division_guard_condition(&self, left: &Value, right: &Value) -> Option<String> {
        let ty = self.resolved_value_ty(left);
        if !ty.is_integer() {
            return None;
        }
        let condition = clc_front::backend::ir::division_check_condition(left, right, &ty)?;
        Some(self.condition_text(&condition))
    }

    /// Emits the index bounds check for a fixed array, slice, or string view.
    pub(in crate::codegen) fn emit_bounds_guard(&mut self, base: &Value, index: &Value) {
        if let Some(condition) = self.bounds_guard_condition(base, index) {
            self.push(&format!(
                "    if ({condition}) cl_trap(\"E11211\", \"index out of range\");"
            ));
        }
    }

    /// The condition under which an index is out of range.
    pub(super) fn bounds_guard_condition(&self, base: &Value, index: &Value) -> Option<String> {
        let ty = self.resolved_value_ty(base);
        if !matches!(
            ty.kind,
            clc_front::backend::types::TyKind::Array { .. }
                | clc_front::backend::types::TyKind::Str
                | clc_front::backend::types::TyKind::StaticStr
        ) {
            return None;
        }
        let index_ty = self.resolved_value_ty(index);
        let condition = clc_front::backend::ir::bounds_check_condition(base, index, &ty, &index_ty)?;
        Some(self.condition_text(&condition))
    }

    /// Emits the float-to-integer range guard.
    pub(in crate::codegen) fn emit_float_guard(&mut self, value: &Value, target: &Ty) {
        if let Some(condition) = self.float_guard_condition(value, target) {
            self.push(&format!(
                "    if ({condition}) cl_trap(\"E11212\", \"float-to-integer conversion out of range\");"
            ));
        }
    }

    /// The condition under which a float-to-integer conversion is out of range.
    pub(super) fn float_guard_condition(&self, value: &Value, target: &Ty) -> Option<String> {
        let source_ty = self.resolved_value_ty(value);
        if !(target.is_integer() && source_ty.is_numeric() && !source_ty.is_integer()) {
            return None;
        }
        let condition = clc_front::backend::ir::float_range_check_condition(
            value,
            &source_ty,
            target,
        )?;
        Some(self.condition_text(&condition))
    }
}

/// The C expression that aborts when `condition` holds.
///
/// A guard that must embed inside an expression cannot use an `if` statement,
/// so it becomes a ternary whose trap branch runs `cl_trap` through the comma
/// operator and yields zero. The expression always has type `int`, so it is a
/// valid comma operand wherever a guard belongs.
pub(super) fn trap_expression(condition: &str, code: &str, message: &str) -> String {
    format!("(({condition}) ? (cl_trap(\"{code}\", \"{message}\"), 0) : 1)")
}
