//! Division, bounds and float-to-integer guard statements and trap expressions.

use clc_front::backend::ast::ScalarType;
use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{is_signed_scalar, Ty, TyKind};

use super::super::render::{bounds_condition, signed_min};
use super::super::types::scalar_of;
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Emits the integer division and modulo guard.
    ///
    /// Float division is IEEE-defined and never faults, so only an integer
    /// operation gets a guard.
    pub(in crate::codegen) fn emit_division_guard(&mut self, left: &Value, right: &Value) {
        if let Some(condition) = self.division_guard_condition(left, right) {
            self.push(&format!(
                "    if ({condition}) cl_trap(\"E11210\", \"integer division by zero\");"
            ));
        }
    }

    /// The condition under which an integer division or modulo aborts.
    pub(super) fn division_guard_condition(&self, left: &Value, right: &Value) -> Option<String> {
        // A generic body records the operand as an unresolved projection, so
        // the instance's concrete scalar decides whether the operation is an
        // integer division that needs the guard.
        let ty = self.resolved_value_ty(left);
        if !ty.is_integer() {
            return None;
        }
        // The value renderer replaces a constant-zero divisor with the trap
        // expression, so a separate `if` guard would be dead (and a boolean
        // divisor would trip `-Werror=bool-compare`).
        if super::super::expr::constant_zero_value(right) {
            return None;
        }
        // The value renderer turns a literal zero divisor into the trap
        // expression, so a second guard would only repeat the trap.
        if matches!(right.kind, ValueKind::Int(0)) {
            return None;
        }
        // A non-zero constant divisor has no zero hazard; only -1 can
        // overflow a signed division at the minimum value. The constant is
        // evaluated with C wrap and shift semantics.
        if let Some(constant) = super::super::expr::constant_guard_integer(right) {
            if constant == 0 {
                return None;
            }
            if constant == -1 {
                if let Some(scalar) = scalar_of(&ty).filter(|scalar| is_signed_scalar(*scalar)) {
                    let dividend = self.value(left);
                    let min = signed_min(scalar);
                    return Some(format!("{dividend} == {min}"));
                }
            }
            return None;
        }
        let dividend = self.value(left);
        let divisor = self.value(right);
        // A boolean divisor is 0 or 1; the signed MIN/-1 branch is impossible
        // and would trip `-Werror=bool-compare`.
        let boolean_divisor = matches!(
            self.resolved_value_ty(right).kind,
            TyKind::Scalar(clc_front::backend::ast::ScalarType::Bool)
        ) || matches!(
            &right.kind,
            ValueKind::Cast { value, .. }
                if matches!(
                    self.resolved_value_ty(value).kind,
                    TyKind::Scalar(clc_front::backend::ast::ScalarType::Bool)
                )
        );
        if boolean_divisor {
            return Some(format!("{divisor} == 0"));
        }
        Some(match scalar_of(&ty) {
            Some(scalar) if is_signed_scalar(scalar) => {
                let min = signed_min(scalar);
                format!("{divisor} == 0 || ({dividend} == {min} && {divisor} == -1)")
            }
            _ => format!("{divisor} == 0"),
        })
    }

    /// Emits the index bounds check for a fixed array, slice, or string view.
    ///
    /// A signed index also has to be non-negative: the upper-bound comparison
    /// alone lets `xs[-1]` through. The comparison casts both sides to the
    /// unsigned `usize` so a signed index does not trigger
    /// `-Werror=sign-compare`; the negative check runs first, so the cast
    /// never sees a value that wrapped.
    pub(in crate::codegen) fn emit_bounds_guard(&mut self, base: &Value, index: &Value) {
        if let Some(condition) = self.bounds_guard_condition(base, index) {
            self.push(&format!(
                "    if ({condition}) cl_trap(\"E11211\", \"index out of range\");"
            ));
        }
    }

    /// The condition under which an index is out of range.
    pub(super) fn bounds_guard_condition(&self, base: &Value, index: &Value) -> Option<String> {
        // The base resolves like any value: a chained index (`xs[i][j]`)
        // carries the element placeholder, and a projection carries the
        // opaque type, so the guard decides on the substituted row exactly as
        // the access does.
        let ty = self.resolved_value_ty(base);
        let index_c = self.value(index);
        let mut signed = scalar_of(&self.substitute(&index.ty)).is_some_and(is_signed_scalar);
        // A non-negative constant index is already in range on the low side;
        // the upper comparison remains. The constant is evaluated with C wrap
        // and shift semantics, so a wrapping binary index is classified by
        // the value its C expression produces.
        if signed && super::super::expr::constant_guard_integer(index).is_some_and(|value| value >= 0) {
            signed = false;
        }
        match &ty.kind {
            TyKind::Array { extents, .. } => {
                if extents.iter().all(Option::is_some) {
                    // The index selects the outermost dimension, so the bound
                    // is the first extent; the constant-index check and the
                    // semantic layer use the same bound.
                    let extent = extents.first().and_then(|size| *size).unwrap_or(0);
                    // A constant index into a fixed array is already
                    // range-checked when the program is validated, so the
                    // emitted guard would be dead code. Leaving it out also
                    // keeps a constant trap expression from folding inside a
                    // short-circuit operand, where its value is discarded and
                    // trips `-Wunused-value`.
                    if let ValueKind::Int(value) = &index.kind {
                        if *value >= 0 && (*value as u128) < extent as u128 {
                            return None;
                        }
                    }
                    Some(bounds_condition(&index_c, signed, &extent.to_string()))
                } else {
                    let base_c = self.value(base);
                    Some(bounds_condition(&index_c, signed, &format!("({base_c}).len")))
                }
            }
            TyKind::Str | TyKind::StaticStr => {
                let base_c = self.value(base);
                Some(bounds_condition(&index_c, signed, &format!("({base_c}).len")))
            }
            _ => None,
        }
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
        let value_c = self.value(value);
        let (low, high) = match scalar_of(target) {
            Some(ScalarType::I8) => ("-128.0", "127.0"),
            Some(ScalarType::I16) => ("-32768.0", "32767.0"),
            Some(ScalarType::I32) | Some(ScalarType::Isize) => ("-2147483648.0", "2147483647.0"),
            Some(ScalarType::U8) => ("0.0", "255.0"),
            Some(ScalarType::U16) => ("0.0", "65535.0"),
            Some(ScalarType::U32) | Some(ScalarType::Usize) => ("0.0", "4294967295.0"),
            _ => return None,
        };
        Some(format!(
            "cl_isnan({value_c}) || !({value_c} >= {low} && {value_c} <= {high})"
        ))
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
