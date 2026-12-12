//! Integer increments and decrements whose result is read.
//!
//! The ownership pass stores a value-position `++`/`--` on an integer place
//! into a fresh compiler temporary, and the consumer reads that temporary.
//! This module renders the store. The arithmetic runs through the unsigned
//! type of the same width, exactly like `+` and `-` do: signed overflow is
//! undefined in C, while the language defines `++` at the limit as a
//! two's-complement wrap, and the host and vbcc builds pass no `-fwrapv`.
//!
//! The place is read once and written once in every form, so a volatile
//! place keeps exactly one load and one store, and a place expression is
//! never evaluated twice. A postfix update copies the old value into the
//! temporary and then stores the successor; a prefix update computes the
//! successor into the temporary and then stores it:
//!
//! ```c
//! /* old = y++;  (i32 y) */
//! __cl_tmp0 = y;
//! y = (i32)((u32)__cl_tmp0 + (u32)1);
//! old = __cl_tmp0;
//! /* fresh = ++b;  (i8 b) */
//! __cl_tmp1 = (i8)((unsigned int)b + (unsigned int)1);
//! b = __cl_tmp1;
//! ```

use clc_front::backend::ast::{ScalarType, UnaryOp};
use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{is_signed_scalar, scalar_bits, Ty};

use super::render::{unsigned_c, unsigned_scalar};
use super::types::{c_type, scalar_of};
use super::Emitter;

/// An integer update that the emitter stores into a temporary.
///
/// `place` is the updated operand (a local, a global, a member, an element,
/// or a raw dereference); its C spelling is read and written once.
pub(super) struct IntegerUpdate<'v> {
    /// One of the four update operators.
    pub(super) op: UnaryOp,
    /// The updated place.
    pub(super) place: &'v Value,
    /// The place's resolved type, an integer scalar.
    pub(super) ty: Ty,
    /// The integer scalar of `ty`.
    pub(super) scalar: ScalarType,
}

impl<'a> Emitter<'a> {
    /// The integer update a value performs, when it is one.
    ///
    /// A float update keeps the C operator, which is defined in C, so only an
    /// update whose resolved type is an integer scalar qualifies. The type
    /// resolves through the instance's substitutions, so a generic body's
    /// update renders with the instance's width.
    pub(super) fn integer_update<'v>(&self, value: &'v Value) -> Option<IntegerUpdate<'v>> {
        let ValueKind::Unary { op, operand } = &value.kind else {
            return None;
        };
        if !op.is_update() {
            return None;
        }
        let ty = self.substitute(&value.ty);
        let ty = if scalar_of(&ty).is_none() {
            self.resolved_value_ty(operand)
        } else {
            ty
        };
        let scalar = scalar_of(&ty).filter(|scalar| clc_front::backend::types::is_integer_scalar(*scalar))?;
        Some(IntegerUpdate {
            op: *op,
            place: operand,
            ty,
            scalar,
        })
    }

    /// The two C assignments that perform `update` and leave its result in
    /// `temp`, without terminators.
    ///
    /// `place_c` is the place's C spelling; it appears once as a read and
    /// once as a write target. The successor is computed in `unsigned int`
    /// for a type narrower than 32 bits — the same-width unsigned type would
    /// promote back to `int` — and in the same-width unsigned type otherwise,
    /// then cast back to the place's type.
    fn update_assignments(&self, temp: &str, update: &IntegerUpdate<'_>, place_c: &str) -> [String; 2] {
        let ty_c = c_type(&update.ty, self.types);
        let unsigned = if scalar_bits(update.scalar) < 32 {
            "unsigned int"
        } else if is_signed_scalar(update.scalar) {
            unsigned_c(unsigned_scalar(update.scalar))
        } else {
            unsigned_c(update.scalar)
        };
        let step = match update.op {
            UnaryOp::PreIncrement | UnaryOp::PostIncrement => "+",
            _ => "-",
        };
        let successor = |source: &str| format!("({ty_c})(({unsigned}){source} {step} ({unsigned})1)");
        match update.op {
            UnaryOp::PostIncrement | UnaryOp::PostDecrement => [
                format!("{temp} = {place_c}"),
                format!("{place_c} = {}", successor(temp)),
            ],
            _ => [
                format!("{temp} = {}", successor(place_c)),
                format!("{place_c} = {temp}"),
            ],
        }
    }

    /// The C statements that perform `update` and leave its result in `temp`.
    ///
    /// Each statement ends with `;` and carries no indentation, so a caller
    /// at any nesting depth adds its own.
    pub(super) fn update_fill_statements(&self, temp: &str, update: &IntegerUpdate<'_>) -> Vec<String> {
        let place_c = self.value(update.place);
        self.update_assignments(temp, update, &place_c)
            .into_iter()
            .map(|assignment| format!("{assignment};"))
            .collect()
    }

    /// The same update as one parenthesized comma expression.
    ///
    /// A conditionally evaluated operand (a short-circuit right side or a
    /// `?:` arm) and a C `for` header carry their effects as expressions.
    /// The expression's own value is not meant to be used: the consumer
    /// reads `temp`, which holds the result once the expression has run.
    pub(super) fn update_fill_expression(&self, temp: &str, update: &IntegerUpdate<'_>) -> String {
        let place_c = self.value(update.place);
        let [first, second] = self.update_assignments(temp, update, &place_c);
        format!("({first}, {second})")
    }
}
