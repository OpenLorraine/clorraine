//! Discarded expression lowering and its statement-owned results.

use super::*;
use super::stability::is_pure_value;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Lowers a discarded expression statement, keeping any side effect it has.
    ///
    /// An expression statement is normally written for its side effect (Ch 05
    /// §4), so a call or update embedded in a wider expression must still run
    /// even though the result is dropped (`f() + 1;` calls `f`). The whole value
    /// is lowered and emitted as a discard, which preserves the short-circuit
    /// behavior of `&&`, `||`, and `?:` instead of running an embedded effect
    /// ahead of its guard. A value with no side effect lowers to nothing.
    ///
    /// A conditional lowers with discard-aware arms: either arm's fresh owning
    /// result materializes into a statement temporary the guard fills on that
    /// arm's path, so the statement's release frees exactly the arm that ran.
    pub(in crate::own) fn lower_discarded(&mut self, expr: &'a Expr) {
        // A discarded pure expression statement still carries its runtime
        // checks (an out-of-range index must fault before later output).
        self.lower_discarded_with(expr, true);
    }

    /// Lowers a discarded expression, keeping a pure value's runtime checks
    /// when `keep_checks` is set.
    ///
    /// An `assert` message is evaluated on every path, so an index or a
    /// division in a message that has no other effect still traps there.
    pub(in crate::own) fn lower_discarded_with(&mut self, expr: &'a Expr, keep_checks: bool) {
        let conditional = matches!(&expr.kind, ExprKind::Conditional { .. });
        if conditional {
            self.discard_conditional_depth += 1;
        }
        let value = self.lower_value(expr);
        if conditional {
            self.discard_conditional_depth -= 1;
        }
        // A pure aggregate can still hold a settled owning temporary whose
        // release was not registered at the store the literal never performs;
        // evaluating its leaves here registers each owner even when the
        // value itself has no effect to emit.
        let value = self.materialize_discarded_literal(value);
        // A projection of a fresh call or literal root has no storage that
        // outlives the statement: bind its root first, even when the
        // projection itself is a pure read, so its fields release at the
        // statement's end.
        let value = if matches!(&value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
            self.bind_ownerless_projection_root(value)
        } else {
            value
        };
        if is_pure_value(&value) {
            if keep_checks && crate::ir::value_needs_guards(&value) {
                self.emit(Statement::Discard { value });
            }
            return;
        }
        // A discarded conditional evaluates only its chosen arm. Lower the
        // selected arm on its own branch, keeping a place-derived field a
        // read while each fresh leaf materializes and releases once.
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            self.emit_discarded_value(value);
            return;
        }
        // A bare call or template result has no literal field to materialize,
        // so bind an owning result to a statement temporary the pending
        // release frees. The expression-statement route handles its own calls;
        // this covers a call reached through a discard-only position such as a
        // structural `len` operand, and a discarded template result.
        if matches!(
            &value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } | ValueKind::TemplateBuild(_)
        ) && self.discard_binds_owner(&value.ty)
        {
            self.bind_discarded_owner(value);
            return;
        }
        // The discarded value is a whole statement right-hand side, so any
        // effect nested inside its operands is settled into a statement
        // temporary at its source position first.
        let value = self.settle_branch_expression(value, true, true);
        self.emit(Statement::Discard { value });
    }

    /// Evaluates the side effects of a fixed-array `len` operand.
    ///
    /// The extent is structural, so the operand's value is not needed. This
    /// evaluates only what the language would run: a call's side effects, an
    /// index's bounds guard and index expression, and a conditional's
    /// condition. A conditional with a caller-backed arm never discards the
    /// whole value; that would move the place arm and free the caller's
    /// storage. A conditional whose arms are all fresh discards the selected
    /// arm path-aware.
    pub(in crate::own) fn evaluate_len_operand_effects(&mut self, expr: &'a Expr) {
        if super::super::is_pure_place(expr) {
            return;
        }
        match &expr.kind {
            ExprKind::Call { .. } => self.lower_discarded(expr),
            // A discarded conditional evaluates the selected arm. The discard
            // emitter keeps a place-rooted arm a read and releases only a fresh
            // arm, so a mixed conditional runs the fresh path without moving
            // the caller's storage.
            ExprKind::Conditional { .. } => self.lower_discarded(expr),
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.evaluate_len_operand_effects(element);
                }
                if let Some(fill) = fill {
                    self.evaluate_len_operand_effects(fill);
                }
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.evaluate_len_operand_effects(&field.value);
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let crate::ast::TemplatePiece::Placeholder(inner) = piece {
                        self.evaluate_len_operand_effects(inner);
                    }
                }
            }
            ExprKind::Index { .. } => {
                // The read evaluates the base and index and runs the bounds
                // guard; it moves no storage.
                self.lower_discarded(expr);
            }
            ExprKind::Member { base, .. } => self.evaluate_len_operand_effects(base),
            ExprKind::Cast { .. } | ExprKind::RawCast { .. } => self.lower_discarded(expr),
            ExprKind::Unsafe(inner) => self.evaluate_len_operand_effects(inner),
            ExprKind::IntrinsicCall { .. } => self.lower_discarded(expr),
            // Literals and lambda values have no run-time effect; a pure
            // name/member was handled by the first check.
            _ => {}
        }
    }

    /// True when a value carries a deferred discard effect.
    ///
    /// A loop test re-evaluates its condition every iteration, so a deferred
    /// `len` effect must fill a per-test temporary. The walk follows the same
    /// shapes the effect lowering produces.
    pub(in crate::own) fn contains_discard_then(value: &Value) -> bool {
        match &value.kind {
            ValueKind::DiscardThen { .. } => true,
            ValueKind::Binary { left, right, .. } => {
                Self::contains_discard_then(left) || Self::contains_discard_then(right)
            }
            ValueKind::Unary { operand, .. } => Self::contains_discard_then(operand),
            ValueKind::Cast { value: inner, .. } => Self::contains_discard_then(inner),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                Self::contains_discard_then(condition)
                    || Self::contains_discard_then(then_value)
                    || Self::contains_discard_then(else_value)
            }
            ValueKind::Member { base, .. } => Self::contains_discard_then(base),
            ValueKind::Index { base, index } => {
                Self::contains_discard_then(base) || Self::contains_discard_then(index)
            }
            ValueKind::Call { args, receiver, .. } => {
                receiver
                    .as_deref()
                    .is_some_and(Self::contains_discard_then)
                    || args.iter().any(Self::contains_discard_then)
            }
            ValueKind::Text { value: inner, .. } => Self::contains_discard_then(inner),
            ValueKind::IsNaN(inner) => Self::contains_discard_then(inner),
            ValueKind::Intrinsic { args, .. } => {
                args.iter().any(Self::contains_discard_then)
            }
            ValueKind::Len { value: inner, .. } => Self::contains_discard_then(inner),
            ValueKind::RawView { pointer, length, .. } => {
                Self::contains_discard_then(pointer) || Self::contains_discard_then(length)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                Self::contains_discard_then(source)
                    || Self::contains_discard_then(lo)
                    || Self::contains_discard_then(hi)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| Self::contains_discard_then(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(Self::contains_discard_then)
                    || fill
                        .as_deref()
                        .is_some_and(Self::contains_discard_then)
            }
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePart::Literal(_) => false,
                TemplatePart::Placeholder { value: inner, .. } => Self::contains_discard_then(inner),
            }),
            ValueKind::Materialize { value: inner, .. } => {
                Self::contains_discard_then(inner)
            }
            _ => false,
        }
    }

    /// Binds a fresh projection root to a statement temporary.
    ///
    /// A `len` operand such as `(S { keep: grow(), arr: [1, 2] }).arr` reads
    /// the member but must release the literal's other fields. Binding the
    /// root to a temporary makes the ordinary guarded fill release the
    /// previous value on every evaluation, including a growable field whose
    /// drop has no C expression form. A place root stays a read.
    pub(super) fn materialize_discard_projection_root(&mut self, value: Value) -> Value {
        match value.kind {
            ValueKind::Member { base, name } => {
                let base = self.materialize_discard_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.materialize_discard_root(*base);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            _ => value,
        }
    }

    /// Materializes one fresh root, leaving a place or temporary alone.
    pub(super) fn materialize_discard_root(&mut self, value: Value) -> Value {
        match &value.kind {
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                self.materialize_discard_projection_root(value)
            }
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
            | ValueKind::StructLit { .. }
            | ValueKind::ArrayLit { .. }
            | ValueKind::Conditional { .. } => self.materialize_guard_operand(value),
            _ => value,
        }
    }

    /// Lowers a fixed-array `len` operand's effects to a value.
    ///
    /// The structural extent needs no storage, but the operand's own effects
    /// still run on the path that evaluates it. A conditional becomes a
    /// conditional of effect values, a literal or template recurses into its
    /// elements or fields, and a call or other fresh value binds through the
    /// ordinary guarded materialization so its result is released. A place
    /// projection stays a read; only its index and bounds checks run.
    pub(in crate::own) fn lower_len_operand_effects_value(&mut self, expr: &'a Expr) -> Value {
        if super::super::is_pure_place(expr) {
            return Value {
                ty: self.ty(expr),
                occurrence: None,
                kind: ValueKind::Aggregate,
            };
        }
        match &expr.kind {
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition = self.lower_value(condition);
                let then_value = self.lower_len_operand_effects_value(then_value);
                let else_value = self.lower_len_operand_effects_value(else_value);
                Value {
                    ty: Ty::usize_ty(),
                    occurrence: None,
                    kind: ValueKind::Conditional {
                        condition: Box::new(condition),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                let elements = elements
                    .iter()
                    .map(|element| self.lower_len_operand_effects_value(element))
                    .collect();
                let fill = fill
                    .as_ref()
                    .map(|fill| Box::new(self.lower_len_operand_effects_value(fill)));
                Value {
                    ty: self.ty(expr),
                    occurrence: None,
                    kind: ValueKind::ArrayLit { elements, fill },
                }
            }
            ExprKind::StructLiteral { name, fields, .. } => {
                let fields = fields
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            self.lower_len_operand_effects_value(&field.value),
                        )
                    })
                    .collect();
                Value {
                    ty: self.ty(expr),
                    occurrence: None,
                    kind: ValueKind::StructLit {
                        name: name.segments.last().cloned().unwrap_or_default(),
                        fields,
                    },
                }
            }
            ExprKind::Template(pieces) => {
                let pieces = pieces
                    .iter()
                    .map(|piece| match piece {
                        crate::ast::TemplatePiece::Literal(bytes) => {
                            TemplatePart::Literal(String::from_utf8_lossy(bytes).into_owned())
                        }
                        crate::ast::TemplatePiece::Placeholder(inner) => {
                            TemplatePart::Placeholder {
                                value: self.lower_len_operand_effects_value(inner),
                                owned: false,
                                form: crate::ir::TextForm::for_type(&self.ty(inner)),
                            }
                        }
                    })
                    .collect();
                Value {
                    ty: self.ty(expr),
                    occurrence: None,
                    kind: ValueKind::TemplateBuild(pieces),
                }
            }
            ExprKind::Member { .. } | ExprKind::Index { .. } => {
                let value = self.lower_value(expr);
                if matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
                    self.materialize_discard_projection_root(value)
                } else {
                    value
                }
            }
            ExprKind::Unsafe(inner) => self.lower_len_operand_effects_value(inner),
            _ => {
                let value = self.lower_value(expr);
                self.materialize_guard_operand(value)
            }
        }
    }

    /// Gives a discarded literal's fresh leaves their own released temporaries.
    ///
    /// The bare statement spelling has no conditional arm to defer through, so
    /// each leaf of a literal binds through the same recursion the conditional
    /// discard uses: a leaf that already travels through a temporary registers
    /// its release, a leaf with an effect (a call, a closure call, or an
    /// update, whether or not it owns storage) materializes into its own
    /// statement temporary the statement's release frees, a leaf that projects
    /// fresh storage binds that root first, and a place leaf stays a read.
    pub(super) fn materialize_discarded_literal(&mut self, value: Value) -> Value {
        let Value { ty, kind, .. } = value;
        match kind {
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, field_ty)| field_ty.clone())
                            .unwrap_or_else(|| field.ty.clone());
                        (field_name, self.materialize_discarded_field(field, &position))
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element = ty.iterated_element();
                let elements = elements
                    .into_iter()
                    .map(|element_value| {
                        self.materialize_discarded_field(element_value, &element)
                    })
                    .collect();
                let fill =
                    fill.map(|fill| Box::new(self.materialize_discarded_field(*fill, &element)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => Value::new(ty, other),
        }
    }

    /// Defers a discarded conditional arm's fresh owning result.
    ///
    /// A conditional statement discards whichever arm it selects, so a fresh
    /// result the arm allocated must bind to a statement temporary the guard
    /// fills on that arm's path; the temporary joins the statement's release
    /// set and is freed exactly once. A place-derived or already bound arm
    /// keeps reading its storage instead of moving it, because the discard
    /// never takes ownership of the arm's value.
    ///
    /// A fixed-array projection arm (a field or element of a fresh call result)
    /// binds its root even when the array itself owns nothing: the per-arm
    /// store copies from the arm, and C has no lvalue for a member of an
    /// rvalue.
    pub(super) fn defer_discarded_arm(&mut self, value: Value) -> Value {
        if self.discard_conditional_depth == 0 {
            return value;
        }
        if value.ty.is_fixed_array()
            && matches!(
                &value.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            )
        {
            return self.bind_guarded_fixed_array_root(value);
        }
        if !self.discard_binds_owner(&value.ty)
            || !matches!(
                &value.kind,
                ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
                    | ValueKind::StructLit { .. }
                    | ValueKind::Member { .. }
                    | ValueKind::Index { .. }
            )
        {
            return value;
        }
        // A projection arm binds its ownerless root through the deferred fill:
        // the root's storage materializes on the arm's own path and releases
        // when the statement ends, while the projected member stays a read. A
        // chain that already roots in storage keeps its spelling.
        if matches!(&value.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
            return self.bind_guarded_projection_root(value);
        }
        // A struct literal whose fields all name fresh results materializes as
        // one value. A field that reads a place, an already bound temporary,
        // or an aggregate built from either is a read the discard never
        // stores: that field stays inline, and only the fresh owning fields
        // materialize, each into its own statement temporary. The literal
        // itself stays inline too, because nothing consumes it and a release
        // of it would free storage the place fields still own.
        let value = match value.kind {
            ValueKind::StructLit { name, fields } => {
                let aliases = fields
                    .iter()
                    .any(|(_, field)| self.field_aliases_owned_storage(field));
                if aliases {
                    let declared = self.instance_fields(&value.ty, &name);
                    let fields = fields
                        .into_iter()
                        .map(|(field_name, field)| {
                            let position = declared
                                .iter()
                                .find(|(declared, _)| declared == &field_name)
                                .map(|(_, field_ty)| field_ty.clone())
                                .unwrap_or_else(|| field.ty.clone());
                            (field_name, self.materialize_discarded_field(field, &position))
                        })
                        .collect();
                    return Value::new(value.ty, ValueKind::StructLit { name, fields });
                }
                Value::new(value.ty, ValueKind::StructLit { name, fields })
            }
            other => Value::new(value.ty, other),
        };
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        self.register_pending_release(temp, &ty);
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: false,
            },
        )
    }

    /// Gives one discarded literal field the owner its value needs.
    ///
    /// A field that already names an owner — a place read or a bound
    /// temporary — stays inline, because the discard reads it while that
    /// owner's own cleanup frees it. A field with an effect materializes into
    /// its own statement temporary, whether or not it owns storage, so the
    /// effect runs and the statement's release frees exactly what the field
    /// allocated. A view position that projects fresh storage binds its root
    /// first, so the root's remaining fields release with the statement while
    /// an owning position keeps its consuming path.
    pub(super) fn materialize_discarded_field(&mut self, field: Value, position: &Ty) -> Value {
        let eager = self.defer_move_outs == 0
            && !self.in_loop_condition
            && !self.speculative_lowering;
        // A field that already travels through a materialized temporary keeps
        // that single owner. The temporary may have been prepared for the
        // literal store the discard never performs, so a missing release is
        // registered here: the statement then frees the storage exactly once.
        match &field.kind {
            ValueKind::Materialize {
                destination: Some(_), ..
            } => return field,
            ValueKind::Materialize { .. } | ValueKind::DiscardThen { .. } if eager => {
                let settled = self.settle_deferred_value(field);
                return self.materialize_discarded_field(settled, position);
            }
            ValueKind::Materialize {
                temp: Some(temp),
                ..
            }
            | ValueKind::Temp(temp) => {
                if !self.has_pending_release(*temp, &field.ty) {
                    self.register_pending_release(*temp, &field.ty);
                }
                return field;
            }
            _ => {}
        }
        // A view position that projects fresh storage binds its root through
        // the statement's deferred fill, so the root's remaining fields release
        // when the statement ends even though the projected value is dropped.
        // A chain that already roots in storage keeps its spelling.
        if (is_view_like(position) || is_view(&field.ty))
            && !self.projects_from_place(&field)
            && matches!(field.kind, ValueKind::Member { .. } | ValueKind::Index { .. })
        {
            let field = self.bind_guarded_projection_root(field);
            if !eager {
                return field;
            }
            let field = self.settle_deferred_value(field);
            if Self::value_has_effect_form(&field) {
                return self.materialize_check_result(field);
            }
            return field;
        }
        // An aggregate recurses: a nested literal's or an array literal's
        // fresh leaves each bind through this rule, so every one of them gets
        // its own released temporary while the place leaves stay reads. The
        // aggregate itself stays inline, because nothing consumes it and its
        // place leaves still own their storage.
        let ty = field.ty.clone();
        match field.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let field = Value::new(
                    ty,
                    ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    },
                );
                if Self::value_has_effect_form(&field) {
                    let settled = self.settle_deferred_value(field);
                    if Self::value_has_effect_form(&settled) {
                        return self.materialize_check_result(settled);
                    }
                    return self.materialize_discarded_field(settled, position);
                }
                // A settled conditional keeps its branch-local temporaries.
                // Recurse into the arms only to register each owning temp's
                // statement release; no path runs eagerly here.
                let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = field.kind
                else {
                    unreachable!("the guard matched a conditional");
                };
                let then_value =
                    Box::new(self.materialize_discarded_field(*then_value, position));
                let else_value =
                    Box::new(self.materialize_discarded_field(*else_value, position));
                Value::new(
                    field.ty,
                    ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    },
                )
            }
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&ty, &name);
                let fields = fields
                    .into_iter()
                    .map(|(field_name, field)| {
                        let position = declared
                            .iter()
                            .find(|(declared, _)| declared == &field_name)
                            .map(|(_, field_ty)| field_ty.clone())
                            .unwrap_or_else(|| field.ty.clone());
                        (field_name, self.materialize_discarded_field(field, &position))
                    })
                    .collect();
                Value::new(ty, ValueKind::StructLit { name, fields })
            }
            ValueKind::ArrayLit { elements, fill } => {
                let element = ty.iterated_element();
                let elements = elements
                    .into_iter()
                    .map(|element_value| {
                        self.materialize_discarded_field(element_value, &element)
                    })
                    .collect();
                let fill =
                    fill.map(|fill| Box::new(self.materialize_discarded_field(*fill, &element)));
                Value::new(ty, ValueKind::ArrayLit { elements, fill })
            }
            other => {
                let field = Value::new(ty, other);
                // A field whose chain reads storage another owner holds stays
                // a read: materializing it would give a second owner the same
                // storage, and the owner's cleanup frees it once.
                if self.field_aliases_owned_storage(&field) {
                    return field;
                }
                if !eager {
                    if !is_pure_value(&field) {
                        return self.materialize_guard_operand(field);
                    }
                    if !(self.owns_drop(&field.ty) || self.maybe_owns(&field.ty)) {
                        return field;
                    }
                    return self.materialize_guard_operand(field);
                }
                if Self::value_has_effect_form(&field)
                    || matches!(&field.kind, ValueKind::Unary { op, .. } if op.is_update())
                {
                    let settled = self.settle_deferred_value(field);
                    if Self::value_has_effect_form(&settled)
                        || matches!(&settled.kind, ValueKind::Unary { op, .. } if op.is_update())
                    {
                        return self.materialize_check_result(settled);
                    }
                    return self.materialize_discarded_field(settled, position);
                }
                field
            }
        }
    }

    /// True when a guard-materialized field reads storage another owner holds.
    ///
    /// A field that reads a place, an already bound temporary, or a projection
    /// of either is copied by the aggregate store, so releasing the
    /// materialized aggregate would free storage the source still owns. An
    /// aggregate built from such fields is covered too, because the same copy
    /// reaches them through the field's own store; a conditional field counts
    /// when either arm does, because the chosen arm supplies its value; a
    /// fresh call or a literal of fresh results aliases nothing. A duplicable
    /// field carries no storage, so it never counts.
    pub(super) fn field_aliases_owned_storage(&self, value: &Value) -> bool {
        if !(self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            return false;
        }
        if self.projects_from_place(value) {
            return true;
        }
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.field_aliases_owned_storage(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.field_aliases_owned_storage(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.field_aliases_owned_storage(fill))
            }
            // Whichever arm the condition selects supplies the field's value,
            // so an aliasing arm aliases it on that path; the aggregate stays
            // inline when either arm reads owned storage.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.field_aliases_owned_storage(then_value)
                    || self.field_aliases_owned_storage(else_value)
            }
            _ => false,
        }
    }

    /// True when a discarded conditional is a plain pair of unguarded calls.
    ///
    /// Both arms materialize fresh unguarded call results and the condition
    /// carries no check or effect, so the guarded fill can stay the statement
    /// discard value the concrete planner already plans per arm.
    fn discard_conditional_is_plain_calls(value: &Value) -> bool {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        else {
            return false;
        };
        if crate::ir::value_needs_guards(condition) || Self::value_has_effect_form(condition) {
            return false;
        }
        Self::materialize_arm_is_plain_call(then_value)
            && Self::materialize_arm_is_plain_call(else_value)
    }

    /// True when a materialized arm wraps a fresh call whose operands carry no
    /// runtime guard, effect form or update.
    fn materialize_arm_is_plain_call(value: &Value) -> bool {
        let ValueKind::Materialize {
            temp: Some(_),
            destination: None,
            value: inner,
            move_outs,
            value_move_outs,
            adopting: false,
        } = &value.kind
        else {
            return false;
        };
        if !move_outs.is_empty() || !value_move_outs.is_empty() {
            return false;
        }
        if !matches!(
            inner.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        ) {
            return false;
        }
        if crate::ir::value_needs_guards(inner) {
            return false;
        }
        !crate::ir::concrete::value_children(inner).into_iter().any(|child| {
            Self::value_has_effect_form(child)
                || crate::ir::value_needs_guards(child)
                || matches!(&child.kind, ValueKind::Unary { op, .. } if op.is_update())
        })
    }

    /// True when a discarded result needs a statement temporary to release.
    ///
    /// An owned or maybe-owning result keeps storage alive past its
    /// expression, so the statement needs a destination the pending release
    /// can free; a duplicable result owns nothing, and a fixed-array result
    /// already releases through the discard path's own destination.
    pub(in crate::own) fn discard_binds_owner(&self, ty: &Ty) -> bool {
        !ty.is_unknown()
            && !ty.is_fixed_array()
            && (self.owns_drop(ty) || self.maybe_owns(ty))
    }

    /// Evaluates a discarded value for its effects without consuming places.
    ///
    /// A conditional runs its condition once and evaluates only the chosen
    /// arm; a literal evaluates its fields or elements in source order; a
    /// fresh owning call binds a statement temporary the pending release frees;
    /// a place read stays a read. Trapping pure operations that need guards
    /// remain a discarded value so the planned checks run.
    pub(in crate::own) fn emit_discarded_value(&mut self, value: Value) {
        self.emit_discarded_value_with(value, false);
    }

    /// Evaluates a discarded value; a plain conditional's unguarded call arms
    /// keep their per-arm guarded fill when `keep_plain_materialize` is set.
    fn emit_discarded_value_with(&mut self, value: Value, keep_plain_materialize: bool) {
        let plain_fill = keep_plain_materialize && Self::materialize_arm_is_plain_call(&value);
        let ty = value.ty.clone();
        match value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let conditional = Value::new(
                    ty.clone(),
                    ValueKind::Conditional {
                        condition: Box::new(*condition),
                        then_value: Box::new(*then_value),
                        else_value: Box::new(*else_value),
                    },
                );
                // Fixed-array conditionals keep the planner's per-arm
                // destination copy, and a struct conditional with a place arm
                // stays a read statement. Other conditionals branch so each
                // chosen arm evaluates and releases on its own path; a plain
                // pair of unguarded fresh calls keeps its per-arm guarded
                // fill, which is what the concrete planner already plans.
                let keep_conditional = ty.is_fixed_array()
                    || (matches!(ty.kind, TyKind::Struct(..))
                        && self.conditional_has_storage_arm(&conditional));
                let plain_calls = Self::discard_conditional_is_plain_calls(&conditional);
                if !keep_conditional && Self::value_needs_effect_split(&conditional) {
                    let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = conditional.kind
                    else {
                        unreachable!("the guard matched a conditional");
                    };
                    let condition = self.settle_branch_expression(*condition, false, true);
                    let cond_ty = condition.ty.clone();
                    let cond_value = if Self::is_settled_pure(&condition) {
                        condition
                    } else {
                        let id = self.new_temp(cond_ty.clone());
                        let place = Place {
                            base: ir::PlaceBase::Temp(id),
                            projections: Vec::new(),
                            ty: cond_ty.clone(),
                        };
                        self.emit_value_into_target(place.clone(), condition, false);
                        Value::new(cond_ty, ValueKind::Place(place))
                    };
                    let then_block = self.new_block();
                    let else_block = self.new_block();
                    let join = self.new_block();
                    self.terminate(Terminator::Branch {
                        condition: cond_value,
                        on_true: then_block,
                        on_false: else_block,
                        shape: BranchShape::If { join },
                    });
                    self.switch_to(then_block);
                    let then_value = self.materialize_discarded_literal(*then_value);
                    self.emit_discarded_value_with(then_value, plain_calls);
                    self.terminate(Terminator::Goto(join));
                    self.switch_to(else_block);
                    let else_value = self.materialize_discarded_literal(*else_value);
                    self.emit_discarded_value_with(else_value, plain_calls);
                    self.terminate(Terminator::Goto(join));
                    self.switch_to(join);
                    return;
                }
                if keep_conditional || crate::ir::value_needs_guards(&conditional) {
                    self.emit(Statement::Discard { value: conditional });
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.emit_discarded_value(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.emit_discarded_value(element);
                }
                if let Some(fill) = fill {
                    self.emit_discarded_value(*fill);
                }
            }
            ValueKind::Materialize {
                temp,
                destination,
                value: inner,
                move_outs,
                value_move_outs,
                adopting,
            } => {
                let fill = Value::new(
                    ty,
                    ValueKind::Materialize {
                        temp,
                        destination,
                        value: inner,
                        move_outs,
                        value_move_outs,
                        adopting,
                    },
                );
                if plain_fill {
                    // A plain call arm's guarded fill is itself the discarded
                    // statement, keeping its per-arm materialization plan.
                    self.emit(Statement::Discard { value: fill });
                    return;
                }
                // A checked or effect-bearing arm settles into explicit
                // statements so its checks run on the arm that evaluates it
                // and no guarded fill stays nested in the discarded value.
                let settled = self.settle_deferred_value(fill);
                self.emit_discarded_value(settled);
            }
            ValueKind::DiscardThen { .. } => {
                let settled = self.settle_deferred_value(Value::new(ty, value.kind));
                self.emit_discarded_value(settled);
            }
            ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. }
            | ValueKind::Closure { .. }
            | ValueKind::Intrinsic { .. } => {
                let settled = self.settle_branch_expression(Value::new(ty, value.kind), true, true);
                match settled.kind {
                    ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    } => {
                        let result_ty = settled.ty.clone();
                        if self.discard_binds_owner(&result_ty) {
                            self.bind_discarded_owner(Value::new(
                                result_ty,
                                ValueKind::Call {
                                    callee,
                                    type_args,
                                    args,
                                    receiver,
                                },
                            ));
                        } else {
                            // A duplicable discarded named call needs no
                            // temporary owner; emit the call statement itself.
                            self.emit(Statement::Call {
                                callee,
                                type_args,
                                args,
                                receiver,
                                result: None,
                            });
                        }
                    }
                    ValueKind::ClosureCall { .. }
                    | ValueKind::Text { .. }
                    | ValueKind::Closure { .. } => {
                        let result_ty = settled.ty.clone();
                        if self.discard_binds_owner(&result_ty) {
                            self.bind_discarded_owner(settled);
                        } else if crate::ir::value_needs_guards(&settled) {
                            self.emit(Statement::Discard { value: settled });
                        } else {
                            self.emit(Statement::Discard { value: settled });
                        }
                    }
                    _ => self.emit_discarded_value(settled),
                }
            }
            ValueKind::Unary { op, .. } if op.is_update() => {
                let settled = self.settle_branch_expression(Value::new(ty, value.kind), true, true);
                self.emit_discarded_value(settled);
            }
            other => {
                let value = Value::new(ty, other);
                let settled = self.settle_branch_expression(value, false, true);
                if matches!(
                    settled.kind,
                    ValueKind::Call { .. }
                        | ValueKind::ClosureCall { .. }
                        | ValueKind::Text { .. }
                        | ValueKind::Closure { .. }
                        | ValueKind::Intrinsic { .. }
                        | ValueKind::Materialize { .. }
                        | ValueKind::DiscardThen { .. }
                        | ValueKind::Conditional { .. }
                ) || matches!(&settled.kind, ValueKind::Unary { op, .. } if op.is_update())
                {
                    self.emit_discarded_value(settled);
                }
            }
        }
    }

    /// Binds a discarded owning result to a declared statement temporary.
    ///
    /// The result assigns into the temporary and the pending release runs at
    /// the statement's end, so a discarded expression's storage is freed
    /// exactly once on every path the statement reaches.
    pub(in crate::own) fn bind_discarded_owner(&mut self, value: Value) {
        let ty = value.ty.clone();
        let temp = self.new_temp(ty.clone());
        self.register_pending_release(temp, &ty);
        let target = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty,
        };
        self.emit(Statement::Assign { target, value });
    }
}
