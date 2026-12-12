//! Operator, assignment, and conditional checking.
//!
//! Binary and unary operators unify their operands, `bool` conditions are
//! enforced, assignment targets must be places, and the conditional operator
//! types its branches. The split from plain expression checking keeps both
//! files focused: this one owns the operator table, the other owns names,
//! calls, literals, and aggregates.

use crate::ast::{AssignOp, BinaryOp, Expr, ExprKind, Radix, ScalarType, UnaryOp};
use crate::borrow::is_view;
use crate::span::Span;
use crate::types::{
    contains_param, int_fits, int_literal_value, is_integer_scalar, is_null_shaped, unify_numeric,
    Ty, TyKind,
};

use super::Checker;

impl Checker<'_, '_> {
    /// Types a unary operator application.
    ///
    /// A negated integer literal is folded before its context is consulted, so
    /// `-5` takes the destination's integer type when the folded value fits,
    /// exactly as the positive literal does. The operand is never context-typed:
    /// the unary minus produces its own type, and only the folded value's fit
    /// decides acceptance. Any other shape keeps the ordinary unary rules.
    pub(super) fn check_unary(
        &mut self,
        expr: &Expr,
        op: UnaryOp,
        operand: &Expr,
        expected: Option<&Ty>,
    ) -> Ty {
        if op == UnaryOp::Neg {
            // The folded negation of a float literal takes its destination
            // float width, exactly as the positive literal does. The integer
            // branch below has the same shape with a fit check.
            if matches!(operand.kind, ExprKind::Float(_)) {
                if let Some(expected) = expected {
                    if matches!(
                        expected.kind,
                        TyKind::Scalar(ScalarType::F32 | ScalarType::F64)
                    ) {
                        let ty = self.check_value(operand, Some(expected));
                        return ty;
                    }
                }
            }
            if let Some(value) = int_literal_value(expr) {
                if let Some(scalar) = expected.and_then(Self::integer_context) {
                    if !int_fits(value, scalar) {
                        self.error(
                            "E10202",
                            format!("literal does not fit '{}'", Ty::scalar(scalar).display()),
                            "use a wider type or a hex/binary form",
                            expr.span,
                        );
                    }
                    let ty = self.check_value(operand, None);
                    // The negated value was judged just above.
                    self.clear_pending_default(operand.span);
                    self.require_numeric(&ty, "-", operand.span);
                    return Ty::scalar(scalar);
                }
                if let ExprKind::Int(_, Radix::Decimal) = operand.kind {
                    // A negated decimal literal is judged by the negated
                    // value, at the minus: `-2147483648` fits `i32` although
                    // its operand alone does not.
                    let ty = self.check_value(operand, None);
                    self.clear_pending_default(operand.span);
                    if expected.is_none() && !int_fits(value, ScalarType::I32) {
                        self.record_pending_default(expr.span);
                    }
                    self.require_numeric(&ty, "-", operand.span);
                    return ty;
                }
            }
        }
        let ty = if op == UnaryOp::Not {
            // The `!` operand is a condition position regardless of the
            // surrounding expression.
            self.check_condition_value(operand)
        } else {
            self.check_value(operand, None)
        };
        // An imported enum member is judged with its enum type by the
        // operators that judge their operand, as the module-local member is;
        // taking an address or dereferencing keeps the recorded type.
        let ty = match op {
            UnaryOp::AddressOf | UnaryOp::Deref => ty,
            _ => self.judged_type(operand, &ty),
        };
        match op {
            UnaryOp::Not => {
                if crate::types::is_null_shaped(&ty) {
                    self.report_null_literal(operand.span);
                } else {
                    self.require_condition(operand, &ty);
                }
                Ty::boolean()
            }
            UnaryOp::BitNot => {
                if self.recorded_arithmetic_span(operand).is_none() {
                    self.require_integer(&ty, "~", operand.span);
                }
                self.record_opaque_negation(&ty, expr.span, operand);
                self.record_opaque_unary(op, &ty, operand);
                ty
            }
            UnaryOp::Neg => {
                if self.recorded_arithmetic_span(operand).is_none() {
                    self.require_numeric(&ty, "-", operand.span);
                }
                self.record_opaque_negation(&ty, expr.span, operand);
                self.record_opaque_unary(op, &ty, operand);
                ty
            }
            UnaryOp::AddressOf => Ty {
                kind: TyKind::Raw(Box::new(ty)),
                nullable: false,
            },
            UnaryOp::Deref => match ty.kind {
                TyKind::Raw(inner) => *inner,
                _ => Ty::unknown(),
            },
            UnaryOp::PreIncrement
            | UnaryOp::PreDecrement
            | UnaryOp::PostIncrement
            | UnaryOp::PostDecrement => {
                self.require_numeric(&ty, unary_spelling(op), operand.span);
                // `x++` is `x = x + 1`, so its operand must be a place just as
                // an assignment's left side must be. A path that names a type
                // has already reported.
                if !self.is_place(operand) && !self.is_type_name_path(operand) {
                    self.error(
                        "E10221",
                        "left side of an assignment must be a place",
                        "increment a variable, field, or element",
                        operand.span,
                    );
                }
                // An increment writes its operand, so the same capture rule
                // applies as for an assignment.
                self.reject_capture_write(operand);
                ty
            }
        }
    }

    /// Records a `-` or `~` whose type is deferred. Its operand's operation
    /// supplies the type or owns the untyped failure.
    fn record_opaque_negation(&mut self, ty: &Ty, whole: Span, operand: &Expr) {
        if ty.is_param() || self.recorded_arithmetic_span(operand).is_some() {
            self.opaque_operation_wrappers.push((whole, operand.span));
        }
    }

    /// Requires a `bool` condition, as [`Checker::require_bool`] does, and
    /// records a condition only an instance can judge.
    pub(super) fn require_condition(&mut self, condition: &Expr, ty: &Ty) {
        let operation = self.recorded_arithmetic_span(condition);
        self.record_opaque_condition(condition, ty, operation);
        // An imported enum member is no `bool`, as the module-local member is
        // none. A recorded operation's declaration type may be a fallback for
        // an instance whose operator is not defined at all.
        if operation.is_none() {
            let judged = self.judged_type(condition, ty);
            self.require_bool(&judged, condition.span);
        }
    }

    /// Finds a recorded arithmetic value without relying on the provisional
    /// type recorded at its declaration. `unsafe`, `-`, and `~` keep the
    /// type of their inner value.
    pub(super) fn recorded_arithmetic_span(&self, expr: &Expr) -> Option<Span> {
        let function = self.function_name.as_deref()?;
        let mut value = unwrap_unsafe(expr);
        while let ExprKind::Unary { op: UnaryOp::Neg | UnaryOp::BitNot, operand } = &value.kind {
            value = unwrap_unsafe(operand);
        }
        if !matches!(value.kind, ExprKind::Binary { op, .. } if is_arithmetic_operator(op)) {
            return None;
        }
        self.opaque_arithmetic
            .iter()
            .rev()
            .any(|operation| operation.function == function && operation.span == value.span)
            .then_some(value.span)
    }

    /// Records a condition operand only an instance can judge: a value whose
    /// type is a type parameter, or a value with the type of a member read on
    /// an opaque base. The declaration accepts it because a parameter may be
    /// any type; each instance applies the concrete `bool` rule.
    ///
    /// A `?:` written as the condition keeps its own per-instance duty, which
    /// already judges its result in the condition position, so it records
    /// nothing here.
    fn record_opaque_condition(&mut self, condition: &Expr, ty: &Ty, operation: Option<Span>) {
        if matches!(condition.kind, ExprKind::Conditional { .. }) {
            return;
        }
        let member = self.opaque_value_member(condition, ty);
        if !(ty.is_param() || member.is_some() || operation.is_some()) {
            return;
        }
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.opaque_conditions.push(super::OpaqueCondition {
            function,
            operand: super::OpaqueOperand {
                ty: ty.clone(),
                member,
                span: condition.span,
                literal: false,
            },
            value: operation.unwrap_or(condition.span),
        });
    }

