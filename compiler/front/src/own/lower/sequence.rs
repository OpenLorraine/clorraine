//! Statement-level lowering for updates whose result is read.
//!
//! An eagerly evaluated `++`/`--` evaluates its place once, reads the old
//! value (postfix) or computes the successor (prefix), stores the wrapped
//! result back, and yields a temporary. The concrete width is chosen by the
//! ordinary binary emitter per instance, exactly as for compound assignment.
//! A deferred operand keeps its guarded form until the enclosing branch/loop
//! lowering places it on its evaluated path.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a value-position `++`/`--` on a numeric or generic place.
    ///
    /// An eager update emits the read, arithmetic and store as separate IR
    /// statements and yields the old or new temporary. A conditionally
    /// evaluated update (a short-circuit right operand, a `?:` arm or a loop
    /// condition without head statements) keeps the deferred update form for
    /// the guard path to fill.
    pub(super) fn lower_update_value(&mut self, op: UnaryOp, operand: &'a Expr, ty: Ty) -> Value {
        let place = self.lower_value(operand);
        let deferred = self.defer_move_outs > 0
            || (self.in_loop_condition && !self.loop_condition_statements);
        let place = self.pin_deref_projection(place, deferred);
        if deferred {
            let update = Value::new(
                ty,
                ValueKind::Unary {
                    op,
                    operand: Box::new(place),
                },
            );
            return self.pin_update_value(update);
        }
        self.emit_update_statements(op, place, ty)
    }

    /// Settles an update target in a deferred branch or loop path.
    ///
    /// The lvalue shape is preserved while its base and index expressions are
    /// lowered to pure values and every element selection records its bounds
    /// check at its own position.
    pub(super) fn settle_update_lvalue(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.settle_update_lvalue(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.settle_update_lvalue(*base);
                let index = self.settle_deferred_value(*index);
                self.emit(Statement::Check {
                    code: crate::ir::CheckCode::Bounds,
                    operands: crate::ir::CheckOperands::Bounds {
                        base: base.clone(),
                        index: index.clone(),
                    },
                });
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand = self.settle_deferred_value(*operand);
                Value::new(
                    ty,
                    ValueKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                )
            }
            other => self.settle_deferred_value(Value::new(ty, other)),
        }
    }

    /// Emits the read-modify-write statements of one eager update and returns
    /// its result temporary.
    pub(super) fn emit_update_statements(&mut self, op: UnaryOp, place: Value, ty: Ty) -> Value {
        let result = self.new_temp(ty.clone());
        self.emit_update_into(result, op, place, ty)
    }

    /// Emits the read-modify-write statements of one update into an existing
    /// result temporary.
    pub(super) fn emit_update_into(
        &mut self,
        result: ir::TempId,
        op: UnaryOp,
        place: Value,
        ty: Ty,
    ) -> Value {
        let increment = matches!(op, UnaryOp::PreIncrement | UnaryOp::PostIncrement);
        let prefix = matches!(op, UnaryOp::PreIncrement | UnaryOp::PreDecrement);
        let binary = if increment {
            BinaryOp::Add
        } else {
            BinaryOp::Sub
        };
        // The step is an unsuffixed C `1`, matching the update operator's
        // existing arithmetic spelling for every width.
        let one = Value::new(Ty::i32_ty(), ValueKind::Int(1));
        let result_place = Place {
            base: ir::PlaceBase::Temp(result),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        if prefix {
            let successor = self.update_successor(binary, place.clone(), one, &ty);
            self.emit(Statement::Assign {
                target: result_place,
                value: successor,
            });
            let value = Value::new(ty, ValueKind::Temp(result));
            self.store_update_target(&place, value.clone());
            value
        } else {
            self.emit(Statement::Assign {
                target: result_place,
                value: place.clone(),
            });
            let old = Value::new(ty.clone(), ValueKind::Temp(result));
            let successor = self.update_successor(binary, old.clone(), one, &ty);
            self.store_update_target(&place, successor);
            old
        }
    }

    /// Builds the wrapped successor expression of an update.
    ///
    /// The ordinary binary emitter already wraps signed and narrow integer
    /// arithmetic; a 32-bit unsigned result runs in its own unsigned C type
    /// already, so the explicit casts preserve the same spelling as the
    /// former update operator renderer.
    fn update_successor(&self, op: BinaryOp, left: Value, right: Value, ty: &Ty) -> Value {
        let unsigned_wide = matches!(
            &ty.kind,
            TyKind::Scalar(ScalarType::U32 | ScalarType::Usize)
        );
        let (left, right) = if unsigned_wide {
            let cast = |value: Value| {
                Value::new(
                    ty.clone(),
                    ValueKind::Cast {
                        to: ty.display(),
                        value: Box::new(value),
                    },
                )
            };
            (cast(left), cast(right))
        } else {
            (left, right)
        };
        let binary = Value::new(
            ty.clone(),
            ValueKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
        );
        if unsigned_wide {
            Value::new(
                ty.clone(),
                ValueKind::Cast {
                    to: ty.display(),
                    value: Box::new(binary),
                },
            )
        } else {
            binary
        }
    }

    /// Stores an update's new value back into its target lvalue.
    fn store_update_target(&mut self, place: &Value, value: Value) {
        if let Some(target) = self.place_from_lvalue(place) {
            self.emit(Statement::Assign { target, value });
            return;
        }
        let pointer = match &place.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => (**operand).clone(),
            _ => Value::new(
                place.ty.clone(),
                ValueKind::Unary {
                    op: UnaryOp::AddressOf,
                    operand: Box::new(place.clone()),
                },
            ),
        };
        self.emit(Statement::StorePointer { pointer, value });
    }

    /// True when a lowered value still contains a deferred update node.
    pub(super) fn value_contains_update(value: &Value) -> bool {
        if matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update()) {
            return true;
        }
        crate::ir::concrete::value_children(value)
            .into_iter()
            .any(Self::value_contains_update)
    }

    /// The IR place of an lvalue rooted in a named or temporary place.
    fn place_from_lvalue(&self, value: &Value) -> Option<Place> {
        match &value.kind {
            ValueKind::Place(place) => Some(place.clone()),
            ValueKind::Member { base, name } => {
                let mut place = self.place_from_lvalue(base)?;
                place.projections.push(ir::Projection::Field(name.clone()));
                place.ty = value.ty.clone();
                Some(place)
            }
            ValueKind::Index { base, index } => {
                let mut place = self.place_from_lvalue(base)?;
                match &index.kind {
                    ValueKind::Int(number) if *number >= 0 => place
                        .projections
                        .push(ir::Projection::Element(usize::try_from(*number).ok())),
                    ValueKind::Temp(temp) => {
                        place.projections.push(ir::Projection::ElementTemp(*temp));
                    }
                    _ => return None,
                }
                place.ty = value.ty.clone();
                Some(place)
            }
            _ => None,
        }
    }
}
