//! The types of values and places in the active generic instance.
//!
//! A generic body records a projection of a type parameter as opaque. The
//! emitter picks a C form by the concrete type, so these queries substitute the
//! instance's types and walk the projections again. They write no C.

use clc_ir::ops::UnaryOp;
use clc_ir::graph::{Place, PlaceBase, Projection, Value, ValueKind};
use clc_ir::types::{Ty, TyKind};

use super::super::render::element_type;
use super::super::Emitter;

impl Emitter<'_> {
    /// The declared type of a place's root.
    ///
    /// A compiler temporary whose recorded type is still opaque resolves
    /// through the value that fills it, so a projected place rooted at such a
    /// temporary reads the instance's concrete type.
    pub(in crate::codegen) fn place_base_type(&self, base: &PlaceBase) -> Ty {
        match base {
            PlaceBase::Local(name) => self
                .function
                .and_then(|function| {
                    function.locals.iter().find(|local| &local.name == name)
                })
                .map(|local| local.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Param(name) => self
                .function
                .and_then(|function| {
                    function.params.iter().find(|param| &param.name == name)
                })
                .map(|param| param.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Global(id) => self
                .declarations
                .globals
                .get(id)
                .map(|global| global.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Temp(id) => {
                let recorded = self
                    .function
                    .and_then(|function| function.temps.get(*id as usize).cloned())
                    .unwrap_or_else(Ty::unknown);
                self.temp_type(*id, &recorded)
            }
            // The environment field carries its own captured type, so the
            // emitter spells a projected field without a site lookup.
            PlaceBase::EnvField { ty, .. } => ty.clone(),
            // The alias carries the type of the value the address points at.
            PlaceBase::DerefTemp { ty, .. } => ty.clone(),
        }
    }

    /// The type of a field selected from `base`, following a raw pointer.
    ///
    /// A generic struct declares its fields in terms of its type parameters, so
    /// the instance's type arguments are substituted into the declaration, and
    /// the enclosing generic context's substitution is applied on top. This
    /// keeps a projected field concrete (`Pair<i32>.first` is `i32`) so a later
    /// projection or index picks the right C type.
    pub(in crate::codegen) fn field_type(&self, base: &Ty, field: &str) -> Ty {
        match &base.kind {
            TyKind::Struct(..) => self
                .declarations
                .instance_field(base, field)
                .map(|declared| self.substitute(&declared))
                .unwrap_or_else(Ty::unknown),
            TyKind::Raw(inner) => self.field_type(inner, field),
            // A view's ABI members resolve through the shared rule, so a
            // substituted member read types for the store's conversion.
            _ => clc_ir::types::view_member_ty(base, field).unwrap_or_else(Ty::unknown),
        }
    }

    /// The type of a place after the active instance substitution.
    ///
    /// A place recorded in a generic body can still be opaque at the emission
    /// — a member of the element placeholder, for example — so the recorded
    /// type is resolved through the base and its projections exactly as the
    /// value resolver walks them. A store's drop decision must see the
    /// resolved type, or the owner it overwrites is never released.
    pub(in crate::codegen) fn resolved_place_ty(&self, place: &Place) -> Ty {
        let ty = self.substitute(&place.ty);
        if !ty.is_unknown() {
            return ty;
        }
        let mut current = self.substitute(&self.place_base_type(&place.base));
        for projection in &place.projections {
            if current.is_unknown() {
                return ty;
            }
            current = match projection {
                Projection::Field(field) => self.field_type(&current, field),
                Projection::Element(_) | Projection::ElementTemp(_) => element_type(&current),
            };
        }
        if current.is_unknown() {
            ty
        } else {
            current
        }
    }

    /// True when a text view's pointer member read reaches a raw destination.
    ///
    /// The member's C field is a `const u8 *` while its checked type is the
    /// plain `raw u8` such a destination holds, so C rejects the store as a
    /// discarded qualifier; the store spells the sanctioned cast instead. A
    /// slice's pointer member is already a mutable pointer, and a `cstring`
    /// destination keeps its own member conversion.
    pub(in crate::codegen) fn raw_text_view_pointer(&self, value: &Value, destination: &Ty) -> bool {
        if !matches!(self.substitute(destination).kind, TyKind::Raw(_)) {
            return false;
        }
        match &value.kind {
            ValueKind::Member { base, name } => {
                name == "ptr"
                    && matches!(
                        self.resolved_value_ty(base).kind,
                        TyKind::Str | TyKind::StaticStr
                    )
            }
            // The dotted spelling lowers to a place whose final projection is
            // the member read, so the type the projection selects from
            // decides the base, exactly as `place` walks it.
            ValueKind::Place(place) => {
                let Some((Projection::Field(name), rest)) = place.projections.split_last() else {
                    return false;
                };
                if name != "ptr" {
                    return false;
                }
                let mut current = self.substitute(&self.place_base_type(&place.base));
                for projection in rest {
                    if current.is_unknown() {
                        return false;
                    }
                    current = match projection {
                        Projection::Field(field) => self.field_type(&current, field),
                        Projection::Element(_) | Projection::ElementTemp(_) => {
                            element_type(&current)
                        }
                    };
                }
                matches!(current.kind, TyKind::Str | TyKind::StaticStr)
            }
            _ => false,
        }
    }

    /// The type of a value after instance substitution, following projections.
    ///
    /// A projection recorded in a generic body carries the opaque type: the
    /// field cannot be resolved until the instance's type arguments are known.
    /// The substituted base makes it concrete, so the projection resolves
    /// through the same field lookup `place` walks and the `len` fold sees the
    /// real type.
    pub(in crate::codegen) fn resolved_value_ty(&self, value: &Value) -> Ty {
        let ty = self.substitute(&value.ty);
        if !ty.is_unknown() {
            return ty;
        }
        match &value.kind {
            ValueKind::Member { base, name } => {
                let base_ty = self.resolved_value_ty(base);
                let field = self.field_type(&base_ty, name);
                if field.is_unknown() {
                    ty
                } else {
                    field
                }
            }
            // `T {}` in a generic body is recorded without a type: it is the
            // zero of what the instance has for `T`.
            ValueKind::StructLit { name, fields } if fields.is_empty() => self.subst.get(name).cloned().unwrap_or(ty),
            // A store target's pointer records the pointee type, which the
            // operand's projection chain carries. A generic declaration records
            // that type opaquely, so the address resolves through the element
            // or member the instance substitutes.
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => self.resolved_value_ty(operand),
            // A raw-deref read names its pointee, so a chain such as
            // `(*h.p).n` resolves the field type the division and index checks
            // need. A non-raw deref keeps the opaque type.
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand_ty = self.resolved_value_ty(operand);
                match operand_ty.kind {
                    TyKind::Raw(inner) => (*inner).clone(),
                    _ => ty,
                }
            }
            ValueKind::Index { base, .. } => {
                let base_ty = self.resolved_value_ty(base);
                let element = element_type(&base_ty);
                if element.is_unknown() {
                    ty
                } else {
                    element
                }
            }
            // A conditional selects one arm at run time, so the projection
            // resolves only when both arms name the same substituted type; a
            // mixed pair stays opaque and keeps the existing behavior.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                // A `null` arm carries the other arm's nullable type. The type
                // stage leaves the conditional opaque when the owning arm is
                // still a generic projection, so resolving the non-null arm
                // here gives the temporary the instance's concrete shape.
                if matches!(then_value.kind, ValueKind::Null)
                    || matches!(else_value.kind, ValueKind::Null)
                {
                    let other = if matches!(then_value.kind, ValueKind::Null) {
                        else_value
                    } else {
                        then_value
                    };
                    let mut other_ty = self.resolved_value_ty(other);
                    if !other_ty.is_unknown() {
                        other_ty.nullable = true;
                        return other_ty;
                    }
                    return ty;
                }
                let then_ty = self.resolved_value_ty(then_value);
                let else_ty = self.resolved_value_ty(else_value);
                if then_ty.is_unknown() || else_ty.is_unknown() {
                    ty
                } else if then_ty == else_ty {
                    then_ty
                } else if then_ty.kind == else_ty.kind {
                    // One arm may be the nullable spelling of the other's
                    // concrete type (`String` versus `String?`). The selected
                    // arm's value is exactly that type widened by the empty
                    // value, so the conditional takes the nullable spelling.
                    let mut merged = then_ty;
                    merged.nullable = merged.nullable || else_ty.nullable;
                    merged
                } else {
                    ty
                }
            }
            // A projected read carries the same opacity: the place's root
            // type is substituted and its projections walk as in `place`, so
            // `(*b).s` resolves through the instance.
            ValueKind::Place(place) => {
                let mut resolved = self.substitute(&self.place_base_type(&place.base));
                for projection in &place.projections {
                    resolved = match projection {
                        Projection::Field(field) => self.field_type(&resolved, field),
                        Projection::Element(_) | Projection::ElementTemp(_) => {
                            element_type(&resolved)
                        }
                    };
                }
                if resolved.is_unknown() {
                    ty
                } else {
                    resolved
                }
            }
            // A compiler temporary's recorded type can still be opaque when a
            // generic body created it for an unresolved value; the fill
            // resolves it, exactly as the place resolver resolves a projected
            // place.
            ValueKind::Temp(id) => self.temp_type(*id, &ty),
            _ => ty,
        }
    }

    /// True when a value carries the null literal's nullable-unknown shape.
    ///
    /// A compiler temporary records the opaque type its generic body wrote; the
    /// instance's fill resolves it, exactly as the declaration does. Judging
    /// the resolved type keeps a materialized `take` carrier from being written
    /// as the parameter's empty value just because the generic spelling was
    /// opaque and nullable.
    pub(in crate::codegen) fn is_null_shaped(&self, value: &Value) -> bool {
        clc_ir::types::is_null_shaped(&self.resolved_value_ty(value))
    }
}