    /// Records a `-` or `~` whose operand only an instance can judge: a value
    /// whose type is a type parameter, or a value with the type of a member
    /// read on an opaque base (the read, or a `-`, `~`, or shift of it).
    ///
    /// The declaration accepts both because a parameter may be any type; each
    /// instance applies the concrete numeric (`-`) or integer (`~`) rule to the
    /// substituted operand.
    fn record_opaque_unary(&mut self, op: UnaryOp, ty: &Ty, operand: &Expr) {
        let member = self.opaque_value_member(operand, ty);
        if !(ty.is_param() || member.is_some() || self.recorded_arithmetic_span(operand).is_some()) {
            return;
        }
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.opaque_unaries.push(super::OpaqueUnary {
            function,
            op,
            operand: super::OpaqueOperand {
                ty: ty.clone(),
                member,
                span: operand.span,
                literal: false,
            },
        });
    }

    /// Types a binary operator application; `span` is the whole expression,
    /// its parentheses included.
    pub(super) fn check_binary(&mut self, op: BinaryOp, left: &Expr, right: &Expr, span: Span) -> Ty {
        let logical = matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr);
        // The `&&`/`||` operands are condition positions regardless of the
        // surrounding expression.
        let (left_ty, right_ty) = if logical {
            let left_ty = self.check_judged_condition_value(left);
            let right_ty = self.check_judged_condition_value(right);
            (left_ty, right_ty)
        } else {
            (
                self.check_value(left, None),
                self.check_value(right, None),
            )
        };
        // An imported enum member, or a local judged as one, is an operand of
        // the enum type, as the module-local member is. Every operator but
        // `==` and `!=` rejects an enum operand, and those two give `bool`
        // either way, so an accepted expression keeps its recorded type.
        let left_ty = self.judged_type(left, &left_ty);
        let right_ty = self.judged_type(right, &right_ty);
        // A literal operand of `&&` or `||` keeps its own type next to a type
        // parameter, so the condition rule rejects it exactly as it rejects
        // `b && 1`.
        let operand = if logical {
            None
        } else if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            Some(super::LiteralOperand::Equality)
        } else {
            Some(super::LiteralOperand::Other)
        };
        let (left_ty, right_ty) = self.adapt_operands(left, left_ty, right, right_ty, operand);
        // The null shape has no arithmetic, relational, or bitwise operator
        // surface. A literal `null` is included here now: only `==`/`!=` with a
        // null-capable sibling stay legal. `&&`/`||` are left to the frozen
        // condition rule (E10218), which the specification names for
        // `null && true`.
        let comparison = matches!(op, BinaryOp::Eq | BinaryOp::Ne);
        let left_null = is_null_shaped(&left_ty);
        let right_null = is_null_shaped(&right_ty);
        // A comparison against a still-open parameter keeps the literal-null
        // spelling legal (`x != null` with `x: T`); a binding inferred from
        // `null` is a concrete use and still reports, exactly as on the base.
        let open_param = |ty: &Ty| ty.is_param() || contains_param(ty);
        let literal_null = |expr: &Expr| matches!(expr.kind, ExprKind::Null);
        let null_capable = |ty: &Ty, null_operand: &Expr| {
            crate::borrow::is_nullable_capable(ty)
                || (open_param(ty) && literal_null(null_operand))
        };
        let report = |checker: &mut Self, span: Span| {
            checker.error(
                "E10012",
                "'null' is not allowed here",
                "declare the type `T?` or avoid the empty state",
                span,
            );
            match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::LogicalAnd
                | BinaryOp::LogicalOr => Ty::boolean(),
                _ => Ty::unknown(),
            }
        };
        if !logical {
            // Both sides null-shaped: a comparison is legal, every other
            // operator has no value to produce, so one report at the left null
            // is enough.
            if left_null && right_null && !comparison {
                return report(self, left.span);
            }
            if left_null && !right_null && !(comparison && null_capable(&right_ty, left)) {
                return report(self, left.span);
            }
            if right_null && !left_null && !(comparison && null_capable(&left_ty, right)) {
                return report(self, right.span);
            }
        }
        // A literal null on the left of a comparison against a still-open
        // parameter defers: the instance substitutes the sibling and applies
        // the concrete E10012 rule. The right-literal `x == null` form is the
        // generic narrowing idiom and keeps the declaration's acceptance; the
        // existing convention-parity oracle pins that the body test itself
        // adds no report when the instance is already judged at its argument.
        // A comparison whose operand types still name a parameter cannot judge
        // here whether the instance supports the operator, whether `==`/`!=`
        // pairs a `bool` with an integer, or whether an ordering pair unifies;
        // each instance does. An integer literal operand is recorded as one,
        // so the instance gives it the type the concrete operator would and
        // leaves its fit to the literal's own record. A member read on an
        // opaque base is typed unknown here, so it is recorded with its
        // member and resolved per instance; so is a `-`, `~`, or shift of
        // one, whose value has the read's type.
        let left_member = self.opaque_value_member(left, &left_ty);
        let right_member = self.opaque_value_member(right, &right_ty);
        if is_comparison_operator(op)
            && (contains_param(&left_ty)
                || contains_param(&right_ty)
                || left_member.is_some()
                || right_member.is_some())
            && !left_null
            && !right_null
        {
            if let Some(function) = self.function_name.clone() {
                self.opaque_comparisons.push(super::OpaqueComparison {
                    function,
                    op,
                    left: super::OpaqueOperand {
                        ty: left_ty.clone(),
                        member: left_member,
                        span: left.span,
                        literal: int_literal_value(left).is_some(),
                    },
                    right: super::OpaqueOperand {
                        ty: right_ty.clone(),
                        member: right_member,
                        span: right.span,
                        literal: int_literal_value(right).is_some(),
                    },
                });
            }
        }
        if comparison {
            if let Some(function) = self.function_name.clone() {
                if matches!(left.kind, ExprKind::Null) && contains_param(&right_ty) {
                    self.opaque_null_comparisons.push(super::OpaqueNullComparison {
                        function,
                        other_ty: right_ty.clone(),
                        null_span: left.span,
                    });
                }
            }
        }
        // A conditional operand with a null arm is judged against the other
        // operand's non-nullable base type. The nullable flag a literal
        // inherits from the other side is stripped: the arithmetic result
        // cannot carry a null arm.
        let mut left_expected = right_ty.clone();
        left_expected.nullable = false;
        self.judge_conditional_argument(left, &left_expected);
        let mut right_expected = left_ty.clone();
        right_expected.nullable = false;
        self.judge_conditional_argument(right, &right_expected);
        if logical {
            self.require_condition(left, &left_ty);
            self.require_condition(right, &right_ty);
            return Ty::boolean();
        }
        self.record_opaque_arithmetic(op, span, (left, &left_ty, left.span), (right, &right_ty, right.span), false);
        self.binary_result(op, &left_ty, left.span, &right_ty, right.span)
    }

    /// Records an arithmetic, bitwise, or shift operation whose operator
    /// surface only an instance can judge: an operand whose type is a bare
    /// type parameter, or a member read on an opaque base.
    ///
    /// `span` is the whole operation as an operand or a value would be
    /// spanned. Each operand is an expression with its checked type and its
    /// span; the span of a compound assignment's target stands in for its
    /// operand, and `compound` marks that form, whose result is stored back.
    fn record_opaque_arithmetic(
        &mut self,
        op: BinaryOp,
        span: Span,
        left: (&Expr, &Ty, Span),
        right: (&Expr, &Ty, Span),
        compound: bool,
    ) {
        if !is_arithmetic_operator(op) {
            return;
        }
        let operand = |(expr, ty, span): (&Expr, &Ty, Span)| {
            // A literal next to a type parameter took the parameter's type,
            // but its own value is an `i32`: that is what a pointer instance
            // advances by, and what its fit check already judges.
            if int_literal_value(expr).is_some() {
                return (
                    super::OpaqueOperand {
                        ty: Ty::i32_ty(),
                        member: None,
                        span,
                        literal: true,
                    },
                    false,
                );
            }
            // A `-`, `~`, or shift of a member read has the read's type, so
            // it is resolved through that read too.
            let member = self.opaque_value_member(expr, ty);
            let opaque = matches!(ty.kind, TyKind::Param(_)) || member.is_some();
            (
                super::OpaqueOperand {
                    ty: ty.clone(),
                    member,
                    span,
                    literal: false,
                },
                opaque,
            )
        };
        let (left, left_opaque) = operand(left);
        let (right, right_opaque) = operand(right);
        if !(left_opaque || right_opaque) {
            return;
        }
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.opaque_arithmetic.push(super::OpaqueArithmetic {
            function,
            op,
            span,
            left,
            right,
            in_unsafe: self.unsafe_depth > 0,
            compound,
        });
    }

    /// Gives an integer literal the type of the other operand when it fits.
    ///
    /// `operand` names the operator the literal is an operand of, which the
    /// per-instance judgment of a literal next to a type parameter needs;
    /// `None` for `&&` and `||`, whose literal keeps its own type.
    fn adapt_operands(
        &mut self,
        left: &Expr,
        left_ty: Ty,
        right: &Expr,
        right_ty: Ty,
        operand: Option<super::LiteralOperand>,
    ) -> (Ty, Ty) {
        let mut left_ty = left_ty;
        let mut right_ty = right_ty;
        // Each literal records its sibling, so an instance that rejects the
        // sibling's operation without a type drops the dependent report.
        if let Some(adapted) = self.adapt_literal(left, &right_ty, operand, Some(right.span)) {
            left_ty = adapted;
        } else {
            self.record_literal_beside_member(left, right, &right_ty, operand, Some(right.span));
        }
        if let Some(adapted) = self.adapt_literal(right, &left_ty, operand, Some(left.span)) {
            right_ty = adapted;
        } else {
            self.record_literal_beside_member(right, left, &left_ty, operand, Some(left.span));
        }
        (left_ty, right_ty)
    }

    /// The member `expr` reads from a value of a type parameter, with the
    /// span of the read's recorded projection, when it is such a read: a
    /// member read typed unknown that recorded a projection of its own. The
    /// projection is matched at the read's own span (the dotted name, or the
    /// postfix read), so parentheses around the operand do not hide it and a
    /// projection nested in an index or an argument (`c.a[c.v].v`) does not
    /// stand in for it. A read inside an `unsafe` wrapper (`unsafe c.v.v`) is
    /// the same read. A member read typed unknown for any other reason, such
    /// as a missing member in concrete code, is no such read.
    pub(super) fn opaque_member_read(&self, expr: &Expr, ty: &Ty) -> Option<(String, Span)> {
        if !ty.is_unknown() || ty.nullable {
            return None;
        }
        // An `unsafe` wrapper leaves the wrapped read's value and type alone.
        if let ExprKind::Unsafe(inner) = &expr.kind {
            return self.opaque_member_read(inner, ty);
        }
        let member = super::expr::member_read_name(expr)?;
        let read = match &expr.kind {
            ExprKind::Qualified(name) => name.span,
            _ => expr.span,
        };
        let function = self.function_name.as_deref()?;
        let recorded = self.opaque_projections.iter().any(|projection| {
            projection.function == function && projection.member() == member && projection.span == read
        });
        recorded.then_some((member, read))
    }

    /// The member read on an opaque base whose type `expr` has: the read
    /// itself, or a `-`, a `~`, or a shift whose left operand is such a value
    /// (`-c.v`, `~(c.v)`, `c.v << 1`).
    ///
    /// Each of those operators gives its value the operand's (or the left
    /// operand's) own type, so the read's per-instance type is the value's
    /// exact type, as in the concrete `-w.v`. Any other expression has no such
    /// read.
    pub(super) fn opaque_value_member(&self, expr: &Expr, ty: &Ty) -> Option<(String, Span)> {
        if let Some(read) = self.opaque_member_read(expr, ty) {
            return Some(read);
        }
        if !ty.is_unknown() || ty.nullable {
            return None;
        }
        match &expr.kind {
            ExprKind::Unary {
                op: UnaryOp::Neg | UnaryOp::BitNot,
                operand,
            } => self.opaque_value_member(operand, ty),
            ExprKind::Binary {
                op: BinaryOp::Shl | BinaryOp::Shr,
                left,
                ..
            } => self.opaque_value_member(left, ty),
            _ => None,
        }
    }

    /// Records an integer literal written beside a member read on an opaque
    /// base (`c.v + 300` with `c: U`), so each instance judges it against the
    /// member's resolved type as the concrete `w.v + 300` would be judged.
    ///
    /// The member's type is unknown here, so the literal keeps its own type
    /// and its default check is left to the instance. An operand of `&&` or
    /// `||` (`operand` is `None`) keeps the condition rule. `sibling` is the
    /// other operand's span, recorded with the literal; `None` beside a place.
    fn record_literal_beside_member(
        &mut self,
        literal: &Expr,
        member_read: &Expr,
        member_ty: &Ty,
        operand: Option<super::LiteralOperand>,
        sibling: Option<Span>,
    ) {
        let Some(operand) = operand else {
            return;
        };
        let Some(value) = int_literal_value(literal) else {
            self.record_float_only_negation_beside_member(literal, member_read, member_ty, operand, sibling);
            return;
        };
        // A `-`, `~`, or shift of the read has the read's type, so the
        // literal beside it is judged against that type too.
        let Some(member) = self.opaque_value_member(member_read, member_ty) else {
            return;
        };
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.clear_pending_default(literal.span);
        self.opaque_conversions.push(super::OpaqueConversion {
            function,
            source: Ty::i32_ty(),
            expected: Ty::unknown(),
            span: literal.span,
            literal: Some(super::ConversionLiteral::Int(value)),
            borrow_slot: false,
            operand: Some(operand),
            expected_member: Some(member),
            sibling,
            // The default fit is judged only where the member resolves to a
            // float. A negated hex or binary literal written after such a
            // member (`c.v < -0xFFFFFFFF`) is judged by its value with the
            // sign applied, as the concrete operand after a float is; written
            // before it, the concrete checker keeps the bit-pattern fit, and
            // so does this record.
            fits_default: literal_fits_default(literal)
                && (literal.span.start < member_read.span.start
                    || negated_bit_pattern_literal(literal).map_or(true, |(value, _, _)| int_fits(value, ScalarType::I32))),
            float_only: false,
        });
    }

    /// Records the innermost negation of a hex or binary literal under a
    /// further `-` (`- -0xFFFFFFFF`), written beside a member read on an
    /// opaque base, whose negated value does not fit `i32`.
    ///
    /// The whole operand is no literal, so only a float member judges the
    /// record: beside a float the concrete checker judges the inner negation
    /// by its value and reports `E10202` there, once. Any other member types
    /// the operand as the `i32` value it is.
    fn record_float_only_negation_beside_member(
        &mut self,
        operand_expr: &Expr,
        member_read: &Expr,
        member_ty: &Ty,
        operand: super::LiteralOperand,
        sibling: Option<Span>,
    ) {
        let Some((value, negation, _)) = negated_bit_pattern_literal(operand_expr) else {
            return;
        };
        if int_fits(value, ScalarType::I32) {
            return;
        }
        let Some(member) = self.opaque_value_member(member_read, member_ty) else {
            return;
        };
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.opaque_conversions.push(super::OpaqueConversion {
            function,
            source: Ty::i32_ty(),
            expected: Ty::unknown(),
            span: negation,
            literal: Some(super::ConversionLiteral::Int(value)),
            borrow_slot: false,
            operand: Some(operand),
            expected_member: Some(member),
            sibling,
            fits_default: false,
            float_only: true,
        });
    }

    /// Gives an integer literal the type of `target` when the target is an
    /// integer, reporting a literal whose value does not fit.
    ///
    /// Next to an operand whose type mentions a type parameter the literal's
    /// fit is decided per instance, and next to a float or `bool` operand a
    /// plain literal is not held to its default `i32`: a float compares it
    /// by its value, and a `bool` rejects the pairing itself.
    ///
    /// Next to an operand whose type is a bare type parameter the literal
    /// takes that parameter's type, as it takes a concrete operand's type, so
    /// `x + 3` has the type `T` and computes at each instance's own width.
    /// The literal is recorded with its operator so each instance judges it.
    /// An operand of `&&` or `||` (`operand` is `None`) is a condition and
    /// keeps its own type. `sibling` is the other operand's span, recorded
    /// with the literal; `None` when the literal stands beside a place.
    ///
    /// Next to a float, a negated hex or binary literal is judged by its
    /// value with the sign applied, exactly as its decimal twin: the
    /// innermost `-literal` (under any further `-`) outside the `i32` range
    /// is recorded as not fitting its default type, so it reports `E10202`
    /// where the twin reports it, after the operator's own report. An outer
    /// `-` wraps as any negation of an `i32` does.
    fn adapt_literal(
        &mut self,
        expr: &Expr,
        target: &Ty,
        operand: Option<super::LiteralOperand>,
        sibling: Option<Span>,
    ) -> Option<Ty> {
        let float = matches!(target.kind, TyKind::Scalar(scalar) if crate::types::is_float_scalar(scalar));
        if float {
            if let Some((value, negation, literal)) = negated_bit_pattern_literal(expr) {
                if !int_fits(value, ScalarType::I32) {
                    // The negated value is judged here, so the literal under
                    // the sign is not judged a second time on its own.
                    self.clear_pending_default(literal);
                    self.record_pending_default(negation);
                }
            }
        }
        // Beside a bare type parameter the same negation is judged at each
        // float instance, as above; a single negation is a literal and is
        // recorded below with its value.
        if operand.is_some() && matches!(target.kind, TyKind::Param(_)) && !target.nullable && int_literal_value(expr).is_none() {
            if let Some((value, negation, _)) = negated_bit_pattern_literal(expr) {
                if !int_fits(value, ScalarType::I32) {
                    self.record_float_only_negation(value, target, negation, operand);
                }
            }
        }
        let value = int_literal_value(expr)?;
        if let Some(operand) = operand {
            if matches!(target.kind, TyKind::Param(_)) && !target.nullable {
                self.clear_pending_default(expr.span);
                let fits_default = literal_fits_default(expr);
                self.record_literal_operand(value, target, expr.span, operand, (sibling, fits_default));
                return Some(target.clone());
            }
        }
        // Next to a type parameter the fit is decided per instance. Next to a
        // float a plain literal is compared by its value (`==` and `!=`
        // accept it; ordering and arithmetic report the mismatch), so its
        // default type does not change its meaning. Next to a `bool` every
        // operator reports the pairing, so the literal's own width is not
        // reported a second time. A negated literal there is still emitted
        // through `i32`, so it keeps the default check.
        let float_or_bool = float || target.is_bool();
        let plain_literal = matches!(expr.kind, ExprKind::Int(..));
        if contains_param(target) || (float_or_bool && plain_literal) {
            self.clear_pending_default(expr.span);
        }
        if target.is_integer() {
            Some(self.literal_type(expr.span, value, target))
        } else {
            None
        }
    }

    /// Records an integer literal written next to a bare type-parameter
    /// operand, so each instance judges it as its concrete twin would.
    ///
    /// The source is the literal's own concrete `i32`: the instance audit
    /// skips a source that still mentions a parameter.
    ///
    /// `sibling` is the other operand's span, when the literal has one, and
    /// `fits_default` tells whether the literal fits its own default type.
    fn record_literal_operand(
        &mut self,
        value: i128,
        target: &Ty,
        span: Span,
        operand: super::LiteralOperand,
        (sibling, fits_default): (Option<Span>, bool),
    ) {
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.opaque_conversions.push(super::OpaqueConversion {
            function,
            source: Ty::i32_ty(),
            expected: target.clone(),
            span,
            literal: Some(super::ConversionLiteral::Int(value)),
            borrow_slot: false,
            operand: Some(operand),
            expected_member: None,
            sibling,
            fits_default,
            float_only: false,
        });
    }

    /// Records the innermost negation of a hex or binary literal under a
    /// further `-`, written beside a bare type-parameter operand, whose
    /// negated `value` does not fit `i32`; `span` is that negation's.
    ///
    /// Only a float instance judges the record, reporting `E10202` at the
    /// negation as the concrete operand beside a float does; any other
    /// instance types the whole operand as its `i32` value.
    fn record_float_only_negation(
        &mut self,
        value: i128,
        target: &Ty,
        span: Span,
        operand: Option<super::LiteralOperand>,
    ) {
        let Some(function) = self.function_name.clone() else {
            return;
        };
        self.opaque_conversions.push(super::OpaqueConversion {
            function,
            source: Ty::i32_ty(),
            expected: target.clone(),
            span,
            literal: Some(super::ConversionLiteral::Int(value)),
            borrow_slot: false,
            operand,
            expected_member: None,
            sibling: None,
            fits_default: false,
            float_only: true,
        });
    }

    /// The integer scalar a destination context supplies, if any.
    ///
    /// Only an integer scalar supplies a literal context. A float, `bool`, or
    /// non-scalar destination leaves the literal at its default type so the
    /// ordinary conversion reports the mismatch.
    fn integer_context(expected: &Ty) -> Option<ScalarType> {
        match expected.kind {
            TyKind::Scalar(scalar) if is_integer_scalar(scalar) => Some(scalar),
            _ => None,
        }
    }

    /// Types an integer literal for an integer target, reporting a literal
    /// that does not fit.
    fn literal_type(&mut self, span: Span, value: i128, target: &Ty) -> Ty {
        self.clear_pending_default(span);
        if let TyKind::Scalar(scalar) = target.kind {
            if !int_fits(value, scalar) {
                self.error(
                    "E10202",
                    format!("literal does not fit '{}'", target.display()),
                    "use a wider type or a hex/binary form",
                    span,
                );
            }
        }
        target.clone()
    }

    /// Computes the result of a binary operator from its operand types.
    fn binary_result(
        &mut self,
        op: BinaryOp,
        left_ty: &Ty,
        left_span: Span,
        right_ty: &Ty,
        right_span: Span,
    ) -> Ty {
        match op {
            BinaryOp::LogicalAnd | BinaryOp::LogicalOr => {
                self.require_bool(left_ty, left_span);
                self.require_bool(right_ty, right_span);
                Ty::boolean()
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                // A view is nullable by definition, so comparing it with the
                // `null` literal is its emptiness test: the emitter lowers the
                // pairing to a pointer test and the ownership walk narrows the
                // place. Every other pairing keeps the operand rules, so two
                // slice views still have no defined equality, a view never
                // pairs with a non-null operand, and an untyped operand is
                // not a null literal.
                let null_on_either_side = null_operand(left_ty) || null_operand(right_ty);
                let view_on_either_side = is_view(left_ty) || is_view(right_ty);
                if !(null_on_either_side && view_on_either_side) {
                    if !comparable(left_ty) {
                        self.report_operator(op, left_ty, left_span);
                    } else if !comparable(right_ty) {
                        self.report_operator(op, right_ty, right_span);
                    } else if left_ty.is_bool() && right_ty.is_integer() {
                        self.report_bool_integer_pair(right_ty, right_span);
                    } else if right_ty.is_bool() && left_ty.is_integer() {
                        self.report_bool_integer_pair(left_ty, left_span);
                    }
                }
                Ty::boolean()
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                if !orderable(left_ty) {
                    self.report_operator(op, left_ty, left_span);
                } else if !orderable(right_ty) {
                    self.report_operator(op, right_ty, right_span);
                } else if left_ty.is_numeric() && right_ty.is_numeric() {
                    // Two numeric operands must unify; `bool` operands are
                    // orderable but are not numeric, so a comparison of a
                    // boolean result with a number is left alone.
                    if unify_numeric(left_ty, right_ty).is_none() {
                        self.error(
                            "E10200",
                            format!(
                                "cannot convert '{}' to '{}' implicitly",
                                left_ty.display(),
                                right_ty.display()
                            ),
                            "use an explicit cast `T(expr)`",
                            left_span,
                        );
                    }
                }
                Ty::boolean()
            }
            BinaryOp::Add | BinaryOp::Sub => {
                if let Some(result) = pointer_arithmetic(op, left_ty, right_ty) {
                    result
                } else {
                    self.arithmetic(op, left_ty, left_span, right_ty, right_span)
                }
            }
            BinaryOp::Mul | BinaryOp::Div => {
                self.arithmetic(op, left_ty, left_span, right_ty, right_span)
            }
            BinaryOp::Rem | BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor => {
                if !self.require_integer_operands(op, left_ty, left_span, right_ty, right_span) {
                    return Ty::unknown();
                }
                self.integer_result(left_ty, left_span, right_ty, right_span)
            }
            BinaryOp::Shl | BinaryOp::Shr => {
                if !self.require_integer_operands(op, left_ty, left_span, right_ty, right_span) {
                    return Ty::unknown();
                }
                left_ty.clone()
            }
        }
    }

    /// Reports `E10200` for a `bool` compared with an integer by `==` or `!=`.
    ///
    /// `bool` is not an integer: it converts to or from one only through an
    /// explicit cast (TY-1), so `b == 1` is as wrong as `b + 1`. The report
    /// sits at the integer operand, which is the side that would have to
    /// convert.
    fn report_bool_integer_pair(&mut self, integer_ty: &Ty, integer_span: Span) {
        self.error(
            "E10200",
            format!("cannot convert '{}' to 'bool' implicitly", integer_ty.display()),
            "use an explicit cast `T(expr)`",
            integer_span,
        );
    }

    /// Types `+ - * /`, which accept integers and floats.
    fn arithmetic(
        &mut self,
        op: BinaryOp,
        left_ty: &Ty,
        left_span: Span,
        right_ty: &Ty,
        right_span: Span,
    ) -> Ty {
        if left_ty.is_unknown() || left_ty.is_param() {
            return right_ty.clone();
        }
        if right_ty.is_unknown() || right_ty.is_param() {
            return left_ty.clone();
        }
        if left_ty.is_numeric() && right_ty.is_numeric() {
            if let Some(unified) = unify_numeric(left_ty, right_ty) {
                return unified;
            }
            self.error(
                "E10200",
                format!(
                    "cannot convert '{}' to '{}' implicitly",
                    left_ty.display(),
                    right_ty.display()
                ),
                "use an explicit cast `T(expr)`",
                left_span,
            );
            return left_ty.clone();
        }
        if !left_ty.is_numeric() {
            self.report_operator(op, left_ty, left_span);
        } else {
            self.report_operator(op, right_ty, right_span);
        }
        Ty::unknown()
    }

    /// Unifies two operands already known to be integers.
    fn integer_result(&mut self, left_ty: &Ty, left_span: Span, right_ty: &Ty, _right_span: Span) -> Ty {
        if left_ty.is_unknown() || left_ty.is_param() {
            return right_ty.clone();
        }
        if right_ty.is_unknown() || right_ty.is_param() {
            return left_ty.clone();
        }
        if let Some(unified) = unify_numeric(left_ty, right_ty) {
            return unified;
        }
        self.error(
            "E10200",
            format!(
                "cannot convert '{}' to '{}' implicitly",
                left_ty.display(),
                right_ty.display()
            ),
            "use an explicit cast `T(expr)`",
            left_span,
        );
        left_ty.clone()
    }

    /// Reports that the operator is not defined for a type.
    fn report_operator(&mut self, op: BinaryOp, ty: &Ty, span: Span) {
        self.error(
            "E10222",
            format!(
                "operator '{}' is not defined for '{}'",
                binary_spelling(op),
                ty.display()
            ),
            "convert explicitly or use a supported operator",
            span,
        );
    }

    /// Requires an integer operand, reporting `E10222` otherwise.
    ///
    /// Returns false when it reported, so a caller can avoid a second report
    /// for the same operator on a pair of operands that share the cause.
    fn require_integer(&mut self, ty: &Ty, op: &str, span: Span) -> bool {
        if ty.is_integer() || ty.is_unknown() || ty.is_param() {
            return true;
        }
        self.error(
            "E10222",
            format!("operator '{op}' is not defined for '{}'", ty.display()),
            "convert explicitly or use a supported operator",
            span,
        );
        false
    }

    /// Requires integer operands for an integer-only operator (`%`, `&`, `|`,
    /// `^`, `<<`, `>>`), reporting `E10222` at the first operand that is not
    /// one; returns false when it reported.
    ///
    /// A rejected operator has no result type, exactly as a rejected `+`
    /// has none, so the caller types it unknown and nothing that uses the
    /// result reports again.
    fn require_integer_operands(
        &mut self,
        op: BinaryOp,
        left_ty: &Ty,
        left_span: Span,
        right_ty: &Ty,
        right_span: Span,
    ) -> bool {
        let spelling = binary_spelling(op);
        self.require_integer(left_ty, spelling, left_span)
            && self.require_integer(right_ty, spelling, right_span)
    }

    /// Requires an integer or float operand, reporting `E10222` otherwise.
    fn require_numeric(&mut self, ty: &Ty, op: &str, span: Span) -> bool {
        if ty.is_numeric() || ty.is_unknown() || ty.is_param() {
            return true;
        }
        self.error(
            "E10222",
            format!("operator '{op}' is not defined for '{}'", ty.display()),
            "convert explicitly or use a supported operator",
            span,
        );
        false
    }

    /// Types `cond ? a : b`, judging each arm against the destination when
    /// one is known.
    ///
    /// The expected type reaches both arm checks so a literal takes the
    /// destination's type, and a null arm is judged against the destination
    /// before unification would swallow the null shape. An arm type that still
    /// names a type parameter keeps the declaration's acceptance: the
    /// per-instance audit re-applies this rule to the substituted arms.
    pub(super) fn check_conditional(
        &mut self,
        condition: &Expr,
        then_value: &Expr,
        else_value: &Expr,
        expected: Option<&Ty>,
        span: Span,
        in_condition: bool,
        judged_operand: bool,
    ) -> Ty {
        let condition_ty = self.check_condition_value(condition);
        self.require_condition(condition, &condition_ty);
        let then_ty = self.check_value(then_value, expected);
        let else_ty = self.check_value(else_value, expected);
        // An arm that is an imported enum member is judged with its enum type,
        // so the arms agree or report as the module-local member's arms do.
        // The recorded arm types stay what the site records and returns: a
        // conditional of two such members keeps the type the emitter reads.
        let then_judged = self.judged_type(then_value, &then_ty);
        let else_judged = self.judged_type(else_value, &else_ty);
        let judged_arm = then_judged != then_ty || else_judged != else_ty;
        let mut null_reported = if let Some(expected) = expected {
            self.report_null_conditional_arm(&then_ty, expected, then_value.span)
                | self.report_null_conditional_arm(&else_ty, expected, else_value.span)
        } else {
            false
        };
        // A conditional with no written destination settles its null arm
        // against the sibling. A concrete non-nullable result that cannot hold
        // the empty state rejects the null at its own span; a view-like result
        // keeps the empty state, and a handle/`Box` result is nullable and is
        // judged later at the use.
        let settled_is_bool = crate::types::conditional_result(&then_judged, &else_judged)
            .is_some_and(|result| result.is_bool());
        if expected.is_none() && (!in_condition || settled_is_bool) {
            if matches!(
                crate::types::settle_null_arm(&then_judged, &else_judged),
                Some(crate::types::NullArmSettlement::NotAllowed)
            ) {
                self.report_null_literal(then_value.span);
                null_reported = true;
            }
            if matches!(
                crate::types::settle_null_arm(&else_judged, &then_judged),
                Some(crate::types::NullArmSettlement::NotAllowed)
            ) {
                self.report_null_literal(else_value.span);
                null_reported = true;
            }
        }
        // The arm types are still open at the declaration, so the instance
        // decides whether they agree and whether a null arm reaches a
        // non-nullable destination. The site records its arms and the
        // destination it has so far; a generic call attaches its resolved
        // parameter later, and the module finish turns every open site into
        // the deferred duty.
        let key = then_value as *const Expr as usize;
        // A null arm whose destination is still open is judged at the
        // instance too: the substituted destination decides whether the null
        // is legal. An arm whose type stays unknown at the declaration can be
        // an opaque member read whose concrete type decides the arm rule, so
        // the instance resolves it before judging.
        let open_destination = expected.is_some_and(contains_param);
        let null_arm = is_null_shaped(&then_ty) || is_null_shaped(&else_ty);
        // A nullable-typed arm at a destination that still names a type
        // parameter is judged by the instance too: the substituted
        // destination decides whether the arm's possible null is legal.
        let nullable_arm = then_ty.nullable || else_ty.nullable;
        let unresolved_arm = (then_ty.is_unknown() && !is_null_shaped(&then_ty))
            || (else_ty.is_unknown() && !is_null_shaped(&else_ty));
        let arms = super::ConditionalArms {
            function: self.function_name.clone(),
            then_ty: then_ty.clone(),
            else_ty: else_ty.clone(),
            then_span: then_value.span,
            else_span: else_value.span,
            then_member: super::expr::member_read_name(unwrap_unsafe(then_value)),
            else_member: super::expr::member_read_name(unwrap_unsafe(else_value)),
            then_read: read_span_of_arm(then_value),
            else_read: read_span_of_arm(else_value),
            then_base: super::expr::plain_binding_root(then_value),
            else_base: super::expr::plain_binding_root(else_value),
            span,
            condition: in_condition,
            judged_operand,
            destination: expected.cloned(),
            opaque: contains_param(&then_ty)
                || contains_param(&else_ty)
                || unresolved_arm
                || ((null_arm || nullable_arm) && open_destination),
            null_reported,
        };
        match self.conditional_index.get(&key).copied() {
            Some(index) => self.conditional_arms[index] = arms,
            None => {
                self.conditional_index.insert(key, self.conditional_arms.len());
                self.conditional_arms.push(arms);
            }
        }
        if judged_arm && !null_reported && crate::types::conditional_result(&then_judged, &else_judged).is_none() {
            self.error(
                "E10200",
                format!(
                    "cannot convert '{}' to '{}' implicitly",
                    else_judged.display(),
                    then_judged.display()
                ),
                "use an explicit cast `T(expr)`",
                else_value.span,
            );
            return then_ty;
        }
        if let Some(result) = crate::types::conditional_result(&then_ty, &else_ty) {
            return result;
        }
        // Two distinct capturing closures have different environment types, so
        // no single callable value can carry either arm. The conditional is an
        // ephemeral closure, not a conversion between two matching closure
        // types.
        if then_ty.is_closure() && else_ty.is_closure() {
            self.error(
                "E10404",
                "closures are ephemeral and cannot be stored, returned, or captured",
                "pass the lambda directly",
                span,
            );
            return Ty::unknown();
        }
        self.error(
            "E10200",
            format!(
                "cannot convert '{}' to '{}' implicitly",
                else_ty.display(),
                then_ty.display()
            ),
            "use an explicit cast `T(expr)`",
            else_value.span,
        );
        then_ty
    }

    /// Reports the null rule at a null literal used where no null value is legal.
    ///
    /// The annotated `bool` control, the explicit cast, and the unary `!`
    /// spelling all reject the empty state with `E10012`; the help names the
    /// two ways to give the value a legal type or avoid it.
    pub(super) fn report_null_literal(&mut self, span: Span) {
        self.error(
            "E10012",
            "'null' is not allowed here",
            "declare the type `T?` or avoid the empty state",
            span,
        );
    }

    /// Reports the null rule for one conditional arm at a known destination.
    ///
    /// A destination that is nullable or still open accepts the null arm. A
    /// concrete non-nullable destination reports at the arm, exactly where the
    /// null is written.
    pub(super) fn report_null_conditional_arm(
        &mut self,
        arm_ty: &Ty,
        expected: &Ty,
        span: Span,
    ) -> bool {
        if crate::types::null_arm_needs_report(arm_ty, expected) {
            self.error(
                "E10012",
                "'null' is not allowed here",
                "declare the type `T?` or avoid the empty state",
                span,
            );
            return true;
        }
        false
    }

    /// Attaches a conditional's destination and reports whether the site is
    /// deferred to its instance.
    ///
    /// A conditional argument to a generic call is typed before the type
    /// arguments are inferred, so its destination is known only afterwards.
    /// The site keeps the destination for the instance audit and the ordinary
    /// deferred conversion is skipped: the conditional's own duty judges both
    /// the arm agreement and the resolved result against it, so one site
    /// reports once exactly as its concrete twin does.
    pub(super) fn note_conditional_destination(&mut self, expr: &Expr, expected: &Ty) -> bool {
        let ExprKind::Conditional { then_value, .. } = &expr.kind else {
            return false;
        };
        let key = &**then_value as *const Expr as usize;
        let Some(index) = self.conditional_index.get(&key).copied() else {
            return false;
        };
        let arms = &mut self.conditional_arms[index];
        // A null arm at a still-open destination is judged by the instance:
        // the substituted destination decides whether the null is legal.
        let open_destination = contains_param(expected);
        let null_arm = is_null_shaped(&arms.then_ty) || is_null_shaped(&arms.else_ty);
        let nullable_arm = arms.then_ty.nullable || arms.else_ty.nullable;
        if open_destination && (null_arm || nullable_arm) {
            arms.opaque = true;
        }
        arms.destination = Some(expected.clone());
        arms.opaque
    }

    /// Applies a resolved destination to a conditional's null arms.
    ///
    /// A generic call types its arguments before its type arguments are
    /// inferred, so a conditional argument's null arm has no destination then.
    /// The recorded arm types let the call site apply the null rule once the
    /// parameter resolves, without walking the expression a second time. The
    /// same helper serves the `if` condition, a cast, and a binary operand:
    /// each is a non-nullable context that the conditional's result feeds.
    pub(super) fn judge_conditional_argument(&mut self, expr: &Expr, expected: &Ty) {
        let ExprKind::Conditional { then_value, .. } = &expr.kind else {
            return;
        };
        let key = &**then_value as *const Expr as usize;
        let Some(index) = self.conditional_index.get(&key).copied() else {
            return;
        };
        let arms = &self.conditional_arms[index];
        // A site whose arms still name a type parameter is judged by the
        // instance audit, which substitutes the same destination.
        if arms.opaque {
            return;
        }
        // A site that already reported at the declaration (a written
        // destination or an inferred null-arm settlement) reports once.
        if arms.null_reported {
            return;
        }
        let (then_ty, else_ty, then_span, else_span) =
            (arms.then_ty.clone(), arms.else_ty.clone(), arms.then_span, arms.else_span);
        self.report_null_conditional_arm(&then_ty, expected, then_span);
        self.report_null_conditional_arm(&else_ty, expected, else_span);
    }

    /// Types an assignment, which has a `void` result.
    pub(super) fn check_assign(&mut self, op: AssignOp, target: &Expr, value: &Expr) -> Ty {
        // A dotted target that names a type (its head is a type name, or a
        // module path reaches a type) names no value, so it reports once, as
        // an undeclared head does, and not as a non-place.
        if let ExprKind::Qualified(name) = &target.kind {
            if name.segments.len() >= 2
                && (self.reject_type_name_head(&name.segments[0], target.span)
                    || self.reject_module_type_path(name, target.span))
            {
                self.check_value(value, None);
                return Ty::void();
            }
        }
        if !self.is_place(target) {
            self.error(
                "E10221",
                "left side of an assignment must be a place",
                "assign to a variable, field, or element",
                target.span,
            );
        }
        // Writing a captured binding needs a `[borrow x]` capture; a copy or a
        // read-only borrow cannot be written.
        self.reject_capture_write(target);
        let target_ty = self.check_value(target, None);
        match op {
            AssignOp::Assign => {
                // A local inferred from an imported enum member is judged as
                // that enum, so a store into it converts as into the
                // module-local twin.
                let slot_ty = if target_ty.is_unknown() && !target_ty.nullable {
                    self.judged_type(target, &target_ty)
                } else {
                    target_ty.clone()
                };
                self.check_into_slot(value, &slot_ty);
                // A store into an unresolved local replaces its recorded
                // shape, so a later raw cast follows the latest lexically
                // checked value rather than its first initializer.
                if super::needs_raw_cast_origin(&target_ty) {
                    if let Some(name) = plain_binding_name(target) {
                        let origin = std::rc::Rc::new(self.raw_cast_operand(value));
                        self.set_binding_origin(name, origin);
                    }
                }
                // A capture moved through the store is recorded with the
                // destination. A borrowed capture is recorded only at a
                // writable lend destination — the out-slot class, where the
                // store writes through the caller's storage; a local, a
                // member, or a plain view destination keeps the frozen
                // lend-store report.
                let lends = match &target.kind {
                    ExprKind::Name(name) => self.binding_lends(name),
                    _ => false,
                };
                self.record_store_capture_move(value, &target_ty, lends);
            }
            _ => {
                let value_ty = self.check_value(value, None);
                // `x op= y` is `x = x op y`, and a target with the null shape
                // has no operator surface, so it reports at the target, as
                // `x = x op y` reports at its left operand.
                if is_null_shaped(&target_ty) {
                    self.report_null_literal(target.span);
                    return Ty::void();
                }
                // `x op= y` is `x = x op y`, so an imported enum member on
                // either side is an operand of the enum type, as in the
                // equivalent binary operator.
                let target_ty = self.judged_type(target, &target_ty);
                let value_ty = self.judged_type(value, &value_ty);
                // `x op= null` is `x = x op null`, and no arithmetic operator
                // takes the null shape, so it reports as the plain operator
                // does, before a pointer target could take it as an offset.
                if is_null_shaped(&value_ty) && !is_null_shaped(&target_ty) {
                    self.report_null_literal(value.span);
                    return Ty::void();
                }
                // A compound assignment is `x = x op y`, so a literal right
                // operand takes the target's type exactly as it would in the
                // equivalent binary operator.
                let operand = Some(super::LiteralOperand::Other);
                // The target is a place, not an operation value, so the
                // literal depends on no sibling rejection.
                let value_ty = match self.adapt_literal(value, &target_ty, operand, None) {
                    Some(adapted) => adapted,
                    None => {
                        self.record_literal_beside_member(value, target, &target_ty, operand, None);
                        value_ty
                    }
                };
                if let Some(binary) = op.binary_op() {
                    let whole = Span::new(target.span.file, target.span.start as usize, value.span.end as usize);
                    self.record_opaque_arithmetic(
                        binary,
                        whole,
                        (target, &target_ty, target.span),
                        (value, &value_ty, value.span),
                        true,
                    );
                    // `x op= y` is `x = x op y`, so the operator result must
                    // convert back to the target exactly as the equivalent
                    // assignment would.
                    let result =
                        self.binary_result(binary, &target_ty, target.span, &value_ty, value.span);
                    self.check_conversion(&result, &target_ty, value.span);
                }
            }
        }
        Ty::void()
    }

    /// True when the expression may stand on the left of an assignment.
    pub(super) fn is_place(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Name(_) => true,
            // An element store needs a place base exactly as a member store
            // does. The walk recurses into the index's base, so an indexing
            // step whose base chain carries no member between a conditional
            // and the index reports the place rule rather than silently
            // dropping the store; a member step above the index is judged by
            // the member arm.
            ExprKind::Index { base, .. } => self.is_place(base),
            // The parser spells `value.field` as a dotted name, so a dotted name
            // that starts with a value in scope is a place just like a field.
            ExprKind::Qualified(name) => {
                name.segments.len() >= 2 && self.name_is_value(&name.segments[0])
            }
            ExprKind::Unary {
                op: UnaryOp::Deref, ..
            } => true,
            ExprKind::Member { base, .. } => self.is_place(base),
            // The unsafe wrapper is transparent to the place it wraps: a field
            // or element write through a raw pointer is still a place, while a
            // selection it wraps is not.
            ExprKind::Unsafe(inner) => self.is_place(inner),
            _ => false,
        }
    }
}

