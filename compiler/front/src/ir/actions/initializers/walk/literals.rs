//! Struct and fixed-array literals of an initializer walk: a literal stored
//! field by field in a slot of its own empties each owned source it moved
//! in, and a fixed-array literal evaluates its elements in order, each one a
//! later element could observe or change into its own slot.

use super::super::{SlotKind, SlotOrigin};
use super::value::{emits_check, fill_binds, fixed_leaves, is_fixed_literal, moves_pointee, pinned, pure, Local, Select, K, V};
use super::Walker;
use crate::own::OperandClass;
use crate::types::{Ty, TyKind};

impl Walker<'_> {

    pub(super) fn struct_literal(&mut self, value: &V, name: &str, fields: &[(String, V)], guarded: bool) -> V {
        let select = std::mem::replace(&mut self.select, Select::Whole);
        let compound = self.literal_stays_compound(name, fields);
        let classes: Vec<OperandClass> = fields.iter().map(|(_, field)| self.classify(field)).collect();
        let mut walked_fields = Vec::new();
        for (index, (field_name, field)) in fields.iter().enumerate() {
            let field_select = select.field(field_name);
            self.select = if matches!(field.kind, K::Lit { .. } | K::Cond { .. }) { field_select.clone() } else { Select::Whole };
            let walked = self.materialize(field, guarded);
            self.select = Select::Whole;
            let later = &fields[index + 1..];
            let mut later_effect = later.iter().any(|(_, later)| !pure(later) || self.needs_materialization(later));
            let later_check = !guarded && later.iter().any(|(_, later)| emits_check(later));
            later_effect |= later_check && self.classify(&walked) == OperandClass::Effect;
            let stored = matches!(walked.kind, K::Local(_));
            let constant = matches!(walked.kind, K::Scalar(_) | K::Str | K::Null | K::Aggregate);
            let walked = if later_effect && !stored && !constant && !self.owns(&walked.ty) {
                let (walked, move_outs) = if self.retain {
                    let field_ty = walked.ty.clone();
                    self.retain_view_array_field_elements(&walked, &field_ty, field_select.clone(), guarded)
                } else {
                    (walked, Vec::new())
                };
                let local = self.bind(&walked, SlotOrigin::Binding);
                for (local, path) in move_outs {
                    self.clear(local, path);
                }
                local
            } else {
                walked
            };
            let walked = if compound { self.pin(walked, &classes[index + 1..]) } else { walked };
            walked_fields.push((field_name.clone(), walked));
        }
        let walked = V {
            kind: K::Lit { name: name.to_owned(), fields: walked_fields.clone() },
            ..value.clone()
        };
        if self.needs_stores(name, &walked_fields) {
            return self.store_literal(&walked, guarded, select);
        }
        walked
    }

    /// Builds a struct literal field by field in a slot of its own.
    pub(super) fn store_literal(&mut self, value: &V, guarded: bool, select: Select) -> V {
        let K::Lit { fields, .. } = &value.kind else {
            return value.clone();
        };
        let moved = value.moved;
        if let Some(at) = value.at {
            self.bound.insert(at.occurrence);
        }
        self.locals.push(Local {
            slot: None,
            registered: false,
            call: false,
            literal: !moved,
            ty: value.ty.clone(),
            at: value.at,
        });
        let local = self.locals.len() - 1;
        // A stored literal is a fresh owned value of its own.
        if self.owns(&value.ty) && !moved {
            let slot = self.push_slot(value.at, &value.ty, SlotOrigin::Binding, SlotKind::Retained);
            self.locals[local].slot = Some(slot);
        }
        let mut fields = fields.clone();
        let mut guarded_move_outs = Vec::new();
        if guarded {
            let (retained, move_outs) = self.retain_guarded_literal_fields(&fields, select.clone());
            fields = retained;
            guarded_move_outs = move_outs;
        }
        self.literal_fields(local, String::new(), &fields, select, guarded, guarded);
        for (local, path) in guarded_move_outs {
            self.clear(local, path);
        }
        if !self.retain && !moved && self.owns(&value.ty) {
            self.register(local, SlotOrigin::Binding);
        }
        let mut read = self.node(K::Local(local), value.ty.clone(), None);
        read.at = value.at;
        read.moved = moved;
        read
    }

    /// Stores a literal's fields into `local` at `path`, emptying each owned
    /// source the store moved in.
    pub(super) fn literal_fields(&mut self, local: usize, path: String, fields: &[(String, V)], select: Select, guarded: bool, already_retained: bool) {
        for (field_name, field) in fields {
            let field_select = select.field(field_name);
            let field_path = format!("{path}.{field_name}");
            if field.ty.is_fixed_array() {
                let (stored, move_outs) = if already_retained {
                    (field.clone(), Vec::new())
                } else {
                    let field_ty = field.ty.clone();
                    self.retain_view_array_field_elements(field, &field_ty, field_select, guarded)
                };
                self.array_store_moves(&stored);
                for (local, path) in move_outs {
                    self.clear(local, path);
                }
                continue;
            }
            if let K::Lit { name, fields: inner } = &field.kind {
                if self.needs_stores(name, inner) || self.holds_projected_conditional(inner) {
                    self.literal_fields(local, field_path, inner, field_select, guarded, already_retained);
                    continue;
                }
            }
            if self.owns(&field.ty) {
                // An owned conditional field moves its chosen arm in on that
                // arm's path, keeping the field's old value in a save it
                // then releases; so does a field of a conditional whose
                // arms read slots, field by field from the chosen arm.
                if let K::Cond { .. } = &field.kind {
                    self.conditional_store_moves(field, Vec::new());
                    continue;
                }
                if let Some(pushed) = self.projected_conditional(field) {
                    self.conditional_store_moves(&pushed, Vec::new());
                    continue;
                }
                self.source_moves(field);
            }
        }
    }

    /// True when a nested literal stored whole would copy an owned field
    /// chain over a conditional, at any depth of its own nested literals,
    /// out of the chosen arm without emptying it there. Such a literal is
    /// stored field by field, so that field moves out of the chosen arm as a
    /// direct field of the stored literal does.
    fn holds_projected_conditional(&self, fields: &[(String, V)]) -> bool {
        fields.iter().any(|(_, field)| match &field.kind {
            K::Lit { fields: inner, .. } => self.holds_projected_conditional(inner),
            _ => self.owns(&field.ty) && self.projected_conditional(field).is_some(),
        })
    }

    /// A field chain over a conditional whose every arm reads a slot, as the
    /// conditional of those fields: `(c ? a : b).p` is `c ? a.p : b.p`.
    pub(super) fn projected_conditional(&self, value: &V) -> Option<V> {
        let mut steps = Vec::new();
        let mut node = value;
        while let K::Member { base, name } = &node.kind {
            steps.push((name.clone(), node.ty.clone()));
            node = base;
        }
        if steps.is_empty() || !matches!(node.kind, K::Cond { .. }) {
            return None;
        }
        steps.reverse();
        self.push_projection(node, &steps)
    }

    fn push_projection(&self, value: &V, steps: &[(String, Ty)]) -> Option<V> {
        match &value.kind {
            K::Cond { condition, then_value, else_value } => Some(V {
                kind: K::Cond {
                    condition: condition.clone(),
                    then_value: Box::new(self.push_projection(then_value, steps)?),
                    else_value: Box::new(self.push_projection(else_value, steps)?),
                },
                ty: steps.last()?.1.clone(),
                ..value.clone()
            }),
            _ if self.local_path(value).is_some() => Some(steps.iter().fold(value.clone(), |base, (name, ty)| V {
                kind: K::Member { base: Box::new(base.clone()), name: name.clone() },
                ty: ty.clone(),
                slot: None,
                ..base
            })),
            _ => None,
        }
    }

    /// Empties the sources a fixed-array store copied out of: each owned
    /// element or row that reads a slot. A conditional array or element
    /// moves its chosen arm in on that arm's path, keeping the old value in
    /// a save it then releases.
    pub(super) fn array_store_moves(&mut self, value: &V) {
        if !self.owns(&value.ty) {
            return;
        }
        match &value.kind {
            K::Arr { elements, fill } => {
                for element in elements.iter().chain(fill.as_deref()) {
                    self.array_store_moves_element(element);
                }
            }
            K::Cond { .. } => self.conditional_store_moves(value, Vec::new()),
            _ => self.source_moves(value),
        }
    }

    pub(super) fn array_store_moves_element(&mut self, element: &V) {
        if element.ty.is_fixed_array() {
            self.array_store_moves(element);
        } else if self.owns(&element.ty) {
            if let K::Cond { .. } = &element.kind {
                self.conditional_store_moves(element, Vec::new());
            } else {
                self.source_moves(element);
            }
        }
    }

    /// Binds the fresh roots of a guarded literal's fields before its stores.
    pub(super) fn retain_guarded_literal_fields(&mut self, fields: &[(String, V)], select: Select) -> (Vec<(String, V)>, Vec<(usize, String)>) {
        let mut stored = Vec::new();
        let mut move_outs = Vec::new();
        for (field_name, field) in fields {
            let field_select = select.field(field_name);
            if field.ty.is_fixed_array() {
                let field_ty = field.ty.clone();
                let (value, mut moves) = self.retain_view_array_field_elements(field, &field_ty, field_select, true);
                stored.push((field_name.clone(), value));
                move_outs.append(&mut moves);
                continue;
            }
            if matches!(field.kind, K::Call { .. } | K::Cond { .. }) {
                let read = self.bind(field, SlotOrigin::Binding);
                // An owned conditional moves its chosen arm into the bound
                // slot, emptying that arm's own slot (#329).
                if matches!(field.kind, K::Cond { .. }) && self.owns(&field.ty) {
                    self.arm_moves(field, Vec::new(), false);
                }
                stored.push((field_name.clone(), read));
                continue;
            }
            if let K::Lit { name, fields: inner } = &field.kind {
                if self.needs_stores(name, inner) {
                    let (inner, mut moves) = self.retain_guarded_literal_fields(inner, field_select);
                    stored.push((
                        field_name.clone(),
                        V {
                            kind: K::Lit { name: name.clone(), fields: inner },
                            ..field.clone()
                        },
                    ));
                    move_outs.append(&mut moves);
                    continue;
                }
            }
            stored.push((field_name.clone(), field.clone()));
        }
        (stored, move_outs)
    }

    pub(super) fn literal_stays_compound(&self, name: &str, fields: &[(String, V)]) -> bool {
        if self.order_differs(name, fields) {
            return false;
        }
        !fields.iter().any(|(_, field)| {
            field.ty.is_fixed_array() || (self.owns(&field.ty) && (matches!(field.kind, K::Cond { .. }) || moves_pointee(field)))
        })
    }

    pub(super) fn order_differs(&self, name: &str, fields: &[(String, V)]) -> bool {
        let Some(declared) = self.sema.table.struct_fields(name) else {
            return false;
        };
        let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
        let declared_written: Vec<&str> =
            declared.iter().map(|(field, _)| field.as_str()).filter(|field| written.contains(field)).collect();
        written != declared_written
    }

    /// True when a struct literal has no single C expression and is stored
    /// field by field.
    pub(super) fn needs_stores(&self, name: &str, fields: &[(String, V)]) -> bool {
        if self.order_differs(name, fields) {
            return true;
        }
        fields.iter().any(|(_, field)| {
            if field.ty.is_fixed_array() || (self.owns(&field.ty) && (matches!(field.kind, K::Cond { .. }) || moves_pointee(field))) {
                return true;
            }
            match &field.kind {
                K::Lit { name, fields } => self.needs_stores(name, fields),
                K::Cond { then_value, else_value, .. } => self.conditional_needs_stores(&field.ty, then_value, else_value),
                _ => false,
            }
        })
    }

    pub(super) fn conditional_needs_stores(&self, ty: &Ty, then_value: &V, else_value: &V) -> bool {
        if !matches!(ty.kind, TyKind::Struct(..)) {
            return false;
        }
        [then_value, else_value].into_iter().any(|arm| match &arm.kind {
            K::Lit { name, fields } => self.needs_stores(name, fields),
            K::Cond { then_value, else_value, .. } => self.conditional_needs_stores(ty, then_value, else_value),
            _ => false,
        })
    }

    // -- fixed-array literals ------------------------------------------------------

    pub(super) fn fixed_literal(&mut self, value: &V, guarded: bool) -> V {
        let fill_row = self.fill_rows.contains(&value.id);
        let mut leaves = Vec::new();
        fixed_leaves(value, &mut leaves);
        let binders = self.fixed_binders(&leaves, fill_row, !guarded);
        let mut position = 0;
        self.fixed_row(value, guarded, fill_row, &binders, &mut position)
    }

    pub(super) fn fixed_row(&mut self, value: &V, guarded: bool, fill_row: bool, binders: &[Vec<OperandClass>], position: &mut usize) -> V {
        let K::Arr { elements, fill } = &value.kind else {
            return self.materialize(value, guarded);
        };
        let elements = elements.iter().map(|element| self.fixed_part(element, guarded, fill_row, binders, position)).collect();
        let fill = fill.as_deref().map(|fill| Box::new(self.fixed_part(fill, guarded, fill_row, binders, position)));
        V {
            kind: K::Arr { elements, fill },
            ..value.clone()
        }
    }

    pub(super) fn fixed_part(&mut self, part: &V, guarded: bool, fill_row: bool, binders: &[Vec<OperandClass>], position: &mut usize) -> V {
        if is_fixed_literal(part) {
            return self.fixed_row(part, guarded, fill_row, binders, position);
        }
        let walked = self.materialize(part, guarded);
        let walked = if fill_row { self.prepare_fill(&walked, guarded) } else { walked };
        let later = binders.get(*position).cloned().unwrap_or_default();
        *position += 1;
        self.pin(walked, &later)
    }

    pub(super) fn fixed_binders(&self, leaves: &[&V], fill_row: bool, eager: bool) -> Vec<Vec<OperandClass>> {
        let mut binders = vec![Vec::new(); leaves.len()];
        let (mut later_unstable, mut later_effect) = (false, false);
        for position in (0..leaves.len()).rev() {
            if later_unstable {
                binders[position].push(OperandClass::Read);
            }
            if later_effect {
                binders[position].push(OperandClass::Effect);
            }
            let leaf = leaves[position];
            if self.needs_materialization(leaf) || (fill_row && fill_binds(leaf)) || (eager && emits_check(leaf)) {
                let class = self.classify(leaf);
                later_unstable |= class != OperandClass::Stable;
                later_effect |= class == OperandClass::Effect;
            }
        }
        binders
    }

    pub(super) fn fixed_needs_pins(&self, value: &V) -> bool {
        if !is_fixed_literal(value) || !self.fill_rows.contains(&value.id) {
            return false;
        }
        let mut leaves = Vec::new();
        fixed_leaves(value, &mut leaves);
        let binders = self.fixed_binders(&leaves, true, false);
        leaves
            .iter()
            .zip(&binders)
            .any(|(leaf, later)| pinned(self.classify(leaf), later) && self.pin_applies(leaf))
    }

    /// Prepares a walked fill value so no part runs once per element: a call
    /// binds, a condition and a run-time index store once.
    pub(super) fn prepare_fill(&mut self, value: &V, guarded: bool) -> V {
        match &value.kind {
            K::Cond {
                condition,
                then_value,
                else_value,
            } => {
                let condition = if matches!(condition.kind, K::Local(_)) {
                    (**condition).clone()
                } else {
                    self.bind(condition, SlotOrigin::Binding)
                };
                let then_value = self.prepare_fill(then_value, true);
                let else_value = self.prepare_fill(else_value, true);
                V {
                    kind: K::Cond {
                        condition: Box::new(condition),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                    ..value.clone()
                }
            }
            K::Index { base, index } => {
                let base = self.prepare_fill(base, guarded);
                let index = if pure(index) { (**index).clone() } else { self.bind(index, SlotOrigin::Binding) };
                V {
                    kind: K::Index { base: Box::new(base), index: Box::new(index) },
                    ..value.clone()
                }
            }
            K::Member { base, name } => V {
                kind: K::Member { base: Box::new(self.prepare_fill(base, guarded)), name: name.clone() },
                ..value.clone()
            },
            K::Call { .. } => self.bind(value, SlotOrigin::Binding),
            K::Arr { elements, fill } => {
                let elements = elements.iter().map(|element| self.prepare_fill(element, guarded)).collect();
                let fill = fill.as_deref().map(|fill| Box::new(self.prepare_fill(fill, guarded)));
                V {
                    kind: K::Arr { elements, fill },
                    ..value.clone()
                }
            }
            _ => value.clone(),
        }
    }
}
