//! Statement checking.
//!
//! Statements drive the scoped walk: every block opens a scope, every binding
//! is declared after its own initializer has been checked, and control-flow
//! conditions are required to be `bool`.

use std::collections::BTreeSet;
use std::rc::Rc;

use crate::ast::{
    Block, ConstStmt, DoWhileStmt, ElseBranch, Expr, ExprKind, ForCStmt, ForInStmt, ForInit, IfStmt,
    LetStmt, Stmt, SwitchLabel, SwitchStmt, BinaryOp, UnaryOp,
};
use crate::consts::ConstValue;
use crate::span::Span;
use crate::types::{integer_scalar, Ty, TyKind};

use super::{Checker, RawCastOperand};

impl Checker<'_, '_> {
    /// Checks a block in a fresh scope.
    pub(super) fn check_block(&mut self, block: &Block) {
        self.push_scope();
        for statement in &block.statements {
            self.check_stmt(statement);
        }
        self.pop_scope();
    }

    /// Checks one statement, then reports the decimal literals in it that
    /// kept their `i32` default without fitting it.
    pub(super) fn check_stmt(&mut self, stmt: &Stmt) {
        let mark = self.pending_defaults.len();
        self.check_stmt_inner(stmt);
        self.flush_pending_defaults(mark);
    }