/// True for the operators whose operand surface depends on the operand
/// types: arithmetic, `%`, the bitwise operators, and the shifts.
fn is_arithmetic_operator(op: BinaryOp) -> bool {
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

/// The operand an arithmetic, bitwise, or shift operator rejects, when it
/// rejects one: `Some(true)` for the left operand, `Some(false)` for the
/// right, `None` when the operator takes both.
///
/// This is the concrete operator rule of [`Checker::check_binary`], shared
/// with the per-instance audit so an instance reports exactly what the
/// concrete expression reports: `+ - * /` take numbers (and `+`/`-` advance a
/// `raw` pointer), `%`, the bitwise operators, and the shifts take integers,
/// and the left operand reports first. An operand still unresolved is taken.
pub(crate) fn rejected_arithmetic_operand(op: BinaryOp, left: &Ty, right: &Ty) -> Option<bool> {
    let open = |ty: &Ty| ty.is_unknown() || ty.is_param();
    if !is_arithmetic_operator(op) || open(left) || open(right) {
        return None;
    }
    let takes = |ty: &Ty| match op {
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => ty.is_numeric(),
        _ => ty.is_integer(),
    };
    if pointer_arithmetic(op, left, right).is_some() {
        return None;
    }
    if !takes(left) {
        Some(true)
    } else if !takes(right) {
        Some(false)
    } else {
        None
    }
}

/// True when an integer literal expression fits its own default type, as
/// the concrete checker judges a literal no context adapts: a decimal literal
/// must fit `i32` (a negated one by its negated value), while a hex or binary
/// literal may use the full unsigned 32-bit width. Any other expression is
/// taken.
fn literal_fits_default(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(value, Radix::Decimal) => int_fits(*value as i128, ScalarType::I32),
        ExprKind::Int(value, _) => int_fits(*value as i128, ScalarType::U32),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => match operand.kind {
            ExprKind::Int(_, Radix::Decimal) => int_literal_value(expr).map_or(true, |value| int_fits(value, ScalarType::I32)),
            ExprKind::Int(value, _) => int_fits(value as i128, ScalarType::U32),
            _ => true,
        },
        _ => true,
    }
}

