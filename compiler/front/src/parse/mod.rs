//! Parser: tokens to the abstract syntax tree.
//!
//! The parser is recursive descent for declarations and statements plus a
//! precedence-climbing chain for expressions. Ambiguous forms follow the
//! grammar's disambiguation notes: generic type arguments are recognized by a
//! bounded speculative parse, `{` after a name in expression position is a
//! struct literal, and the diagnostic-only starts (`union`, a misplaced
//! `volatile`) are recognized to produce their targeted diagnostics.
//!
//! Recovery is token-based: a syntax error records one `E20000` diagnostic and
//! the parser skips ahead to the next plausible boundary, so one mistake does
//! not cascade into a wall of messages.
//!
//! Nesting is bounded. Every later stage walks the tree recursively, so the
//! parser keeps two measures in one unit, a level of source nesting: the
//! `depth` of its own descent, and the height of every node it builds. A
//! parenthesis, an operand, an argument, an element, a statement with its
//! block, each element of a left-associated chain, and each written type level
//! are one level each. The first input that would pass [`MAX_NESTING`] levels
//! (or [`MAX_TYPE_NESTING`] written type levels) reports one `E20009`; the
//! parser then abandons the file: it builds nothing more, reports nothing
//! more, and moves to the end of the input. The compiler drops the file like
//! any rejected file, and the language server keeps the truncated tree.

mod expr;
mod items;
mod stmt;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod type_args_scan_tests;
mod types;

use std::collections::HashSet;

use crate::ast::*;
use crate::diag::{Diagnostic, Diagnostics};
use crate::lex::{Keyword, Lexer, Punct, Token, TokenKind};
use crate::span::{FileId, SourceMap, Span};

/// The deepest source nesting the compiler supports, in levels.
///
/// The function body block is level 1. The bound is a design limit: every
/// later stage recurses over the tree, and the compiler thread's stack is
/// sized for this many levels with a margin.
pub const MAX_NESTING: u32 = 1024;

/// The deepest written type the compiler supports, in type levels.
///
/// The outermost type is level 1; each type argument, array element, `raw`
/// target, and function parameter or result is one level deeper.
pub const MAX_TYPE_NESTING: u32 = 64;

/// Decides, without recursion, whether the type-argument attempt that starts
/// at the `<` at `start` would be the reading the parser keeps: the list must
/// close with `>` directly before `(` or `{`, leaving no split `>` behind.
///
/// The scan counts `<`, `>`, and `>>` outside `[...]` (an extent holds an
/// expression whose `<` is a comparison) and follows `(...)` and `[...]` so
/// that a bracket the list never opened ends the scan. It stops with "not
/// kept" at a `>>` that closes past the list, a `>=` or `>>=`, an unmatched
/// `)` or `]`, a `(` right after a nested list closes inside the list (a type
/// list never calls, so `a < f<W>(2), b > (c)` is a comparison), or a token
/// no type list holds (`;`, `=`, `{`, `}`, or the end).
fn type_args_reading_kept(tokens: &[Token], start: usize) -> bool {
    let mut angles: i64 = 0;
    let mut parens: usize = 0;
    let mut brackets: usize = 0;
    // The index of a `>` or `>>` that closed a nested list and left this
    // one open.
    let mut nested_close: Option<usize> = None;
    for (index, token) in tokens.iter().enumerate().skip(start) {
        let punct = match &token.kind {
            TokenKind::Punct(punct) => *punct,
            TokenKind::Eof => return false,
            _ => continue,
        };
        let closes = match punct {
            Punct::Lt if brackets == 0 => {
                angles += 1;
                0
            }
            Punct::Gt if brackets == 0 => 1,
            Punct::Shr if brackets == 0 => 2,
            Punct::GtEq | Punct::ShrEq if brackets == 0 => return false,
            Punct::LParen => {
                if nested_close.is_some_and(|close| close + 1 == index) {
                    return false;
                }
                parens += 1;
                0
            }
            Punct::RParen => {
                if parens == 0 {
                    return false;
                }
                parens -= 1;
                0
            }
            Punct::LBracket => {
                brackets += 1;
                0
            }
            Punct::RBracket => {
                if brackets == 0 {
                    return false;
                }
                brackets -= 1;
                0
            }
            Punct::Semi | Punct::Eq | Punct::LBrace | Punct::RBrace if parens == 0 && brackets == 0 => {
                return false;
            }
            _ => 0,
        };
        if closes > 0 {
            angles -= closes;
            if angles < 0 {
                return false;
            }
            if angles == 0 {
                return matches!(
                    tokens.get(index + 1).map(|next| &next.kind),
                    Some(TokenKind::Punct(Punct::LParen | Punct::LBrace))
                );
            }
            nested_close = Some(index);
        }
    }
    false
}

