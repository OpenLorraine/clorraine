//! Integer increments and decrements whose result is read.
//!
//! The ownership pass stores a value-position `++`/`--` on an integer place
//! into a fresh compiler temporary, and the consumer reads that temporary.
//! This module builds the store. The arithmetic runs through the unsigned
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
use clc_front::backend::ir::{Place, Value, ValueKind};
use clc_front::backend::types::{scalar_bits, Ty};

use super::ctree::expr::{BinaryToken, CExpr};
use super::ctree::ident::CTypeName;
use super::ctree::ty::CType;
use super::render::unsigned_type;
use super::types::{scalar_of, value_type};
use super::Emitter;

/// An integer update that the emitter stores into a temporary.
///
/// `place` is the updated operand (a local, a global, a member, an element,
/// or a raw dereference); it is read and written once.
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
    /// `target`.
    ///
    /// The place appears once as a read and once as a write target. The
    /// successor is computed in `unsigned int` for a type narrower than 32
    /// bits (the same-width unsigned type would promote back to `int`) and in
    /// the same-width unsigned type otherwise, then cast back to the place's
    /// type.
    pub(super) fn update_fill(&self, target: &Place, update: &IntegerUpdate<'_>) -> [CExpr; 2] {
        let result = CExpr::verbatim(self.place(target));
        let place = CExpr::verbatim(self.value(update.place));
        let unsigned = if scalar_bits(update.scalar) < 32 {
            CType::name(CTypeName::builtin("unsigned int"))
        } else {
            unsigned_type(update.scalar)
        };
        let step = match update.op {
            UnaryOp::PreIncrement | UnaryOp::PostIncrement => BinaryToken::Add,
            _ => BinaryToken::Subtract,
        };
        let successor = |source: CExpr| {
            let one = CExpr::cast(unsigned.clone(), CExpr::integer(1));
            let sum = CExpr::binary(step, CExpr::cast(unsigned.clone(), source), one);
            CExpr::cast(value_type(&update.ty, self.types), CExpr::group(sum))
        };
        match update.op {
            UnaryOp::PostIncrement | UnaryOp::PostDecrement => [
                CExpr::assign(result.clone(), place.clone()),
                CExpr::assign(place, successor(result)),
            ],
            _ => [
                CExpr::assign(result.clone(), successor(place.clone())),
                CExpr::assign(place, result),
            ],
        }
    }

    /// The same update as one parenthesized comma expression.
    ///
    /// A conditionally evaluated operand (a short-circuit right side or a
    /// `?:` arm) and a C `for` header carry their effects as expressions.
    /// The expression's own value is not meant to be used: the consumer
    /// reads `target`, which holds the result once the expression has run.
    pub(super) fn update_fill_expression(&self, target: &Place, update: &IntegerUpdate<'_>) -> CExpr {
        let [first, second] = self.update_fill(target, update);
        CExpr::group(CExpr::comma(first, second))
    }
}