/// The innermost negation of a hex or binary literal under one or more `-`
/// (`-0xFFFFFFFF`, `-(0xFFFFFFFF)`, the inner `-0xFFFFFFFF` of
/// `- -0xFFFFFFFF`): its value with the sign applied, its span, and the
/// literal's span. `None` for any other shape, a decimal literal included,
/// whose negation the unary check already judges by value.
fn negated_bit_pattern_literal(expr: &Expr) -> Option<(i128, Span, Span)> {
    let ExprKind::Unary {
        op: UnaryOp::Neg,
        operand,
    } = &expr.kind
    else {
        return None;
    };
    match operand.kind {
        ExprKind::Int(value, Radix::Hex | Radix::Binary) => Some((-(value as i128), expr.span, operand.span)),
        _ => negated_bit_pattern_literal(operand),
    }
}

/// The expression an `unsafe` wrapper holds, however many wrap it; any other
/// expression is itself. The wrapper leaves the value and its type alone.
pub(super) fn unwrap_unsafe(expr: &Expr) -> &Expr {
    match &expr.kind {
        ExprKind::Unsafe(inner) => unwrap_unsafe(inner),
        _ => expr,
    }
}

/// The span whose start identifies a conditional arm's recorded read: the
/// arm's own span, or the wrapped read's when the arm is an `unsafe` wrapper.
fn read_span_of_arm(arm: &Expr) -> Span {
    if matches!(arm.kind, ExprKind::Unsafe(_)) {
        unwrap_unsafe(arm).span
    } else {
        arm.span
    }
}