/// The diagnostic for input nested deeper than the compiler supports.
///
/// The lexer reports it for nested templates and the parser for every other
/// construct, so both share this one spelling.
pub(crate) fn nesting_too_deep(span: Span) -> Diagnostic {
    Diagnostic::error("E20009", "nesting is deeper than the compiler supports", span).with_help(
        "split it into smaller expressions, blocks, or types (`let` bindings, helper functions, `switch`)",
    )
}

/// Heights of a parsed type, in levels.
#[derive(Clone, Copy, Debug)]
struct TypeHeight {
    /// Written type levels; checked against [`MAX_TYPE_NESTING`].
    levels: u32,
    /// Nesting levels, including the expressions inside array extents;
    /// checked against [`MAX_NESTING`].
    nesting: u32,
}

impl TypeHeight {
    /// The height of a type with no nested type or expression.
    const LEAF: TypeHeight = TypeHeight {
        levels: 1,
        nesting: 1,
    };

    /// The height of a type one level above `children`.
    fn over(children: &[TypeHeight]) -> TypeHeight {
        TypeHeight {
            levels: 1 + children.iter().map(|child| child.levels).max().unwrap_or(0),
            nesting: 1 + children.iter().map(|child| child.nesting).max().unwrap_or(0),
        }
    }
}

/// The recursive-descent parser.
pub struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    /// Number of `>` characters a split `>>` token still owes the type
    /// argument parser.
    pending_gt: usize,
    /// True when a `>=` or `>>=` that closed a declared type's argument list
    /// still owes the declaration its `=`.
    pending_eq: bool,
    /// True while the declared type of a `let` or `const` is parsed, the only
    /// place where a `=` follows a type, so a `>=` or `>>=` there may close the
    /// type's argument list and leave its `=` to the declaration.
    type_before_eq: bool,
    /// Nesting depth of the angle-bracket list currently being parsed.
    angle_depth: usize,
    sources: &'a SourceMap,
    file: FileId,
    diagnostics: &'a mut Diagnostics,
    /// Depth of speculative parses; while above zero diagnostics are
    /// suppressed and any reported problem marks the guess as failed.
    speculation: usize,
    /// Set when a diagnostic is produced inside a speculative parse.
    speculation_failed: bool,
    /// The source nesting level of the construct being parsed: the number of
    /// nesting levels the parser has descended from the item.
    depth: u32,
    /// The written type level of the type being parsed; zero outside a type
    /// and inside an array extent's expression.
    type_depth: u32,
    /// Set once the input passed the nesting limit. From then on the parser
    /// builds nothing more and reports nothing more for this file.
    too_deep: bool,
    /// Speculative attempts that already failed, keyed by start position,
    /// kind, and the parser state the attempt reads; a recorded failure is
    /// never attempted again.
    failed_speculations: HashSet<SpeculationKey>,
    /// The running speculative attempts, innermost last, each with the token
    /// index where it started. A type-argument attempt starts at its `<`.
    attempts_running: Vec<(SpeculationKind, usize)>,
    /// Diagnostics of template placeholders parsed inside the running
    /// speculative attempt. A placeholder's own problems do not decide the
    /// attempt; they are kept when the attempt succeeds and dropped with a
    /// discarded reading, so they are reported once, for the reading kept.
    pending: Vec<Diagnostic>,
    /// Every speculative attempt started, in order; the parser's unit tests
    /// read it to check that no attempt is repeated.
    #[cfg(test)]
    attempts: Vec<SpeculationKey>,
}

