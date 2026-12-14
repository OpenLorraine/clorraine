//! The evaluation-order predicates of an initializer walk: an operand's
//! order class, and whether the walk would bind or store inside a value.

use super::value::{float_to_integer, index_in_range, pure, safe_divisor, K, V};
use super::Walker;
use crate::ast::{BinaryOp, UnaryOp};
use crate::own::{pin_positions, OperandClass};
use crate::types::TyKind;

impl Walker<'_> {

    pub(super) fn classify(&self, value: &V) -> OperandClass {
        use OperandClass::*;
        match &value.kind {
            K::Scalar(_) | K::Str | K::Null | K::Path | K::Local(_) => Stable,
            K::Global(class) => *class,
            K::Member { base, .. } if self.local_projection(value) => self.classify(base),
            K::Member { base, .. } => {
                if self.reaches_overlay(&base.ty) {
                    Effect
                } else {
                    self.classify(base).join(Read)
                }
            }
            K::Index { base, index } => {
                let parts = self.classify(base).join(self.classify(index));
                match (index_in_range(base, index), self.local_projection(value)) {
                    (true, true) => parts,
                    (true, false) => parts.join(Read),
                    (false, _) => parts.join(Trap),
                }
            }
            K::Unary { op, operand } => match op {
                _ if op.is_update() => Effect,
                UnaryOp::Not | UnaryOp::BitNot | UnaryOp::Neg => self.classify(operand),
                _ => self.classify(operand).join(Read),
            },
            K::Binary { op, left, right } => {
                let parts = self.classify(left).join(self.classify(right));
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) && !safe_divisor(right) {
                    parts.join(Trap)
                } else {
                    parts
                }
            }
            K::Cast { inner } => {
                let class = self.classify(inner);
                if float_to_integer(&value.ty, &inner.ty) {
                    class.join(Trap)
                } else {
                    class
                }
            }
            K::Cond {
                condition,
                then_value,
                else_value,
            } => self.classify(condition).join(self.classify(then_value)).join(self.classify(else_value)),
            K::Lit { fields, .. } => fields.iter().fold(Stable, |class, (_, field)| class.join(self.classify(field))),
            K::Arr { elements, fill } => elements.iter().chain(fill.as_deref()).fold(Stable, |class, element| class.join(self.classify(element))),
            K::Intrinsic { name, args } => match name.as_str() {
                "sizeof" | "offsetof" | "embed" => Stable,
                "len" => args.first().map_or(Stable, |arg| self.classify(arg)),
                _ => Effect,
            },
            K::Call { .. } | K::Template(_) => Effect,
            K::Aggregate => Read,
        }
    }

    /// True when a value reads a slot of the init function or a field or
    /// constant element of one, without stepping through a pointer.
    pub(super) fn local_projection(&self, value: &V) -> bool {
        let through_pointer = |base: &V| matches!(base.ty.kind, TyKind::Raw(_) | TyKind::Box(_));
        match &value.kind {
            K::Local(_) => true,
            K::Member { base, .. } => !through_pointer(base) && self.local_projection(base),
            K::Index { base, index } => matches!(index.kind, K::Scalar(Some(_))) && !through_pointer(base) && self.local_projection(base),
            _ => false,
        }
    }

    pub(super) fn operands_need_pins(&self, operands: &[&V]) -> bool {
        let classes: Vec<OperandClass> = operands.iter().map(|operand| self.classify(operand)).collect();
        pin_positions(&classes)
            .into_iter()
            .zip(operands)
            .any(|(pinned, operand)| pinned && self.pin_applies(operand))
    }

    /// True when the walk would bind or store inside a value.
    pub(super) fn needs_materialization(&self, value: &V) -> bool {
        match &value.kind {
            K::Call { callable, args, .. } => {
                let operands: Vec<&V> = callable.as_deref().into_iter().chain(args).collect();
                value.ty.is_fixed_array()
                    || self.result_binds(&value.ty)
                    || callable.as_deref().is_some_and(|callable| self.needs_materialization(callable))
                    || args.iter().any(|arg| self.needs_materialization(arg))
                    || self.operands_need_pins(&operands)
            }
            K::Intrinsic { name, args } => {
                let operands: Vec<&V> = args.iter().collect();
                args.iter().any(|arg| self.needs_materialization(arg))
                    || (name == "slice" && args.iter().any(|arg| !pure(arg) && !arg.ty.is_fixed_array()))
                    || self.operands_need_pins(&operands)
            }
            K::Index { base, index } => {
                self.needs_materialization(base)
                    || self.needs_materialization(index)
                    || (!pure(base) && !base.ty.is_fixed_array())
                    || !pure(index)
                    || (!base.ty.is_fixed_array() && self.operands_need_pins(&[base, index]))
            }
            K::Member { base, .. } => self.needs_materialization(base),
            K::Unary { op, operand } => op.is_update() || self.needs_materialization(operand),
            K::Binary { op, left, right } => {
                self.needs_materialization(left)
                    || self.needs_materialization(right)
                    || (matches!(op, BinaryOp::Div | BinaryOp::Rem) && (!pure(left) || !pure(right)))
                    || (!matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) && self.operands_need_pins(&[left, right]))
            }
            K::Cast { inner } => self.needs_materialization(inner) || !pure(inner),
            K::Cond {
                condition,
                then_value,
                else_value,
            } => self.needs_materialization(condition) || self.needs_materialization(then_value) || self.needs_materialization(else_value),
            K::Lit { name, fields } => {
                let operands: Vec<&V> = fields.iter().map(|(_, field)| field).collect();
                self.needs_stores(name, fields)
                    || fields.iter().any(|(_, field)| self.needs_materialization(field))
                    || (self.literal_stays_compound(name, fields) && self.operands_need_pins(&operands))
            }
            K::Arr { elements, fill } => {
                elements.iter().chain(fill.as_deref()).any(|element| self.needs_materialization(element)) || self.fixed_needs_pins(value)
            }
            K::Template(pieces) => {
                (!self.retain && !self.skip && self.owns(&value.ty))
                    || pieces.iter().flatten().any(|inner| self.needs_materialization(inner))
            }
            _ => false,
        }
    }
}
