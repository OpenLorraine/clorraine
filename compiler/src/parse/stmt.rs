//! Statement parsing.
//!
//! A statement and the block it introduces share one nesting level, so each
//! brace pair costs one level: the statements of a block are one level below
//! the construct that owns the block. Statement parsers return the statement
//! with its height in levels.

use super::*;

impl Parser<'_> {
    /// Parses `{ statements }` at the level of the construct that owns it.
    ///
    /// Returns the block and its inner height: the greatest height of its
    /// statements, each parsed one level below the owner (0 when empty). The
    /// owner adds its own level.
    pub(super) fn parse_block(&mut self) -> (Block, u32) {
        let start = self.current_start();
        self.expect_punct(Punct::LBrace);
        let mut statements = Vec::new();
        let mut inner = 0;
        while !self.at_punct(Punct::RBrace) && !self.at_eof() {
            let before = self.pos;
            match self.child_statement() {
                Some((statement, height)) => {
                    inner = inner.max(height);
                    statements.push(statement);
                }
                None => {
                    if self.abandoned() {
                        break;
                    }
                    if self.pos == before {
                        self.bump();
                    }
                }
            }
        }
        self.expect_punct(Punct::RBrace);
        (
            Block {
                statements,
                span: self.span_from(start),
            },
            inner,
        )
    }

    /// Parses one statement one level below the construct being parsed.
    ///
    /// Returns `None` when the cursor is not at a statement start, when the
    /// statement would pass the nesting limit, or when the parse is
    /// abandoned: the abandoned statement is dropped, not built.
    fn child_statement(&mut self) -> Option<(Stmt, u32)> {
        if !self.enter() {
            return None;
        }
        let parsed = self.parse_statement();
        let fits = parsed
            .as_ref()
            .is_some_and(|(_, height)| self.fits(*height));
        self.leave();
        if fits {
            parsed
        } else {
            None
        }
    }

    /// Parses one statement, or reports and returns `None` when the cursor is
    /// not at a statement start.
    ///
    /// A misplaced `volatile` before a statement is reported and skipped in a
    /// loop, so a long run of them cannot recurse.
    fn parse_statement(&mut self) -> Option<(Stmt, u32)> {
        while self.at_keyword(Keyword::Volatile) {
            self.volatile_here();
            self.bump();
        }
        match self.peek_kind() {
            TokenKind::Keyword(Keyword::Let) => {
                let (statement, height) = self.parse_let();
                Some((Stmt::Let(statement), height))
            }
            TokenKind::Keyword(Keyword::Const) => {
                let (statement, height) = self.parse_const();
                Some((Stmt::Const(statement), height))
            }
            TokenKind::Keyword(Keyword::If) => {
                let (statement, height) = self.parse_if();
                Some((Stmt::If(statement), height))
            }
            TokenKind::Keyword(Keyword::While) => {
                let (statement, height) = self.parse_while();
                Some((Stmt::While(statement), height))
            }
            TokenKind::Keyword(Keyword::Do) => {
                let (statement, height) = self.parse_do_while();
                Some((Stmt::DoWhile(statement), height))
            }
            TokenKind::Keyword(Keyword::For) => Some(self.parse_for()),
            TokenKind::Keyword(Keyword::Switch) => {
                let (statement, height) = self.parse_switch();
                Some((Stmt::Switch(statement), height))
            }
            TokenKind::Keyword(Keyword::Return) => Some(self.parse_return()),
            TokenKind::Keyword(Keyword::Break) => {
                let token = self.bump();
                self.expect_punct(Punct::Semi);
                Some((Stmt::Break(token.span), 1))
            }
            TokenKind::Keyword(Keyword::Continue) => {
                let token = self.bump();
                self.expect_punct(Punct::Semi);
                Some((Stmt::Continue(token.span), 1))
            }
            TokenKind::Keyword(Keyword::Defer) => {
                self.bump();
                let (block, inner) = self.parse_block();
                Some((Stmt::Defer(block), 1 + inner))
            }
            TokenKind::Keyword(Keyword::Unsafe) if matches!(self.kind_at(1), TokenKind::Punct(Punct::LBrace)) => {
                self.bump();
                let (block, inner) = self.parse_block();
                Some((Stmt::Unsafe(block), 1 + inner))
            }
            TokenKind::Punct(Punct::LBrace) => {
                let (block, inner) = self.parse_block();
                Some((Stmt::Block(block), 1 + inner))
            }
            TokenKind::Error => {
                // The lexer already recorded the problem.
                self.bump();
                None
            }
            _ => {
                let (expr, height) = self.child_expression();
                self.expect_statement_end();
                Some((Stmt::Expr(expr), 1 + height))
            }
        }
    }

    /// Parses a `let` statement including its semicolon.
    fn parse_let(&mut self) -> (LetStmt, u32) {
        let statement = self.parse_let_head();
        self.expect_statement_end();
        statement
    }

    /// Parses a `let` head without its semicolon; its type and value are one
    /// level below it.
    fn parse_let_head(&mut self) -> (LetStmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::Let);
        let (name, name_span) = self.parse_declared_name(false);
        let mut height = 0;
        let ty = if self.eat_punct(Punct::Colon) {
            let (ty, type_height) = self.child_type();
            height = type_height.nesting;
            Some(ty)
        } else {
            None
        };
        let value = if self.eat_punct(Punct::Eq) {
            let (value, value_height) = self.child_expression();
            height = height.max(value_height);
            Some(value)
        } else {
            None
        };
        (
            LetStmt {
                name,
                name_span,
                ty,
                value,
                span: self.span_from(start),
            },
            1 + height,
        )
    }

    /// Parses a `const` statement including its semicolon.
    fn parse_const(&mut self) -> (ConstStmt, u32) {
        let statement = self.parse_const_head();
        self.expect_statement_end();
        statement
    }

    /// Parses a `const` head without its semicolon; its type and value are
    /// one level below it.
    fn parse_const_head(&mut self) -> (ConstStmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::Const);
        let (name, name_span) = self.parse_declared_name(false);
        let mut height = 0;
        let ty = if self.eat_punct(Punct::Colon) {
            let (ty, type_height) = self.child_type();
            height = type_height.nesting;
            Some(ty)
        } else {
            None
        };
        self.expect_punct(Punct::Eq);
        let (value, value_height) = self.child_expression();
        (
            ConstStmt {
                name,
                name_span,
                ty,
                value,
                span: self.span_from(start),
            },
            1 + height.max(value_height),
        )
    }

    /// Parses an `if` statement, including an `else if` chain.
    ///
    /// Each `else if` arm is one level below the arm before it, so a long
    /// chain is as deep as it is long.
    fn parse_if(&mut self) -> (IfStmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::If);
        self.expect_punct(Punct::LParen);
        let (condition, condition_height) = self.child_expression();
        self.expect_punct(Punct::RParen);
        let (then_block, then_inner) = self.parse_block();
        let mut height = condition_height.max(then_inner);
        let else_branch = if self.eat_keyword(Keyword::Else) {
            if self.at_keyword(Keyword::If) {
                if self.enter() {
                    let (next, next_height) = self.parse_if();
                    let fits = self.fits(next_height);
                    self.leave();
                    height = height.max(next_height);
                    fits.then(|| ElseBranch::If(Box::new(next)))
                } else {
                    None
                }
            } else {
                let (block, inner) = self.parse_block();
                height = height.max(inner);
                Some(ElseBranch::Block(block))
            }
        } else {
            None
        };
        (
            IfStmt {
                condition,
                then_block,
                else_branch,
                span: self.span_from(start),
            },
            1 + height,
        )
    }

    /// Parses a `while` loop.
    fn parse_while(&mut self) -> (WhileStmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::While);
        self.expect_punct(Punct::LParen);
        let (condition, condition_height) = self.child_expression();
        self.expect_punct(Punct::RParen);
        let (body, inner) = self.parse_block();
        (
            WhileStmt {
                condition,
                body,
                span: self.span_from(start),
            },
            1 + condition_height.max(inner),
        )
    }

    /// Parses a `do ... while` loop.
    fn parse_do_while(&mut self) -> (DoWhileStmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::Do);
        let (body, inner) = self.parse_block();
        self.expect_keyword(Keyword::While);
        self.expect_punct(Punct::LParen);
        let (condition, condition_height) = self.child_expression();
        self.expect_punct(Punct::RParen);
        self.expect_punct(Punct::Semi);
        (
            DoWhileStmt {
                body,
                condition,
                span: self.span_from(start),
            },
            1 + condition_height.max(inner),
        )
    }

    /// Parses either `for` header form.
    fn parse_for(&mut self) -> (Stmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::For);
        self.expect_punct(Punct::LParen);
        let element_form = self.at_keyword(Keyword::Borrow)
            || (matches!(self.peek_kind(), TokenKind::Ident(_))
                && matches!(self.kind_at(1), TokenKind::Keyword(Keyword::In)));
        if element_form {
            let borrow = self.eat_keyword(Keyword::Borrow);
            let (name, name_span) = self.parse_declared_name(false);
            self.expect_keyword(Keyword::In);
            let (iterable, iterable_height) = self.child_expression();
            self.expect_punct(Punct::RParen);
            let (body, inner) = self.parse_block();
            return (
                Stmt::ForIn(ForInStmt {
                    borrow,
                    name,
                    name_span,
                    iterable,
                    body,
                    span: self.span_from(start),
                }),
                1 + iterable_height.max(inner),
            );
        }
        let mut height = 0;
        let init = if self.at_punct(Punct::Semi) {
            None
        } else if self.at_keyword(Keyword::Let) {
            self.child_head(Self::parse_let_head, &mut height)
                .map(ForInit::Let)
        } else if self.at_keyword(Keyword::Const) {
            self.child_head(Self::parse_const_head, &mut height)
                .map(ForInit::Const)
        } else {
            let (exprs, exprs_height) = self.parse_expression_list();
            height = exprs_height;
            Some(ForInit::Expr(exprs))
        };
        self.expect_punct(Punct::Semi);
        let condition = if self.at_punct(Punct::Semi) {
            None
        } else {
            let (condition, condition_height) = self.child_expression();
            height = height.max(condition_height);
            Some(condition)
        };
        self.expect_punct(Punct::Semi);
        let step = if self.at_punct(Punct::RParen) {
            Vec::new()
        } else {
            let (step, step_height) = self.parse_expression_list();
            height = height.max(step_height);
            step
        };
        self.expect_punct(Punct::RParen);
        let (body, inner) = self.parse_block();
        (
            Stmt::ForC(ForCStmt {
                init,
                condition,
                step,
                body,
                span: self.span_from(start),
            }),
            1 + height.max(inner),
        )
    }

    /// Parses a `let` or `const` head as a `for` initializer, one level below
    /// the loop, raising `height` to its height; `None` when the level would
    /// pass the limit.
    fn child_head<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> (T, u32),
        height: &mut u32,
    ) -> Option<T> {
        if !self.enter() {
            return None;
        }
        let (head, head_height) = parse(self);
        self.leave();
        *height = (*height).max(head_height);
        Some(head)
    }

    /// Parses a comma-separated expression list, each one level below the
    /// statement, returning it with the greatest height.
    fn parse_expression_list(&mut self) -> (Vec<Expr>, u32) {
        let (first, mut height) = self.child_expression();
        let mut exprs = vec![first];
        while self.eat_punct(Punct::Comma) {
            let (expr, expr_height) = self.child_expression();
            height = height.max(expr_height);
            exprs.push(expr);
        }
        (exprs, height)
    }

    /// Parses a `switch` statement.
    ///
    /// The switch body's braces share the statement's level, like a block:
    /// the labels and the statements of every clause are one level below.
    fn parse_switch(&mut self) -> (SwitchStmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::Switch);
        self.expect_punct(Punct::LParen);
        let (scrutinee, mut height) = self.child_expression();
        self.expect_punct(Punct::RParen);
        self.expect_punct(Punct::LBrace);
        let mut clauses = Vec::new();
        while !self.at_punct(Punct::RBrace) && !self.at_eof() && !self.abandoned() {
            let clause_start = self.current_start();
            let label = if self.eat_keyword(Keyword::Case) {
                let (label, label_height) = self.child_expression();
                height = height.max(label_height);
                SwitchLabel::Case(label)
            } else if self.eat_keyword(Keyword::Default) {
                SwitchLabel::Default
            } else {
                self.unexpected();
                self.bump();
                continue;
            };
            self.expect_punct(Punct::Colon);
            let mut statements = Vec::new();
            while !self.at_punct(Punct::RBrace)
                && !self.at_keyword(Keyword::Case)
                && !self.at_keyword(Keyword::Default)
                && !self.at_eof()
            {
                let before = self.pos;
                match self.child_statement() {
                    Some((statement, statement_height)) => {
                        height = height.max(statement_height);
                        statements.push(statement);
                    }
                    None => {
                        if self.abandoned() {
                            break;
                        }
                        if self.pos == before {
                            self.bump();
                        }
                    }
                }
            }
            clauses.push(SwitchClause {
                label,
                statements,
                span: self.span_from(clause_start),
            });
        }
        self.expect_punct(Punct::RBrace);
        (
            SwitchStmt {
                scrutinee,
                clauses,
                span: self.span_from(start),
            },
            1 + height,
        )
    }

    /// Parses a `return` statement with an optional value.
    fn parse_return(&mut self) -> (Stmt, u32) {
        let start = self.current_start();
        self.expect_keyword(Keyword::Return);
        let (value, height) = if self.at_punct(Punct::Semi) {
            (None, 0)
        } else {
            let (value, height) = self.child_expression();
            (Some(value), height)
        };
        self.expect_statement_end();
        (
            Stmt::Return {
                value,
                span: self.span_from(start),
            },
            1 + height,
        )
    }
}
