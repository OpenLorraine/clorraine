//! Constant array templates, global array fills and filled arrays.

use std::collections::BTreeSet;

use clc_front::backend::ast::ScalarType;
use clc_front::backend::ir::{
    Place, PlaceBase, Value, ValueKind,
};
use clc_front::backend::profile::Profile;
use clc_front::backend::types::{Ty, TyKind};

use super::super::types::declarator;
use super::super::Emitter;

use super::init_helpers::{collect_fill_rows, fill_element_value, guard_free_constant, init_operand_is_pure, rebuilt, stored_init_read_name};

impl<'a> Emitter<'a> {
    /// Emits a module-level constant scalar array as one read-only template
    /// plus a copy, when the shape is eligible.
    ///
    /// The target remains the writable global; the copy runs at the same init
    /// position as the stores it replaces, so the init order and any later
    /// mutation are unchanged. Every other shape returns false and keeps the
    /// existing fill path.
    pub(super) fn emit_constant_array_template(
        &mut self,
        target: &str,
        ty: &Ty,
        value: &Value,
        volatile: bool,
    ) -> bool {
        let Some(name) =
            self.emit_constant_array_template_data(ty, value, volatile, &BTreeSet::new())
        else {
            return false;
        };
        self.push(&format!("    memcpy({target}, {name}, sizeof({target}));"));
        true
    }

    /// Emits the read-only data for an eligible constant scalar array and
    /// returns its C name.
    ///
    /// The shape is deliberately narrow: one fixed extent, a 2- or 4-byte
    /// scalar leaf, a complete explicit list of guard-free constant values,
    /// at least 16 elements and 64 bytes, and a non-volatile binding on a
    /// non-freestanding profile. A 1-byte leaf keeps the stores because the
    /// measured template costs more instructions than GCC's packed byte
    /// stores. The declaration is a block-scope `static const`, so the same
    /// helper serves a module initializer and a function-local table; the
    /// caller copies the bytes into the writable destination.
    ///
    /// `local_taken` names the C spellings of the current function's locals
    /// and parameters. A function-local template shares their scope, so its
    /// name must also avoid them; the module path passes an empty set because
    /// no user local is in scope in an init function.
    ///
    /// Every other shape returns `None` and keeps the existing store path.
    pub(in crate::codegen) fn emit_constant_array_template_data(
        &mut self,
        ty: &Ty,
        value: &Value,
        volatile: bool,
        local_taken: &BTreeSet<String>,
    ) -> Option<String> {
        if volatile || matches!(self.profile, Profile::Freestanding) {
            return None;
        }
        let TyKind::Array { element, extents } = &ty.kind else {
            return None;
        };
        if extents.len() != 1 {
            return None;
        }
        let extent = extents[0]?;
        if extent < 16 {
            return None;
        }
        let element_ty = element.as_ref();
        if !matches!(
            element_ty.kind,
            TyKind::Scalar(
                ScalarType::I16
                    | ScalarType::I32
                    | ScalarType::U16
                    | ScalarType::U32
                    | ScalarType::Usize
                    | ScalarType::Isize
            )
        ) {
            return None;
        }
        let element_size = self.types.size_of(element_ty)?;
        let bytes = extent.checked_mul(element_size)?;
        if bytes < 64 {
            return None;
        }
        let ValueKind::ArrayLit {
            elements,
            fill: None,
        } = &value.kind
        else {
            return None;
        };
        if elements.len() != extent {
            return None;
        }
        if !elements.iter().all(|element| {
            guard_free_constant(element) && super::super::expr::constant_integer(element).is_some()
        }) {
            return None;
        }
        // A user `ffi` declaration is a literal C symbol, and a block-scope
        // template with the same spelling would shadow it inside a function.
        // Advance the counter until the reserved prefix is free.
        let mut name = format!("__cl_ctmpl_{}", self.init_templates);
        while self.is_taken_symbol(&name) || local_taken.contains(&name) {
            self.init_templates += 1;
            name = format!("__cl_ctmpl_{}", self.init_templates);
        }
        self.init_templates += 1;
        let array_ty = Ty::array(element.as_ref().clone(), vec![Some(extent)]);
        let declaration = declarator(&array_ty, &name, self.types);
        let values: Vec<String> = elements
            .iter()
            .map(|element| self.store_text(element, element_ty))
            .collect();
        self.push(&format!("    static const {declaration} = {{"));
        for row in values.chunks(8) {
            self.push(&format!("        {},", row.join(", ")));
        }
        self.push("    };");
        Some(name)
    }

