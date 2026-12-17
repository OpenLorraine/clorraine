//! Storage handover checks and expression-form struct and array stores.

use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::super::function::arm_has_storage_root;
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// True when an owned value moves from caller storage at any depth.
    ///
    /// A compound literal copies a field's handle but leaves the source
    /// storage owning the same value, so the field must be stored through a
    /// move: a place, a compiler temporary, a materialized root, a member or
    /// element selection, or a raw-deref read names that storage directly. A
    /// nested struct literal or array literal is searched through its own
    /// positions, because a place reached inside it has the same problem.
    pub(super) fn value_hands_over_storage(&self, ty: &Ty, value: &Value) -> bool {
        self.value_hands_over_storage_with(ty, value, true)
    }

    /// True when an owned literal field moves from caller storage.
    ///
    /// An adopting materialized carrier is compiler storage whose consumer
    /// already owns the value, so the direct literal fill keeps its compact
    /// copy for that form. A place, a deref, a member, an element, a
    /// non-adopting carrier, or a nested literal that reaches one still forces
    /// the move.
    pub(super) fn value_hands_over_literal_storage(&self, ty: &Ty, value: &Value) -> bool {
        self.value_hands_over_storage_with(ty, value, false)
    }

    /// The shared walk for the two storage judgments.
    pub(super) fn value_hands_over_storage_with(
        &self,
        ty: &Ty,
        value: &Value,
        include_materialized: bool,
    ) -> bool {
        if arm_has_storage_root(value) {
            let counts = include_materialized
                || !matches!(
                    value.kind,
                    ValueKind::Materialize {
                        adopting: true,
                        ..
                    }
                );
            return counts && self.planned_only(self.part_plan(value).map(super::super::plan::clears));
        }
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(field, value)| {
                self.value_hands_over_storage_with(
                    &self.field_type(ty, field),
                    value,
                    include_materialized,
                )
            }),
            ValueKind::ArrayLit { elements, fill } => {
                let element = ty.iterated_element();
                elements.iter().any(|value| {
                    self.value_hands_over_storage_with(&element, value, include_materialized)
                }) || fill.as_deref().is_some_and(|value| {
                    self.value_hands_over_storage_with(&element, value, include_materialized)
                })
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.value_hands_over_storage_with(ty, then_value, include_materialized)
                    || self.value_hands_over_storage_with(
                        ty,
                        else_value,
                        include_materialized,
                    )
            }
            _ => false,
        }
    }

    /// True when a fixed-array value is entirely literal leaves.
    ///
    /// A brace list of constants needs no statement form. A nested row is
    /// checked recursively, so an all-literal grid keeps its brace list while
    /// a row with a call, a conditional, or a storage read does not.
    pub(super) fn fixed_array_value_is_literal(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .all(|value| self.fixed_array_value_is_literal(value))
                    && fill
                        .as_deref()
                        .map_or(true, |value| self.fixed_array_value_is_literal(value))
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .all(|(_, value)| self.fixed_array_value_is_literal(value)),
            ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Str(_)
            | ValueKind::Null => true,
            _ => false,
        }
    }

    /// True when a literal writes its fields in a non-declaration order.
    ///
    /// Only the written fields are compared: an omitted field has no
    /// evaluation, so its position in the declaration does not matter.
    pub(in crate::codegen) fn struct_literal_order_differs(
        &self,
        name: &str,
        fields: &[(String, Value)],
    ) -> bool {
        let Some(declared) = self.types.struct_fields(name) else {
            return false;
        };
        let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
        let declared_written: Vec<&str> = declared
            .iter()
            .map(|(field, _)| field.as_str())
            .filter(|field| written.contains(field))
            .collect();
        written != declared_written
    }

    /// True when a struct literal needs field-by-field stores inside a guard.
    ///
    /// Only a fixed-array field whose element is itself an aggregate forces the
    /// per-field form: a C compound literal would brace-elide its initializer
    /// into the element's first member, which the strict build rejects, and a
    /// nested literal that names one has no initializer form either. Every
    /// other literal keeps its compound spelling, so an emission that names no
    /// such field stays unchanged.
    pub(super) fn struct_literal_needs_guard_stores(
        &self,
        name: &str,
        ty: &Ty,
        fields: &[(String, Value)],
    ) -> bool {
        // The C compound literal evaluates its initializer in declaration
        // order on the supported toolchains, which C99 6.7.8p23 leaves
        // unspecified. A source order that differs would run the fields out
        // of order, so the literal takes the per-field store form; a
        // same-order literal keeps the initializer and is pinned by
        // `st22_same_order_aggregate_evaluates_in_order` in
        // `template_placeholder_residuals_ii_spec_test`.
        if self.struct_literal_order_differs(name, fields) {
            return true;
        }
        fields.iter().any(|(field, value)| {
            let field_ty = self.field_type(ty, field);
            let field_ty = if field_ty.is_unknown() {
                value.ty.clone()
            } else {
                field_ty
            };
            if field_ty.is_fixed_array() {
                if self.fixed_array_value_needs_guard_stores(value, &field_ty) {
                    return true;
                }
            }
            // An owned field that moves from caller storage — a place, a
            // raw-deref read, a member or element selection, or a nested
            // literal carrying one — must store through the move, because the
            // compound literal cannot empty the source. A materialized carrier
            // is already owned by its consumer, so its compact copy stays.
            if self.value_hands_over_literal_storage(&field_ty, value) {
                return true;
            }
            if let ValueKind::StructLit {
                name: inner_name,
                fields: inner_fields,
            } = &value.kind
            {
                if matches!(field_ty.kind, TyKind::Struct(..)) {
                    return self.struct_literal_needs_guard_stores(
                        inner_name,
                        &field_ty,
                        inner_fields,
                    );
                }
            }
            false
        })
    }

    /// True when a fixed-array field's value has no C initializer form here.
    ///
    /// A field whose element is an aggregate takes the per-field form, because
    /// the strict build rejects the brace elision a compound literal would
    /// apply. A field that is not a brace list is forced too: a conditional or
    /// a call writing through the hidden destination has no array value. A
    /// nested row must itself be a brace list, so a call or a conditional at
    /// any depth forces the store form. An element or fill that moves an owned
    /// value from caller storage forces it as well, and an all-literal nested
    /// grid keeps its brace list because every leaf is a constant.
    pub(super) fn fixed_array_value_needs_guard_stores(&self, value: &Value, ty: &Ty) -> bool {
        let element = ty.iterated_element();
        if matches!(
            element.kind,
            TyKind::Struct(..) | TyKind::Str | TyKind::StaticStr
        ) {
            return true;
        }
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return true;
        };
        if element.is_fixed_array() {
            if self.fixed_array_value_is_literal(value) {
                return false;
            }
            let needs = |inner: &Value| {
                if !matches!(inner.kind, ValueKind::ArrayLit { .. }) {
                    return true;
                }
                self.fixed_array_value_needs_guard_stores(inner, &element)
            };
            return elements.iter().any(needs) || fill.as_deref().is_some_and(needs);
        }
        let needs = |inner: &Value| self.value_hands_over_literal_storage(&element, inner);
        elements.iter().any(needs) || fill.as_deref().is_some_and(needs)
    }

    /// Renders a struct literal as field-by-field stores inside a guard.
    ///
    /// A struct literal whose view-array field would take a brace-elided
    /// initializer cannot materialize as one compound literal under the strict
    /// build, and a field whose value carries its own guards must be evaluated
    /// where the guard reaches it. Each declared field is therefore stored in a
    /// comma sequence: a fixed-array field assigns element by element, a nested
    /// literal recurses, and every other field stores its value with its own
    /// guards first. A field the literal omits takes its empty state. Returns
    /// `None` when the type names no declared fields, so the caller keeps the
    /// compound-literal spelling.
    pub(super) fn struct_assign_expr(
        &self,
        target_c: &str,
        ty: &Ty,
        name: &str,
        fields: &[(String, Value)],
    ) -> Option<String> {
        if !matches!(ty.kind, TyKind::Struct(..)) {
            return None;
        }
        let declared = self
            .types
            .struct_fields(name)
            .map(<[(String, Ty)]>::to_vec)
            .unwrap_or_default();
        if declared.is_empty() {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        // The literal's fields evaluate in source order (Ch 04 §3), so the
        // stores follow the written order, not the declaration order. Omitted
        // fields are zeroed afterwards; zeroing has no side effects.
        for (field, value) in fields {
            let field_ty = self.field_type(ty, field);
            let sub = format!("{target_c}.{}", super::super::member_c_name(field));
            if field_ty.is_fixed_array() {
                if let ValueKind::ArrayLit { elements, fill } = &value.kind {
                    if let Some(stored) = self.array_assign_expr(&sub, &field_ty, elements, fill) {
                        parts.push(stored);
                        continue;
                    }
                }
                // Every other fixed-array value stores through the row core:
                // a conditional fills per arm, a call writes through the hidden
                // destination, and a place source copies its bytes and empties.
                if let Some(stored) = self.array_row_expr(&sub, &field_ty, value) {
                    parts.push(stored);
                    continue;
                }
            }
            // An owned conditional field moves the chosen arm into the field
            // and empties that arm's source, exactly as an element store does.
            // A plain store would copy the handle and leave the chosen arm
            // owning the same value until its own cleanup released it again.
            if matches!(value.kind, ValueKind::Conditional { .. }) && self.conditional_plan(value).is_some() {
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &value.kind
                {
                    parts.push(self.conditional_move_expr(
                        &sub,
                        &field_ty,
                        condition,
                        then_value,
                        else_value,
                    ));
                    continue;
                }
            }
            if matches!(field_ty.kind, TyKind::Struct(..)) {
                if let ValueKind::StructLit {
                    name: inner,
                    fields: inner_fields,
                } = &value.kind
                {
                    if let Some(stored) =
                        self.struct_assign_expr(&sub, &field_ty, inner, inner_fields)
                    {
                        parts.push(stored);
                        continue;
                    }
                }
            }
            let mut guards: Vec<String> = Vec::new();
            self.guard_expressions(value, &mut guards);
            let lowered = self.store_text(value, &field_ty);
            let mut store = format!("{sub} = {lowered}");
            // An owned field source is a move: the store leaves the field
            // owning, so the source is emptied in the same comma expression.
            if arm_has_storage_root(value) && self.planned_only(self.part_plan(value).map(super::super::plan::clears)) {
                let source = self.value(value);
                store = format!(
                    "({store}, {})",
                    self.move_zero_text_expr(&source, &field_ty)
                );
            }
            parts.push(if guards.is_empty() {
                store
            } else {
                format!("(({}), {})", guards.join(", "), store)
            });
        }
        for (field, _) in &declared {
            if fields.iter().any(|(written, _)| written == field) {
                continue;
            }
            let field_ty = self.field_type(ty, field);
            let sub = format!("{target_c}.{}", super::super::member_c_name(field));
            // C cannot assign an array, so an omitted fixed-array field is
            // zeroed through its address; every other omitted field takes its
            // empty state as a store.
            if field_ty.is_fixed_array() {
                parts.push(format!("cl_zero(&{sub})"));
            } else {
                parts.push(format!("{sub} = {}", self.empty_state(&field_ty)));
            }
        }
        Some(parts.join(", "))
    }

    /// The move-out of a consumed storage value as a comma operand.
    ///
    /// A raw-deref `take` argument transfers its pointee, a projected member
    /// (`(*p).name`) empties only the selected member, and a named place names
    /// its own storage. The move-out records the take capture in the same
    /// comma sequence, so a skipped short-circuit right leaves the store's
    /// save owned. The guard expression runs after the call, on the evaluated
    /// path only.
    pub(super) fn storage_move_zero_expr(&self, value: &Value, ty: &Ty) -> Option<String> {
        // A named place has its own array-parameter-aware zero helper.
        if let ValueKind::Place(place) = &value.kind {
            return Some(self.place_move_zero_expr(place));
        }
        let address = self.take_alias_address(value)?;
        let rendered = self.value(value);
        let move_out = self.move_zero_text_expr(&rendered, ty);
        if self.take_capture.is_empty() {
            return Some(move_out);
        }
        // The flag and range are set here, in the move-out's own comma
        // sequence, so a skipped take never marks a save consumed. Every live
        // capture is checked, because a nested materialization keeps the
        // outer store's save alive. The addresses are cast to unsigned long:
        // the comparison is a range test, not a pointer relational test.
        let source = format!("((unsigned long)({address}))");
        let source_end = format!("({source} + (unsigned long)(sizeof(*({address}))))");
        let mut parts = Vec::new();
        let mut clears = Vec::new();
        for capture in &self.take_capture {
            if address == capture.address {
                // The named place is the destination itself; the move-out
                // runs on the evaluated path, so the range needs no runtime
                // comparison (which would trip tautological-compare).
                parts.push(format!("({} = 1)", capture.flag));
                parts.push(format!("({} = 0)", capture.offset));
                parts.push(format!("({} = {})", capture.length, capture.save_bytes));
                // Clear the save at this move-out too: a second take of the
                // same save must not be the only range the final clear sees.
                clears.push(format!(
                    "memset((char *)({}), 0, ({}))",
                    capture.save_base, capture.save_bytes
                ));
                continue;
            }
            let destination = format!("((unsigned long)({}))", capture.address);
            let destination_end =
                format!("({destination} + (unsigned long)({}))", capture.save_bytes);
            let contains = format!(
                "((({source} >= {destination}) && ({source} < {destination_end})) || \
                 (({destination} >= {source}) && ({destination} < {source_end})))"
            );
            let start = format!("(({source} > {destination}) ? {source} : {destination})");
            let end =
                format!("(({source_end} < {destination_end}) ? {source_end} : {destination_end})");
            parts.push(format!(
                "({flag} = ({flag} || {contains}))",
                flag = capture.flag
            ));
            parts.push(format!(
                "({offset} = ({contains}) ? ({start}) - ({destination}) : {offset})",
                offset = capture.offset
            ));
            parts.push(format!(
                "({length} = ({contains}) ? ({end}) - ({start}) : {length})",
                length = capture.length
            ));
            // Each consumed subrange is cleared where it is consumed, so two
            // takes that name different part of one saved destination both
            // leave the save zeroed instead of overwriting one range.
            clears.push(format!(
                "(({contains}) && memset((char *)({}) + (({start}) - ({destination})), 0, (({end}) - ({start}))))",
                capture.save_base
            ));
        }
        parts.extend(clears);
        parts.push(move_out);
        Some(format!("({})", parts.join(", ")))
    }

    /// The move-out of a named place with the take-capture flag.
    ///
    /// A named-place `take` in a guarded operand runs only on the evaluated
    /// path. Its capture flag and taken range are recorded in the same comma
    /// sequence as the move-out, so a skipped short-circuit right leaves the
    /// store's save owned.
    pub(super) fn place_move_zero_expr(&self, place: &clc_front::backend::ir::Place) -> String {
        let zero = self.move_zero_expr(place);
        if self.take_capture.is_empty() {
            return zero;
        }
        let ty = self.resolved_place_ty(place);
        let c_name = self.place(place);
        let address = if self.is_array_param_place(place) {
            c_name.clone()
        } else {
            format!("&({c_name})")
        };
        let source = format!("((unsigned long)({address}))");
        // A C-adjusted array parameter already names the array address; its
        // `sizeof(*address)` is one element, so use the whole extent.
        let source_size = if self.is_array_param_place(place) {
            self.array_param_bytes(&c_name, &ty)
        } else {
            format!("sizeof(*({address}))")
        };
        let source_end = format!("({source} + (unsigned long)({source_size}))");
        let mut parts = Vec::new();
        let mut clears = Vec::new();
        for capture in &self.take_capture {
            if address == capture.address {
                // The named place is the destination itself; the move-out runs
                // on the evaluated path, so the range needs no runtime
                // comparison (which would trip tautological-compare).
                parts.push(format!("({} = 1)", capture.flag));
                parts.push(format!("({} = 0)", capture.offset));
                parts.push(format!("({} = {})", capture.length, capture.save_bytes));
                clears.push(format!(
                    "memset((char *)({}), 0, ({}))",
                    capture.save_base, capture.save_bytes
                ));
                continue;
            }
            let destination = format!("((unsigned long)({}))", capture.address);
            let destination_end =
                format!("({destination} + (unsigned long)({}))", capture.save_bytes);
            let contains = format!(
                "((({source} >= {destination}) && ({source} < {destination_end})) || \
                 (({destination} >= {source}) && ({destination} < {source_end})))"
            );
            let start = format!("(({source} > {destination}) ? {source} : {destination})");
            let end =
                format!("(({source_end} < {destination_end}) ? {source_end} : {destination_end})");
            parts.push(format!(
                "({flag} = ({flag} || {contains}))",
                flag = capture.flag
            ));
            parts.push(format!(
                "({offset} = ({contains}) ? ({start}) - ({destination}) : {offset})",
                offset = capture.offset
            ));
            parts.push(format!(
                "({length} = ({contains}) ? ({end}) - ({start}) : {length})",
                length = capture.length
            ));
            clears.push(format!(
                "(({contains}) && memset((char *)({}) + (({start}) - ({destination})), 0, (({end}) - ({start}))))",
                capture.save_base
            ));
        }
        parts.extend(clears);
        parts.push(zero);
        format!("({})", parts.join(", "))
    }
}
