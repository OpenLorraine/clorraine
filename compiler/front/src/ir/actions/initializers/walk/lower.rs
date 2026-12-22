//! Lowering an initializer expression to the value its walk evaluates.
//!
//! Each fresh owned value gets its slot here: one a callee takes is adopted,
//! one moved into an aggregate inside a taken argument is adopted with it,
//! one lent inside a taken argument has no owner, and every other one is
//! kept until a step of the walk takes it over.

use super::super::{InitSlot, SlotId, SlotKind, SlotOrigin};
use super::value::{intrinsic_name, At, Role, K, V};
use super::Walker;
use crate::ast::{Expr, ExprKind, IntrinsicArg, TemplatePiece};
use crate::ops::Mode;
use crate::own::OperandClass;
use crate::span::Span;
use crate::types::{Ty, TyKind};

impl Walker<'_> {

    pub(super) fn ty_of(&self, expr: &Expr) -> Ty {
        super::super::expr_type(self.sema, expr)
    }

    pub(super) fn owns(&self, ty: &Ty) -> bool {
        super::super::owns(self.sema, ty)
    }

    pub(super) fn node(&mut self, kind: K, ty: Ty, expr: Option<&Expr>) -> V {
        let at = expr.and_then(|expr| {
            self.numbers
                .get(&(expr as *const Expr as usize))
                .map(|occurrence| At { occurrence: *occurrence, span: expr.span })
        });
        self.next_id += 1;
        V { kind, ty, at, slot: None, moved: false, id: self.next_id }
    }

    /// Lowers an initializer expression to the value the init function
    /// evaluates, giving each fresh owned value its slot: one a callee takes
    /// is adopted, one moved into an aggregate inside a taken argument is
    /// adopted with it, one lent inside a taken argument has no owner, and
    /// every other one is kept until a step of the walk takes it over.
    pub(super) fn lower(&mut self, expr: &Expr, role: Role) -> V {
        let ty = self.ty_of(expr);
        let kind = match &expr.kind {
            ExprKind::Unsafe(inner) => return self.lower(inner, role),
            ExprKind::Int(value, _) => K::Scalar(Some(*value as i128)),
            ExprKind::Float(_) | ExprKind::Char(_) | ExprKind::Bool(_) => K::Scalar(None),
            ExprKind::Null => K::Null,
            ExprKind::Str(_) => K::Str,
            ExprKind::Name(name) => match crate::init_graph::resolve_name_global(self.loaded, self.module, name) {
                Some(global) => K::Global(self.global_class(&global.module, &global.name, false)),
                None => K::Path,
            },
            ExprKind::Qualified(name) => match crate::init_graph::resolve_global(self.loaded, self.module, name) {
                Some(global) => K::Global(self.global_class(&global.module, &global.name, !global.fields.is_empty())),
                None => K::Path,
            },
            ExprKind::Lambda { .. } => K::Path,
            ExprKind::Member { base, name } => K::Member { base: Box::new(self.lower(base, Role::Residual)), name: name.clone() },
            ExprKind::Index { base, index } => K::Index {
                base: Box::new(self.lower(base, Role::Residual)),
                index: Box::new(self.lower(index, Role::Value)),
            },
            ExprKind::Unary { op, operand } => K::Unary { op: *op, operand: Box::new(self.lower(operand, Role::Value)) },
            ExprKind::Binary { op, left, right } => K::Binary {
                op: *op,
                left: Box::new(self.lower(left, Role::Value)),
                right: Box::new(self.lower(right, Role::Value)),
            },
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => K::Cast { inner: Box::new(self.lower(value, Role::Value)) },
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => K::Cond {
                condition: Box::new(self.lower(condition, Role::Value)),
                then_value: Box::new(self.lower(then_value, role)),
                else_value: Box::new(self.lower(else_value, role)),
            },
            ExprKind::StructLiteral { name, fields, .. } => K::Lit {
                name: name.segments.last().cloned().unwrap_or_default(),
                fields: fields
                    .iter()
                    .map(|field| {
                        let owned = self.owns(&self.ty_of(&field.value));
                        let role = role.part(owned);
                        (field.name.clone(), self.lower(&field.value, role))
                    })
                    .collect(),
            },
            ExprKind::ArrayLiteral { elements, fill } => K::Arr {
                elements: elements
                    .iter()
                    .map(|element| {
                        let owned = self.owns(&self.ty_of(element));
                        let role = role.part(owned);
                        self.lower(element, role)
                    })
                    .collect(),
                fill: fill.as_ref().map(|fill| {
                    let owned = self.owns(&self.ty_of(fill));
                    let role = role.part(owned);
                    Box::new(self.lower(fill, role))
                }),
            },
            ExprKind::IntrinsicCall { name, args } => K::Intrinsic {
                name: name.clone(),
                args: args
                    .iter()
                    .filter_map(|arg| match arg {
                        IntrinsicArg::Expr(inner) if name == "offsetof" && matches!(inner.kind, ExprKind::Name(_)) => {
                            Some(self.node(K::Path, Ty::unknown(), None))
                        }
                        IntrinsicArg::Expr(inner) => Some(self.lower(inner, Role::Value)),
                        _ => None,
                    })
                    .collect(),
            },
            ExprKind::Template(pieces) => K::Template(
                pieces
                    .iter()
                    .map(|piece| match piece {
                        TemplatePiece::Literal(_) => None,
                        TemplatePiece::Placeholder(inner) => Some(self.lower(inner, Role::Placeholder)),
                    })
                    .collect(),
            ),
            ExprKind::Call { callee, args, type_args } => return self.lower_call(expr, callee, type_args, args, role),
            _ => K::Aggregate,
        };
        let mut lowered = self.node(kind, ty.clone(), Some(expr));
        lowered.moved = role.is_moved();
        if matches!(lowered.kind, K::Template(_)) {
            self.fresh(&mut lowered, role);
        }
        lowered
    }

    /// The order class of a module binding read.
    pub(super) fn global_class(&self, module: &str, name: &str, projected: bool) -> OperandClass {
        let Some(target) = self.loaded.module(module) else {
            return OperandClass::Read;
        };
        let mut volatile = false;
        let mut constant = false;
        for item in &target.items {
            match item {
                crate::ast::Item::GlobalLet(decl) if decl.name == name => volatile = decl.volatile,
                crate::ast::Item::GlobalConst(decl) if decl.name == name => constant = true,
                _ => {}
            }
        }
        let declared = self.sema.table.global(module, name).cloned().unwrap_or_else(Ty::unknown);
        if volatile || (projected && self.reaches_overlay(&declared)) {
            OperandClass::Effect
        } else if constant && !projected {
            OperandClass::Stable
        } else {
            OperandClass::Read
        }
    }

    pub(super) fn reaches_overlay(&self, ty: &Ty) -> bool {
        match &ty.kind {
            TyKind::Struct(name, _) => self.sema.table.is_overlay(name),
            TyKind::Raw(inner) => self.reaches_overlay(inner),
            _ => false,
        }
    }

    /// Lowers a call: a type conversion, a view intrinsic, or a call through
    /// a declared function, a callable value or a lambda.
    pub(super) fn lower_call(&mut self, expr: &Expr, callee: &Expr, type_args: &[crate::ast::Type], args: &[crate::ast::Arg], role: Role) -> V {
        let ty = self.ty_of(expr);
        if self.sema.type_casts.contains(&(expr as *const Expr as usize)) && args.len() == 1 && !ty.is_unknown() {
            let inner = self.lower(&args[0].value, Role::Value);
            let mut lowered = self.node(K::Cast { inner: Box::new(inner) }, ty, Some(expr));
            lowered.moved = role.is_moved();
            return lowered;
        }
        let target = super::super::resolve_call(self.loaded, self.sema, self.module, callee, type_args);
        if target.is_none() {
            if let Some(name) = intrinsic_name(callee) {
                let dot = matches!(callee.kind, ExprKind::Member { .. });
                let mut lowered_args = Vec::new();
                if let ExprKind::Member { base, .. } = &callee.kind {
                    lowered_args.push(self.lower(base, Role::Value));
                }
                for arg in args {
                    lowered_args.push(self.lower(&arg.value, Role::Value));
                }
                if name == "len" {
                    let foldable = dot || matches!(args.first().map(|arg| &arg.value.kind), Some(ExprKind::Name(_) | ExprKind::Qualified(_)));
                    let fixed = lowered_args.first().is_some_and(|operand| operand.ty.is_fixed_array());
                    if foldable && fixed {
                        return self.node(K::Scalar(None), Ty::usize_ty(), Some(expr));
                    }
                }
                return self.node(K::Intrinsic { name, args: lowered_args }, ty, Some(expr));
            }
        }
        let (modes, formals, receiver, callable) = match &target {
            Some(target) => {
                let formals = (!target.formals.is_empty()).then(|| target.formals.clone());
                let receiver = match target.receiver {
                    super::super::Receiver::Expr(base) => Some(base),
                    _ => None,
                };
                let callable = match target.kind {
                    super::super::CallKind::Named => None,
                    // A lambda, a func-typed binding or field, or a computed
                    // callee is the callable value itself.
                    _ => Some(callee),
                };
                (Some(target.modes.clone()), formals, receiver, callable)
            }
            None => (None, None, None, None),
        };
        let callable = callable.map(|callee| Box::new(self.lower_callable(callee)));
        let mut lowered_args = Vec::new();
        // A receiver spelled as a binding path reads the binding as the first
        // argument.
        let path_receiver = target.as_ref().is_some_and(|target| matches!(target.receiver, super::super::Receiver::Path));
        if let (true, ExprKind::Qualified(path)) = (path_receiver, &callee.kind) {
            let receiver = crate::ast::QualifiedName {
                segments: path.segments[..path.segments.len() - 1].to_vec(),
                span: path.span,
            };
            let read = crate::init_graph::resolve_global(self.loaded, self.module, &receiver);
            let class = read.map_or(OperandClass::Read, |global| self.global_class(&global.module, &global.name, !global.fields.is_empty()));
            let node = self.node(K::Global(class), Ty::unknown(), None);
            lowered_args.push(node);
        }
        let offset = lowered_args.len();
        let operands = receiver.into_iter().chain(args.iter().map(|arg| &arg.value));
        for (index, operand) in operands.enumerate() {
            let index = index + offset;
            let formal = formals.as_ref().and_then(|formals| formals.get(index));
            let widened = formal.is_some_and(|formal| self.widens_owned_text(&self.ty_of(operand), formal));
            let taken = !widened && modes.as_ref().and_then(|modes| modes.get(index)) == Some(&Mode::Take);
            let mut lowered = self.lower(operand, Role::Pin { taken });
            if taken && self.owns(&lowered.ty) && lowered.slot.is_none() && !self.has_slot(lowered.at) {
                self.adopt(&mut lowered, SlotOrigin::Pin);
            }
            lowered_args.push(lowered);
        }
        let mut lowered = self.node(
            K::Call {
                callable,
                args: lowered_args,
                modes,
                formals,
            },
            ty,
            Some(expr),
        );
        self.fresh(&mut lowered, role);
        lowered.moved = role.is_moved();
        lowered
    }

    /// The callable value a computed or named callee evaluates.
    pub(super) fn lower_callable(&mut self, callee: &Expr) -> V {
        let mut ty = self.ty_of(callee);
        match &callee.kind {
            ExprKind::Lambda { .. } | ExprKind::Name(_) | ExprKind::Qualified(_) => {
                let global = match &callee.kind {
                    ExprKind::Name(name) => crate::init_graph::resolve_name_global(self.loaded, self.module, name),
                    ExprKind::Qualified(name) => crate::init_graph::resolve_global(self.loaded, self.module, name),
                    _ => None,
                };
                let class = global.as_ref().map(|global| self.global_class(&global.module, &global.name, !global.fields.is_empty()));
                // A func-typed binding, or a func-typed field of one, is the
                // callable whatever type the checker gave the path.
                if ty.is_unknown() {
                    let declared = global.as_ref().and_then(|global| self.sema.table.global(&global.module, &global.name).cloned());
                    let fields = global.as_ref().map(|global| global.fields.as_slice()).unwrap_or_default();
                    if let Some(found) = fields.iter().try_fold(declared, |ty, field| ty.map(|ty| self.sema.table.instance_field(&ty, field))).flatten() {
                        ty = found;
                    }
                }
                let kind = class.map_or(K::Path, K::Global);
                self.node(kind, ty, Some(callee))
            }
            _ => self.lower(callee, Role::Value),
        }
    }

    /// True when an owned `String` widens to a text view formal: the callee
    /// receives a view and the caller keeps the String.
    pub(super) fn widens_owned_text(&self, arg: &Ty, formal: &Ty) -> bool {
        matches!(&arg.kind, TyKind::Handle(name) if name == "String") && matches!(formal.kind, TyKind::Str | TyKind::StaticStr)
    }

    pub(super) fn has_slot(&self, at: Option<At>) -> bool {
        at.is_some_and(|at| self.slots.iter().any(|slot| slot.id.occurrence == at.occurrence))
    }

    /// Gives a fresh owned value its slot.
    pub(super) fn fresh(&mut self, value: &mut V, role: Role) {
        if !self.owns(&value.ty) {
            return;
        }
        let kind = if role.is_moved() {
            SlotKind::Adopted
        } else {
            SlotKind::Retained
        };
        value.slot = Some(self.push_slot(value.at, &value.ty, role.origin(), kind));
    }

    /// Gives a value a taken argument carries its adopted slot.
    pub(super) fn adopt(&mut self, value: &mut V, origin: SlotOrigin) {
        value.slot = Some(self.push_slot(value.at, &value.ty.clone(), origin, SlotKind::Adopted));
    }

    pub(super) fn push_slot(&mut self, at: Option<At>, ty: &Ty, origin: SlotOrigin, kind: SlotKind) -> usize {
        let occurrence = at.map_or(u32::MAX, |at| at.occurrence);
        let counter = self.per_occurrence.entry(occurrence).or_insert(0);
        let slot = *counter;
        *counter += 1;
        self.slots.push(InitSlot {
            id: SlotId {
                module: self.module.name.clone(),
                global: self.global.to_owned(),
                occurrence,
                slot,
            },
            origin,
            kind,
            span: at.map_or_else(Span::default, |at| at.span),
            ty: ty.clone(),
            recipe: None,
        });
        self.slots.len() - 1
    }
}
