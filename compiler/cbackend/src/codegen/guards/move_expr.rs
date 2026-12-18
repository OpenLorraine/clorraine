//! Expression-form conditional moves, array rows and element stores.

use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::super::function::arm_has_storage_root;
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Renders an owned conditional store as one expression.
    ///
    /// The expression spelling is used where the conditional is evaluated only
    /// on some paths, so the store cannot be a statement: the chosen arm moves
    /// into the destination through a nested ternary, and that arm's source is
    /// emptied in the same comma expression. The arm's own guards embed where
    /// the arm is evaluated, so the condition decides what runs.
    pub(super) fn conditional_move_expr(
        &self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) -> String {
        // Each arm is parenthesized: a field-wise arm returns a bare comma
        // sequence, and a `?:`'s third operand cannot carry a top-level comma
        // — unparenthesized, the sequence's tail would run after the whole
        // conditional on every path.
        let condition = self.guarded_value(condition);
        let then_text = self.conditional_move_arm_expr(target_c, ty, then_value);
        let else_text = self.conditional_move_arm_expr(target_c, ty, else_value);
        format!("({condition} ? ({then_text}) : ({else_text}))")
    }

    /// Renders one arm of an expression-form owned conditional store.
    ///
    /// A call arm produces a fresh value. A place, temporary, or materialized
    /// call result is copied into the destination and then emptied, so only the
    /// chosen arm is moved. A nested conditional recurses.
    pub(super) fn conditional_move_arm_expr(&self, target_c: &str, ty: &Ty, arm: &Value) -> String {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            return self.conditional_move_expr(target_c, ty, condition, then_value, else_value);
        }
        // A struct-literal arm whose owned field moves from caller storage
        // stores field by field: the field's move-out empties the source in
        // the same comma sequence, so the destination is the only owner and
        // the source's own cleanup finds nothing. The same form covers a
        // materialized root, a place, a raw-deref read, a member or element
        // selection, and a nested literal or array carrying one of those. A
        // literal without such a field keeps the compact compound-literal
        // spelling.
        if let ValueKind::StructLit { name, fields } = &arm.kind {
            let hands_over = fields.iter().any(|(field, value)| {
                self.value_hands_over_storage(&self.field_type(ty, field), value)
            });
            if hands_over || self.struct_literal_needs_guard_stores(name, ty, fields) {
                if let Some(stored) = self.struct_assign_expr(target_c, ty, name, fields) {
                    return stored;
                }
            }
        }
        let value_text = self.guarded_value(arm);
        // A place, temporary, materialized value, projection of storage, or
        // raw-deref read names caller storage the chosen arm moves: the copy
        // is emptied in the same expression, so only the destination owns it.
        let storage = arm_has_storage_root(arm);
        // Only an owning arm is emptied. A duplicable destination copies the
        // arm, so zeroing its source would corrupt a value the source still
        // owns.
        if storage && self.planned_only(self.arm_plan(arm).map(|plan| super::super::plan::clears(&plan.operations))) {
            let source = self.value(arm);
            // A storage arm is moved into the destination. When the arm is
            // the source of a taken conditional, the move-out records the
            // consumed subrange against every live conditional save in the
            // same comma sequence.
            let move_out = self
                .storage_move_zero_expr(arm, ty)
                .unwrap_or_else(|| self.move_zero_text_expr(&source, ty));
            format!("({target_c} = {value_text}, {move_out})")
        } else {
            format!("({target_c} = {value_text})")
        }
    }

    /// Renders one row of an array literal as a C expression.
    ///
    /// A row that is not itself a literal cannot use a brace list, which has no
    /// C place. It becomes a comma expression instead, in source order, with
    /// its guards embedded where the row is evaluated and its owned source
    /// emptied after the copy. A conditional row nests, and a call row writes
    /// through the row's hidden destination. Returns `None` only when the row's
    /// literal form has no expression form; the caller propagates that to the
    /// deferred store's own fallback.
    pub(super) fn array_row_expr(&self, target_c: &str, row_ty: &Ty, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                self.array_assign_expr(target_c, row_ty, elements, fill)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let then_row = self.array_row_expr(target_c, row_ty, then_value)?;
                let else_row = self.array_row_expr(target_c, row_ty, else_value)?;
                // Both arms end in the same value, so the ternary has one
                // operand type; the row's own value is discarded later.
                Some(format!(
                    "({} ? ({then_row}, 0) : ({else_row}, 0))",
                    self.guarded_value(condition)
                ))
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                let call = self.call_with_destination_form(self.call_form(value), 
                    callee,
                    &self.value_call_type_args(value, type_args),
                    args,
                    receiver.as_deref(),
                    target_c,
                );
                Some(self.row_call_expr(value, &call))
            }
            ValueKind::ClosureCall { callable, args } => {
                let call = self.closure_call_with_destination(value, callable, args, Some(target_c));
                Some(self.row_call_expr(value, &call))
            }
            // A place, temporary, or otherwise rendered value with storage is
            // copied by bytes; anything else has no row storage form, so the
            // same fallback keeps the renderer total.
            _ => self.row_memcpy_expr(target_c, row_ty, value),
        }
    }

    /// Wraps a row-writing call with its guards.
    ///
    /// The call writes the row through its hidden destination, so the
    /// expression only has to run the call. No value tail is appended: a
    /// discarded `0` would trip the unused-value warning in the strict build,
    /// and a conditional arm wraps the whole row with the value it needs.
    pub(super) fn row_call_expr(&self, value: &Value, call: &str) -> String {
        let mut guards: Vec<String> = Vec::new();
        self.guard_expressions(value, &mut guards);
        if guards.is_empty() {
            call.to_owned()
        } else {
            format!("(({}), {call})", guards.join(", "))
        }
    }

    /// Renders a row copy from a value that already has storage.
    ///
    /// The row's bytes travel through `memcpy`; when the row is owned the
    /// source is emptied in the same comma expression, so only the destination
    /// owns the moved values. A place that roots at a C-adjusted array
    /// parameter is addressed by its name, and its move-out walks the elements
    /// instead of zeroing the adjusted pointer.
    pub(super) fn row_memcpy_expr(&self, target_c: &str, row_ty: &Ty, value: &Value) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        self.guard_expressions(value, &mut parts);
        let source = self.value(value);
        let address = self.array_source_address(value, &source);
        parts.push(format!(
            "memcpy({target_c}, {address}, sizeof({target_c}))"
        ));
        // An owned row is a move only when the source really has storage; a
        // rendered expression is a fresh value the destination already took.
        let storage = matches!(
            &value.kind,
            ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. }
        ) || ((matches!(
            &value.kind,
            ValueKind::Member { .. } | ValueKind::Index { .. }
        )) && arm_has_storage_root(value));
        if storage && self.planned_only(self.part_plan(value).map(super::super::plan::clears)) {
            let zero = self
                .storage_move_zero_expr(value, row_ty)
                .unwrap_or_else(|| {
                    self.move_zero_text_expr(&source, &self.substitute(&value.ty))
                });
            parts.push(zero);
        }
        Some(format!("({})", parts.join(", ")))
    }

    /// Renders an array literal as comma-separated element stores.
    ///
    /// A conditionally evaluated array literal cannot use a brace list, which
    /// has no C place. Each element becomes an assignment expression instead,
    /// in source order, with its guards embedded ahead of its own store, so a
    /// skipped path evaluates no element. A multi-extent literal stores each
    /// row through [`Self::array_row_expr`]; a fill covers every index the
    /// prefix did not. Returns `None` for a shape with no expression form, so
    /// the caller can fall back.
    pub(super) fn array_assign_expr(
        &self,
        target_c: &str,
        ty: &Ty,
        elements: &[Value],
        fill: &Option<Box<Value>>,
    ) -> Option<String> {
        let TyKind::Array { element, extents } = &ty.kind else {
            return None;
        };
        let extent = extents.first().and_then(|size| *size).unwrap_or(0);
        let nested_ty =
            (extents.len() > 1).then(|| Ty::array((**element).clone(), extents[1..].to_vec()));
        let mut parts: Vec<String> = Vec::new();
        for (index, value) in elements.iter().enumerate() {
            let sub = format!("{target_c}[{index}]");
            if let Some(element_ty) = &nested_ty {
                if let ValueKind::ArrayLit { elements, fill } = &value.kind {
                    parts.push(self.array_assign_expr(&sub, element_ty, elements, fill)?);
                    continue;
                }
                // A whole row that is not itself a literal is stored through
                // the row expression, which keeps its guards on the path that
                // evaluates the row.
                parts.push(self.array_row_expr(&sub, element_ty, value)?);
                continue;
            }
            parts.push(self.array_element_store(&sub, element, value)?);
        }
        let Some(fill) = fill else {
            return if parts.is_empty() {
                Some("0".to_owned())
            } else {
                Some(parts.join(", "))
            };
        };
        let prefix = elements.len();
        if let Some(element_ty) = &nested_ty {
            if let ValueKind::ArrayLit { elements, fill } = &fill.kind {
                for index in prefix..extent {
                    let sub = format!("{target_c}[{index}]");
                    parts.push(self.array_assign_expr(&sub, element_ty, elements, fill)?);
                }
                return Some(if parts.is_empty() {
                    "0".to_owned()
                } else {
                    parts.join(", ")
                });
            }
            // A non-literal fill row also uses the expression form, for every
            // index the prefix did not cover.
            for index in prefix..extent {
                let sub = format!("{target_c}[{index}]");
                parts.push(self.array_row_expr(&sub, element_ty, fill)?);
            }
            return Some(if parts.is_empty() {
                "0".to_owned()
            } else {
                parts.join(", ")
            });
        }
        let mut guards: Vec<String> = Vec::new();
        self.guard_expressions(fill, &mut guards);
        let lowered = self.store_text(fill, element);
        for index in prefix..extent {
            let assignment = format!("{target_c}[{index}] = {lowered}");
            parts.push(if guards.is_empty() {
                assignment
            } else {
                format!("(({}), {})", guards.join(", "), assignment)
            });
        }
        Some(if parts.is_empty() {
            "0".to_owned()
        } else {
            parts.join(", ")
        })
    }

    /// Stores one array element inside a guard.
    ///
    /// A struct-typed element that is a literal stores field by field through
    /// [`Self::struct_assign_expr`]: the compound spelling would brace-elide the
    /// element's own nested fixed-array field, which the strict build rejects
    /// and which loses the nested view's length. Every other element keeps the
    /// plain store with its own guards and its owned-source move.
    pub(super) fn array_element_store(&self, sub: &str, element: &Ty, value: &Value) -> Option<String> {
        if matches!(element.kind, TyKind::Struct(..)) {
            if let ValueKind::StructLit { name, fields } = &value.kind {
                if let Some(stored) = self.struct_assign_expr(sub, element, name, fields) {
                    return Some(stored);
                }
            }
        }
        // A conditional element moves the chosen arm into the element and
        // empties that arm, exactly as the unguarded per-arm store does: each
        // arm's own release then finds nothing to free, so the element stays
        // the single owner of the moved fields.
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            if self.conditional_plan(value).is_some() {
                return Some(self.conditional_move_expr(
                    sub,
                    element,
                    condition,
                    then_value,
                    else_value,
                ));
            }
        }
        let mut guards: Vec<String> = Vec::new();
        self.guard_expressions(value, &mut guards);
        let lowered = self.store_text(value, element);
        let mut store = format!("{sub} = {lowered}");
        // An owned element source is a move: the store leaves the element
        // owning, so the source is emptied in the same comma expression.
        if arm_has_storage_root(value) && self.planned_only(self.part_plan(value).map(super::super::plan::clears)) {
            let source = self.value(value);
            store = format!(
                "({store}, {})",
                self.move_zero_text_expr(&source, element)
            );
        }
        Some(if guards.is_empty() {
            store
        } else {
            format!("(({}), {})", guards.join(", "), store)
        })
    }
}
