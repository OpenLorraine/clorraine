//! Consuming owned places and conditional projections into destinations.

use super::*;
use super::stability::{ConditionalProjectionStep, apply_conditional_steps, apply_conditional_steps_deep};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Consumes an owned place value as a deferred move, emptying its source.
    ///
    /// A place value whose type is non-duplicable and does not mention a generic
    /// parameter travels through a deferred materialization: the temporary's
    /// fill copies the value at the consuming point and the carried move-out
    /// zeroes the source, so a later drop of the source cannot free the value
    /// the destination now owns. Every other value is returned unchanged. This
    /// realizes the "a move is a copy plus a zero of the source" rule for a
    /// value consumed inside an aggregate literal or stored into an element.
    ///
    /// The preparation stays deferred so the fill runs where the value is
    /// consumed: a fresh call root is bound through the guard-emitter
    /// materialization, a run-time index is pinned, and the field or element
    /// projection then moves out of the bound temporary. The consuming
    /// destination adopts the value and empties the temporary; without that,
    /// a loop's reassigned-temp drop would free what the destination owns.
    /// A value that already names no storage is returned unchanged.
    pub(in crate::own) fn consume_place(&mut self, value: Value) -> Value {
        self.consume_place_into(value, None)
    }

    /// Consumes an owned place into a chosen destination temporary.
    ///
    /// [`Self::consume_place`] allocates a fresh temporary for the consumed
    /// value. A caller that already owns a destination — the shared carrier a
    /// `take` argument fills — passes that temporary here instead, so no
    /// unused temporary is created.
    pub(super) fn consume_place_into(&mut self, value: Value, target: Option<ir::TempId>) -> Value {
        // A maybe-owning value moves through the same shape: the emitted move
        // copies and zeroes only for an owning instance.
        if !(self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            return value;
        }
        let value = if matches!(
            value.kind,
            ValueKind::Index { .. } | ValueKind::Member { .. }
        ) {
            let value = self.bind_guarded_projection_root(value);
            self.materialize_index_chain(value)
        } else {
            value
        };
        let Some(source) = self.value_place(&value) else {
            return value;
        };
        let ty = self.materialized_ty(&value);
        let temp = match target {
            Some(temp) => temp,
            None => self.new_temp(ty.clone()),
        };
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: vec![source],
                value_move_outs: Vec::new(),
                adopting: true,
            },
        )
    }

    /// Lowers a consumed projection of a conditional per arm.
    ///
    /// A member or element projection whose root is a conditional that mixes a
    /// place arm with an ownerless one cannot be consumed as one copy: the
    /// chosen arm's member must move out of its root, or the root's release
    /// frees the storage the consumer now owns (a double free) and the place
    /// arm's own cleanup frees it again at scope exit. The condition is
    /// evaluated once into a temporary; each arm runs in its own branch, where
    /// the projected member is copied into an adopting temporary and zeroed in
    /// the chosen root; the consumer then selects between the two temporaries.
    /// The place arm keeps ownership of its remaining fields, and a fresh
    /// arm's root releases only its un-moved fields. Evaluation order is
    /// preserved: the condition evaluates once, then the chosen arm alone.
    ///
    /// Only an eager statement position (a store, a return, a `take` argument,
    /// or a deferred body) reaches here; a conditionally evaluated operand
    /// keeps its own deferred shapes.
    pub(in crate::own) fn consume_conditional_projection(&mut self, value: Value) -> Value {
        self.consume_conditional_projection_into(value, None)
    }

    /// Lowers a `take` projection of a conditional into one caller carrier.
    ///
    /// The callee owns a `take` argument, so the caller's copy of the value
    /// must be emptied once the call returns. A per-arm temporary would keep
    /// the pointer the callee freed, and a statement that runs again — a loop
    /// iteration or a duplicated deferred copy — would free it a second time.
    /// Every arm therefore fills one shared carrier temporary that the
    /// ordinary post-call move-out empties, exactly as a plain-place `take`
    /// argument empties its source.
    pub(in crate::own) fn materialize_take_conditional_projection(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        let carrier = self.new_temp(ty.clone());
        self.consume_conditional_projection_into(value, Some(carrier));
        Value::new(ty, ValueKind::Temp(carrier))
    }

    /// Lowers a guarded projection of a conditional into a deferred carrier.
    ///
    /// The operand runs only on the path its guard reaches, so the per-arm
    /// move-out cannot be eager branch statements. Each arm binds its
    /// ownerless root through the deferred fill, the projection chain is
    /// rebuilt on the arm, and the chosen member moves into one carrier the
    /// guard emitter fills where the operand is evaluated. A fresh arm's root
    /// releases only its un-moved fields, and a place-rooted arm stays a place
    /// the carrier copies and empties.
    ///
    /// A `take` argument passes `adopting: false`: the call's post-call
    /// move-out empties the carrier. A struct-literal field passes
    /// `adopting: true`: the field copies the carried value and its own
    /// cleanup is the sole release, so the carrier must not be released.
    pub(super) fn materialize_guarded_conditional_projection(
        &mut self,
        value: Value,
        adopting: bool,
    ) -> Value {
        let result_ty = value.ty.clone();
        let mut steps: Vec<ConditionalProjectionStep> = Vec::new();
        let mut cursor = value;
        let (condition, then_value, else_value) = loop {
            match cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(ConditionalProjectionStep::Field {
                        name,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Index { base, index } => {
                    steps.push(ConditionalProjectionStep::Index {
                        index: *index,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => break (condition, then_value, else_value),
                other => return Value::new(cursor.ty, other),
            }
        };
        let then_value = apply_conditional_steps_deep(self.own_ownerless_arm(*then_value), &steps);
        let else_value = apply_conditional_steps_deep(self.own_ownerless_arm(*else_value), &steps);
        let carrier = self.new_temp(result_ty.clone());
        let conditional = Value::new(
            result_ty.clone(),
            ValueKind::Conditional {
                condition,
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
        );
        Value::new(
            result_ty,
            ValueKind::Materialize {
                temp: Some(carrier),
                destination: None,
                value: Box::new(conditional),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting,
            },
        )
    }

    /// Lowers a consumed projection of a conditional, optionally into a
    /// shared carrier.
    ///
    /// Without a carrier each arm fills its own adopting temporary and the
    /// result selects between them; with one every arm fills that temporary
    /// and the result is the carrier itself.
    pub(super) fn consume_conditional_projection_into(
        &mut self,
        value: Value,
        carrier: Option<ir::TempId>,
    ) -> Value {
        let result_ty = value.ty.clone();
        let mut steps: Vec<ConditionalProjectionStep> = Vec::new();
        let mut cursor = value;
        let (condition, then_value, else_value) = loop {
            match cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(ConditionalProjectionStep::Field {
                        name,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Index { base, index } => {
                    steps.push(ConditionalProjectionStep::Index {
                        index: *index,
                        ty: cursor.ty.clone(),
                    });
                    cursor = *base;
                }
                ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => break (condition, then_value, else_value),
                other => return Value::new(cursor.ty, other),
            }
        };
        let cond_ty = condition.ty.clone();
        let cond_id = self.new_temp(cond_ty.clone());
        let cond_place = Place {
            base: ir::PlaceBase::Temp(cond_id),
            projections: Vec::new(),
            ty: cond_ty.clone(),
        };
        self.emit(Statement::Assign {
            target: cond_place.clone(),
            value: *condition,
        });
        let cond_value =
            || Value::new(cond_ty.clone(), ValueKind::Place(cond_place.clone()));
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: cond_value(),
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        let then_value = self.consume_conditional_arm(*then_value, &steps, carrier);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_value = self.consume_conditional_arm(*else_value, &steps, carrier);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        match carrier {
            Some(carrier) => Value::new(result_ty, ValueKind::Temp(carrier)),
            None => Value::new(
                result_ty,
                ValueKind::Conditional {
                    condition: Box::new(cond_value()),
                    then_value: Box::new(then_value),
                    else_value: Box::new(else_value),
                },
            ),
        }
    }

    /// True when a consumed value carries a projection over a conditional.
    ///
    /// Only the shapes this predicate names route into
    /// [`Self::consume_conditional_projection`]: a member or element chain
    /// rooted at a conditional with a place arm, or a conditional with such a
    /// chain in one of its arms. A chain rooted anywhere else keeps its
    /// existing lowering.
    pub(in crate::own) fn consume_needs_conditional_arms(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.consume_needs_conditional_arms(then_value)
                    || self.consume_needs_conditional_arms(else_value)
            }
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                self.conditional_borrows_place_root(value)
            }
            _ => false,
        }
    }

    /// True when a `take` conditional needs the shared carrier per arm.
    ///
    /// A conditional whose member type is still unresolved can own at the
    /// instance. When at least one arm projects out of an owned place, that
    /// arm must move its selected member out before the call, and an arm that
    /// owns nothing (a `null`, a literal, or a duplicable value) fills the
    /// carrier as a plain store. Requiring every arm to own would lose the
    /// move-out whenever the other arm is `null`, which is the common spelling.
    pub(super) fn conditional_take_needs_carrier(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                (self.take_arm_needs_move(then_value) || self.take_arm_needs_move(else_value))
                    && self.take_arm_can_fill(then_value)
                    && self.take_arm_can_fill(else_value)
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.conditional_take_needs_carrier(base)
            }
            _ => false,
        }
    }

    /// True when a take arm projects out of a place a move may empty.
    pub(super) fn take_arm_needs_move(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.take_arm_needs_move(base)
            }
            ValueKind::Place(place) => self.owned_place_root(place),
            ValueKind::Conditional { .. } => self.conditional_take_needs_carrier(value),
            _ => false,
        }
    }

    /// True when a take arm can fill the shared carrier.
    ///
    /// A place copies into the carrier and is emptied only when it owns; a
    /// value that owns nothing stores as-is. A nested conditional recurses on
    /// both of its arms.
    pub(super) fn take_arm_can_fill(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.take_arm_can_fill(base)
            }
            ValueKind::Place(_) => true,
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.take_arm_can_fill(then_value) && self.take_arm_can_fill(else_value),
            _ => !self.owns_drop(&value.ty) && !self.maybe_owns(&value.ty),
        }
    }

    /// True when a place's root is storage a move may leave.
    ///
    /// An owned local and a `take`/out parameter own their value; a borrow
    /// element alias, a read-only lend parameter, a capture, a global, and a
    /// temporary do not.
    pub(super) fn owned_place_root(&self, place: &ir::Place) -> bool {
        let name = match &place.base {
            ir::PlaceBase::Local(name) | ir::PlaceBase::Param(name) => name,
            _ => return false,
        };
        self.bindings
            .iter()
            .filter(|binding| binding.ir_name == *name)
            .any(|binding| self.binding_owns_moves(binding))
    }

    /// Consumes one arm's projection in its own branch.
    ///
    /// The projection below the conditional is rebuilt on the arm, then the
    /// selected member moves out of the arm's root into the destination. A
    /// nested conditional arm recurses, so every level moves out its own
    /// chosen member.
    pub(super) fn consume_conditional_arm(
        &mut self,
        arm: Value,
        steps: &[ConditionalProjectionStep],
        carrier: Option<ir::TempId>,
    ) -> Value {
        let projected = apply_conditional_steps(arm, steps);
        if self.consume_needs_conditional_arms(&projected) {
            self.consume_conditional_projection_into(projected, carrier)
        } else {
            self.settle_consumed_arm(projected, carrier)
        }
    }

    /// Fills a consumed arm's destination in the current branch.
    ///
    /// The projection's root settles first — a fresh call root fills its own
    /// temporary — then the selected member is copied into the destination and
    /// the source is zeroed. The root keeps ownership of its remaining fields
    /// and the consumer owns the moved value exactly once. With a carrier the
    /// destination is the shared temporary the callee's `take` empties, and a
    /// value that owns nothing fills the carrier as a plain store; without
    /// one, such a value keeps its existing form.
    pub(super) fn settle_consumed_arm(&mut self, value: Value, carrier: Option<ir::TempId>) -> Value {
        let value = self.consume_place_into(value, carrier);
        let kind = value.kind;
        let ValueKind::Materialize {
            temp,
            destination,
            value: inner,
            move_outs,
            ..
        } = kind
        else {
            let value = Value::new(value.ty, kind);
            let Some(carrier) = carrier else {
                return value;
            };
            let ty = value.ty.clone();
            let place = Place {
                base: ir::PlaceBase::Temp(carrier),
                projections: Vec::new(),
                ty: ty.clone(),
            };
            self.emit(Statement::Assign {
                target: place,
                value,
            });
            return Value::new(ty, ValueKind::Temp(carrier));
        };
        let inner = self.settle_projection_base(*inner);
        let ty = inner.ty.clone();
        let (place, result) = match destination {
            Some(place) => {
                let result = Value::new(place.ty.clone(), ValueKind::Place(place.clone()));
                (place, result)
            }
            None => {
                let temp =
                    temp.expect("a materialization names a temporary or a destination");
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: ty.clone(),
                };
                (place.clone(), Value::new(ty, ValueKind::Temp(temp)))
            }
        };
        self.emit(Statement::Assign {
            target: place,
            value: inner,
        });
        for source in move_outs {
            self.emit(Statement::MoveOut { place: source });
        }
        result
    }
}