/// True for the six comparison operators: `==`, `!=`, `<`, `<=`, `>`, `>=`.
fn is_comparison_operator(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    )
}

/// The operand a comparison operator rejects, when it rejects one:
/// `Some(true)` for the left operand, `Some(false)` for the right, `None`
/// when the operator takes both.
///
/// This is the operator-availability part of [`Checker::binary_result`],
/// shared with the per-instance audit: `==` and `!=` need operands that
/// support equality (a view compared with the `null` shape excepted), the
/// ordering operators need numeric operands, and the left operand reports
/// first. An operand still unresolved is taken.
pub(crate) fn rejected_comparison_operand(op: BinaryOp, left: &Ty, right: &Ty) -> Option<bool> {
    let takes: fn(&Ty) -> bool = match op {
        BinaryOp::Eq | BinaryOp::Ne => {
            let null_on_either_side = null_operand(left) || null_operand(right);
            if null_on_either_side && (is_view(left) || is_view(right)) {
                return None;
            }
            comparable
        }
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => orderable,
        _ => return None,
    };
    if !takes(left) {
        Some(true)
    } else if !takes(right) {
        Some(false)
    } else {
        None
    }
}

/// True when an ordering operator's numeric operands cannot unify.
///
/// This is the conversion part of [`Checker::binary_result`]'s ordering arm,
/// shared with the per-instance audit: two numeric operands must unify, and
/// the report lands at the left operand. A `bool` is orderable-checked
/// separately and is not numeric, so it never reaches this rule.
pub(crate) fn ordering_pair_rejected(left: &Ty, right: &Ty) -> bool {
    left.is_numeric() && right.is_numeric() && unify_numeric(left, right).is_none()
}