    /// Fills a fixed-array global element-wise.
    ///
    /// An array value has no C assignment form, so the init function writes
    /// one element per statement, in declaration order. A nested array
    /// recurses one extent per level; a literal's fill covers the elements its
    /// list omits, and an omitted trailing element keeps the zero state the
    /// global declaration starts from. A place value is copied element-wise
    /// from its rendered base, and a conditional value reads its chosen arm
    /// per element from a condition the preparation stored exactly once.
    pub(super) fn emit_global_array_fill(&mut self, target: &str, ty: &Ty, value: &Value) {
        // A view array of fresh members retains each member while its root's
        // remaining fields release: a projection over a fresh owning root
        // binds that root first, and every element's root binds into an init
        // local, with the read positions emptied after the fills.
        // Prepare the value first: every condition and run-time index becomes
        // an init local before retention records a move-out. Retaining first
        // would copy the raw index expression into the move-out and evaluate it
        // a second time there.
        let prepared = self.prepare_fill_value(value, None);
        let prepared = self.retain_view_array_fill_root(&prepared);
        let (prepared, move_outs) = self.retain_view_array_roots(&prepared);
        // The preparation emitted the fill operand guards at its source
        // position. The element stores must not repeat them once per element;
        // the flag is restored so a later statement fill still guards itself.
        let saved_fill_guards = self.init_fill_guards_emitted;
        self.init_fill_guards_emitted = true;
        self.emit_filled_array(target, ty, &prepared);
        self.init_fill_guards_emitted = saved_fill_guards;
        for move_out in move_outs {
            self.push_init_move_out(&move_out);
        }
    }

