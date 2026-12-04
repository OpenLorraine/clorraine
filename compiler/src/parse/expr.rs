//! Expression parsing: precedence climbing plus the primary forms.
//!
//! Every function returns the expression with its height in nesting levels
//! (a leaf is 1). A child that sits one level below its parent (an operand
//! after the first, an argument, an element, a parenthesized expression) is
//! parsed through [`Parser::child_expression`] or between
//! [`Parser::enter`] and [`Parser::leave`]; the pass-through calls of the
//! precedence chain do not count. Every node is checked with
//! [`Parser::fits`] before it is built.

use super::*;
use crate::lex::{TemplatePart, TokenKind};

impl Parser<'_> {
    /// Parses an expression one nesting level below the construct being
    /// parsed, returning it with its height.
    ///
    /// When the level would pass the limit (or the parse is abandoned) an
    /// error expression stands in for it.
    pub(super) fn child_expression(&mut self) -> (Expr, u32) {
        if !self.enter() {
            return (self.error_expr(), 1);
        }
        let parsed = self.parse_assignment();
        self.leave();
        parsed
    }

    /// Builds `kind` as a node of `height` levels, or an error expression
    /// when the node would pass the nesting limit.
    fn node(&mut self, kind: ExprKind, start: usize, height: u32) -> (Expr, u32) {
        if !self.fits(height) {
            return (self.error_expr(), 1);
        }
        (
            Expr {
                kind,
                span: self.span_from(start),
            },
            height,
        )
    }

    /// Parses assignment, which is right-associative.
    fn parse_assignment(&mut self) -> (Expr, u32) {
        let start = self.current_start();
        let (target, target_height) = self.parse_conditional();
        let Some(op) = self.assign_op() else {
            return (target, target_height);
        };
        self.bump();
        if !self.enter() {
            return (self.error_expr(), 1);
        }
        let (value, value_height) = self.parse_assignment();
        self.leave();
        self.node(
            ExprKind::Assign {
                op,
                target: Box::new(target),
                value: Box::new(value),
            },
            start,
            1 + target_height.max(value_height),
        )
    }

    /// Assignment operator at the cursor, if any.
    fn assign_op(&self) -> Option<AssignOp> {
        let op = match self.peek_kind() {
            TokenKind::Punct(punct) => match punct {
                Punct::Eq => AssignOp::Assign,
                Punct::PlusEq => AssignOp::Add,
                Punct::MinusEq => AssignOp::Sub,
                Punct::StarEq => AssignOp::Mul,
                Punct::SlashEq => AssignOp::Div,
                Punct::PercentEq => AssignOp::Rem,
                Punct::AmpEq => AssignOp::BitAnd,
                Punct::PipeEq => AssignOp::BitOr,
                Punct::CaretEq => AssignOp::BitXor,
                Punct::ShlEq => AssignOp::Shl,
                Punct::ShrEq => AssignOp::Shr,
                _ => return None,
            },
            _ => return None,
        };
        Some(op)
    }

    /// Parses the conditional `? :` operator, which is right-associative.
    fn parse_conditional(&mut self) -> (Expr, u32) {
        let start = self.current_start();
        let (condition, condition_height) = self.parse_binary(1);
        if !self.eat_punct(Punct::Question) {
            return (condition, condition_height);
        }
        let (then_value, then_height) = self.child_expression();
        self.expect_punct(Punct::Colon);
        if !self.enter() {
            return (self.error_expr(), 1);
        }
        let (else_value, else_height) = self.parse_conditional();
        self.leave();
        self.node(
            ExprKind::Conditional {
                condition: Box::new(condition),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
            start,
            1 + condition_height.max(then_height).max(else_height),
        )
    }

    /// Precedence-climbing loop over the binary operator table.
    ///
    /// The loop builds a left-nested chain without descending, so each new
    /// node's height is checked: a long chain, or a short chain over a deep
    /// first operand, stops at the limit.
    fn parse_binary(&mut self, min_precedence: u8) -> (Expr, u32) {
        let start = self.current_start();
        let (mut left, mut left_height) = self.parse_unary();
        while let Some(op) = self.binary_op() {
            let precedence = op.precedence();
            if precedence < min_precedence {
                break;
            }
            self.bump();
            if !self.enter() {
                return (self.error_expr(), 1);
            }
            let (right, right_height) = self.parse_binary(precedence + 1);
            self.leave();
            (left, left_height) = self.node(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                start,
                1 + left_height.max(right_height),
            );
        }
        (left, left_height)
    }

    /// Binary operator at the cursor, if any.
    fn binary_op(&self) -> Option<BinaryOp> {
        let op = match self.peek_kind() {
            TokenKind::Punct(Punct::PipePipe) => BinaryOp::LogicalOr,
            TokenKind::Punct(Punct::AmpAmp) => BinaryOp::LogicalAnd,
            TokenKind::Punct(Punct::Pipe) => BinaryOp::BitOr,
            TokenKind::Punct(Punct::Caret) => BinaryOp::BitXor,
            TokenKind::Punct(Punct::Amp) => BinaryOp::BitAnd,
            TokenKind::Punct(Punct::EqEq) => BinaryOp::Eq,
            TokenKind::Punct(Punct::BangEq) => BinaryOp::Ne,
            TokenKind::Punct(Punct::Lt) => BinaryOp::Lt,
            TokenKind::Punct(Punct::LtEq) => BinaryOp::Le,
            TokenKind::Punct(Punct::Gt) => BinaryOp::Gt,
            TokenKind::Punct(Punct::GtEq) => BinaryOp::Ge,
            TokenKind::Punct(Punct::Shl) => BinaryOp::Shl,
            TokenKind::Punct(Punct::Shr) => BinaryOp::Shr,
            TokenKind::Punct(Punct::Plus) => BinaryOp::Add,
            TokenKind::Punct(Punct::Minus) => BinaryOp::Sub,
            TokenKind::Punct(Punct::Star) => BinaryOp::Mul,
            TokenKind::Punct(Punct::Slash) => BinaryOp::Div,
            TokenKind::Punct(Punct::Percent) => BinaryOp::Rem,
            _ => return None,
        };
        Some(op)
    }

    /// Parses the operand of a prefix operator or `unsafe`, one level below.
    fn prefix_operand(&mut self) -> (Expr, u32) {
        if !self.enter() {
            return (self.error_expr(), 1);
        }
        let operand = self.parse_unary();
        self.leave();
        operand
    }

    /// Parses prefix operators, `unsafe` expressions, and postfix chains.
    fn parse_unary(&mut self) -> (Expr, u32) {
        let start = self.current_start();
        if self.at_keyword(Keyword::Unsafe) {
            self.bump();
            let (operand, height) = self.prefix_operand();
            return self.node(ExprKind::Unsafe(Box::new(operand)), start, 1 + height);
        }
        let op = match self.peek_kind() {
            TokenKind::Punct(Punct::Bang) => Some(UnaryOp::Not),
            TokenKind::Punct(Punct::Tilde) => Some(UnaryOp::BitNot),
            TokenKind::Punct(Punct::Minus) => Some(UnaryOp::Neg),
            TokenKind::Punct(Punct::Amp) => Some(UnaryOp::AddressOf),
            TokenKind::Punct(Punct::Star) => Some(UnaryOp::Deref),
            TokenKind::Punct(Punct::PlusPlus) => Some(UnaryOp::PreIncrement),
            TokenKind::Punct(Punct::MinusMinus) => Some(UnaryOp::PreDecrement),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let (operand, height) = self.prefix_operand();
            return self.node(
                ExprKind::Unary {
                    op,
                    operand: Box::new(operand),
                },
                start,
                1 + height,
            );
        }
        self.parse_postfix()
    }

    /// Parses a primary expression followed by its postfix operators.
    ///
    /// Like the binary loop, the postfix loop builds a left-nested chain
    /// without descending, so each new node's height is checked.
    fn parse_postfix(&mut self) -> (Expr, u32) {
        let start = self.current_start();
        let (mut expr, mut height) = self.parse_primary();
        loop {
            if self.at_punct(Punct::LParen) {
                let (args, args_height) = self.parse_call_args();
                (expr, height) = self.node(
                    ExprKind::Call {
                        callee: Box::new(expr),
                        type_args: Vec::new(),
                        args,
                    },
                    start,
                    1 + height.max(args_height),
                );
            } else if self.at_punct(Punct::LBracket) {
                self.bump();
                let (index, index_height) = self.child_expression();
                self.expect_punct(Punct::RBracket);
                (expr, height) = self.node(
                    ExprKind::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                    },
                    start,
                    1 + height.max(index_height),
                );
            } else if self.at_punct(Punct::Dot) {
                self.bump();
                let Some((name, _)) = self.expect_ident() else {
                    break;
                };
                (expr, height) = self.node(
                    ExprKind::Member {
                        base: Box::new(expr),
                        name,
                    },
                    start,
                    1 + height,
                );
            } else if self.at_punct(Punct::PlusPlus) {
                self.bump();
                (expr, height) = self.postfix_update(expr, height, UnaryOp::PostIncrement, start);
            } else if self.at_punct(Punct::MinusMinus) {
                self.bump();
                (expr, height) = self.postfix_update(expr, height, UnaryOp::PostDecrement, start);
            } else {
                break;
            }
        }
        (expr, height)
    }

    /// Wraps an expression in a postfix `++`/`--` node.
    fn postfix_update(
        &mut self,
        expr: Expr,
        height: u32,
        op: UnaryOp,
        start: usize,
    ) -> (Expr, u32) {
        self.node(
            ExprKind::Unary {
                op,
                operand: Box::new(expr),
            },
            start,
            1 + height,
        )
    }

    /// Parses `( arguments )`, returning the arguments and the greatest
    /// argument height (0 for none).
    fn parse_call_args(&mut self) -> (Vec<Arg>, u32) {
        let mut args = Vec::new();
        let mut height = 0;
        self.expect_punct(Punct::LParen);
        if !self.at_punct(Punct::RParen) {
            loop {
                let start = self.current_start();
                let marker = self.parse_mode();
                let (value, value_height) = self.child_expression();
                height = height.max(value_height);
                args.push(Arg {
                    marker,
                    value,
                    span: self.span_from(start),
                });
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RParen);
        (args, height)
    }

    /// Parses one primary expression.
    fn parse_primary(&mut self) -> (Expr, u32) {
        let start = self.current_start();
        let kind = match self.peek_kind().clone() {
            TokenKind::Int(value, radix) => {
                self.bump();
                ExprKind::Int(value, radix)
            }
            TokenKind::Float(value) => {
                self.bump();
                ExprKind::Float(value)
            }
            TokenKind::Char(value) => {
                self.bump();
                ExprKind::Char(value)
            }
            TokenKind::Str(bytes) => {
                self.bump();
                ExprKind::Str(bytes)
            }
            TokenKind::Template(parts) => {
                self.bump();
                return self.build_template(parts, start);
            }
            TokenKind::Keyword(Keyword::True) => {
                self.bump();
                ExprKind::Bool(true)
            }
            TokenKind::Keyword(Keyword::False) => {
                self.bump();
                ExprKind::Bool(false)
            }
            TokenKind::Keyword(Keyword::Null) => {
                self.bump();
                ExprKind::Null
            }
            TokenKind::Keyword(Keyword::Raw) => return self.parse_raw_cast(start),
            TokenKind::Keyword(keyword) if super::scalar_type_of(keyword).is_some() => {
                return self.parse_scalar_cast(start);
            }
            TokenKind::Punct(Punct::LParen) => {
                if let Some(lambda) = self.try_lambda() {
                    return lambda;
                }
                self.bump();
                // Parentheses leave no node, so the parser adds their level
                // itself: the inner expression is one level deeper.
                let (inner, height) = self.child_expression();
                self.expect_punct(Punct::RParen);
                return self.node(inner.kind, start, 1 + height);
            }
            TokenKind::Punct(Punct::LBracket) => {
                if let Some(lambda) = self.try_lambda() {
                    return lambda;
                }
                return self.parse_array_literal(start);
            }
            TokenKind::Ident(name) => return self.parse_name_expression(name, start),
            TokenKind::Error => {
                // The lexer already recorded the problem; consuming the token
                // as an expression keeps the surrounding statement intact.
                self.bump();
                ExprKind::Error
            }
            _ => {
                self.unexpected();
                self.bump();
                ExprKind::Error
            }
        };
        (
            Expr {
                kind,
                span: self.span_from(start),
            },
            1,
        )
    }

    /// Parses a scalar cast `T(expression)`.
    fn parse_scalar_cast(&mut self, start: usize) -> (Expr, u32) {
        let scalar = match self.peek_kind() {
            TokenKind::Keyword(keyword) => super::scalar_type_of(*keyword),
            _ => None,
        };
        let Some(scalar) = scalar else {
            self.unexpected();
            return (
                Expr {
                    kind: ExprKind::Error,
                    span: self.span_from(start),
                },
                1,
            );
        };
        self.bump();
        if !self.at_punct(Punct::LParen) {
            self.unexpected();
            return (
                Expr {
                    kind: ExprKind::Error,
                    span: self.span_from(start),
                },
                1,
            );
        }
        self.bump();
        let (value, height) = self.child_expression();
        self.expect_punct(Punct::RParen);
        let ty = Type {
            kind: TypeKind::Scalar(scalar),
            nullable: false,
            span: self.span_from(start),
        };
        self.node(
            ExprKind::Cast {
                ty,
                value: Box::new(value),
            },
            start,
            1 + height,
        )
    }

    /// Parses a raw-value cast `raw T(expression)`.
    fn parse_raw_cast(&mut self, start: usize) -> (Expr, u32) {
        self.bump();
        let (ty, type_height) = self.child_raw_target();
        self.expect_punct(Punct::LParen);
        let (value, height) = self.child_expression();
        self.expect_punct(Punct::RParen);
        self.node(
            ExprKind::RawCast {
                ty,
                value: Box::new(value),
            },
            start,
            1 + type_height.nesting.max(height),
        )
    }

    /// Parses a name-led expression: plain names, dotted names, calls,
    /// generic references, struct literals, and intrinsic calls.
    fn parse_name_expression(&mut self, first: String, start: usize) -> (Expr, u32) {
        if crate::token::is_reserved_builtin(&first)
            && matches!(self.kind_at(1), TokenKind::Punct(Punct::LParen))
        {
            return self.parse_intrinsic_call(first, start);
        }
        self.bump();
        let mut segments = vec![first];
        while self.at_punct(Punct::Dot) && matches!(self.kind_at(1), TokenKind::Ident(_)) {
            self.bump();
            if let TokenKind::Ident(segment) = self.peek_kind().clone() {
                segments.push(segment);
                self.bump();
            }
        }
        let name = QualifiedName {
            segments,
            span: self.span_from(start),
        };
        if self.at_punct(Punct::Lt) {
            // An accepted list is always followed by `(` or `{`; a list
            // followed by anything else was a comparison, which the attempt
            // itself rejects, so the cursor is still at the `<`.
            if let Some((args, args_height)) = self.try_type_args() {
                if self.at_punct(Punct::LParen) {
                    let (call_args, call_height) = self.parse_call_args();
                    let callee = self.name_expression(name, start);
                    return self.node(
                        ExprKind::Call {
                            callee: Box::new(callee),
                            type_args: args,
                            args: call_args,
                        },
                        start,
                        1 + args_height.max(call_height).max(1),
                    );
                }
                if self.at_punct(Punct::LBrace) {
                    let (fields, fields_height) = self.parse_field_inits();
                    return self.node(
                        ExprKind::StructLiteral {
                            name,
                            type_args: args,
                            fields,
                        },
                        start,
                        1 + args_height.max(fields_height),
                    );
                }
            }
        }
        if self.at_punct(Punct::LBrace) {
            let (fields, fields_height) = self.parse_field_inits();
            return self.node(
                ExprKind::StructLiteral {
                    name,
                    type_args: Vec::new(),
                    fields,
                },
                start,
                1 + fields_height,
            );
        }
        (self.name_expression(name, start), 1)
    }

    /// Builds a `Name` or `Qualified` expression for a dotted name.
    fn name_expression(&self, name: QualifiedName, start: usize) -> Expr {
        let kind = if name.segments.len() == 1 {
            ExprKind::Name(name.segments[0].clone())
        } else {
            ExprKind::Qualified(name)
        };
        Expr {
            kind,
            span: self.span_from(start),
        }
    }

    /// Parses `{ field: value, ... }`, returning the initializers and the
    /// greatest value height (0 for none).
    fn parse_field_inits(&mut self) -> (Vec<FieldInit>, u32) {
        let mut fields = Vec::new();
        let mut height = 0;
        self.expect_punct(Punct::LBrace);
        if !self.at_punct(Punct::RBrace) {
            loop {
                let start = self.current_start();
                let (name, name_span) = self.parse_field_name();
                self.expect_punct(Punct::Colon);
                let (value, value_height) = self.child_expression();
                height = height.max(value_height);
                fields.push(FieldInit {
                    name,
                    name_span,
                    value,
                    span: self.span_from(start),
                });
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                if self.at_punct(Punct::RBrace) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RBrace);
        (fields, height)
    }

    /// Parses an array literal in list or fill form.
    fn parse_array_literal(&mut self, start: usize) -> (Expr, u32) {
        self.expect_punct(Punct::LBracket);
        let mut elements = Vec::new();
        let mut fill = None;
        let mut height = 0;
        if self.eat_punct(Punct::Semi) {
            let (value, value_height) = self.child_expression();
            height = value_height;
            fill = Some(Box::new(value));
        } else if !self.at_punct(Punct::RBracket) {
            let (first, first_height) = self.child_expression();
            height = first_height;
            elements.push(first);
            while self.eat_punct(Punct::Comma) {
                if self.at_punct(Punct::RBracket) {
                    break;
                }
                let (element, element_height) = self.child_expression();
                height = height.max(element_height);
                elements.push(element);
            }
            if self.eat_punct(Punct::Semi) {
                let (value, value_height) = self.child_expression();
                height = height.max(value_height);
                fill = Some(Box::new(value));
            }
        }
        self.expect_punct(Punct::RBracket);
        self.node(ExprKind::ArrayLiteral { elements, fill }, start, 1 + height)
    }

    /// Parses a call of a reserved built-in name.
    ///
    /// `sizeof` and `offsetof` take type-shaped arguments; the other
    /// intrinsics take expressions.
    fn parse_intrinsic_call(&mut self, name: String, start: usize) -> (Expr, u32) {
        self.bump();
        self.expect_punct(Punct::LParen);
        let mut args = Vec::new();
        let mut height = 0;
        if !self.at_punct(Punct::RParen) {
            loop {
                let arg = match name.as_str() {
                    "sizeof" => self.intrinsic_type_arg(&mut height),
                    "offsetof" if args.is_empty() => self.intrinsic_type_arg(&mut height),
                    _ => {
                        let (value, value_height) = self.child_expression();
                        height = height.max(value_height);
                        IntrinsicArg::Expr(value)
                    }
                };
                args.push(arg);
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RParen);
        self.node(ExprKind::IntrinsicCall { name, args }, start, 1 + height)
    }

    /// Parses a type-shaped intrinsic argument, raising `height` to its
    /// nesting height.
    fn intrinsic_type_arg(&mut self, height: &mut u32) -> IntrinsicArg {
        let (ty, type_height) = self.child_type();
        *height = (*height).max(type_height.nesting);
        IntrinsicArg::Type(ty)
    }

    /// Builds a parsed template expression from the lexer's pieces.
    ///
    /// Each placeholder is one level below the template.
    fn build_template(&mut self, parts: Vec<TemplatePart>, start: usize) -> (Expr, u32) {
        let mut pieces = Vec::new();
        let mut height = 0;
        for part in parts {
            match part {
                TemplatePart::Literal(bytes) => pieces.push(TemplatePiece::Literal(bytes)),
                TemplatePart::Placeholder(span) => {
                    if !self.enter() {
                        return (self.error_expr(), 1);
                    }
                    let (expr, expr_height) = self.parse_placeholder(span);
                    self.leave();
                    if self.too_deep {
                        return (self.error_expr(), 1);
                    }
                    height = height.max(expr_height);
                    pieces.push(TemplatePiece::Placeholder(expr));
                }
            }
        }
        self.node(ExprKind::Template(pieces), start, 1 + height)
    }

    /// Parses the expression inside one template placeholder.
    ///
    /// A top-level `:` is the deferred format specifier and reports `E10501`
    /// here, before any semantic stage runs. Diagnostics from the placeholder
    /// text are dropped in that case: the text behind the colon is a format
    /// spelling, not code, so re-lexing it would produce misleading errors.
    ///
    /// The placeholder's parser starts at this parser's nesting levels, so a
    /// placeholder counts with the nesting around it. When it crosses the
    /// limit, its one `E20009` and its abandoned state pass back to this
    /// parser, which then stops too.
    fn parse_placeholder(&mut self, span: Span) -> (Expr, u32) {
        let mut placeholder_diagnostics = Diagnostics::new(false, None);
        let (tokens, lexed_too_deep) =
            Lexer::range(self.sources, self.file, span, &mut placeholder_diagnostics)
                .lex_bounded();
        let mut inner =
            Parser::with_tokens(tokens, self.sources, self.file, &mut placeholder_diagnostics);
        inner.depth = self.depth;
        inner.type_depth = self.type_depth;
        // The placeholder shares the record of failed attempts, so a
        // placeholder re-parsed by each enclosing attempt never repeats an
        // attempt of its own.
        inner.failed_speculations = std::mem::take(&mut self.failed_speculations);
        if lexed_too_deep {
            inner.too_deep = true;
            inner.pos = inner.tokens.len() - 1;
        }
        let (expr, height) = inner.parse_assignment();
        let format_specifier = if inner.too_deep {
            None
        } else if inner.at_punct(Punct::Colon) {
            Some(inner.peek().span)
        } else {
            if !inner.at_eof() {
                inner.unexpected();
            }
            None
        };
        let too_deep = inner.too_deep;
        self.failed_speculations = std::mem::take(&mut inner.failed_speculations);
        drop(inner);
        if too_deep {
            self.diagnostics.absorb(placeholder_diagnostics);
            self.too_deep = true;
            if self.speculation > 0 {
                self.speculation_failed = true;
            }
            self.pos = self.tokens.len() - 1;
            self.pending_gt = 0;
            self.pending_eq = false;
            return (self.error_expr(), 1);
        }
        if let Some(colon) = format_specifier {
            self.report(
                Diagnostic::error("E10501", "format specifiers are not supported in v1", colon)
                    .with_help("use a conversion function"),
            );
            return (
                Expr {
                    kind: ExprKind::Error,
                    span,
                },
                1,
            );
        }
        if self.speculation > 0 {
            // Kept only if the running attempt succeeds; see `pending`.
            self.pending
                .extend(placeholder_diagnostics.items().iter().cloned());
        } else {
            self.diagnostics.absorb(placeholder_diagnostics);
        }
        (expr, height)
    }

    /// Tries to parse a lambda without committing, for `(` and `[` starts.
    fn try_lambda(&mut self) -> Option<(Expr, u32)> {
        let plausible = match self.peek_kind() {
            TokenKind::Punct(Punct::LParen) => {
                matches!(self.kind_at(1), TokenKind::Punct(Punct::RParen))
                    || (matches!(self.kind_at(1), TokenKind::Ident(_))
                        && matches!(self.kind_at(2), TokenKind::Punct(Punct::Colon)))
            }
            TokenKind::Punct(Punct::LBracket) => true,
            _ => false,
        };
        if !plausible {
            return None;
        }
        self.speculate(SpeculationKind::Lambda, Self::parse_lambda)
    }

    /// Parses `[captures](params) => body`.
    ///
    /// The lambda's body block shares the lambda's level, like a statement's
    /// block: its statements are one level below.
    fn parse_lambda(&mut self) -> (Expr, u32) {
        let start = self.current_start();
        let captures = if self.at_punct(Punct::LBracket) {
            self.parse_captures()
        } else {
            Vec::new()
        };
        self.expect_punct(Punct::LParen);
        let mut params = Vec::new();
        let mut height = 0;
        if !self.at_punct(Punct::RParen) {
            loop {
                let param_start = self.current_start();
                let (name, name_span) = self.parse_declared_name(false);
                self.expect_punct(Punct::Colon);
                let (ty, type_height) = self.child_type();
                height = height.max(type_height.nesting);
                params.push(LambdaParam {
                    name,
                    name_span,
                    ty,
                    span: self.span_from(param_start),
                });
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RParen);
        self.expect_punct(Punct::FatArrow);
        let body = if self.at_punct(Punct::LBrace) {
            let (block, inner) = self.parse_block();
            height = height.max(inner);
            LambdaBody::Block(block)
        } else {
            let (value, value_height) = self.child_expression();
            height = height.max(value_height);
            LambdaBody::Expr(Box::new(value))
        };
        self.node(
            ExprKind::Lambda {
                captures,
                params,
                body,
            },
            start,
            1 + height,
        )
    }

    /// Parses `[capture, ...]`.
    fn parse_captures(&mut self) -> Vec<Capture> {
        let mut captures = Vec::new();
        self.expect_punct(Punct::LBracket);
        if !self.at_punct(Punct::RBracket) {
            loop {
                let start = self.current_start();
                let mode = if self.eat_keyword(Keyword::Borrow) {
                    Mode::Borrow
                } else if self.eat_keyword(Keyword::Take) {
                    Mode::Take
                } else {
                    Mode::None
                };
                let (name, _) = self.parse_declared_name(false);
                captures.push(Capture {
                    mode,
                    name,
                    span: self.span_from(start),
                });
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RBracket);
        captures
    }
}