/// True when an arithmetic or bitwise operator's resolved operands do not
/// unify, so the concrete checker reports `E10200` at the left operand.
///
/// This is the unification part of [`Checker::arithmetic`] and
/// [`Checker::integer_result`], shared with the per-instance audit: `+ - * /`
/// unify two numbers and `% & | ^` two integers; a shift keeps its left
/// operand's type and unifies nothing. A pair the operator rejects for its
/// own operands, a pointer offset, or an unresolved operand is judged
/// elsewhere, so it is never rejected here.
pub(crate) fn numeric_pair_rejected(op: BinaryOp, left: &Ty, right: &Ty) -> bool {
    let takes: fn(&Ty) -> bool = match op {
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => Ty::is_numeric,
        BinaryOp::Rem | BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor => Ty::is_integer,
        _ => return false,
    };
    takes(left) && takes(right) && unify_numeric(left, right).is_none()
}

/// True when a unary `-` or `~` rejects its resolved operand.
///
/// This is the concrete rule of [`Checker::check_unary`], shared with the
/// per-instance audit: `-` needs a number and `~` needs an integer. An
/// operand still unresolved is taken, and every other unary operator is
/// judged elsewhere.
pub(crate) fn rejected_unary_operand(op: UnaryOp, operand: &Ty) -> bool {
    if operand.is_unknown() || operand.is_param() {
        return false;
    }
    match op {
        UnaryOp::Neg => !operand.is_numeric(),
        UnaryOp::BitNot => !operand.is_integer(),
        _ => false,
    }
}