    /// Binds the fresh root under a retained fixed-array view fill.
    ///
    /// A fixed-array view destination keeps every element's storage, but the
    /// elements of a member projection read the root's own field: the root
    /// binds with its release registered, so its remaining owning fields free
    /// at the initializer's end while the element views keep reading what they
    /// name. Only a position whose elements own nothing binds this way — an
    /// owning element would be freed while the destination still reads it —
    /// and a value that is not a projection over a fresh owning call keeps its
    /// form.
    pub(super) fn retain_view_array_fill_root(&mut self, value: &Value) -> Value {
        if !self.init_retain_owners {
            return value.clone();
        }
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, .. } => cursor = base,
                ValueKind::Index { base, index } => {
                    if !matches!(index.kind, ValueKind::Int(_)) {
                        return value.clone();
                    }
                    cursor = base;
                }
                _ => break,
            }
        }
        // The preparation pass may already have bound the root call into an
        // init local. The retention must register that local; reading it as a
        // place and binding it again is impossible (C cannot assign an array),
        // and skipping it would free no residual owning fields.
        let prepared_root = match &cursor.kind {
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_call_locals.contains(name) => Some(name.clone()),
            _ => None,
        };
        if prepared_root.is_none()
            && !matches!(cursor.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. })
        {
            return value.clone();
        }
        if !self.init_takes_over(cursor) {
            return value.clone();
        }
        if let Some(name) = prepared_root {
            if !self.init_owners.iter().any(|(owner, _, _)| owner == &name) {
                self.register_init_owner(name, cursor.ty.clone());
            }
            return value.clone();
        }
        let zero = self.empty_state(&cursor.ty);
        let retaining = std::mem::replace(&mut self.init_retain_owners, false);
        let (_, root) = self.materialize_init_local(cursor, None, &zero);
        self.init_retain_owners = retaining;
        Self::rebind_projection_root(value, root)
    }

    /// Writes the prepared element stores of a filled array.
    pub(super) fn emit_filled_array(&mut self, target: &str, ty: &Ty, value: &Value) {
        let TyKind::Array { element, extents } = &ty.kind else {
            return;
        };
        let Some(Some(extent)) = extents.first() else {
            return;
        };
        let row_ty = if extents.len() > 1 {
            Ty::array((**element).clone(), extents[1..].to_vec())
        } else {
            (**element).clone()
        };
        for index in 0..*extent {
            let sub_target = format!("{target}[{index}]");
            let Some(element_value) = fill_element_value(value, index, &row_ty) else {
                continue;
            };
            if row_ty.is_fixed_array() {
                self.emit_filled_array(&sub_target, &row_ty, &element_value);
                continue;
            }
            if !self.init_fill_guards_emitted {
                self.emit_guards(&element_value);
            }
            let text = self.store_text(&element_value, &row_ty);
            self.push(&format!("    {sub_target} = {text};"));
        }
    }

    /// Prepares a fill value so no sub-expression runs more than once.
    ///
    /// The materializing walk runs first, in source order: a call that needs a
    /// place is bound, an impure operand stores, and a lazily evaluated
    /// position keeps its stores under its own guard. Then a conditional's
    /// condition runs exactly once, before the element stores, and a nested
    /// condition or run-time index runs only when its enclosing arm is chosen,
    /// so the prepared value reads an init local per stored operand and each
    /// local's assignment carries its enclosing guard. Every other form is
    /// safe to render per element.
    pub(super) fn prepare_fill_value(&mut self, value: &Value, guard: Option<&str>) -> Value {
        // The literals this fill binds element by element walk their elements
        // in source order with the bindings at their own positions.
        let outer = std::mem::take(&mut self.init_fill_rows);
        collect_fill_rows(value, &mut self.init_fill_rows);
        let walked = self.materialize_init_value(value, guard);
        self.init_fill_rows = outer;
        self.prepare_walked_fill_value(&walked, guard)
    }

    /// Applies the fill discipline to a value the walk already prepared.
    ///
    /// The walk owns the binds and the single-evaluation stores, so this pass
    /// only adds what the element stores need from an already-walked value:
    /// a conditional's condition stored once for all element reads, and a
    /// call bound into a place so no element re-evaluates it. A traversal
    /// that would re-run the walk would emit its guards a second time.
    pub(super) fn prepare_walked_fill_value(&mut self, value: &Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                // The walk left the condition alone unless an arm needed it;
                // when it did store the condition, that read is the branch
                // guard, so the element stores and the arms share one
                // evaluation.
                let (local_name, local) = match stored_init_read_name(condition) {
                    Some(name) => (name, (**condition).clone()),
                    None => {
                        let zero = self.empty_state(&condition.ty);
                        self.materialize_init_local(condition, guard, &zero)
                    }
                };
                let then_guard = match guard {
                    Some(enclosing) => format!("{enclosing} && {local_name}"),
                    None => local_name.clone(),
                };
                let else_guard = match guard {
                    Some(enclosing) => format!("{enclosing} && !{local_name}"),
                    None => format!("!{local_name}"),
                };
                let then_value = self.prepare_walked_fill_value(then_value, Some(&then_guard));
                let else_value = self.prepare_walked_fill_value(else_value, Some(&else_guard));
                rebuilt(
                    value,
                    ValueKind::Conditional {
                        condition: Box::new(local),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.prepare_walked_fill_value(base, guard);
                // The walk stored an impure index; a form it left in place is
                // safe to read per element, so it keeps its spelling.
                let index = if init_operand_is_pure(index) {
                    (**index).clone()
                } else {
                    let (_, local) = self.materialize_init_local(index, guard, "0");
                    local
                };
                rebuilt(
                    value,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => rebuilt(
                value,
                ValueKind::Member {
                    base: Box::new(self.prepare_walked_fill_value(base, guard)),
                    name: name.clone(),
                },
            ),
            // A call has no place form, so the fill binds it into an init
            // local: a fixed-array result writes through the local as its
            // hidden destination, and any other result assigns into it.
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => {
                let value = self.prepare_call_arguments(value, guard);
                let zero = self.empty_state(&value.ty);
                let (_, local) = self.materialize_init_local(&value, guard, &zero);
                local
            }
            // An element of a literal is read once per element store, so a
            // condition or run-time index inside it is prepared under the same
            // guard the stores carry; a nested row recurses.
            ValueKind::ArrayLit { elements, fill } => rebuilt(
                value,
                ValueKind::ArrayLit {
                    elements: elements
                        .iter()
                        .map(|element| self.prepare_walked_fill_value(element, guard))
                        .collect(),
                    fill: fill
                        .as_deref()
                        .map(|fill| Box::new(self.prepare_walked_fill_value(fill, guard))),
                },
            ),
            _ => value.clone(),
        }
    }

}
