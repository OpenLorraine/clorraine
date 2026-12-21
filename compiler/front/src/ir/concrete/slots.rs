//! Concrete types of one body's slots and operands.
//!
//! The rules follow the C printer's: a recorded type is substituted first, and
//! only a type that stays opaque is resolved through its base, its
//! projections, or the value that fills it.

use std::collections::BTreeMap;

use super::{instance_key, Context};
use crate::ir::{Function, Place, PlaceBase, Projection, Statement, Terminator, Value, ValueKind, TemplatePart};
use crate::types::{self, Ty, TyKind};

/// The type resolution of one body under one set of bindings.
///
/// The rules follow the printer's: a recorded type is substituted first, and
/// only a type that stays opaque is resolved through its base, its
/// projections, or the value that fills it.
pub(crate) struct Slots<'a, 'b> {
    pub(crate) context: &'b Context<'a>,
    pub(crate) function: &'b Function,
    pub(crate) bindings: &'b BTreeMap<String, Ty>,
    pub(crate) key: Option<&'b str>,
    /// Opaque temporaries resolved from their first resolving fill.
    pub(crate) temps: BTreeMap<crate::ir::TempId, Ty>,
}

impl Slots<'_, '_> {
    /// Applies the bindings and tags closure types with the instance.
    pub(crate) fn substitute(&self, ty: &Ty) -> Ty {
        let substituted = types::substitute(ty, self.bindings);
        match self.key {
            Some(key) => self.tag_closures(substituted, key),
            None => substituted,
        }
    }

    /// Marks every closure type the instance specializes with its key, so a
    /// slot that holds a closure names the specialized callable.
    fn tag_closures(&self, mut ty: Ty, key: &str) -> Ty {
        match &mut ty.kind {
            TyKind::Closure(closure) => {
                if closure.instance.is_none() && self.specializes(closure.id, key) {
                    closure.instance = Some(key.to_owned());
                }
            }
            TyKind::Raw(inner) => **inner = self.tag_closures((**inner).clone(), key),
            TyKind::Array { element, .. } => {
                **element = self.tag_closures((**element).clone(), key);
            }
            TyKind::Struct(_, args) => {
                for arg in args {
                    *arg = self.tag_closures(arg.clone(), key);
                }
            }
            TyKind::Func(signature) => {
                for param in &mut signature.params {
                    param.ty = self.tag_closures(param.ty.clone(), key);
                }
                signature.returns = Box::new(self.tag_closures((*signature.returns).clone(), key));
            }
            _ => {}
        }
        ty
    }

    /// True when the lambda site is emitted for the instance named `key`.
    fn specializes(&self, site: usize, key: &str) -> bool {
        self.context
            .lifted
            .iter()
            .any(|specialization| specialization.site == site && instance_key(&specialization.args) == key)
    }

    /// The concrete type of one temporary.
    pub(crate) fn temp_type(&self, id: crate::ir::TempId) -> Ty {
        let recorded = self
            .function
            .temps
            .get(id as usize)
            .cloned()
            .unwrap_or_else(Ty::unknown);
        let substituted = self.substitute(&recorded);
        if !substituted.is_unknown() {
            return substituted;
        }
        self.temps.get(&id).cloned().unwrap_or(substituted)
    }

    /// Resolves the opaque temporaries from the values that fill them, in
    /// block and statement order; the first resolving fill decides.
    pub(super) fn resolve_temps(&mut self) {
        let function = self.function;
        for block in &function.blocks {
            for instr in &block.statements {
                match &instr.statement {
                    Statement::Assign { target, value } | Statement::Adopt { target, value } => {
                        let filled = self.value_type(value);
                        self.record_fill(target, filled);
                        self.collect_materialized(value);
                    }
                    Statement::Move { target, source } => {
                        let filled = self.place_type(source);
                        self.record_fill(target, filled);
                    }
                    Statement::StorePointer { pointer, value } => {
                        self.collect_materialized(pointer);
                        self.collect_materialized(value);
                    }
                    Statement::Call { args, receiver, .. } => {
                        for arg in args {
                            self.collect_materialized(arg);
                        }
                        if let Some(receiver) = receiver {
                            self.collect_materialized(receiver);
                        }
                    }
                    Statement::Discard { value } => self.collect_materialized(value),
                    Statement::Guards { checks } => {
                        for check in checks {
                            self.collect_materialized(check);
                        }
                    }
                    Statement::Check { operands, .. } => {
                        for operand in operands.values() {
                            self.collect_materialized(operand);
                        }
                    }
                    _ => {}
                }
            }
            match &block.terminator {
                Terminator::Branch { condition, .. } => self.collect_materialized(condition),
                Terminator::Switch { value, arms, .. } => {
                    self.collect_materialized(value);
                    for (label, _) in arms {
                        self.collect_materialized(label);
                    }
                }
                Terminator::Return {
                    value: Some(value), ..
                } => self.collect_materialized(value),
                _ => {}
            }
        }
    }

