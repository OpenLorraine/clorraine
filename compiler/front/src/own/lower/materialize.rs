//! Guarded operand temporaries, index/take materialization and template pieces.

use super::*;
use super::stability::{is_pure_value, mentions_type_param};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Records a deferred fill and returns the marker value the consumer uses
    /// until settlement.
    pub(in crate::own) fn defer_materialize(
        &mut self,
        ty: Ty,
        target: PendingTarget,
        value: Value,
        move_outs: Vec<Place>,
        value_move_outs: Vec<Value>,
        adopting: bool,
    ) -> Value {
        let marker = PENDING_TEMP_TAG | self.next_pending_fill;
        self.next_pending_fill += 1;
        self.pending_fills.insert(
            marker,
            PendingFill {
                target,
                value,
                move_outs,
                value_move_outs,
                adopting,
                settled: false,
            },
        );
        Value::new(ty, ValueKind::Temp(marker))
    }

    /// Records a deferred fill into a real compiler temporary.
    pub(in crate::own) fn defer_temp_fill(
        &mut self,
        ty: Ty,
        temp: ir::TempId,
        value: Value,
        move_outs: Vec<Place>,
        value_move_outs: Vec<Value>,
        adopting: bool,
    ) -> Value {
        self.defer_materialize(
            ty,
            PendingTarget::Temp(temp),
            value,
            move_outs,
            value_move_outs,
            adopting,
        )
    }

    /// Records a deferred fill into a named destination place.
    pub(in crate::own) fn defer_place_fill(
        &mut self,
        ty: Ty,
        place: Place,
        value: Value,
        move_outs: Vec<Place>,
        value_move_outs: Vec<Value>,
        adopting: bool,
    ) -> Value {
        self.defer_materialize(
            ty,
            PendingTarget::Place(place),
            value,
            move_outs,
            value_move_outs,
            adopting,
        )
    }

    /// The pending fill carried by `value`, when it is a marker.
    pub(in crate::own) fn pending_fill_at(&self, value: &Value) -> Option<&PendingFill> {
        let marker = pending_marker_id(value)?;
        self.pending_fills.get(&marker)
    }

    /// The real temporary a pending fill lands in, when it targets one.
    pub(in crate::own) fn pending_temp_target(&self, value: &Value) -> Option<ir::TempId> {
        match self.pending_fill_at(value)?.target {
            PendingTarget::Temp(temp) => Some(temp),
            PendingTarget::Place(_) => None,
        }
    }

    /// Marks the pending fill carried by `value` settled and returns its
    /// record the first time. Later reads of a cloned marker return `None` so
    /// the fill is emitted only once.
    pub(in crate::own) fn take_pending_fill(&mut self, value: &Value) -> Option<PendingFill> {
        let marker = pending_marker_id(value)?;
        let entry = self.pending_fills.get_mut(&marker)?;
        if entry.settled {
            return None;
        }
        entry.settled = true;
        Some(entry.clone())
    }

    /// The value a settled pending fill produces without emitting it again.
    pub(in crate::own) fn pending_result_value(&self, value: &Value) -> Option<Value> {
        let fill = self.pending_fill_at(value)?;
        Some(match &fill.target {
            PendingTarget::Temp(temp) => {
                Value::new(value.ty.clone(), ValueKind::Temp(*temp))
            }
            PendingTarget::Place(place) => {
                Value::new(value.ty.clone(), ValueKind::Place(place.clone()))
            }
        })
    }

    /// The place a deferred fill's result names before settlement.
    pub(in crate::own) fn pending_target_place(&self, fill: &PendingFill, ty: &Ty) -> Place {
        match &fill.target {
            PendingTarget::Temp(temp) => Place {
                base: ir::PlaceBase::Temp(*temp),
                projections: Vec::new(),
                ty: ty.clone(),
            },
            PendingTarget::Place(place) => place.clone(),
        }
    }
    /// The declared type of a materialized temporary.
    ///
    /// A call expression's recorded type may still name the callee's type
    /// parameters (a dot call on a generic receiver), so the temporary would
    /// be declared with the unsubstituted type. The callee's own declared
    /// return type, resolved in its declaring module, is substituted with the
    /// call's type arguments instead; every other value keeps its type.
    ///
    /// The recorded type cannot be substituted by name: inside a generic
    /// function it may already name the enclosing function's parameters, and
    /// one of those can share a name with a callee parameter (`arrayNew<T>`
    /// called with `Box<GB<T>>` inside `tree<T>`), which would be captured.
    pub(in crate::own) fn materialized_ty(&self, value: &Value) -> Ty {
        let ty = value.ty.clone();
        if !mentions_type_param(&ty) {
            return ty;
        }
        match &value.kind {
            ValueKind::Call {
                callee, type_args, ..
            } => {
                let Some(Callee::User(decl)) = self.resolved_callee(callee) else {
                    return ty;
                };
                if type_args.is_empty() || decl.type_params.len() != type_args.len() {
                    return ty;
                }
                let Some(module) = self.declaring_module(decl) else {
                    return ty;
                };
                let declared: Vec<String> =
                    decl.type_params.iter().map(|param| param.name.clone()).collect();
                let returns = crate::types::resolve_ty_folded(
                    &decl.returns,
                    &declared,
                    &self.sema.table,
                    module,
                    self.loaded,
                );
                let bindings: BTreeMap<String, Ty> =
                    declared.into_iter().zip(type_args.iter().cloned()).collect();
                crate::types::substitute(&returns, &bindings)
            }
            // The recorded element type of a dot-call result still names the
            // callee's parameter; the base's resolved type supplies the
            // concrete element instead.
            ValueKind::Index { base, .. } => {
                let element = self.materialized_ty(base).iterated_element();
                if !element.is_unknown() {
                    return element;
                }
                ty
            }
            _ => ty,
        }
    }

    /// Defers a side-effecting guarded operand into a temporary, evaluated once.
    ///
    /// A runtime check and the operation it protects both read the operand.
    /// An operand with no side effect is safe to render twice, so it is
    /// returned unchanged. A side-effecting one (a call such as `a[next()]` or
    /// `10/d()`) records a deferred fill so both reads see the same value and
    /// the call runs once. Settlement emits the fill on the path where the
    /// operand is actually evaluated. A fixed array is left alone unless the
    /// operand is a call: C cannot assign a place read to a temporary, but a
    /// by-value fixed-array call is written through its hidden trailing
    /// out-parameter, which the deferred fill emits.
    pub(in crate::own) fn materialize_guard_operand(&mut self, value: Value) -> Value {
        if is_pure_value(&value) || value.ty.is_closure() {
            return value;
        }
        let fixed_array = matches!(
            &value.ty.kind,
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some)
        );
        // A fixed-array call writes into the temporary through its hidden
        // out-parameter, so no array assignment is emitted. A fixed-array
        // conditional whose arm is such a call (or a fresh projection) has no
        // C expression form either, so it fills the temporary through the
        // per-arm store. Every other fixed-array value keeps its array-decay
        // spelling.
        let constructor = matches!(
            value.kind,
            ValueKind::Call { .. }
        ) || (matches!(value.kind, ValueKind::Conditional { .. })
            && (self.arms_project_through_conditional(&value)
                || self.conditional_has_ownerless_projection_arm(&value)
                || self.conditional_needs_arm_fill(&value)));
        if fixed_array && !constructor {
            return value;
        }
        // A type that mentions a generic parameter materializes like any
        // other: the temporary is declared with the substituted type per
        // instance, and a maybe-owning release is a no-op for a duplicable one.
        // The value is assigned to the temporary where the guard runs, not
        // here: an operand inside `&&`/`||`/`?:` is evaluated only on the path
        // that reaches it, so a statement emitted now would run it even when
        // the left operand short-circuits.
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        self.defer_temp_fill(ty, temp, value, Vec::new(), Vec::new(), false)
    }

    /// Materializes a conditionally evaluated literal whose fields only a
    /// store can fill.
    ///
    /// Unlike [`Self::materialize_guard_operand`] the literal is judged by its
    /// fields, not by purity: a literal of pure operands can still carry a
    /// fixed-array field no C brace list can spell, so it fills a destination
    /// temporary on the path that evaluates it. The fill's release frees the
    /// fresh roots the field values bound.
    pub(in crate::own) fn materialize_guard_literal(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        self.defer_temp_fill(ty, temp, value, Vec::new(), Vec::new(), false)
    }

    /// Routes a deferred carrier's conditional arms through the literal store.
    ///
    /// A ternary arm keeps the enclosing eager-arm flag, so an arm literal with
    /// a call-filled fixed-array field would otherwise keep the compound-literal
    /// call without the hidden destination. The deferred carrier needs each arm
    /// wrapped in the guarded literal materialization, so the hidden destination
    /// is passed where the arm is evaluated. A non-conditional value is
    /// returned unchanged.
    pub(super) fn materialize_deferred_conditional_arms(&mut self, value: Value) -> Value {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = value.kind
        else {
            return value;
        };
        let then_value = self.materialize_deferred_carrier_arm(*then_value);
        let else_value = self.materialize_deferred_carrier_arm(*else_value);
        Value::new(
            value.ty,
            ValueKind::Conditional {
                condition,
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
        )
    }

    /// Wraps one deferred carrier arm that only a guarded literal store fills.
    ///
    /// A nested conditional recurses, and a struct literal whose fixed-array
    /// field has no compound-literal form takes the guarded literal form. Every
    /// other arm keeps its spelling.
    pub(super) fn materialize_deferred_carrier_arm(&mut self, value: Value) -> Value {
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.materialize_deferred_conditional_arms(value);
        }
        if matches!(value.kind, ValueKind::StructLit { .. })
            && self.literal_fields_need_stores(&value)
        {
            return self.materialize_guard_literal(value);
        }
        value
    }

    /// Binds every non-constant element index in a value's projection chain.
    ///
    /// A `take` move-out must empty the slot the callee received, so a run-time
    /// index has to survive on the place. Each level of a nested chain is
    /// handled (`mk()[i][j]` keeps both indices), and a `Member` chain recurses
    /// to its element base. A constant index and an index that already names
    /// storage are left alone.
    pub(in crate::own) fn materialize_index_chain(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.materialize_index_chain(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.materialize_index_chain(*base);
                let index = self.materialize_index(*index);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Stores one index expression so the call and its move-out share it.
    ///
    /// The index is evaluated exactly once. Outside a guard it is assigned to a
    /// compiler temporary now; under a guard the assignment is deferred to the
    /// path that evaluates the operand, so a short-circuited index never runs.
    /// A constant or an index that already names storage is returned unchanged.
    pub(super) fn materialize_index(&mut self, index: Value) -> Value {
        if matches!(index.kind, ValueKind::Int(_) | ValueKind::Temp(_)) {
            return index;
        }
        if self.defer_move_outs > 0 {
            let ty = self.materialized_ty(&index);
            let temp = self.new_temp(ty.clone());
            self.defer_temp_fill(ty, temp, index, Vec::new(), Vec::new(), false)
        } else {
            self.materialize_value(index)
        }
    }

    /// Materializes a `take` argument that has no C place into a non-releasing
    /// temporary.
    ///
    /// The callee's parameter cleanup owns the argument, so the caller never
    /// releases the temporary; the call empties it through a move-out after the
    /// call runs. That move-out also leaves the empty state the branch store's
    /// own save and release expect. An operand that is evaluated only sometimes
    /// (the right side of `&&`/`||`, or an arm of `?:`) defers the store to its
    /// guard, so a skipped path never runs an arm or the call; an unresolved
    /// conditional takes that route too, because its member type is only known
    /// at the instance. A struct literal stores eagerly, because only its
    /// statement form exists.
    pub(super) fn materialize_take_place(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        // An owned conditional has an expression form in a guard; a
        // duplicable struct conditional does not, so it stores eagerly. An
        // unresolved conditional is guarded like an owned one: the instance
        // resolves its member type and the emitted branch store moves the
        // chosen member.
        let deferred = self.defer_move_outs > 0
            && match &value.kind {
                ValueKind::Conditional { .. } => {
                    value.ty.is_fixed_array()
                        || !self.sema.table.duplicable(&value.ty)
                        || value.ty.is_unknown()
                }
                ValueKind::ArrayLit { .. }
                | ValueKind::Call { .. } => true,
                _ => false,
            };
        if deferred {
            let temp = self.new_temp(ty.clone());
            return self.defer_temp_fill(ty, temp, value, Vec::new(), Vec::new(), false);
        }
        self.materialize_value(value)
    }

    /// Lowers a template's pieces in source order.
    ///
    /// A string-like placeholder is copied to an owned `String` at its own
    /// position, before a later sibling can move or release the source. A
    /// scalar keeps its direct part unless it has effects or precedes a later
    /// effect, in which case it is stored at its position. The `owned` flag on
    /// the piece tells the emitter to adopt the copy instead of copying again.
    pub(super) fn lower_template_pieces(&mut self, pieces: &'a [TemplatePiece]) -> Vec<TemplatePart> {
        let effectful: Vec<bool> = pieces
            .iter()
            .map(|piece| match piece {
                TemplatePiece::Placeholder(inner) => {
                    super::super::call::expression_has_effects(inner)
                }
                TemplatePiece::Literal(_) => false,
            })
            .collect();
        let last_effect = effectful.iter().rposition(|&effect| effect);
        let mut lowered = Vec::with_capacity(pieces.len());
        for (index, piece) in pieces.iter().enumerate() {
            let lowered_piece = match piece {
                TemplatePiece::Literal(bytes) => {
                    TemplatePart::Literal(String::from_utf8_lossy(bytes).into_owned())
                }
                TemplatePiece::Placeholder(inner) => {
                    let value = self.lower_value(inner);
                    let value = self.materialize_owned_argument(value, false);
                    // A projection over a fresh root reads through a stable
                    // temporary, so a field or view is not re-evaluated.
                    let value = self.bind_member_receiver(value);
                    if self.speculative_lowering {
                        TemplatePart::Placeholder {
                            value,
                            owned: false,
                        }
                    } else {
                        let ty = self.ty(inner);
                        if Self::template_placeholder_is_string_like(&ty) {
                            let value = if Self::template_source_needs_evaluation(&value) {
                                self.materialize_at_position(value)
                            } else {
                                value
                            };
                            let copy = self.internal_text_copy(value);
                            // The part adopts the copy. An eager position
                            // stores it with an `Adopt` statement at this
                            // source position, so a later sibling's hoisted
                            // mutation cannot run first and a loop re-entry
                            // does not pre-drop a value the builder freed. A
                            // guarded position uses the adopting fill.
                            let copy = self.materialize_adopted_copy(copy);
                            TemplatePart::Placeholder {
                                value: copy,
                                owned: true,
                            }
                        } else if effectful[index] || last_effect.is_some_and(|last| index < last)
                        {
                            TemplatePart::Placeholder {
                                value: self.materialize_scalar_at_position(value),
                                owned: false,
                            }
                        } else {
                            TemplatePart::Placeholder {
                                value,
                                owned: false,
                            }
                        }
                    }
                }
            };
            lowered.push(lowered_piece);
        }
        lowered
    }

    /// True when a placeholder's value is copied into the template builder.
    pub(super) fn template_placeholder_is_string_like(ty: &Ty) -> bool {
        ty.is_param()
            || ty.is_unknown()
            || matches!(ty.kind, TyKind::Str | TyKind::StaticStr)
            || matches!(&ty.kind, TyKind::Handle(name) if name == "String")
    }

    /// True when a string-like source must be stored before the copy.
    ///
    /// A direct fresh call is evaluated once. A view over an impure root (a
    /// view projection over a call, a view conditional, a raw dereference of an
    /// impure pointer) is also stored once; a view owns nothing, so its
    /// temporary is a cheap non-owning copy. An owning projection and an owning
    /// conditional were already bound by the ownership walk.
    pub(super) fn template_source_needs_evaluation(value: &Value) -> bool {
        matches!(
            value.kind,
            ValueKind::Call { .. }
        ) || (is_view_like(&value.ty) && !is_pure_value(value))
    }

    /// Stores a value at its source position.
    ///
    /// An eager position emits a statement; a guarded position defers the fill
    /// to the path that evaluates the operand.
    pub(super) fn materialize_at_position(&mut self, value: Value) -> Value {
        if self.defer_move_outs == 0 {
            self.materialize_value(value)
        } else {
            self.materialize_guard_operand(value)
        }
    }

    /// Stores a scalar at its source position.
    ///
    /// A scalar owns nothing, so the deferred carrier registers no release.
    pub(super) fn materialize_scalar_at_position(&mut self, value: Value) -> Value {
        if self.defer_move_outs == 0 {
            self.materialize_value(value)
        } else {
            self.materialize_forced(value, false)
        }
    }

    /// Binds a template copy into an adopted temporary.
    ///
    /// An eager position emits an [`Statement::Adopt`] at the placeholder's
    /// source position: the copy is made before a later sibling's hoisted
    /// mutation, and a loop re-entry does not pre-drop a value the builder
    /// already freed. A guarded position uses the adopting fill.
    pub(super) fn materialize_adopted_copy(&mut self, value: Value) -> Value {
        if self.defer_move_outs > 0 {
            return self.materialize_forced(value, true);
        }
        self.materialize_adopted_operand(value)
    }

    /// Binds a value into a deferred compiler temporary.
    ///
    /// Unlike [`Self::materialize_guard_operand`] this stores even a pure value,
    /// so a pure scalar read before a later effect keeps its source position.
    /// The carrier takes no part in the ownership walk; `adopting` marks a copy
    /// the template part consumes.
    pub(super) fn materialize_forced(&mut self, value: Value, adopting: bool) -> Value {
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        self.defer_temp_fill(ty, temp, value, Vec::new(), Vec::new(), adopting)
    }

    /// Builds the ordinary call value for a lowered template.
    ///
    /// Literal pieces are `str` literal arguments; placeholder values are
    /// wrapped in a same-type cast carrying the planned part owner flag so the
    /// call carries only ordinary IR values. The concrete-instance plan records
    /// each placeholder's text form at its argument site.
    pub(in crate::own) fn template_call_value(&self, parts: Vec<TemplatePart>) -> ValueKind {
        let literal_ty = Ty {
            kind: TyKind::StaticStr,
            nullable: false,
        };
        let args = parts
            .into_iter()
            .filter_map(|part| match part {
                TemplatePart::Literal(text) if text.is_empty() => None,
                TemplatePart::Literal(text) => {
                    Some(Value::new(literal_ty.clone(), ValueKind::Str(text)))
                }
                TemplatePart::Placeholder { value, owned } => {
                    let to = if owned {
                        "__cl_template_owned".to_owned()
                    } else {
                        "__cl_template_copy".to_owned()
                    };
                    Some(Value::new(
                        value.ty.clone(),
                        ValueKind::Cast {
                            to,
                            value: Box::new(value),
                        },
                    ))
                }
            })
            .collect();
        ValueKind::Call {
            callee: "$cl_template__".to_owned(),
            type_args: Vec::new(),
            args,
            receiver: None,
        }
    }

    /// Builds the internal text-conversion call a template copy uses.
    ///
    /// The concrete-instance plan selects the text converter for the site, so
    /// the reserved callee never appears in the emitted C.
    pub(super) fn internal_text_copy(&self, value: Value) -> Value {
        Value::new(
            Ty::handle("String"),
            ValueKind::Call {
                callee: "$cl_text__".to_owned(),
                type_args: Vec::new(),
                args: vec![value],
                receiver: None,
            },
        )
    }

    /// Stores a value in a compiler temporary and returns the temporary value.
    ///
    /// The assignment is emitted into the current block, so the temporary is
    /// computed before the construct that reads it. The temporary is an
    /// unnamed compiler slot, so it takes no part in the ownership walk.
    pub(in crate::own) fn materialize_value(&mut self, value: Value) -> Value {
        let ty = self.materialized_ty(&value);
        let id = self.new_temp(ty.clone());
        let place = Place {
            base: ir::PlaceBase::Temp(id),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit_value_into_target(place, value, false);
        Value::new(ty, ValueKind::Temp(id))
    }
}
