//! Conditional projection distribution, arm settling and location pinning.

use super::*;
use super::stability::{ConditionalProjectionStep, apply_conditional_steps, arm_reads_run_time_index, is_pure_value};

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Binds the ownerless root a fixed-array copy reads.
    ///
    /// A fixed-array copy takes its source's address, and C cannot take the
    /// address of a member of a function call. A projection whose root is a
    /// fresh call, a closure call, or a struct literal binds the root to a
    /// local first, so the copy names an addressable value. A projection whose
    /// root is a conditional has no single lvalue either: it distributes into
    /// the arms, each arm's own root supplies the address, and an ownerless
    /// arm's root binds first so its owned fields release with the statement.
    /// An arm that projects through a nested conditional distributes the same
    /// way, so no chain names a member of a struct conditional's temporary.
    /// A root that owns storage registers its release through the ordinary
    /// argument binding; a root that owns nothing only provides the address.
    /// A chain that roots in existing storage is returned unchanged.
    pub(in crate::own) fn bind_fixed_array_root(&mut self, value: Value) -> Value {
        // A projection chain rooted at a conditional, and a conditional whose
        // arm projects through a nested conditional, have no single C lvalue:
        // the projection distributes into the arms so each names its own
        // field. An ownerless arm's root binds first, so a fresh literal's or
        // call's owned fields release with the statement instead of leaking
        // beside the copy; a place arm keeps its storage.
        if self.roots_in_conditional(&value)
            && (matches!(
                value.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            ) || self.arms_project_through_conditional(&value)
                || self.conditional_has_ownerless_projection_arm(&value))
        {
            if let Some(distributed) = self.distribute_conditional_projection(&value) {
                return self.own_ownerless_conditional_arms(distributed);
            }
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.bind_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.bind_fixed_array_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            ValueKind::Call { .. } | ValueKind::StructLit { .. } => {
                let owning = !self.sema.table.duplicable(&value.ty) || self.maybe_owns(&value.ty);
                if owning && !is_view(&value.ty) && !value.ty.is_unknown() {
                    self.materialize_owned_argument(value, false)
                } else {
                    let ty = value.ty.clone();
                    let temp = self.new_temp(ty.clone());
                    let target = Place {
                        base: ir::PlaceBase::Temp(temp),
                        projections: Vec::new(),
                        ty: ty.clone(),
                    };
                    self.emit_value_into_target(target, value, false);
                    Value::new(ty, ValueKind::Temp(temp))
                }
            }
            _ => value,
        }
    }

    /// Rewrites a fixed-array projection of a conditional into a per-arm form.
    ///
    /// A C conditional has no lvalue, so `&((c ? b1 : b2).xs)` cannot be
    /// emitted. The projection steps between the value and the conditional
    /// root are collected and rebuilt on each arm, so the result selects
    /// between the arms' own projections (`c ? b1.xs : b2.xs`) and the
    /// per-arm fixed-array store copies from the selected arm's root. A nested
    /// conditional arm distributes the same way, so a chain never survives as
    /// a member of a struct rvalue (`c ? (d ? b1 : b2).ys` becomes
    /// `c ? (d ? b1.ys : b2.ys)`). No value copy of the root is made, so a
    /// move-only root stays owned by its binding until its own cleanup.
    /// Returns `None` when the chain does not root at a conditional.
    pub(super) fn distribute_conditional_projection(&self, value: &Value) -> Option<Value> {
        let mut steps: Vec<ConditionalProjectionStep> = Vec::new();
        let mut cursor = value;
        let (condition, then_value, else_value) = loop {
            match &cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(ConditionalProjectionStep::Field {
                        name: name.clone(),
                        ty: cursor.ty.clone(),
                    });
                    cursor = base;
                }
                ValueKind::Index { base, index } => {
                    steps.push(ConditionalProjectionStep::Index {
                        index: (**index).clone(),
                        ty: cursor.ty.clone(),
                    });
                    cursor = base;
                }
                ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => {
                    break (
                        (**condition).clone(),
                        (**then_value).clone(),
                        (**else_value).clone(),
                    )
                }
                _ => return None,
            }
        };
        Some(Value::new(
            value.ty.clone(),
            ValueKind::Conditional {
                condition: Box::new(condition),
                then_value: Box::new(self.distribute_conditional_arm(then_value, &steps)),
                else_value: Box::new(self.distribute_conditional_arm(else_value, &steps)),
            },
        ))
    }

    /// Applies a distributed projection's steps to one arm.
    ///
    /// A conditional arm takes the steps at every leaf, so an arm that selects
    /// between two roots projects each of them (`c ? (d ? b1 : b2).ys` becomes
    /// `c ? (d ? b1.ys : b2.ys)`). An arm that itself projects through a
    /// conditional distributes its own chain the same way, so no nested
    /// conditional root survives under a member or element projection. Every
    /// other arm is rebuilt by applying the steps to it.
    pub(super) fn distribute_conditional_arm(
        &self,
        arm: Value,
        steps: &[ConditionalProjectionStep],
    ) -> Value {
        let ty = arm.ty.clone();
        match arm.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => Value::new(
                ty,
                ValueKind::Conditional {
                    condition,
                    then_value: Box::new(self.distribute_conditional_arm(*then_value, steps)),
                    else_value: Box::new(self.distribute_conditional_arm(*else_value, steps)),
                },
            ),
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                let projected = apply_conditional_steps(Value::new(ty, arm.kind), steps);
                self.distribute_conditional_projection(&projected)
                    .unwrap_or(projected)
            }
            other => apply_conditional_steps(Value::new(ty, other), steps),
        }
    }

    /// True when a projection chain roots at a conditional.
    ///
    /// A chain through a conditional has no single C lvalue even when both
    /// arms name existing storage, so the fixed-array store and return paths
    /// distribute it into the arms rather than take an address of the whole
    /// chain.
    pub(in crate::own) fn roots_in_conditional(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.roots_in_conditional(base)
            }
            ValueKind::Conditional { .. } => true,
            _ => false,
        }
    }

    /// True when a conditional's arm projects through a nested conditional.
    ///
    /// Such an arm renders as a member of a struct conditional's C temporary,
    /// which cannot be addressed and does not outlive the expression, so the
    /// value must distribute before it is stored or returned. A plain
    /// conditional — every arm a place, a projection of a place, or an
    /// ownerless root — stores directly. A nested conditional recurses, so the
    /// predicate holds at any depth.
    pub(in crate::own) fn arms_project_through_conditional(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => [then_value, else_value].iter().any(|arm| {
                (matches!(
                    arm.kind,
                    ValueKind::Member { .. } | ValueKind::Index { .. }
                ) && self.roots_in_conditional(arm))
                    || self.arms_project_through_conditional(arm)
            }),
            _ => false,
        }
    }

    /// Prepares a fixed-array projection of a conditional for in-place reads.
    ///
    /// A loop iterates the selected arm's storage directly, so the projection
    /// distributes into the arms: a place arm keeps its storage untouched and
    /// an ownerless arm's root binds at its own path through the eager arm
    /// binding, so its owned fields release with the enclosing statement. The
    /// result — a conditional of the arms' own fields — decays to the element
    /// pointer in C, so the element reads name the selected storage and never
    /// copy or move the iterable. The condition is stored once, because the
    /// element reads re-render the selection.
    pub(in crate::own) fn hoist_fixed_array_conditional_root(&mut self, value: Value) -> Value {
        let distributed = self
            .distribute_conditional_projection(&value)
            .unwrap_or(value);
        // An arm that is still to be made is no storage yet: read from here,
        // every element would make it again.
        if self.projects_from_place(&distributed) && !Self::value_contains_materialize(&distributed) {
            return self.pin_conditional_condition(distributed, None);
        }
        self.hoist_ownerless_conditional_arms(distributed)
    }

    /// Stores a conditional's conditions once for reads that re-render them.
    ///
    /// A loop's element reads render the iterable expression once per element,
    /// so every condition must be evaluated once, before the loop, and every
    /// read must see that value. A nested conditional's condition is stored
    /// under its ancestors' guard, so it is evaluated only on the path that
    /// reaches it, exactly as the source evaluates it; the outermost condition
    /// has no guard and is stored directly. `guard` names the conjunction of
    /// the ancestor conditions (or their negation) that must hold for this
    /// condition to be evaluated.
    pub(super) fn pin_conditional_condition(&mut self, value: Value, guard: Option<Value>) -> Value {
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let cond_ty = condition.ty.clone();
                let id = self.new_temp(cond_ty.clone());
                let place = Place {
                    base: ir::PlaceBase::Temp(id),
                    projections: Vec::new(),
                    ty: cond_ty.clone(),
                };
                let assign = match &guard {
                    Some(guard) => Value::new(
                        cond_ty.clone(),
                        ValueKind::Conditional {
                            condition: Box::new(guard.clone()),
                            then_value: condition,
                            else_value: Box::new(Value::new(
                                cond_ty.clone(),
                                ValueKind::Bool(false),
                            )),
                        },
                    ),
                    None => *condition,
                };
                self.emit_value_into_target(place.clone(), assign, false);
                let read = Value::new(cond_ty.clone(), ValueKind::Place(place));
                let then_guard = self.and_guard(guard.as_ref(), &read);
                let negated = Value::new(
                    cond_ty.clone(),
                    ValueKind::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(read.clone()),
                    },
                );
                let else_guard = self.and_guard(guard.as_ref(), &negated);
                Value::new(
                    value.ty,
                    ValueKind::Conditional {
                        condition: Box::new(read),
                        then_value: Box::new(
                            self.pin_conditional_condition(*then_value, then_guard),
                        ),
                        else_value: Box::new(
                            self.pin_conditional_condition(*else_value, else_guard),
                        ),
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Conjoins an ancestor guard with the branch's own condition.
    ///
    /// A nested condition is evaluated only when its ancestors' conditions
    /// select its path, so the stored value is guarded by their conjunction;
    /// with no ancestor guard the branch condition is the guard itself. The
    /// conjunction reads only stored conditions, so it has no side effect.
    pub(super) fn and_guard(&self, guard: Option<&Value>, branch: &Value) -> Option<Value> {
        match guard {
            None => Some(branch.clone()),
            Some(guard) => Some(Value::new(
                Ty::boolean(),
                ValueKind::Binary {
                    op: BinaryOp::LogicalAnd,
                    left: Box::new(guard.clone()),
                    right: Box::new(branch.clone()),
                },
            )),
        }
    }

    /// Fills an eager materialized projection base before an index is pinned.
    ///
    /// A projection base expression runs before its index (`m()[i]` evaluates
    /// `m()` first), and the base may change the index. A base that is already
    /// materialized defers its fill to the statement that renders the value, so
    /// when a separate index statement must follow the base, the fill is emitted
    /// here first. A guarded operand keeps its deferred form — its fill and its
    /// index already share one comma expression inside the guard, in the right
    /// order. A loop condition without loop-head statements keeps it too: its
    /// fills all run together, in tree order, before every test, so a
    /// statement settled into the loop head would run ahead of an earlier
    /// operand's fill. A loop condition that needs loop-head statements anyway
    /// lowers its pins as head statements and settles here as an eager
    /// context does.
    pub(in crate::own) fn settle_projection_base(&mut self, value: Value) -> Value {
        if let Some(is_temp) = self
            .pending_fill_at(&value)
            .map(|fill| matches!(fill.target, PendingTarget::Temp(_)))
        {
            if is_temp
                && self.defer_move_outs == 0
                && !(self.in_loop_condition && !self.loop_condition_statements)
            {
                return self.settle_deferred_value(value);
            }
            return value;
        }
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.settle_projection_base(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.settle_projection_base(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            other => Value::new(value.ty, other),
        }
    }

    /// Pins the element locations of a value at the position where it stands.
    ///
    /// Evaluation is strictly left-to-right, and C leaves the parts of one
    /// expression unordered: an element index that a later operand updates must
    /// be read first, and an index that arrives as a deferred materialization
    /// would otherwise run with the consumer's guards — after a later operand's
    /// pin. Each element selection therefore settles its deferred fill and
    /// binds a pure index to a temporary here, where the value stands. Only the
    /// element selections change: a member chain recurses, and the base — a
    /// place or a value — keeps its spelling, because copying a base would
    /// point a store or a move-out at the copy.
    pub(in crate::own) fn pin_operand_location(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Index { base, index } => {
                let base = self.pin_operand_location(*base);
                let index = self.settle_projection_base(*index);
                let index = self.pin_update_value(index);
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                let base = self.pin_operand_location(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            // The chosen arm of a conditional reads its element indices
            // when the arm is evaluated, inside the expression, so an index
            // a later operand could change is read on the arm's own path:
            // the condition is stored first, then, under it, the arm's
            // projection base is filled and its index stored, before any
            // later operand runs. A guarded operand, and a loop condition
            // that carries no head statements, keep the arm inline, where it
            // is evaluated after the condition. A choice between new values is
            // stored whole, so its condition is read only once.
            ValueKind::Conditional { .. }
                if self.defer_move_outs == 0
                    && (!self.in_loop_condition || self.loop_condition_statements)
                    && (arm_reads_run_time_index(&value)
                        || (value.ty.is_fixed_array() || self.may_own(&value.ty)) && Self::chooses_storage(&value)) =>
            {
                self.pin_conditional_arm_locations(value)
            }
            other => {
                // A deferred base fill settles here too: the base runs before
                // its index and before any later operand.
                self.settle_projection_base(Value::new(ty, other))
            }
        }
    }

    /// Stores a conditional's condition, then, under it, settles each arm
    /// that reads an element at a plain scalar index: its projection base is
    /// filled and its index stored on the arm's path, so the condition runs
    /// first and the arm's base before its index, as the source evaluates
    /// them (see [`Self::settle_arm_chain`]). An arm that reads no such index
    /// keeps its form.
    pub(super) fn pin_conditional_arm_locations(&mut self, value: Value) -> Value {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = value.kind
        else {
            return value;
        };
        let cond_value = self.stored_condition(*condition);
        if !arm_reads_run_time_index(&then_value) && !arm_reads_run_time_index(&else_value) {
            return Value::new(value.ty, ValueKind::Conditional { condition: Box::new(cond_value), then_value, else_value });
        }
        let then_block = self.new_block();
        let else_block = self.new_block();
        let join = self.new_block();
        self.terminate(Terminator::Branch {
            condition: cond_value.clone(),
            on_true: then_block,
            on_false: else_block,
            shape: BranchShape::If { join },
        });
        self.switch_to(then_block);
        let then_value = self.settle_arm_location(*then_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(else_block);
        let else_value = self.settle_arm_location(*else_value);
        self.terminate(Terminator::Goto(join));
        self.switch_to(join);
        Value::new(
            value.ty,
            ValueKind::Conditional {
                condition: Box::new(cond_value),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
        )
    }

    /// Settles one arm at its branch position: an arm that reads an element
    /// at a plain scalar index fills its projection base and stores the
    /// index once the base has nothing left to evaluate; a nested
    /// conditional stores its own condition under this one; every other arm
    /// keeps its form.
    pub(super) fn settle_arm_location(&mut self, value: Value) -> Value {
        if !arm_reads_run_time_index(&value) {
            return value;
        }
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.pin_conditional_arm_locations(value);
        }
        self.settle_arm_chain(value)
    }

    /// Settles the field and element chain of an arm at its branch
    /// position: the chain's root is filled or bound, then each plain scalar
    /// index is stored, but only once everything its base evaluates has run.
    /// An index read after a call or an update its base still makes in the
    /// expression stays inline, where that base runs first.
    pub(super) fn settle_arm_chain(&mut self, value: Value) -> Value {
        let ty = value.ty.clone();
        if let Some(fill) = self.pending_fill_at(&value) {
            if fill.settled {
                if let Some(result) = self.pending_result_value(&value) {
                    return result;
                }
            }
            let direct = !fill.adopting
                && matches!(fill.target, PendingTarget::Temp(_))
                && (!fill.move_outs.is_empty() || !fill.value_move_outs.is_empty());
            if direct {
                let fill = self.take_pending_fill(&value).expect("a pending fill");
                let temp = match fill.target {
                    PendingTarget::Temp(temp) => temp,
                    PendingTarget::Place(_) => unreachable!("the guard matched a temporary"),
                };
                let place = Place {
                    base: ir::PlaceBase::Temp(temp),
                    projections: Vec::new(),
                    ty: fill.value.ty.clone(),
                };
                self.emit_value_into_target(place, fill.value, false);
                for place in fill.move_outs {
                    self.emit(Statement::MoveOut { place });
                }
                for value in fill.value_move_outs {
                    let value = self.settle_deferred_value(value);
                    self.emit(Statement::MoveOutValue { value });
                }
                return Value::new(ty, ValueKind::Temp(temp));
            }
            return self.settle_projection_base(value);
        }
        match value.kind {
            ValueKind::Index { base, index } => {
                let base = self.settle_arm_chain(*base);
                // The index is evaluated here, at its source position on the
                // arm's path, so one that traps (a remainder, an element
                // read) traps exactly where the source evaluates it.
                let index = if is_pure_value(&base) && !matches!(index.kind, ValueKind::Int(_)) {
                    let index = self.settle_projection_base(*index);
                    self.pin_update_value(index)
                } else {
                    *index
                };
                Value::new(
                    ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                let base = self.settle_arm_chain(*base);
                Value::new(
                    ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            // The chain's root runs first on the arm's path: a deferred fill
            // is filled, and a call binds a temporary the statement
            // releases, so nothing of the base is left for the expression.
            // A deferred call that consumes `take` arguments fills its
            // temporary and empties what it consumed right after, as the
            // same call evaluated eagerly does.
            ValueKind::Call { .. } => self.hoist_ownerless_arm(Value::new(ty, value.kind)),
            other => Value::new(ty, other),
        }
    }
}