    /// Records one fill's type for an opaque temporary written whole.
    fn record_fill(&mut self, target: &Place, filled: Ty) {
        let PlaceBase::Temp(id) = &target.base else {
            return;
        };
        if !target.projections.is_empty()
            || !self.substitute(&target.ty).is_unknown()
            || filled.is_unknown()
        {
            return;
        }
        self.temps.entry(*id).or_insert(filled);
    }

    /// Resolves the temporaries a deferred materialization fills.
    fn collect_materialized(&mut self, value: &Value) {
        if let ValueKind::Materialize {
            temp: Some(temp),
            destination: None,
            value: inner,
            ..
        } = &value.kind
        {
            if self.substitute(&inner.ty).is_unknown() {
                let resolved = self.value_type(inner);
                if !resolved.is_unknown() {
                    self.temps.entry(*temp).or_insert(resolved);
                }
            }
        }
        match &value.kind {
            ValueKind::DiscardThen { effects, value } => {
                self.collect_materialized(effects);
                self.collect_materialized(value);
            }
            ValueKind::Member { base, .. } => self.collect_materialized(base),
            ValueKind::Index { base, index } => {
                self.collect_materialized(base);
                self.collect_materialized(index);
            }
            ValueKind::Unary { operand, .. } => self.collect_materialized(operand),
            ValueKind::Binary { left, right, .. } => {
                self.collect_materialized(left);
                self.collect_materialized(right);
            }
            ValueKind::Cast { value: inner, .. } => self.collect_materialized(inner),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_materialized(condition);
                self.collect_materialized(then_value);
                self.collect_materialized(else_value);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.collect_materialized(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_materialized(element);
                }
                if let Some(fill) = fill {
                    self.collect_materialized(fill);
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                for piece in pieces {
                    if let TemplatePart::Placeholder { value: inner, .. } = piece {
                        self.collect_materialized(inner);
                    }
                }
            }
            ValueKind::Call { args, receiver, .. } => {
                for arg in args {
                    self.collect_materialized(arg);
                }
                if let Some(receiver) = receiver {
                    self.collect_materialized(receiver);
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.collect_materialized(capture);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.collect_materialized(callable);
                for arg in args {
                    self.collect_materialized(arg);
                }
            }
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.collect_materialized(arg);
                }
            }
            ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => self.collect_materialized(inner),
            ValueKind::RawView { pointer, length, .. } => {
                self.collect_materialized(pointer);
                self.collect_materialized(length);
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                self.collect_materialized(source);
                self.collect_materialized(lo);
                self.collect_materialized(hi);
            }
            ValueKind::IsNaN(inner) => self.collect_materialized(inner),
            ValueKind::Materialize { value: inner, .. } => self.collect_materialized(inner),
            ValueKind::SizeOf(_)
            | ValueKind::OffsetOf { .. }
            | ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => {}
        }
    }

    /// The declared type of a place's root, before substitution.
    fn base_type(&self, base: &PlaceBase) -> Ty {
        match base {
            PlaceBase::Local(name) => self
                .function
                .locals
                .iter()
                .find(|local| &local.name == name)
                .map(|local| local.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Param(name) => self
                .function
                .params
                .iter()
                .find(|param| &param.name == name)
                .map(|param| param.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Global(id) => self
                .context
                .types
                .global(&id.module, &id.name)
                .cloned()
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Temp(id) => self.temp_type(*id),
            PlaceBase::EnvField { ty, .. } | PlaceBase::DerefTemp { ty, .. } => ty.clone(),
        }
    }

    /// The type a named field selects from `base`, through a raw pointer.
    fn field_type(&self, base: &Ty, field: &str) -> Ty {
        match &base.kind {
            TyKind::Struct(..) => self
                .context
                .types
                .instance_field(base, field)
                .map(|declared| self.substitute(&declared))
                .unwrap_or_else(Ty::unknown),
            TyKind::Raw(inner) => self.field_type(inner, field),
            _ => types::view_member_ty(base, field).unwrap_or_else(Ty::unknown),
        }
    }

    /// The type one projection selects from `current`.
    fn project(&self, current: &Ty, projection: &Projection) -> Ty {
        match projection {
            Projection::Field(field) => self.field_type(current, field),
            Projection::Element(_) | Projection::ElementTemp(_) => types::index_element(current),
        }
    }

    /// The concrete type of a place, resolved through its root and
    /// projections when the recorded type is opaque.
    pub(crate) fn place_type(&self, place: &Place) -> Ty {
        let ty = self.substitute(&place.ty);
        if !ty.is_unknown() {
            return ty;
        }
        let mut current = self.substitute(&self.base_type(&place.base));
        for projection in &place.projections {
            if current.is_unknown() {
                return ty;
            }
            current = self.project(&current, projection);
        }
        if current.is_unknown() {
            ty
        } else {
            current
        }
    }

    /// The concrete type of a value, resolved through its projections when
    /// the recorded type is opaque.
    pub(crate) fn value_type(&self, value: &Value) -> Ty {
        let ty = self.substitute(&value.ty);
        if !ty.is_unknown() {
            return ty;
        }
        let known = |resolved: Ty| if resolved.is_unknown() { ty.clone() } else { resolved };
        match &value.kind {
            ValueKind::Member { base, name } => known(self.field_type(&self.value_type(base), name)),
            ValueKind::Unary {
                op: crate::ast::UnaryOp::AddressOf,
                operand,
            } => self.value_type(operand),
            ValueKind::Unary {
                op: crate::ast::UnaryOp::Deref,
                operand,
            } => match self.value_type(operand).kind {
                TyKind::Raw(inner) => (*inner).clone(),
                _ => ty,
            },
            ValueKind::Index { base, .. } => known(types::index_element(&self.value_type(base))),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.conditional_type(then_value, else_value, ty.clone()),
            ValueKind::Place(place) => {
                let mut resolved = self.substitute(&self.base_type(&place.base));
                for projection in &place.projections {
                    resolved = self.project(&resolved, projection);
                }
                known(resolved)
            }
            ValueKind::Temp(id) => self.temp_type(*id),
            ValueKind::Call { callee, type_args, args, .. } => {
                known(self.call_return_type(callee, type_args, args))
            }
            ValueKind::Materialize {
                destination: Some(place),
                ..
            } => self.substitute(&place.ty),
            ValueKind::Materialize {
                temp: Some(temp), ..
            } => self.temp_type(*temp),
            _ => ty,
        }
    }

    /// The concrete return type of a call whose recorded type stays opaque.
    ///
    /// Generic calls in a shared body may record a type argument that still
    /// names the callee's parameter; the call's argument types at this
    /// instance infer the concrete instance and its declared return type.
    fn call_return_type(&self, callee: &str, type_args: &[Ty], args: &[Value]) -> Ty {
        let Some(loaded) = self.context.loaded else {
            return Ty::unknown();
        };
        let Some((module, decl)) = super::resolve_callee(loaded, &self.function.module, callee)
        else {
            return Ty::unknown();
        };
        let declared: Vec<String> = decl.type_params.iter().map(|param| param.name.clone()).collect();
        let parameters: Vec<Ty> = decl
            .params
            .iter()
            .map(|param| {
                types::resolve_ty_folded(
                    &param.ty,
                    &declared,
                    self.context.types,
                    module,
                    loaded,
                )
            })
            .collect();
        let arg_types: Vec<Ty> = args.iter().map(|arg| self.value_type(arg)).collect();
        let bindings: Vec<Ty> = if declared.is_empty() {
            Vec::new()
        } else if let Some(inferred) =
            crate::sema::call::infer_type_args(&declared, &parameters, &arg_types)
        {
            inferred
        } else if type_args.len() == declared.len() {
            type_args.iter().map(|ty| self.substitute(ty)).collect()
        } else {
            return Ty::unknown();
        };
        let returns = types::resolve_ty_folded(
            &decl.returns,
            &declared,
            self.context.types,
            module,
            loaded,
        );
        let map: BTreeMap<String, Ty> = declared.into_iter().zip(bindings).collect();
        types::substitute(&returns, &map)
    }

    /// The type a conditional selects: a `null` arm takes the other arm's
    /// nullable type, two equal arms their type, and an arm that is the
    /// nullable spelling of the other the nullable type.
    fn conditional_type(&self, then_value: &Value, else_value: &Value, opaque: Ty) -> Ty {
        let then_null = matches!(then_value.kind, ValueKind::Null);
        if then_null || matches!(else_value.kind, ValueKind::Null) {
            let other = if then_null { else_value } else { then_value };
            let mut other_ty = self.value_type(other);
            if other_ty.is_unknown() {
                return opaque;
            }
            other_ty.nullable = true;
            return other_ty;
        }
        let then_ty = self.value_type(then_value);
        let else_ty = self.value_type(else_value);
        if then_ty.is_unknown() || else_ty.is_unknown() {
            opaque
        } else if then_ty == else_ty {
            then_ty
        } else if then_ty.kind == else_ty.kind {
            let mut merged = then_ty;
            merged.nullable = merged.nullable || else_ty.nullable;
            merged
        } else {
            opaque
        }
    }
}
