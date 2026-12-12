//! Type parsing.
//!
//! Every written type is one type level per nesting step: the outermost type
//! is level 1, and each type argument, array element, `raw` target, and
//! function parameter or result is one level deeper. Type levels count
//! toward the source nesting bound too, and an array extent's expression
//! starts a fresh type count inside that bound.

use super::*;

impl Parser<'_> {
    /// Parses a value type one level below the construct being parsed,
    /// returning it with its heights.
    ///
    /// When the level would pass a limit (or the parse is abandoned) an error
    /// type stands in for it.
    pub(super) fn child_type(&mut self) -> (Type, TypeHeight) {
        if !self.enter_type() {
            return (self.error_type(), TypeHeight::LEAF);
        }
        let (ty, height) = self.parse_type();
        let fits = self.type_fits(height);
        self.leave_type();
        if fits {
            (ty, height)
        } else {
            (self.error_type(), TypeHeight::LEAF)
        }
    }

    /// Parses a value type: a type atom with an optional `?` suffix.
    ///
    /// While a split `>>` still owes a `>` to an enclosing list, the token
    /// after it follows that enclosing list's close, so the suffix belongs to
    /// the enclosing type: `Box<G<T>>?` is `(Box<G<T>>)?`, the same as
    /// `Box<G<T> >?`. Once a `>=` owes the declaration its `=`, the type is
    /// complete and takes no suffix.
    fn parse_type(&mut self) -> (Type, TypeHeight) {
        let start = self.current_start();
        let (kind, height) = self.parse_type_atom();
        let nullable = self.pending_gt == 0 && !self.pending_eq && self.eat_punct(Punct::Question);
        (
            Type {
                kind,
                nullable,
                span: self.span_from(start),
            },
            height,
        )
    }

    /// Parses the declared type of a `let` or `const`, which `=` may follow.
    ///
    /// The type's argument list may then close with `>=` or `>>=`
    /// (`let a: G<i32>= …`): the `>` closes the list and the `=` is owed to
    /// the declaration, which takes it with [`Self::eat_eq`] or
    /// [`Self::expect_eq`].
    pub(super) fn child_type_before_eq(&mut self) -> (Type, TypeHeight) {
        let outer = std::mem::replace(&mut self.type_before_eq, true);
        let parsed = self.child_type();
        self.type_before_eq = outer;
        parsed
    }

    /// Consumes the `=` after a declared type: a pending one owed by a `>=`
    /// or `>>=` that closed the type, or the next token.
    pub(super) fn eat_eq(&mut self) -> bool {
        if self.pending_eq {
            self.pending_eq = false;
            return true;
        }
        self.eat_punct(Punct::Eq)
    }

    /// Like [`Self::eat_eq`], reporting a missing `=`.
    pub(super) fn expect_eq(&mut self) {
        if !self.eat_eq() {
            self.expect_punct(Punct::Eq);
        }
    }

    /// Parses `void` or a value type one level below the construct being
    /// parsed.
    pub(super) fn child_return_type(&mut self) -> (Type, TypeHeight) {
        let start = self.current_start();
        if self.at_keyword(Keyword::Void) {
            self.bump();
            return (
                Type {
                    kind: TypeKind::Void,
                    nullable: false,
                    span: self.span_from(start),
                },
                TypeHeight::LEAF,
            );
        }
        self.child_type()
    }

    /// Parses a type atom and any bracketed extents behind it.
    ///
    /// `raw` binds to the immediately following atom, so `raw u8[4]` becomes
    /// an array of four raw bytes. The element of an array is one type level
    /// below the array; the atom is parsed before its extents show it to be an
    /// element, so that level is added to the atom's height afterwards.
    ///
    /// Extents written after a split `>>` belong to the enclosing type, as
    /// the `?` suffix does (see `parse_type`), so `G<G<i32>>[2]` is an array of
    /// `G<G<i32>>`.
    fn parse_type_atom(&mut self) -> (TypeKind, TypeHeight) {
        let (base, base_span, base_height) = self.parse_type_atom_base();
        let mut extents = Vec::new();
        let mut extent_height = 0;
        while self.pending_gt == 0 && !self.pending_eq && self.at_punct(Punct::LBracket) {
            let start = self.current_start();
            self.bump();
            let size = if self.at_punct(Punct::RBracket) {
                None
            } else {
                // An extent is an expression, so the written type count
                // starts afresh inside it, and a `>=` there is a comparison.
                let type_depth = std::mem::replace(&mut self.type_depth, 0);
                let before_eq = std::mem::replace(&mut self.type_before_eq, false);
                let (size, size_height) = self.child_expression();
                self.type_depth = type_depth;
                self.type_before_eq = before_eq;
                extent_height = extent_height.max(size_height);
                Some(size)
            };
            self.expect_punct(Punct::RBracket);
            extents.push(Extent {
                size,
                span: self.span_from(start),
            });
        }
        if extents.is_empty() {
            (base, base_height)
        } else {
            (
                TypeKind::Array {
                    element: Box::new(Type {
                        kind: base,
                        nullable: false,
                        span: base_span,
                    }),
                    extents,
                },
                TypeHeight {
                    levels: 1 + base_height.levels,
                    nesting: 1 + base_height.nesting.max(extent_height),
                },
            )
        }
    }

    /// Parses one type atom without its extents.
    fn parse_type_atom_base(&mut self) -> (TypeKind, Span, TypeHeight) {
        let start = self.current_start();
        let mut height = TypeHeight::LEAF;
        let kind = match self.peek_kind().clone() {
            TokenKind::Keyword(keyword) => {
                if let Some(scalar) = super::scalar_type_of(keyword) {
                    self.bump();
                    TypeKind::Scalar(scalar)
                } else {
                    match keyword {
                        Keyword::Str => {
                            self.bump();
                            TypeKind::Str
                        }
                        Keyword::Cstring => {
                            self.bump();
                            TypeKind::CString
                        }
                        Keyword::Static => {
                            self.bump();
                            self.expect_keyword(Keyword::Str);
                            TypeKind::StaticStr
                        }
                        Keyword::Raw => {
                            self.bump();
                            let (target, target_height) = self.child_raw_target();
                            height = TypeHeight::over(&[target_height]);
                            TypeKind::Raw(Box::new(target))
                        }
                        Keyword::Func => {
                            let (kind, function_height) = self.parse_function_type();
                            height = function_height;
                            kind
                        }
                        _ => {
                            self.unexpected();
                            TypeKind::Error
                        }
                    }
                }
            }
            TokenKind::Punct(Punct::LParen) => {
                self.bump();
                let (kind, function_height) = self.parse_function_type();
                height = function_height;
                self.expect_punct(Punct::RParen);
                kind
            }
            TokenKind::Ident(_) => {
                let name = self.parse_qualified_name();
                let args = if self.at_punct(Punct::Lt) {
                    let (args, args_height) = self.parse_type_args();
                    height = TypeHeight::over(&[args_height]);
                    args
                } else {
                    Vec::new()
                };
                TypeKind::Named { name, args }
            }
            _ => {
                self.unexpected();
                TypeKind::Error
            }
        };
        (kind, self.span_from(start), height)
    }

    /// Parses the target atom of a `raw` type one type level below the
    /// construct being parsed.
    pub(super) fn child_raw_target(&mut self) -> (Type, TypeHeight) {
        if !self.enter_type() {
            return (self.error_type(), TypeHeight::LEAF);
        }
        let (ty, height) = self.parse_raw_target();
        let fits = self.type_fits(height);
        self.leave_type();
        if fits {
            (ty, height)
        } else {
            (self.error_type(), TypeHeight::LEAF)
        }
    }

    /// Parses the target atom of a `raw` type.
    fn parse_raw_target(&mut self) -> (Type, TypeHeight) {
        let start = self.current_start();
        let mut height = TypeHeight::LEAF;
        let kind = match self.peek_kind().clone() {
            TokenKind::Keyword(keyword) => {
                if let Some(scalar) = super::scalar_type_of(keyword) {
                    self.bump();
                    TypeKind::Scalar(scalar)
                } else if keyword == Keyword::Str {
                    self.bump();
                    TypeKind::Str
                } else if keyword == Keyword::Cstring {
                    self.bump();
                    TypeKind::CString
                } else {
                    self.unexpected();
                    TypeKind::Error
                }
            }
            TokenKind::Ident(_) => {
                let name = self.parse_qualified_name();
                let args = if self.at_punct(Punct::Lt) {
                    let (args, args_height) = self.parse_type_args();
                    height = TypeHeight::over(&[args_height]);
                    args
                } else {
                    Vec::new()
                };
                TypeKind::Named { name, args }
            }
            _ => {
                self.unexpected();
                TypeKind::Error
            }
        };
        (
            Type {
                kind,
                nullable: false,
                span: self.span_from(start),
            },
            height,
        )
    }

    /// Parses `func(types): return`.
    fn parse_function_type(&mut self) -> (TypeKind, TypeHeight) {
        self.expect_keyword(Keyword::Func);
        self.expect_punct(Punct::LParen);
        let mut params = Vec::new();
        let mut heights = Vec::new();
        if !self.at_punct(Punct::RParen) {
            loop {
                let start = self.current_start();
                let mode = self.parse_mode();
                let (ty, ty_height) = self.child_type();
                heights.push(ty_height);
                params.push(FunctionTypeParam {
                    mode,
                    ty,
                    span: self.span_from(start),
                });
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RParen);
        self.expect_punct(Punct::Colon);
        let (returns, returns_height) = self.child_return_type();
        heights.push(returns_height);
        (
            TypeKind::Function {
                params,
                returns: Box::new(returns),
            },
            TypeHeight::over(&heights),
        )
    }

    /// Parses explicit type arguments `<T, ...>`, returning them with their
    /// greatest heights.
    ///
    /// While a split `>>` still owes a `>` to an enclosing list, the token
    /// after it follows that enclosing list's close, so a `,` there separates
    /// the items of an outer list, never another argument of this one:
    /// `f(a: W<W<i32>>, b: i32)` reads `b` as the next parameter.
    pub(super) fn parse_type_args(&mut self) -> (Vec<Type>, TypeHeight) {
        let mut args = Vec::new();
        let mut height = TypeHeight {
            levels: 0,
            nesting: 0,
        };
        self.expect_punct(Punct::Lt);
        self.angle_depth += 1;
        loop {
            let (arg, arg_height) = self.child_type();
            height.levels = height.levels.max(arg_height.levels);
            height.nesting = height.nesting.max(arg_height.nesting);
            args.push(arg);
            if self.pending_gt > 0 || self.pending_eq || !self.eat_punct(Punct::Comma) {
                break;
            }
        }
        self.expect_type_args_close();
        self.angle_depth -= 1;
        (args, height)
    }

    /// Consumes the `>` that closes a type-argument list.
    ///
    /// A nested list such as `Box<Box<i32>>` arrives as one `>>` token, so the
    /// brackets are split and the extra one is owed to the enclosing close.
    /// A list that has no enclosing close cannot own both brackets; there the
    /// second `>` is stray and reported.
    ///
    /// In a declared type that `=` may follow, `>=` closes the list and owes
    /// the declaration its `=`, and `>>=` closes two lists the same way;
    /// everywhere else they stay the comparison and the shift assignment.
    pub(super) fn expect_type_args_close(&mut self) -> bool {
        if self.pending_gt > 0 {
            self.pending_gt -= 1;
            return true;
        }
        if self.at_punct(Punct::Shr) {
            if self.angle_depth >= 2 {
                self.bump();
                self.pending_gt += 1;
                return true;
            }
            self.unexpected();
            self.bump();
            return false;
        }
        if self.type_before_eq {
            if self.at_punct(Punct::GtEq) {
                self.bump();
                self.pending_eq = true;
                return true;
            }
            if self.at_punct(Punct::ShrEq) && self.angle_depth >= 2 {
                self.bump();
                self.pending_gt += 1;
                self.pending_eq = true;
                return true;
            }
        }
        self.expect_punct(Punct::Gt)
    }

    /// Tries to parse type arguments without recording diagnostics.
    ///
    /// Used in expression position, where `<` is type arguments only when the
    /// list closes with `>` directly before `(` or `{`; a close that leaves a
    /// split angle bracket behind never matches that rule. A list that closes
    /// before anything else fails the attempt, so the `<` is a comparison and
    /// the same attempt is never made again.
    pub(super) fn try_type_args(&mut self) -> Option<(Vec<Type>, u32)> {
        self.speculate(SpeculationKind::TypeArgs, |parser| {
            let (args, height) = parser.parse_type_args();
            if parser.pending_gt != 0
                || !(parser.at_punct(Punct::LParen) || parser.at_punct(Punct::LBrace))
            {
                parser.speculation_failed = true;
            }
            (args, height.nesting)
        })
    }

    /// Parses an optional `<T: bound, ...>` parameter list.
    pub(super) fn parse_type_params(&mut self) -> Vec<TypeParam> {
        let mut params = Vec::new();
        if !self.at_punct(Punct::Lt) {
            return params;
        }
        self.bump();
        self.angle_depth += 1;
        loop {
            let start = self.current_start();
            let (name, _) = self.parse_declared_name(false);
            let bound = if self.eat_punct(Punct::Colon) {
                Some(self.parse_callable_bound())
            } else {
                None
            };
            params.push(TypeParam {
                name,
                bound,
                span: self.span_from(start),
            });
            if !self.eat_punct(Punct::Comma) {
                break;
            }
        }
        self.expect_type_args_close();
        self.angle_depth -= 1;
        params
    }

    /// Parses `func(types): return` inside a type-parameter bound.
    fn parse_callable_bound(&mut self) -> CallableBound {
        let start = self.current_start();
        self.expect_keyword(Keyword::Func);
        self.expect_punct(Punct::LParen);
        let mut params = Vec::new();
        if !self.at_punct(Punct::RParen) {
            loop {
                params.push(self.child_type().0);
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RParen);
        self.expect_punct(Punct::Colon);
        let returns = self.child_return_type().0;
        CallableBound {
            params,
            returns: Box::new(returns),
            span: self.span_from(start),
        }
    }
}