/// The source spelling of a binary operator, for diagnostics.
pub(crate) fn operator_spelling(op: BinaryOp) -> &'static str {
    binary_spelling(op)
}

/// The source spelling of a unary operator, for diagnostics.
pub(crate) fn unary_operator_spelling(op: UnaryOp) -> &'static str {
    unary_spelling(op)
}

/// Types pointer arithmetic when an operand is a raw pointer.
///
/// `raw T + n`, `n + raw T`, and `raw T - n` all yield `raw T`. The operation
/// itself is legal only inside `unsafe`; the type layer accepts it so the
/// unsafe-context check owns the diagnostic instead of reporting an undefined
/// operator. Any other shape, including `raw - raw`, is left to the ordinary
/// arithmetic rules.
pub(crate) fn pointer_arithmetic(op: BinaryOp, left_ty: &Ty, right_ty: &Ty) -> Option<Ty> {
    let left_pointer = matches!(left_ty.kind, TyKind::Raw(_));
    let right_pointer = matches!(right_ty.kind, TyKind::Raw(_));
    match op {
        BinaryOp::Add if left_pointer && offset_operand(right_ty) => Some(left_ty.clone()),
        BinaryOp::Add if right_pointer && offset_operand(left_ty) => Some(right_ty.clone()),
        BinaryOp::Sub if left_pointer && offset_operand(right_ty) => Some(left_ty.clone()),
        _ => None,
    }
}