/// What a speculative parse tries to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SpeculationKind {
    /// A lambda at `(` or `[`.
    Lambda,
    /// Explicit type arguments after a name and `<`.
    TypeArgs,
}

/// Identifies one speculative attempt: the same attempt from the same state
/// always gives the same answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SpeculationKey {
    /// Byte offset in the file where the attempt starts. A byte offset, not
    /// a token index, so a template placeholder's parser, which has its own
    /// token list, shares the record with the parser around it.
    pos: usize,
    /// What the attempt reads.
    kind: SpeculationKind,
    /// Whether the attempt starts inside an angle-bracket list. The
    /// type-argument parser reads the depth only to decide whether a `>>`
    /// may close two lists (depth 2 or more), so an attempt that starts at
    /// any depth of 1 or more behaves the same; keying on the exact depth
    /// would repeat equivalent attempts at every enclosing depth.
    inside_angles: bool,
    /// The split `>` count the type-argument parser reads.
    pending_gt: usize,
}

impl<'a> Parser<'a> {
    /// Lexes a whole file and prepares it for parsing.
    ///
    /// Lexical-error tokens stay in the stream so the parser can consume them
    /// as expression atoms and keep the surrounding statement intact; their
    /// diagnostics are already recorded.
    ///
    /// When the lexer already passed the nesting limit (templates nested too
    /// deep), the parser starts abandoned: the file has its one `E20009`.
    pub fn new(sources: &'a SourceMap, file: FileId, diagnostics: &'a mut Diagnostics) -> Self {
        let (tokens, too_deep) = Lexer::new(sources, file, diagnostics).lex_bounded();
        let mut parser = Self::with_tokens(tokens, sources, file, diagnostics);
        if too_deep {
            parser.too_deep = true;
            parser.pos = parser.tokens.len() - 1;
        }
        parser
    }

    /// A parser over already-lexed tokens, at depth zero.
    fn with_tokens(
        tokens: Vec<Token>,
        sources: &'a SourceMap,
        file: FileId,
        diagnostics: &'a mut Diagnostics,
    ) -> Self {
        Self {
            tokens,
            pos: 0,
            pending_gt: 0,
            pending_eq: false,
            type_before_eq: false,
            angle_depth: 0,
            sources,
            file,
            diagnostics,
            speculation: 0,
            speculation_failed: false,
            depth: 0,
            type_depth: 0,
            too_deep: false,
            failed_speculations: HashSet::new(),
            attempts_running: Vec::new(),
            pending: Vec::new(),
            #[cfg(test)]
            attempts: Vec::new(),
        }
    }

    /// Parses the whole token stream into a program.
    pub fn parse_program(mut self) -> Program {
        let module = self.parse_module_decl();
        let mut misplaced_module = None;
        let mut imports = Vec::new();
        let mut items = Vec::new();
        while !self.at_eof() {
            if self.at_keyword(Keyword::Module) {
                let misplaced = self.parse_module_decl();
                if misplaced_module.is_none() {
                    misplaced_module = Some(misplaced);
                }
                continue;
            }
            if self.at_keyword(Keyword::Import) {
                if let Some(import) = self.parse_import() {
                    imports.push(import);
                }
                continue;
            }
            if self.at_union_decl() {
                self.parse_union_decl();
                continue;
            }
            let before = self.pos;
            match self.parse_item() {
                Some(item) => items.push(item),
                None => {
                    if self.pos == before {
                        self.bump();
                    }
                }
            }
        }
        Program {
            module,
            misplaced_module,
            imports,
            items,
            // The parser only sees text; the driver marks the embedded sources
            // it injects, so a user file never carries the flag.
            embedded: false,
        }
    }

    /// Token helpers

    /// The token at the cursor; the last token is always `Eof`.
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    /// Kind of the token at the cursor.
    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    /// Kind of the token `offset` positions ahead, when it exists.
    fn kind_at(&self, offset: usize) -> &TokenKind {
        let index = (self.pos + offset).min(self.tokens.len() - 1);
        &self.tokens[index].kind
    }

