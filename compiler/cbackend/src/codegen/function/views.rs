//! View guards, widening and text stores.


use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::super::types::is_struct_view;
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// True when a possibly-null owned handle reaches a view destination.
    ///
    /// The view constructor dereferences the handle, so a null one must select
    /// the destination's empty view instead of widening: the guard applies
    /// exactly where the value can be null and the destination is a view.
    pub(in crate::codegen) fn needs_view_guard(&self, value_ty: &Ty, target: &Ty) -> bool {
        let value_ty = self.substitute(value_ty);
        value_ty.nullable
            && is_struct_view(&self.substitute(target))
            && matches!(&value_ty.kind, TyKind::Handle(name) if name == "String")
    }

    /// True when re-reading a value reads storage that already exists.
    ///
    /// A place, a statement temporary, and a deferred materialization all name
    /// storage the program already holds, and a field or element of one reads
    /// that storage again. A field or element of a fresh call or closure
    /// result re-runs the call on every read, so a guard that reads it twice
    /// would evaluate the call twice and keep the first result; a conditional
    /// re-reads the arm it selected, so it is stable exactly when every
    /// reachable arm is.
    pub(in crate::codegen) fn reads_stable_storage(&self, value: &Value) -> bool {
        match &value.kind {
            // The null literal re-reads nothing, so testing it twice costs
            // nothing and cannot change its value.
            ValueKind::Null => true,
            ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.reads_stable_storage(base)
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.reads_stable_storage(then_value) && self.reads_stable_storage(else_value)
            }
            _ => false,
        }
    }

    /// Renders a nullable owned handle at a view destination under its guard.
    ///
    /// The view constructor would dereference a null handle, so a source that
    /// can be null tests it first and selects the destination's empty view:
    /// `(handle ? cl_string_view(handle) : cl_zero_ClStr())`. The test reads
    /// the source twice, so only a stable source spells it; a source that
    /// reads a fresh value — a call, or a field of one — binds to a temporary
    /// before the store instead. Every other source keeps the plain widening.
    /// A flat store already emitted the source's operand guards as statements,
    /// so the test reads the plain place; a caller with no statement position
    /// for them calls [`Self::guarded_view_widening_inline`] instead.
    pub(in crate::codegen) fn guarded_view_widening(
        &self,
        value: &Value,
        value_ty: &Ty,
        target: &Ty,
    ) -> Option<String> {
        self.widening_with_guards(value, value_ty, target, false)
    }

    /// Renders the same guard with the source's operand guards inline.
    ///
    /// A conditional arm and a call argument are evaluated inside an
    /// expression, so they have no statement position for the source's
    /// materialize fill or traps: the guard carries them once, ahead of the
    /// test. A flat store's caller already emitted them as statements.
    pub(in crate::codegen) fn guarded_view_widening_inline(
        &self,
        value: &Value,
        value_ty: &Ty,
        target: &Ty,
    ) -> Option<String> {
        self.widening_with_guards(value, value_ty, target, true)
    }

    /// Renders the guarded view widening, optionally with the guards inline.
    ///
    /// `value_ty` is the source type after the active instance substitution:
    /// a generic body records the member read as opaque, so the caller
    /// resolves it before the nullness decision.
    pub(in crate::codegen) fn widening_with_guards(
        &self,
        value: &Value,
        value_ty: &Ty,
        target: &Ty,
        inline_guards: bool,
    ) -> Option<String> {
        if !self.reads_stable_storage(value) || !self.needs_view_guard(value_ty, target) {
            return None;
        }
        let (text, guards) = self.guarded_parts(value);
        let guarded = format!(
            "({text} ? cl_string_view({text}) : {})",
            self.null_value(target)
        );
        Some(if inline_guards && !guards.is_empty() {
            format!("(({}), {guarded})", guards.join(", "))
        } else {
            guarded
        })
    }

    /// Renders a value for a store into a target of type `ty`.
    ///
    /// An owned `String` widens implicitly to the `str` view the target holds,
    /// through the same shim view the call-argument widening uses, and a
    /// view's pointer member converts to the `cstring` the target declares.
    /// Every other store renders the value directly.
    pub(in crate::codegen) fn store_text(&self, value: &Value, ty: &Ty) -> String {
        // A null literal is typed by its destination, and a struct-typed view
        // destination needs its zero struct rather than a null pointer.
        if matches!(value.kind, ValueKind::Null) {
            return self.null_value(ty);
        }
        // A conditional at a null-capable destination renders per arm: each
        // arm keeps its own nullness (an owned arm widens to the view, a null
        // arm carries the destination's empty value). A conditional whose
        // arms are all null carries the null literal's unknown type, so its
        // empty spelling must come from the destination; and rendering an
        // owned arm as one value and widening the whole conditional after
        // would construct a view over whichever arm ran, including the null
        // one.
        if matches!(value.kind, ValueKind::Conditional { .. })
            && self.carries_null_value(ty)
        {
            return self.conditional_arm(value, ty);
        }
        // A local inferred from `null` carries the null literal's shape, so it
        // lowers to the destination's empty value too. A conditional renders
        // per arm (its own path above), and a copy whose destination still is
        // the shape keeps the value's own rendering.
        if self.is_null_shaped(value)
            && !matches!(value.kind, ValueKind::Conditional { .. })
            && !clc_front::backend::types::is_null_shaped(&self.substitute(ty))
            && self.carries_null_value(ty)
        {
            let empty = self.null_value(ty);
            // A value that is not the literal's own carry — a lambda call
            // whose inferred return is the shape, for example — still
            // computes something: it runs first, and the result is the
            // destination's empty value. A conditional renders per arm
            // instead, so it keeps its own path.
            if self.carries_null_shape(value) {
                return empty;
            }
            return format!("({}, {empty})", self.value(value));
        }
        // The store's source type decides the view widening. A generic body
        // records an opaque member read, so the instance substitution resolves
        // the member through its base before the destination's conversion is
        // applied, exactly as the concrete spelling does.
        let value_ty = self.resolved_value_ty(value);
        // A possibly-null handle keeps its nullness through the widening: a
        // view constructed over the null handle would dereference it, so the
        // null guard selects the destination's empty view instead. The guard
        // reads the source twice, so only a place-rooted source spells it; a
        // fresh call root binds into an owner before a view store, and every
        // other value keeps the plain constructor.
        if let Some(guarded) = self.guarded_view_widening(value, &value_ty, ty) {
            return guarded;
        }
        let text = self.value(value);
        let text = self.widen_text_view(text, &value_ty, ty);
        // A view's pointer member is a `const u8 *` in the C while a
        // `cstring` destination is a `char *`: the store spells the
        // conversion the declaration expects. The member's own checked type
        // (a byte pointer) selects the conversion, so every byte pointer
        // reaching a `cstring` destination converts.
        if matches!(ty.kind, TyKind::CString)
            && matches!(self.resolved_value_ty(value).kind, TyKind::Raw(_))
        {
            return format!("(char *)({text})");
        }
        // A text view's pointer member is a `const u8 *` in the C while a
        // raw destination is a mutable byte pointer: the store spells the
        // sanctioned cast exactly as the `cstring` conversion does.
        if self.raw_text_view_pointer(value, ty) {
            return format!("(u8 *)({text})");
        }
        text
    }

    /// Wraps a rendered owned `String` in the shim view constructor.
    ///
    /// An owned `String` widens implicitly to the `str` view in a value
    /// position, and the C spells the widening through the shim view. A store
    /// and a conditional arm both need the wrapper: one C `?:` must carry one
    /// type in both arms, so the owned arm takes the same shape the store
    /// spells.
    pub(in crate::codegen) fn widen_text_view(&self, text: String, value_ty: &Ty, target: &Ty) -> String {
        if matches!(target.kind, TyKind::Str | TyKind::StaticStr)
            && matches!(&value_ty.kind, TyKind::Handle(name) if name == "String")
        {
            return format!("cl_string_view({text})");
        }
        text
    }

}