/// True for an operand that advances a raw pointer: an integer, an opaque
/// type, or a generic parameter.
fn offset_operand(ty: &Ty) -> bool {
    ty.is_integer() || ty.is_unknown() || ty.is_param()
}

/// True for a type that supports ordering with `<`, `<=`, `>`, `>=`.
///
/// Ordering is defined for the numeric scalars only. `bool` is a scalar for
/// storage but is not a number and has no ordering, so it is excluded.
fn orderable(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Scalar(scalar) => *scalar != ScalarType::Bool,
        TyKind::Unknown | TyKind::Param(_) => true,
        _ => false,
    }
}

/// True for a type that supports `==` and `!=`.
fn comparable(ty: &Ty) -> bool {
    matches!(
        ty.kind,
        TyKind::Scalar(_)
            | TyKind::Enum(_)
            | TyKind::Raw(_)
            | TyKind::Handle(_)
            | TyKind::Box(_)
            | TyKind::CString
    ) || ty.is_unknown()
        || ty.is_param()
}

/// True for a nullable unknown type: the `null` literal's shape.
///
/// The null literal types as a nullable unknown, while an untyped local or an
/// unresolved operand is unknown *without* the flag. Only a nullable unknown
/// may pair with a view, so an untyped operand keeps the operand rules and
/// reports on the view side instead of emitting a comparison C cannot
/// represent. A binding initialized from `null` shares the literal's type and
/// therefore pairs too; making that binding's own type and emission exact is
/// separate work.
fn null_operand(ty: &Ty) -> bool {
    ty.is_unknown() && ty.nullable
}

/// The source spelling of a binary operator.
fn binary_spelling(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::LogicalOr => "||",
        BinaryOp::LogicalAnd => "&&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::BitAnd => "&",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Rem => "%",
    }
}

/// The source spelling of a unary operator.
fn unary_spelling(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Not => "!",
        UnaryOp::BitNot => "~",
        UnaryOp::Neg => "-",
        UnaryOp::AddressOf => "&",
        UnaryOp::Deref => "*",
        UnaryOp::PreIncrement | UnaryOp::PostIncrement => "++",
        UnaryOp::PreDecrement | UnaryOp::PostDecrement => "--",
    }
}

/// The binding name a store assigns when its target is a plain local.
///
/// A member, index, or dereference target keeps the binding's own recorded
/// shape: only a whole-local store replaces it. The `unsafe` wrapper is
/// transparent to the place it wraps.
fn plain_binding_name(target: &Expr) -> Option<&str> {
    match &target.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Unsafe(inner) => plain_binding_name(inner),
        _ => None,
    }
}