    /// Checks one statement.
    fn check_stmt_inner(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let(decl) => self.check_let(decl),
            Stmt::Const(decl) => self.check_const(decl),
            Stmt::Expr(expr) => {
                self.check_expr(expr, None);
            }
            Stmt::If(decl) => self.check_if(decl),
            Stmt::While(decl) => {
                let condition = self.check_condition_value(&decl.condition);
                self.require_condition(&decl.condition, &condition);
                self.check_block(&decl.body);
            }
            Stmt::DoWhile(decl) => self.check_do_while(decl),
            Stmt::ForC(decl) => self.check_for_c(decl),
            Stmt::ForIn(decl) => self.check_for_in(decl),
            Stmt::Return { value, span } => {
                let returns = self.returns.clone();
                match value {
                    Some(value) => {
                        let value_ty = if returns.is_void() {
                            self.check_value(value, None)
                        } else {
                            self.check_into_slot(value, &returns)
                        };
                        self.reject_callable_only_value(&value_ty, value.span);
                        // A closure cannot be returned: its environment dies
                        // with the enclosing frame, so the caller would receive
                        // a dangling callable. A concrete `func(...)` return is
                        // the E10400 case, already reported above.
                        if value_ty.is_closure() && !matches!(returns.kind, TyKind::Func(_)) {
                            self.reject_ephemeral_storage(&value_ty, value.span);
                        }
                        self.reject_capture_move(value);
                        self.record_generic_capture_move(value);
                        self.record_lambda_return(&value_ty);
                    }
                    // A block-bodied lambda infers its return type from its
                    // `return` statements, so a bare `return;` there is not the
                    // void-return error. Anywhere else it returns nothing where
                    // the declared type needs a value.
                    None if !returns.is_void() && self.lambda_returns.is_empty() => {
                        self.error(
                            "E10200",
                            format!("cannot convert '()' to '{}' implicitly", returns.display()),
                            "return a value of the declared type",
                            *span,
                        );
                    }
                    None => {}
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Switch(decl) => self.check_switch(decl),
            Stmt::Defer(block) | Stmt::Block(block) => self.check_block(block),
            Stmt::Unsafe(block) => {
                self.unsafe_depth += 1;
                self.check_block(block);
                self.unsafe_depth -= 1;
            }
        }
    }

    /// Checks a `let` binding; the name is declared after its initializer.
    ///
    /// An overlay type has no by-value form, so a declared overlay type is
    /// rejected before its initializer is checked.
    fn check_let(&mut self, decl: &LetStmt) {
        let declared = decl.ty.as_ref().map(|ty| self.resolve_type(ty));
        if let Some(ty) = &declared {
            self.check_nullable_type(ty, decl.span);
            // The overlay's own literal reports the same statement already.
            if !decl.value.as_ref().is_some_and(|value| self.is_overlay_literal(value, ty)) {
                self.check_overlay_value(ty, decl.name_span);
            }
        }
        match (&declared, &decl.value) {
            (Some(ty), Some(value)) => {
                let value_ty = self.check_into_slot(value, ty);
                self.reject_callable_only_value(&value_ty, value.span);
                // A closure is accepted only where a callable bound consumes it
                // inline; storing one in a named binding is E10404. A concrete
                // `func(...)` target is the E10400 case, reported above.
                if value_ty.is_closure() && !matches!(ty.kind, TyKind::Func(_)) {
                    self.reject_ephemeral_storage(&value_ty, value.span);
                }
                if super::needs_raw_cast_origin(ty) {
                    // A declared type the checker cannot model keeps the
                    // initializer's shape for a later raw cast.
                    let origin = Rc::new(self.raw_cast_operand(value));
                    self.declare_with_origin(&decl.name, ty.clone(), origin);
                } else {
                    self.declare(&decl.name, ty.clone());
                }
            }
            (Some(ty), None) => self.declare(&decl.name, ty.clone()),
            (None, Some(value)) => {
                let ty = self.check_value(value, None);
                // An inferred local may not hold an overlay by value either.
                // A literal of an overlay struct itself was already reported
                // by the literal check, so it is not reported twice.
                if !self.is_overlay_literal(value, &ty) {
                    self.check_overlay_value(&ty, decl.name_span);
                }
                self.reject_callable_only_value(&ty, value.span);
                self.reject_ephemeral_storage(&ty, value.span);
                // An initializer that reads a member of an opaque value gives
                // the binding that read's type at each instance.
                let provenance = self.opaque_member_read(value, &ty);
                let judged = self.inferred_judgment(value, &ty);
                if super::needs_raw_cast_origin(&ty) {
                    // An unresolved initializer keeps its shape so a later raw
                    // cast through this binding can follow a substituted box.
                    let origin = Rc::new(self.raw_cast_operand(value));
                    self.declare_with_origin(&decl.name, ty, origin);
                } else {
                    self.declare(&decl.name, ty);
                }
                if let Some(provenance) = provenance {
                    self.set_binding_provenance(&decl.name, provenance);
                }
                if let Some(judged) = judged {
                    self.set_binding_judged(&decl.name, judged);
                }
            }
            (None, None) => self.declare(&decl.name, Ty::unknown()),
        }
        // A `let` initializer is a move site of its own: the value's move may
        // not escape (a local binding receives it), so the capture rule is
        // recorded here for the per-instance judgment.
        if let Some(value) = &decl.value {
            self.record_generic_capture_move(value);
        }
    }

    /// True when `value` is a literal of the overlay struct `ty` itself: the
    /// literal check reports `E10207` for it already.
    pub(super) fn is_overlay_literal(&self, value: &Expr, ty: &Ty) -> bool {
        let ExprKind::StructLiteral { name: literal, .. } = &value.kind else {
            return false;
        };
        matches!(
            &ty.kind,
            TyKind::Struct(name, _)
                if self.table.is_overlay(name) && literal.segments.last() == Some(name)
        )
    }

    /// Reports `E10304` when a callable-only type-parameter value is stored or
    /// returned instead of called or passed on.
    ///
    /// A value of a parameter declared `F: func(...)` has no storable form: its
    /// concrete function is chosen only at the call, so binding it to a name or
    /// returning it would outlive that choice.
    fn reject_callable_only_value(&mut self, ty: &Ty, span: crate::span::Span) {
        if let TyKind::Param(name) = &ty.kind {
            if self.callable_bound_params.iter().any(|bound| bound == name) {
                self.error(
                    "E10304",
                    format!("value of type parameter '{name}' cannot be stored or returned"),
                    "call it or pass it on",
                    span,
                );
            }
        }
    }

    /// Checks a `const` binding, whose initializer is mandatory.
    fn check_const(&mut self, decl: &ConstStmt) {
        let declared = decl.ty.as_ref().map(|ty| self.resolve_type(ty));
        let ty = match declared {
            Some(ty) => {
                self.check_nullable_type(&ty, decl.span);
                // A local `const` holds its value like a `let` does, so an
                // overlay by value is reported at its name (the overlay's own
                // literal reports itself).
                if !self.is_overlay_literal(&decl.value, &ty) {
                    self.check_overlay_value(&ty, decl.name_span);
                }
                let value_ty = self.check_into_slot(&decl.value, &ty);
                if value_ty.is_closure() && !matches!(ty.kind, TyKind::Func(_)) {
                    self.reject_ephemeral_storage(&value_ty, decl.value.span);
                }
                ty
            }
            None => {
                let ty = self.check_value(&decl.value, None);
                if !self.is_overlay_literal(&decl.value, &ty) {
                    self.check_overlay_value(&ty, decl.name_span);
                }
                self.reject_ephemeral_storage(&ty, decl.value.span);
                ty
            }
        };
        // A `const` initializer is a move site of its own, exactly as a `let`
        // initializer is: the value's move may not escape, so the capture rule
        // is recorded here for the per-instance judgment.
        self.record_generic_capture_move(&decl.value);
        let judged = match decl.ty {
            Some(_) => None,
            None => self.inferred_judgment(&decl.value, &ty),
        };
        self.declare(&decl.name, ty);
        if let Some(judged) = judged {
            self.set_binding_judged(&decl.name, judged);
        }
    }

    /// The enum an inferred local is judged as when its initializer `value`,
    /// recorded as `ty`, is judged as one: an imported or module-qualified
    /// member, a local judged as one, or a conditional of such values.
    ///
    /// The local's recorded type stays the initializer's, so its emitted
    /// declaration is unchanged; its reads are judged as the module-local
    /// enum's would be.
    fn inferred_judgment(&self, value: &Expr, ty: &Ty) -> Option<Ty> {
        if ty.nullable {
            return None;
        }
        if let crate::types::TyKind::Array { element, extents } = &ty.kind {
            // A listed array of such members is an array of the enum.
            if !element.is_unknown() {
                return None;
            }
            // A local copied from a local judged as such an array.
            if let ExprKind::Name(name) = &value.kind {
                return self.binding_judged(name).filter(|judged| matches!(judged.kind, crate::types::TyKind::Array { .. }));
            }
            let ExprKind::ArrayLiteral { elements, fill: None } = &value.kind else {
                return None;
            };
            let first = self.judged_enum(elements.first()?)?;
            if elements.iter().any(|item| self.judged_enum(item).as_ref() != Some(&first)) {
                return None;
            }
            return Some(Ty::array(first, extents.clone()));
        }
        if !ty.is_unknown() {
            return None;
        }
        self.judged_enum(value)
    }

    /// Checks an `if` statement, including a chained `else if`.
    fn check_if(&mut self, decl: &IfStmt) {
        let condition = self.check_condition_value(&decl.condition);
        self.require_condition(&decl.condition, &condition);
        // A nullable bool conditional is still a bool condition; its null arm
        // is a null in a non-nullable bool context. A non-bool condition keeps
        // its own E10218 and does not also report the null arm.
        if matches!(
            condition.kind,
            crate::types::TyKind::Scalar(crate::ast::ScalarType::Bool)
        ) {
            let expected = crate::types::Ty {
                kind: crate::types::TyKind::Scalar(crate::ast::ScalarType::Bool),
                nullable: false,
            };
            self.judge_conditional_argument(&decl.condition, &expected);
        }
        self.check_block(&decl.then_block);
        match &decl.else_branch {
            Some(ElseBranch::If(nested)) => self.check_if(nested),
            Some(ElseBranch::Block(block)) => self.check_block(block),
            None => {}
        }
    }

    /// Checks a `do ... while` loop.
    fn check_do_while(&mut self, decl: &DoWhileStmt) {
        self.check_block(&decl.body);
        let condition = self.check_condition_value(&decl.condition);
        self.require_condition(&decl.condition, &condition);
    }

    /// Checks a three-clause `for` loop.
    fn check_for_c(&mut self, decl: &ForCStmt) {
        self.push_scope();
        match &decl.init {
            Some(ForInit::Let(binding)) => self.check_let(binding),
            Some(ForInit::Const(binding)) => self.check_const(binding),
            Some(ForInit::Expr(expressions)) => {
                for expression in expressions {
                    self.check_expr(expression, None);
                }
            }
            None => {}
        }
        if let Some(condition) = &decl.condition {
            let ty = self.check_condition_value(condition);
            self.require_condition(condition, &ty);
        }
        for step in &decl.step {
            self.check_expr(step, None);
        }
        self.check_block(&decl.body);
        self.pop_scope();
    }

    /// Checks an element `for` loop, binding the element type when known.
    fn check_for_in(&mut self, decl: &ForInStmt) {
        let iterable = self.check_value(&decl.iterable, None);
        // A bare type parameter cannot name its one-step element, so the
        // binding carries the same placeholder the ownership stage writes; the
        // instance substitution fills it from the substituted argument's
        // element.
        let element = match &iterable.kind {
            TyKind::Param(name) => Ty {
                kind: TyKind::Param(crate::types::element_param(name)),
                nullable: false,
            },
            _ => iterable.iterated_element(),
        };
        // An unresolved iterable still yields a shaped element: a later raw
        // cast through the loop binding follows the iterable's shape one index
        // step, so a Box element stays judged after substitution.
        let origin = if super::needs_raw_cast_origin(&element) {
            Some(Rc::new(RawCastOperand::Index(Rc::new(
                self.raw_cast_operand(&decl.iterable),
            ))))
        } else {
            None
        };
        self.push_scope();
        // A loop over a listed array of imported enum members, or a local
        // judged as one, binds each element judged as the enum.
        let judged_element = (element.is_unknown() && !element.nullable)
            .then(|| self.inferred_judgment(&decl.iterable, &iterable))
            .flatten()
            .map(|judged| judged.iterated_element())
            .filter(|judged| matches!(judged.kind, TyKind::Enum(_)));
        match origin {
            Some(origin) => self.declare_with_origin(&decl.name, element, origin),
            None => self.declare(&decl.name, element),
        };
        if let Some(judged) = judged_element {
            self.set_binding_judged(&decl.name, judged);
        }
        self.check_block(&decl.body);
        self.pop_scope();
    }

    /// Checks a `switch` statement: the scrutinee, each label, and each body.
    ///
    /// A `switch` is C-exact, and C rejects two labels with the same value
    /// and a second `default`. Each `case` label is checked as an initializer
    /// of the scrutinee's type, so a label that does not convert implicitly
    /// (`case ~0:` or a `u8` constant on an `i8` scrutinee) reports `E10200`
    /// and one that does not fit reports `E10202`, as `let x: T = label;`
    /// would; at a generic scrutinee that judgment is recorded for each
    /// instance. Each label is folded after its own checks (an enum member
    /// to its value); a later label with a value an
    /// earlier label of the same `switch` already has reports `E10229` at
    /// itself, and each `default` after the first reports `E10230`. A label
    /// whose own check reported (it does not fold, or does not fit the
    /// scrutinee) is not compared, so it reports once. A nested `switch` is
    /// checked through its own call, with labels of its own.
    ///
    /// The scrutinee must be an integer, an enum, or `bool`, as a C `switch`
    /// needs an integer. Any other scrutinee reports `E10222` once, at
    /// itself, and its labels are walked but not judged against it. A
    /// scrutinee whose type is unresolved or a type parameter is judged at
    /// each instance instead.
    fn check_switch(&mut self, decl: &SwitchStmt) {
        let scrutinee = self.check_value(&decl.scrutinee, None);
        // A scrutinee that is an imported enum member, or a local judged as
        // one, takes labels of that enum, as the module-local scrutinee does.
        let judged_scrutinee = self.judged_type(&decl.scrutinee, &scrutinee);
        let rejected = !switchable(&judged_scrutinee);
        if rejected {
            let shown = if crate::types::is_null_shaped(&judged_scrutinee) {
                "null".to_owned()
            } else {
                judged_scrutinee.display()
            };
            self.error(
                "E10222",
                format!("operator 'switch' is not defined for '{shown}'"),
                "switch on an integer, an enum, or `bool`; compare other values with `if`",
                decl.scrutinee.span,
            );
        } else {
            self.record_opaque_switch(decl, &scrutinee);
        }
        let mut values = BTreeSet::new();
        let mut has_default = false;
        for clause in &decl.clauses {
            self.push_scope();
            match &clause.label {
                SwitchLabel::Case(value) if rejected => {
                    // The scrutinee has no `switch`, so the label is only
                    // walked for its own errors.
                    let saved_const_context = self.in_const_context;
                    self.in_const_context = true;
                    self.check_value(value, None);
                    self.in_const_context = saved_const_context;
                }
                SwitchLabel::Case(value) => {
                    let errors = self.diagnostics.error_count();
                    self.require_constant(value, integer_scalar(&scrutinee));
                    // A label is a constant context: the folder above is its
                    // one reporter for a constant-only form such as `embed`.
                    // The label is judged as an initializer of the
                    // scrutinee's type (`let x: T = label;`), so it reports
                    // exactly what that initializer reports; on a generic
                    // scrutinee the conversion is recorded and judged at
                    // each instance.
                    let saved_const_context = self.in_const_context;
                    self.in_const_context = true;
                    self.check_into_slot(value, &judged_scrutinee);
                    self.in_const_context = saved_const_context;
                    if self.diagnostics.error_count() == errors {
                        self.check_distinct_label(value, &scrutinee, &mut values);
                    }
                }
                SwitchLabel::Default => {
                    if has_default {
                        // The clause span covers the body too; the report
                        // marks the `default` keyword the clause starts with.
                        let keyword = Span {
                            end: clause.span.start + "default".len() as u32,
                            ..clause.span
                        };
                        self.error("E10230", "duplicate default label", "keep one default per switch", keyword);
                    }
                    has_default = true;
                }
            }
            for statement in &clause.statements {
                self.check_stmt(statement);
            }
            self.pop_scope();
        }
    }

    /// Records a `switch` whose scrutinee only an instance can judge: a value
    /// whose type is a type parameter, a value with the type of a member read
    /// on an opaque base (an index of one included, `c.v[0]`), or an
    /// arithmetic, bitwise, or shift operation the instance types
    /// (`c.v * c.v`). The label spans go with it, so an instance that rejects
    /// the scrutinee leaves its labels unjudged.
    fn record_opaque_switch(&mut self, decl: &SwitchStmt, scrutinee: &Ty) {
        let Some(function) = self.function_name.clone() else {
            return;
        };
        let span = decl.scrutinee.span;
        // An `unsafe` wrapper keeps the wrapped value and its type, so the
        // read or the operation inside it is the scrutinee's.
        let mut inner = &decl.scrutinee;
        while let ExprKind::Unsafe(wrapped) = &inner.kind {
            inner = wrapped;
        }
        let value = inner.span;
        let open = scrutinee.is_unknown() && !scrutinee.nullable;
        let member = self.opaque_value_member(&decl.scrutinee, scrutinee).or_else(|| {
            let read = self.opaque_read_at(value).filter(|_| open)?;
            let projection = &self.opaque_projections[read];
            Some((projection.member().to_owned(), projection.span))
        });
        let operation = open
            && self
                .opaque_arithmetic
                .iter()
                .any(|operation| operation.function == function && operation.span == value);
        // A call, a dot call, a conditional, a negation, an index, or an
        // operation over such values keeps its shape, which each instance
        // types.
        let shape = (!(scrutinee.is_param() || member.is_some()) && !self.type_params.is_empty())
            .then(|| self.scrutinee_shape(inner, 0))
            .filter(super::ScrutineeShape::is_opaque);
        if !(scrutinee.is_param() || member.is_some() || operation || shape.is_some()) {
            return;
        }
        let labels = decl
            .clauses
            .iter()
            .filter_map(|clause| match &clause.label {
                SwitchLabel::Case(value) => Some(value.span),
                SwitchLabel::Default => None,
            })
            .collect();
        self.opaque_switches.push(super::OpaqueSwitch {
            function,
            operand: super::OpaqueOperand {
                ty: scrutinee.clone(),
                member,
                span,
                literal: false,
            },
            value,
            labels,
            shape,
        });
    }

    /// The recorded type of a checked expression.
    fn recorded_type(&self, expr: &Expr) -> Ty {
        let key = expr as *const Expr as usize;
        self.recorded
            .iter()
            .rev()
            .find(|(recorded, _)| *recorded == key)
            .map_or_else(Ty::unknown, |(_, ty)| ty.clone())
    }

    /// The shape of a scrutinee (or one of its parts) an instance types.
    fn scrutinee_shape(&self, expr: &Expr, depth: usize) -> super::ScrutineeShape {
        use super::ScrutineeShape as Shape;
        if depth >= super::SCRUTINEE_SHAPE_DEPTH_LIMIT {
            return Shape::Unknown;
        }
        let ty = self.recorded_type(expr);
        // A recorded projection at this span is a member read on an opaque
        // base (an indexed one included), whatever type the declaration
        // provisionally gave it.
        if let Some(read) = self.opaque_read_at(expr.span) {
            let projection = &self.opaque_projections[read];
            return Shape::Operand(super::OpaqueOperand {
                ty: Ty::unknown(),
                member: Some((projection.member().to_owned(), projection.span)),
                span: expr.span,
                literal: false,
            });
        }
        // A local inferred from such a read has that read's type.
        if let ExprKind::Name(name) = &expr.kind {
            if let Some(read) = self.binding_provenance(name) {
                return Shape::Operand(super::OpaqueOperand {
                    ty: Ty::unknown(),
                    member: Some(read),
                    span: expr.span,
                    literal: false,
                });
            }
        }
        match &expr.kind {
            ExprKind::Unsafe(inner) => self.scrutinee_shape(inner, depth + 1),
            ExprKind::Int(..) | ExprKind::Float(_) | ExprKind::Char(_) => Shape::Literal,
            ExprKind::Unary { op: UnaryOp::Neg | UnaryOp::BitNot, operand } => {
                Shape::Negate(Box::new(self.scrutinee_shape(operand, depth + 1)))
            }
            ExprKind::Conditional { then_value, else_value, .. } => Shape::Conditional(
                Box::new(self.scrutinee_shape(then_value, depth + 1)),
                Box::new(self.scrutinee_shape(else_value, depth + 1)),
            ),
            ExprKind::Binary { op, left, right } if is_arithmetic_or_bitwise(*op) => Shape::Arithmetic {
                span: expr.span,
                shift: matches!(op, BinaryOp::Shl | BinaryOp::Shr),
                left: Box::new(self.scrutinee_shape(left, depth + 1)),
                right: Box::new(self.scrutinee_shape(right, depth + 1)),
            },
            ExprKind::Index { base, .. } => {
                // An element of a member read on an opaque base is typed by
                // the member's element type, whatever the declaration
                // provisionally recorded for it.
                let base_shape = self.scrutinee_shape(base, depth + 1);
                if base_shape.is_opaque() {
                    return Shape::Index(Box::new(base_shape));
                }
                if let Some(member) = self.opaque_value_member(expr, &Ty::unknown()) {
                    return Shape::Operand(super::OpaqueOperand { ty: Ty::unknown(), member: Some(member), span: expr.span, literal: false });
                }
                if ty.is_unknown() { Shape::Unknown } else { Shape::Typed(ty) }
            }
            ExprKind::Call { callee, args, type_args } if type_args.is_empty() && ty.is_unknown() => {
                let callee_shape = match &callee.kind {
                    ExprKind::Name(name) if !self.is_local(name) => {
                        self.free_function(name).map(|signature| (signature, Vec::new()))
                    }
                    ExprKind::Qualified(path) if path.segments.len() >= 2 => {
                        // A dot call whose receiver is a member read on an
                        // opaque base: its receiver goes first.
                        let receiver = self
                            .opaque_dot_calls
                            .iter()
                            .rev()
                            .find(|call| call.span == path.span && !call.intrinsic)
                            .map(|call| call.receiver.clone());
                        let name = path.segments.last().expect("a dotted callee");
                        match (receiver, self.free_function(name)) {
                            (Some(receiver), Some(signature)) => Some((
                                signature,
                                vec![Shape::Operand(super::OpaqueOperand {
                                    ty: Ty::unknown(),
                                    member: Some(receiver),
                                    span: path.span,
                                    literal: false,
                                })],
                            )),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let Some((signature, mut shapes)) = callee_shape else {
                    return Shape::Unknown;
                };
                shapes.extend(args.iter().map(|arg| self.scrutinee_shape(&arg.value, depth + 1)));
                Shape::Call {
                    type_params: signature.type_params.iter().map(|param| param.name.clone()).collect(),
                    params: signature.params.clone(),
                    returns: signature.returns.clone(),
                    args: shapes,
                }
            }
            _ => {
                // A recorded projection marks a member read on an opaque
                // base, whatever type the declaration provisionally gave it.
                if let Some(member) = self.opaque_value_member(expr, &Ty::unknown()) {
                    return Shape::Operand(super::OpaqueOperand { ty: Ty::unknown(), member: Some(member), span: expr.span, literal: false });
                }
                if ty.is_unknown() {
                    Shape::Unknown
                } else {
                    Shape::Typed(ty)
                }
            }
        }
    }

    /// Reports `E10229` when the folded value of a `case` label is already
    /// in `values`, the folded values of the earlier labels of the same
    /// `switch`; otherwise adds it.
    ///
    /// The label folds at the width its own constant check used, and a
    /// `sizeof` in it measures the size the target gives, as the emitted C
    /// label does; the value is printed in decimal, or as `true`/`false` on a
    /// `bool` scrutinee. A label in a generic body, whose scrutinee is a type
    /// parameter, folds in its own type. A label that folds to a `bool`
    /// compares as `0` or `1`, as C converts it; a label that folds to
    /// neither is not compared.
    fn check_distinct_label(&mut self, value: &Expr, scrutinee: &Ty, values: &mut BTreeSet<i128>) {
        let folded = match self.extent_folder.integer_at(value, integer_scalar(scrutinee)) {
            Some(folded) => folded,
            None => match self.extent_folder.fold(value) {
                Ok(ConstValue::Bool(flag)) => i128::from(flag),
                _ => return,
            },
        };
        if !values.insert(folded) {
            let shown = if scrutinee.is_bool() { (folded != 0).to_string() } else { folded.to_string() };
            self.error(
                "E10229",
                format!("duplicate case value {shown}"),
                "give every label a distinct value",
                value.span,
            );
        }
    }
}

/// True when a value of `ty` may be a `switch` scrutinee: an integer, an
/// enum, or `bool`, as a C `switch` needs an integer. A type that is still
/// unresolved or a type parameter is accepted here and judged at each
/// instance; the null shape has no `switch`.
pub(super) fn switchable(ty: &Ty) -> bool {
    ty.is_integer()
        || ty.is_bool()
        || matches!(ty.kind, TyKind::Enum(_))
        || ty.is_param()
        || (ty.is_unknown() && !crate::types::is_null_shaped(ty))
}

/// True for the operators whose value takes an operand's numeric type.
fn is_arithmetic_or_bitwise(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Rem
            | BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
    )
}