    /// True when the cursor is at the end of the file.
    fn at_eof(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Eof)
    }

    /// True when the cursor is at the given punctuation.
    fn at_punct(&self, punct: Punct) -> bool {
        matches!(self.peek_kind(), TokenKind::Punct(found) if *found == punct)
    }

    /// True when the cursor is at the given keyword.
    fn at_keyword(&self, keyword: Keyword) -> bool {
        matches!(self.peek_kind(), TokenKind::Keyword(found) if *found == keyword)
    }

    /// True when the cursor is at an identifier with the given spelling.
    fn at_ident(&self, spelling: &str) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(name) if name == spelling)
    }

    /// Consumes and returns the token at the cursor.
    fn bump(&mut self) -> Token {
        let token = self.tokens[self.pos.min(self.tokens.len() - 1)].clone();
        if !self.at_eof() {
            self.pos += 1;
        }
        token
    }

    /// Consumes the given punctuation when present.
    fn eat_punct(&mut self, punct: Punct) -> bool {
        if self.at_punct(punct) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Consumes the given keyword when present.
    fn eat_keyword(&mut self, keyword: Keyword) -> bool {
        if self.at_keyword(keyword) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Consumes the semicolon that ends a statement.
    ///
    /// A statement whose expression ended in a lexical-error token may have
    /// had its semicolon swallowed by that token, so a missing semicolon right
    /// after an error ends the statement without a second diagnostic.
    fn expect_statement_end(&mut self) {
        if self.eat_punct(Punct::Semi) {
            return;
        }
        if self.pos > 0 && self.tokens[self.pos - 1].kind == TokenKind::Error {
            return;
        }
        self.unexpected();
    }

    /// Consumes the given punctuation or reports `E20000`.
    fn expect_punct(&mut self, punct: Punct) -> bool {
        if self.eat_punct(punct) {
            true
        } else {
            self.unexpected();
            false
        }
    }

    /// Consumes the given keyword or reports `E20000`.
    fn expect_keyword(&mut self, keyword: Keyword) -> bool {
        if self.eat_keyword(keyword) {
            true
        } else {
            self.unexpected();
            false
        }
    }

    /// Consumes an identifier, or reports `E20000`.
    fn expect_ident(&mut self) -> Option<(String, Span)> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Some((name, span))
            }
            _ => {
                self.unexpected();
                None
            }
        }
    }

    /// Diagnostics

    /// Records a diagnostic unless a speculative parse is running.
    ///
    /// After the nesting limit was crossed nothing more is recorded: the
    /// constructs left open by the abandoned parse would otherwise each add a
    /// syntax error at the end of the file.
    fn report(&mut self, diagnostic: Diagnostic) {
        if self.too_deep {
            return;
        }
        if self.speculation > 0 {
            self.speculation_failed = true;
        } else {
            self.diagnostics.push(diagnostic);
        }
    }

    /// Reports `E20000` for the token at the cursor.
    fn unexpected(&mut self) {
        let token = self.peek();
        let text = self.token_text(token);
        let span = token.span;
        self.report(Diagnostic::error(
            "E20000",
            format!("syntax error: unexpected {text}"),
            span,
        ));
    }

    /// Source spelling of a token, used in diagnostics.
    fn token_text(&self, token: &Token) -> String {
        match token.kind {
            TokenKind::Eof => "end of file".to_owned(),
            _ => self.sources.snippet(token.span).to_owned(),
        }
    }

    /// Span helpers

    /// Byte offset where the token at the cursor starts.
    fn current_start(&self) -> usize {
        self.peek().span.start as usize
    }

    /// Byte offset just past the last consumed token.
    fn previous_end(&self) -> usize {
        if self.pos == 0 {
            0
        } else {
            self.tokens[self.pos - 1].span.end as usize
        }
    }

    /// Span from `start` to the end of the last consumed token.
    fn span_from(&self, start: usize) -> Span {
        Span::new(self.file, start, self.previous_end())
    }

    /// Speculation

    /// Runs `parse` speculatively.
    ///
    /// Any diagnostic produced inside marks the attempt as failed; the cursor
    /// is restored and `None` is returned. On success the cursor stays where
    /// the attempt left it.
    ///
    /// A failed attempt is remembered by where it started, what it tried,
    /// and the parser state it reads, and is never made again: the same
    /// attempt from the same state always fails the same way. Without this,
    /// nested constructs that each start an attempt (`[` as a lambda, `<` as
    /// type arguments) re-parse their contents once per enclosing attempt,
    /// which is exponential in the nesting.
    fn speculate<T>(
        &mut self,
        kind: SpeculationKind,
        parse: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        let key = SpeculationKey {
            pos: self.current_start(),
            kind,
            inside_angles: self.angle_depth > 0,
            pending_gt: self.pending_gt,
        };
        if self.too_deep || self.failed_speculations.contains(&key) {
            return None;
        }
        #[cfg(test)]
        self.attempts.push(key);
        let checkpoint = self.pos;
        let pending_mark = self.pending.len();
        let pending_gt = self.pending_gt;
        let pending_eq = self.pending_eq;
        self.speculation += 1;
        let previously_failed = self.speculation_failed;
        self.speculation_failed = false;
        self.attempts_running.push((kind, checkpoint));
        let value = parse(self);
        self.attempts_running.pop();
        let failed = self.speculation_failed || self.too_deep;
        self.speculation -= 1;
        self.speculation_failed = previously_failed;
        if failed {
            // An abandoned parse stays at the end of the input; only a
            // genuinely failed guess rewinds.
            if !self.too_deep {
                self.pos = checkpoint;
                self.pending_gt = pending_gt;
                self.pending_eq = pending_eq;
                self.failed_speculations.insert(key);
            }
            self.pending.truncate(pending_mark);
            None
        } else {
            if self.speculation == 0 {
                for diagnostic in self.pending.drain(..) {
                    self.diagnostics.push(diagnostic);
                }
            }
            Some(value)
        }
    }

    /// Nesting

    /// Enters one level of source nesting for a child construct.
    ///
    /// Returns false, without entering, when the parse is abandoned or the
    /// level would pass [`MAX_NESTING`]; the latter reports the crossing at
    /// the token that starts the child. A caller that gets false builds an
    /// error node instead of the child and does not call [`Self::leave`].
    ///
    /// Inside a speculative attempt that has already failed the parser stops
    /// descending too (without a report): the attempt's result is discarded,
    /// so finishing it early changes nothing but the time it takes.
    fn enter(&mut self) -> bool {
        if self.abandoned() {
            return false;
        }
        if self.depth >= MAX_NESTING {
            let span = self.peek().span;
            self.cross_limit(span);
            return false;
        }
        self.depth += 1;
        true
    }

    /// True when nothing more of the current parse will be kept: the file
    /// passed the nesting limit, or the running speculative attempt already
    /// failed.
    fn abandoned(&self) -> bool {
        self.too_deep || (self.speculation > 0 && self.speculation_failed)
    }

    /// Leaves the level a successful [`Self::enter`] entered.
    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Enters one written type level, which is also one level of source
    /// nesting. Same contract as [`Self::enter`].
    fn enter_type(&mut self) -> bool {
        if self.abandoned() {
            return false;
        }
        if self.type_depth >= MAX_TYPE_NESTING {
            let span = self.peek().span;
            self.cross_type_limit(span);
            return false;
        }
        if !self.enter() {
            return false;
        }
        self.type_depth += 1;
        true
    }

    /// Leaves the type level a successful [`Self::enter_type`] entered.
    fn leave_type(&mut self) {
        self.type_depth -= 1;
        self.leave();
    }

    /// Checks the height of a node about to be built at the current depth.
    ///
    /// A node of `height` levels built at level `depth` reaches level
    /// `depth + height - 1`. Loops build left-nested chains without
    /// descending, so this check, not the descent bound, is what keeps such a
    /// tree within the limit. Returns false after reporting the crossing at
    /// the token that completes the node, which the caller then does not
    /// build.
    fn fits(&mut self, height: u32) -> bool {
        if self.too_deep {
            return false;
        }
        if self.depth.max(1) + height - 1 > MAX_NESTING {
            let span = self.previous_span();
            self.cross_limit(span);
            return false;
        }
        true
    }

    /// Checks a type's written levels and nesting height, like
    /// [`Self::fits`].
    fn type_fits(&mut self, height: TypeHeight) -> bool {
        if self.too_deep {
            return false;
        }
        if self.type_depth.max(1) + height.levels - 1 > MAX_TYPE_NESTING {
            let span = self.previous_span();
            self.cross_type_limit(span);
            return false;
        }
        self.fits(height.nesting)
    }

    /// Reports the one `E20009` for this file and abandons the parse.
    ///
    /// The report is definitive even inside a speculative parse, so it is
    /// recorded directly rather than through [`Self::report`]; the running
    /// speculation fails. The cursor moves to the end of the input so every
    /// loop in the parser ends at once.
    fn cross_limit(&mut self, span: Span) {
        if self.too_deep {
            return;
        }
        self.diagnostics.push(nesting_too_deep(span));
        self.too_deep = true;
        if self.speculation > 0 {
            self.speculation_failed = true;
        }
        self.pos = self.tokens.len() - 1;
        self.pending_gt = 0;
        self.pending_eq = false;
    }

    /// Handles a crossing of the written-type limit.
    ///
    /// Inside a type-argument attempt (`a < f<…>(2)` tried as `a<…>`) the
    /// attempt reads a type one level deeper than the reading the parser may
    /// keep, so the crossing decides nothing unless the attempt's own reading
    /// would be kept: then it is the one `E20009` for the file. Otherwise the
    /// attempt fails without a report, and the other reading continues. The
    /// source nesting limit is not affected: it is the same in both readings.
    fn cross_type_limit(&mut self, span: Span) {
        if let Some(&(SpeculationKind::TypeArgs, start)) = self.attempts_running.last() {
            if !type_args_reading_kept(&self.tokens, start) {
                self.speculation_failed = true;
                return;
            }
        }
        self.cross_limit(span);
    }

    /// Span of the last consumed token, or of the cursor at the start.
    fn previous_span(&self) -> Span {
        if self.pos == 0 {
            self.peek().span
        } else {
            self.tokens[self.pos - 1].span
        }
    }

    /// An error expression at the cursor, standing in for a construct the
    /// parser did not build.
    fn error_expr(&self) -> Expr {
        let at = self.current_start();
        Expr {
            kind: ExprKind::Error,
            span: Span::new(self.file, at, at),
        }
    }

    /// An error type at the cursor, standing in for a type the parser did not
    /// build.
    fn error_type(&self) -> Type {
        let at = self.current_start();
        Type {
            kind: TypeKind::Error,
            nullable: false,
            span: Span::new(self.file, at, at),
        }
    }

    /// Declared names

    /// Parses a declared name.
    ///
    /// A keyword name reports `E20005` and a reserved built-in name reports
    /// `E20006`, except inside an `intrinsic func` declaration where binding a
    /// reserved name is the documented purpose.
    fn parse_declared_name(&mut self, allow_reserved: bool) -> (String, Span) {
        let token = self.peek().clone();
        match token.kind {
            TokenKind::Ident(name) => {
                if !allow_reserved && crate::token::is_reserved_builtin(&name) {
                    self.report(Diagnostic::error(
                        "E20006",
                        format!("'{name}' is a reserved built-in and cannot be redeclared"),
                        token.span,
                    ));
                }
                self.pos += 1;
                (name, token.span)
            }
            TokenKind::Keyword(keyword) => {
                let spelling = keyword_spelling(keyword).to_owned();
                self.report(Diagnostic::error(
                    "E20005",
                    format!("'{spelling}' is a keyword and cannot be used as a name"),
                    token.span,
                ));
                self.pos += 1;
                (spelling, token.span)
            }
            _ => {
                let text = self.token_text(&token);
                self.unexpected();
                self.bump();
                (text, token.span)
            }
        }
    }

    /// Parses a struct field or field-initializer name.
    ///
    /// A field name is a member label, not a binding of a callable built-in, so
    /// a reserved built-in spelling is allowed there; `sizeof` stays a valid
    /// function name to redeclare only if the declaration rule catches it
    /// elsewhere.
    fn parse_field_name(&mut self) -> (String, Span) {
        self.parse_declared_name(true)
    }

    /// Parses a dotted name.
    fn parse_qualified_name(&mut self) -> QualifiedName {
        let start = self.current_start();
        let Some((first, _)) = self.expect_ident() else {
            return QualifiedName {
                segments: Vec::new(),
                span: self.span_from(start),
            };
        };
        let mut segments = vec![first];
        while self.at_punct(Punct::Dot) {
            self.bump();
            match self.expect_ident() {
                Some((segment, _)) => segments.push(segment),
                None => break,
            }
        }
        QualifiedName {
            segments,
            span: self.span_from(start),
        }
    }

    /// Parses an optional `const`/`borrow`/`take` mode.
    fn parse_mode(&mut self) -> Mode {
        if self.eat_keyword(Keyword::Const) {
            Mode::Const
        } else if self.eat_keyword(Keyword::Borrow) {
            Mode::Borrow
        } else if self.eat_keyword(Keyword::Take) {
            Mode::Take
        } else {
            Mode::None
        }
    }

    /// Recovery

    /// Skips a brace-balanced block; the cursor must be at `{`.
    fn skip_braced_block(&mut self) {
        if !self.eat_punct(Punct::LBrace) {
            return;
        }
        let mut depth = 1usize;
        while depth > 0 && !self.at_eof() {
            if self.eat_punct(Punct::LBrace) {
                depth += 1;
            } else if self.eat_punct(Punct::RBrace) {
                depth -= 1;
            } else {
                self.bump();
            }
        }
    }

    /// Skips tokens up to and including the next semicolon.
    fn skip_to_semicolon(&mut self) {
        while !self.at_eof() && !self.eat_punct(Punct::Semi) {
            self.bump();
        }
    }
}

