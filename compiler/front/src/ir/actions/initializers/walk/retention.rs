//! View retention of an initializer walk: a view binding keeps the storage
//! its value points into, so a value read through a fresh owned root keeps
//! only the read position, and a selected position of a literal keeps its
//! backing while an unselected one is released.

use super::super::{SlotKind, SlotOrigin};
use super::value::{rebind_root, reads_stable_storage, view_select, Select, K, V};
use super::Walker;
use crate::types::{Ty, TyKind};

impl Walker<'_> {

    /// At a view destination, a value read through members and elements of a
    /// fresh owned root keeps only the read position: the root binds so the
    /// initializer releases its other parts, and the read position is
    /// emptied after the store. A conditional binds each arm's root under the
    /// arm. Returns the value and the emptyings to record after the store.
    pub(super) fn retain_view_member_root(&mut self, value: &V, move_out: bool, guarded: bool) -> (V, Vec<(usize, String)>) {
        if !self.retain || value.moved {
            return (value.clone(), Vec::new());
        }
        if let K::Cond { then_value, else_value, .. } = &value.kind {
            if self.fresh_chain(then_value).is_none() && self.fresh_chain(else_value).is_none() {
                return (value.clone(), Vec::new());
            }
            let mut move_outs = Vec::new();
            for arm in [then_value, else_value] {
                if matches!(arm.kind, K::Cond { .. }) {
                    let (_, mut nested) = self.retain_view_member_root(arm, move_out, true);
                    move_outs.append(&mut nested);
                    continue;
                }
                if let Some((root, path)) = self.fresh_chain(arm) {
                    let saved = std::mem::replace(&mut self.retain, false);
                    let read = self.bind(&root, SlotOrigin::Residual);
                    self.retain = saved;
                    if let (K::Local(local), true) = (read.kind, move_out) {
                        move_outs.push((local, path));
                    }
                }
            }
            return (value.clone(), move_outs);
        }
        let prepared = self.materialize_containing_literal(value, guarded);
        let value = prepared.as_ref().unwrap_or(value);
        let (value, move_out) = self.retain_fresh_root(value, move_out);
        (value, move_out.into_iter().collect())
    }

    /// Stores the containing literal of a projection whose field is a literal
    /// already built in a slot, so its other fields keep their evaluation.
    pub(super) fn materialize_containing_literal(&mut self, value: &V, guarded: bool) -> Option<V> {
        let mut cursor = value;
        while let K::Member { base, .. } | K::Index { base, .. } = &cursor.kind {
            cursor = base;
        }
        let K::Lit { fields, .. } = &cursor.kind else {
            return None;
        };
        let inner = fields.iter().any(|(_, field)| matches!(field.kind, K::Local(local) if self.locals[local].literal));
        if !inner {
            return None;
        }
        let stored = self.store_literal(cursor, guarded, view_select(value));
        Some(rebind_root(value, stored))
    }

    /// The fresh owned root a projection chain reads and the read position
    /// below it.
    pub(super) fn fresh_chain(&self, value: &V) -> Option<(V, String)> {
        let mut steps: Vec<String> = Vec::new();
        let mut cursor = value;
        loop {
            match &cursor.kind {
                K::Member { base, name } => {
                    steps.push(format!(".{name}"));
                    cursor = base;
                }
                K::Index { base, index } => {
                    steps.push(match index.kind {
                        K::Scalar(Some(position)) => format!("[{position}]"),
                        _ => "[?]".to_owned(),
                    });
                    cursor = base;
                }
                _ => break,
            }
        }
        if let K::Lit { fields, .. } = &cursor.kind {
            if let Some(first) = steps.last() {
                if let Some(field) = first.strip_prefix('.') {
                    if let Some((_, field_value)) = fields.iter().find(|(name, _)| name == field) {
                        if matches!(field_value.kind, K::Local(local) if self.locals[local].literal) {
                            cursor = field_value;
                            steps.pop();
                        }
                    }
                }
            }
        }
        let bound_root = matches!(cursor.kind, K::Local(local) if self.locals[local].literal || self.locals[local].call);
        if steps.is_empty()
            || !(matches!(cursor.kind, K::Call { .. } | K::Lit { .. }) || bound_root)
            || !self.owns(&cursor.ty)
            || value.ty.is_fixed_array()
        {
            return None;
        }
        steps.reverse();
        Some((cursor.clone(), steps.concat()))
    }

    /// Binds a projection's fresh root and returns the emptying of the read
    /// position.
    pub(super) fn retain_fresh_root(&mut self, value: &V, move_out: bool) -> (V, Option<(usize, String)>) {
        let Some((root, path)) = self.fresh_chain(value) else {
            return (value.clone(), None);
        };
        let local = match root.kind {
            K::Local(local) => {
                self.register(local, SlotOrigin::Residual);
                local
            }
            _ => {
                let saved = std::mem::replace(&mut self.retain, false);
                let read = self.bind(&root, SlotOrigin::Residual);
                self.retain = saved;
                match read.kind {
                    K::Local(local) => local,
                    _ => return (value.clone(), None),
                }
            }
        };
        if let Some(slot) = self.locals[local].slot {
            if self.slots[slot].kind == SlotKind::Owned {
                self.slots[slot].origin = SlotOrigin::Residual;
            }
        }
        (value.clone(), move_out.then_some((local, path)))
    }

    /// Binds the fresh roots a view array field's elements read.
    pub(super) fn retain_view_array_field_elements(&mut self, field: &V, field_ty: &Ty, select: Select, guarded: bool) -> (V, Vec<(usize, String)>) {
        if !self.retain || field.moved {
            return (field.clone(), Vec::new());
        }
        let TyKind::Array { element, extents } = &field_ty.kind else {
            return (field.clone(), Vec::new());
        };
        let row_ty = (extents.len() > 1).then(|| Ty::array((**element).clone(), extents[1..].to_vec()));
        if row_ty.is_none() && !crate::borrow::is_view_like(element) {
            return (field.clone(), Vec::new());
        }
        let K::Arr { elements, fill } = &field.kind else {
            return (field.clone(), Vec::new());
        };
        let bind_fills = select != Select::Whole;
        let mut stored = Vec::new();
        let mut move_outs = Vec::new();
        for (index, element_value) in elements.iter().enumerate() {
            let element_select = select.index(index);
            let (value, mut moves) = if let (Some(row_ty), K::Arr { .. }) = (&row_ty, &element_value.kind) {
                self.retain_view_array_field_elements(element_value, row_ty, element_select, guarded)
            } else if bind_fills && matches!(element_value.kind, K::Call { .. }) {
                (self.bind_fill_root(element_value, element_select == Select::Unselected), Vec::new())
            } else if bind_fills
                && !self.owns(&element_value.ty)
                && !self.has_fresh_root(element_value)
                && !matches!(element_value.kind, K::Scalar(_) | K::Str | K::Null | K::Aggregate)
            {
                (self.bind(element_value, SlotOrigin::Binding), Vec::new())
            } else {
                self.retain_view_member_root(element_value, element_select != Select::Unselected, guarded)
            };
            stored.push(value);
            move_outs.append(&mut moves);
        }
        let fill = fill.as_deref().map(|fill| {
            let fill_select = select.fill(elements.len());
            if let (Some(row_ty), K::Arr { .. }) = (&row_ty, &fill.kind) {
                let (value, mut moves) = self.retain_view_array_field_elements(fill, row_ty, fill_select, guarded);
                move_outs.append(&mut moves);
                Box::new(value)
            } else if bind_fills {
                if matches!(fill.kind, K::Member { .. } | K::Index { .. }) {
                    let (value, mut moves) = self.retain_view_member_root(fill, fill_select != Select::Unselected, guarded);
                    move_outs.append(&mut moves);
                    Box::new(value)
                } else {
                    Box::new(self.bind_fill_root(fill, fill_select == Select::Unselected))
                }
            } else {
                Box::new(fill.clone())
            }
        });
        (
            V {
                kind: K::Arr { elements: stored, fill },
                ..field.clone()
            },
            move_outs,
        )
    }

    pub(super) fn has_fresh_root(&self, value: &V) -> bool {
        if self.fresh_chain(value).is_some() {
            return true;
        }
        match &value.kind {
            K::Cond { then_value, else_value, .. } => self.has_fresh_root(then_value) || self.has_fresh_root(else_value),
            _ => false,
        }
    }

    /// Binds a fill row's fresh call at its source position: a root the
    /// destination stores stays with the program, an unselected one is
    /// released by the initializer.
    pub(super) fn bind_fill_root(&mut self, fill: &V, register: bool) -> V {
        if !matches!(fill.kind, K::Call { .. }) || reads_stable_storage(fill) {
            return fill.clone();
        }
        let saved = std::mem::replace(&mut self.retain, !register);
        let read = self.bind(fill, SlotOrigin::Binding);
        self.retain = saved;
        read
    }

    /// At a view array destination, the fresh root a projection of the whole
    /// array reads is released by the initializer, while the elements keep
    /// reading what they name.
    pub(super) fn retain_view_array_fill_root(&mut self, value: &V) -> V {
        if !self.retain || self.owns(&value.ty.iterated_element()) {
            return value.clone();
        }
        let mut cursor = value;
        loop {
            match &cursor.kind {
                K::Member { base, .. } => cursor = base,
                K::Index { base, index } => {
                    if !matches!(index.kind, K::Scalar(Some(_))) {
                        return value.clone();
                    }
                    cursor = base;
                }
                _ => break,
            }
        }
        let prepared = match cursor.kind {
            K::Local(local) if self.locals[local].call => Some(local),
            _ => None,
        };
        if prepared.is_none() && !matches!(cursor.kind, K::Call { .. }) {
            return value.clone();
        }
        if !self.owns(&cursor.ty) {
            return value.clone();
        }
        if let Some(local) = prepared {
            self.register(local, SlotOrigin::Residual);
            return value.clone();
        }
        let saved = std::mem::replace(&mut self.retain, false);
        let root = self.bind(cursor, SlotOrigin::Residual);
        self.retain = saved;
        rebind_root(value, root)
    }

    /// Binds every fresh member root a view array's elements read.
    pub(super) fn retain_view_array_roots(&mut self, value: &V) -> Vec<(usize, String)> {
        if !self.retain || value.moved {
            return Vec::new();
        }
        match &value.kind {
            K::Arr { elements, fill } => {
                let mut move_outs = Vec::new();
                for element in elements.iter().chain(fill.as_deref()) {
                    let (_, move_out) = self.retain_fresh_root(element, true);
                    move_outs.extend(move_out);
                }
                move_outs
            }
            K::Cond { then_value, else_value, .. } => {
                let mut move_outs = self.retain_view_array_roots(then_value);
                move_outs.extend(self.retain_view_array_roots(else_value));
                move_outs
            }
            _ => Vec::new(),
        }
    }
}
