//! Initializer operand classes, overlays and purity checks.


use clc_front::backend::ast::{
    BinaryOp, UnaryOp,
};
use clc_front::backend::ir::{
    Place, PlaceBase, Projection, Value, ValueKind, TemplatePart,
};
use clc_front::backend::own::OperandClass;
use clc_front::backend::types::{Ty, TyKind};

use super::super::Emitter;

use super::init_helpers::{place_reads_init_local, safe_init_divisor};

impl<'a> Emitter<'a> {
    /// The class of an initializer operand, from its lowered value.
    ///
    /// The walk orders an initializer's operands with the same rule as a
    /// function body ([`clc_front::backend::own::pin_positions`]), but it reads lowered
    /// values instead of source expressions:
    ///
    /// - an **effect** is a call, a closure call, a template, an update, an
    ///   intrinsic other than `sizeof`, `offsetof`, `len`, and `embed`, or a
    ///   volatile access (a `volatile` global or an overlay field);
    /// - a **trap** is a run-time index, a `/` or `%` whose divisor is not a
    ///   constant other than `0` and `-1`, or a float-to-integer conversion;
    /// - a **stable** value is a literal, a `const` global, a function or enum
    ///   member, a capture-less lambda, or an init local some step already
    ///   stored (or a field or constant element of one), and any pure,
    ///   non-trapping operator or cast over stable parts;
    /// - every other value, a global's read included, is a **read**: the
    ///   initializer runs once, so the cautious class costs little.
    ///
    /// An effect anywhere makes the whole value one, then a trap; the value is
    /// stable only when every part is.
    pub(super) fn classify_value(&self, value: &Value) -> OperandClass {
        use OperandClass::*;
        match &value.kind {
            ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_) => Stable,
            ValueKind::Place(place) => self.classify_init_place(place),
            // A field or constant element of an init local is as stable as
            // the local: no other operand can name or lend it.
            ValueKind::Member { base, .. } if self.init_local_projection(value) => self.classify_value(base),
            ValueKind::Member { base, .. } => {
                if self.init_reaches_overlay(&self.substitute(&base.ty)) {
                    Effect
                } else {
                    self.classify_value(base).join(Read)
                }
            }
            ValueKind::Index { base, index } => {
                let parts = self.classify_value(base).join(self.classify_value(index));
                match (self.init_index_in_range(base, index), self.init_local_projection(value)) {
                    (true, true) => parts,
                    (true, false) => parts.join(Read),
                    (false, _) => parts.join(Trap),
                }
            }
            ValueKind::Unary { op, operand } => match op {
                _ if op.is_update() => Effect,
                UnaryOp::Not | UnaryOp::BitNot | UnaryOp::Neg => self.classify_value(operand),
                _ => self.classify_value(operand).join(Read),
            },
            ValueKind::Binary { op, left, right } => {
                let parts = self.classify_value(left).join(self.classify_value(right));
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) && !safe_init_divisor(right) {
                    parts.join(Trap)
                } else {
                    parts
                }
            }
            ValueKind::Cast { value: inner, .. } => {
                let class = self.classify_value(inner);
                let target = self.substitute(&value.ty);
                let source = self.substitute(&inner.ty);
                if target.is_integer() && source.is_numeric() && !source.is_integer() {
                    class.join(Trap)
                } else {
                    class
                }
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => self
                .classify_value(condition)
                .join(self.classify_value(then_value))
                .join(self.classify_value(else_value)),
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .fold(Stable, |class, (_, field)| class.join(self.classify_value(field))),
            ValueKind::ArrayLit { elements, fill } => elements
                .iter()
                .chain(fill.as_deref())
                .fold(Stable, |class, element| class.join(self.classify_value(element))),
            ValueKind::IsNaN(inner) => self.classify_value(inner),
            ValueKind::Len { value: inner, .. } => self.classify_value(inner),
            ValueKind::Intrinsic { name, args, .. } => match name.as_str() {
                "sizeof" | "offsetof" | "embed" => Stable,
                "len" => args.first().map_or(Stable, |arg| self.classify_value(arg)),
                _ => Effect,
            },
            // A module initializer's lambda captures nothing, so its value is
            // the lifted function's identity.
            ValueKind::Closure { captures, .. } => captures
                .iter()
                .fold(Stable, |class, capture| class.join(self.classify_value(capture))),
            ValueKind::RawView { .. }
            | ValueKind::SliceView { .. }
            | ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
            | ValueKind::TemplateBuild(_)
            | ValueKind::Materialize { .. }
            | ValueKind::DiscardThen { .. } => Effect,
            ValueKind::Temp(_) | ValueKind::Aggregate => Read,
        }
    }

    /// The class of a place an initializer reads.
    ///
    /// An init local the walk stored is written once, before any operand
    /// reads it, and a `const` global never changes, so both are stable; a
    /// `volatile` global or a path through an overlay struct is an access in
    /// its own right; any other place is a read.
    pub(super) fn classify_init_place(&self, place: &Place) -> OperandClass {
        match &place.base {
            PlaceBase::Local(_) if place_reads_init_local(place) => OperandClass::Stable,
            PlaceBase::Global(id) => {
                let Some(global) = self.globals.get(id) else {
                    return OperandClass::Read;
                };
                if global.volatile || self.init_path_reaches_overlay(&global.ty, &place.projections) {
                    return OperandClass::Effect;
                }
                let constant = self
                    .modules
                    .module(&id.module)
                    .and_then(|module| module.decl(&id.name))
                    .is_some_and(|decl| decl.kind == clc_front::backend::load::DeclKind::Const);
                if constant && place.projections.is_empty() {
                    OperandClass::Stable
                } else {
                    OperandClass::Read
                }
            }
            _ => OperandClass::Read,
        }
    }

    /// True when a value reads a field or constant element of an init local
    /// without stepping through a pointer.
    ///
    /// A `raw` pointer or a box the local holds points at storage another
    /// operand can change, so a read through one is an ordinary read.
    pub(super) fn init_local_projection(&self, value: &Value) -> bool {
        let through_pointer =
            |base: &Value| matches!(self.substitute(&base.ty).kind, TyKind::Raw(_) | TyKind::Box(_));
        match &value.kind {
            ValueKind::Place(place) => place_reads_init_local(place),
            ValueKind::Member { base, .. } => !through_pointer(base) && self.init_local_projection(base),
            ValueKind::Index { base, index } => {
                matches!(index.kind, ValueKind::Int(_)) && !through_pointer(base) && self.init_local_projection(base)
            }
            _ => false,
        }
    }

    /// True when an index is a constant inside a fixed array's extent, so the
    /// access needs no bounds check.
    pub(super) fn init_index_in_range(&self, base: &Value, index: &Value) -> bool {
        match (&index.kind, &self.substitute(&base.ty).kind) {
            (ValueKind::Int(position), TyKind::Array { extents, .. }) => extents
                .first()
                .copied()
                .flatten()
                .is_some_and(|extent| u128::try_from(*position).is_ok_and(|at| at < extent as u128)),
            _ => false,
        }
    }

    /// True when walking a value in an eager position emits a runtime check
    /// as a statement of its own: a bounds check of a run-time index, a
    /// division check of a divisor that can fault, a float-to-integer range
    /// check, or a view-construction check. A lazily evaluated part (a
    /// short-circuit right side, a conditional's arms) embeds its checks and
    /// is not examined.
    pub(super) fn init_value_emits_check(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Index { base, index } => {
                !self.init_index_in_range(base, index)
                    || self.init_value_emits_check(base)
                    || self.init_value_emits_check(index)
            }
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                ..
            } => self.init_value_emits_check(left),
            ValueKind::Binary { op, left, right } => {
                (matches!(op, BinaryOp::Div | BinaryOp::Rem) && !safe_init_divisor(right))
                    || self.init_value_emits_check(left)
                    || self.init_value_emits_check(right)
            }
            ValueKind::Cast { value: inner, .. } => {
                let target = self.substitute(&value.ty);
                let source = self.substitute(&inner.ty);
                (target.is_integer() && source.is_numeric() && !source.is_integer())
                    || self.init_value_emits_check(inner)
            }
            ValueKind::Intrinsic { name, args, .. } => {
                name == "slice" || args.iter().any(|arg| self.init_value_emits_check(arg))
            }
            ValueKind::Len { value: inner, .. } => self.init_value_emits_check(inner),
            ValueKind::RawView { pointer, length, .. } => {
                self.init_value_emits_check(pointer) || self.init_value_emits_check(length)
            }
            ValueKind::SliceView { .. } => true,
            ValueKind::Conditional { condition, .. } => self.init_value_emits_check(condition),
            ValueKind::Call { args, receiver, .. } => receiver
                .as_deref()
                .into_iter()
                .chain(args)
                .any(|part| self.init_value_emits_check(part)),
            ValueKind::Text { value: inner, .. } => self.init_value_emits_check(inner),
            ValueKind::ClosureCall { callable, args } => std::iter::once(&**callable)
                .chain(args)
                .any(|part| self.init_value_emits_check(part)),
            ValueKind::Member { base, .. } => self.init_value_emits_check(base),
            ValueKind::Unary { operand, .. } => self.init_value_emits_check(operand),
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| self.init_value_emits_check(field)),
            ValueKind::ArrayLit { elements, fill } => elements
                .iter()
                .chain(fill.as_deref())
                .any(|element| self.init_value_emits_check(element)),
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePart::Placeholder { value, .. } => self.init_value_emits_check(value),
                TemplatePart::Literal(_) => false,
            }),
            _ => false,
        }
    }

    /// True when a global path steps through an overlay struct, whose fields
    /// may be hardware registers that every access can change.
    pub(super) fn init_path_reaches_overlay(&self, root: &Ty, projections: &[Projection]) -> bool {
        let mut ty = self.substitute(root);
        for projection in projections {
            if self.init_reaches_overlay(&ty) {
                return true;
            }
            let base = match &ty.kind {
                TyKind::Raw(inner) => (**inner).clone(),
                _ => ty.clone(),
            };
            ty = match projection {
                Projection::Field(field) => match self.types.instance_field(&base, field) {
                    Some(next) => self.substitute(&next),
                    None => return false,
                },
                Projection::Element(_) | Projection::ElementTemp(_) => base.iterated_element(),
            };
        }
        false
    }

    /// True when a member read's base is an overlay struct or a pointer to
    /// one.
    pub(super) fn init_reaches_overlay(&self, base: &Ty) -> bool {
        match &base.kind {
            TyKind::Struct(name, _) => self.types.is_overlay(name),
            TyKind::Raw(inner) => self.init_reaches_overlay(inner),
            _ => false,
        }
    }
}