/// Scalar type behind a scalar keyword, if the keyword names one.
fn scalar_type_of(keyword: Keyword) -> Option<ScalarType> {
    let scalar = match keyword {
        Keyword::I8 => ScalarType::I8,
        Keyword::I16 => ScalarType::I16,
        Keyword::I32 => ScalarType::I32,
        Keyword::U8 => ScalarType::U8,
        Keyword::U16 => ScalarType::U16,
        Keyword::U32 => ScalarType::U32,
        Keyword::F32 => ScalarType::F32,
        Keyword::F64 => ScalarType::F64,
        Keyword::Bool => ScalarType::Bool,
        Keyword::Usize => ScalarType::Usize,
        Keyword::Isize => ScalarType::Isize,
        _ => return None,
    };
    Some(scalar)
}

/// Spelling of a keyword, used in diagnostics.
fn keyword_spelling(keyword: Keyword) -> &'static str {
    match keyword {
        Keyword::Module => "module",
        Keyword::Import => "import",
        Keyword::Export => "export",
        Keyword::From => "from",
        Keyword::Func => "func",
        Keyword::Comptime => "comptime",
        Keyword::Return => "return",
        Keyword::Struct => "struct",
        Keyword::Enum => "enum",
        Keyword::Handle => "handle",
        Keyword::FreedBy => "freedBy",
        Keyword::Ffi => "ffi",
        Keyword::Intrinsic => "intrinsic",
        Keyword::Unsafe => "unsafe",
        Keyword::Volatile => "volatile",
        Keyword::Raw => "raw",
        Keyword::Let => "let",
        Keyword::Const => "const",
        Keyword::Borrow => "borrow",
        Keyword::Take => "take",
        Keyword::Defer => "defer",
        Keyword::If => "if",
        Keyword::Else => "else",
        Keyword::While => "while",
        Keyword::Do => "do",
        Keyword::For => "for",
        Keyword::In => "in",
        Keyword::Switch => "switch",
        Keyword::Case => "case",
        Keyword::Default => "default",
        Keyword::Break => "break",
        Keyword::Continue => "continue",
        Keyword::I8 => "i8",
        Keyword::I16 => "i16",
        Keyword::I32 => "i32",
        Keyword::U8 => "u8",
        Keyword::U16 => "u16",
        Keyword::U32 => "u32",
        Keyword::F32 => "f32",
        Keyword::F64 => "f64",
        Keyword::Bool => "bool",
        Keyword::Void => "void",
        Keyword::Usize => "usize",
        Keyword::Isize => "isize",
        Keyword::Str => "str",
        Keyword::Cstring => "cstring",
        Keyword::Static => "static",
        Keyword::True => "true",
        Keyword::False => "false",
        Keyword::Null => "null",
    }
}
