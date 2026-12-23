//! C statements with stored indentation and layout forms.
//!
//! Every statement stores the indentation in columns that it prints with, and
//! the statement kind that determines its lines. The printer never derives an
//! inner indentation from the nesting of statements: the emitter's C is
//! indented by hand in places that do not follow the block nesting, so the
//! columns are part of the tree.
//!
//! Each statement also stores `1 + max(depth of its expression and statement
//! children)`. A statement with no such children has depth 1. A `switch` clause
//! adds no level of its own: its label expression and its statements are
//! children of the `switch`.

use std::rc::Rc;

use super::expr::CExpr;
use super::ident::CIdent;
use super::ty::CDeclarator;

/// A source location for a `#line` directive.
///
/// The path is shared as an [`Rc<str>`] so the many line nodes in one body do
/// not each copy the source path, and the path and number are the values the
/// printer's per-body memory compares.
///
/// # Example
///
/// ```ignore
/// let line = Line::new("main.clo", 4);
/// assert_eq!(line.number(), 4);
/// ```
#[derive(Clone, Debug)]
pub struct Line {
    path: Rc<str>,
    number: u32,
}

impl Line {
    /// A line directive source location for `path` at `number`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let line = Line::new("main.clo", 1);
    /// assert_eq!(line.path(), "main.clo");
    /// ```
    pub fn new(path: impl Into<Rc<str>>, number: u32) -> Self {
        Line {
            path: path.into(),
            number,
        }
    }

    /// The logical source path.
    pub(super) fn path(&self) -> &Rc<str> {
        &self.path
    }

    /// The one-based line number.
    pub(super) fn number(&self) -> u32 {
        self.number
    }
}

/// A `#line` directive node.
///
/// The four kinds differ in how the printer's per-body memory treats them: a
/// repeated `Statement` line is written once, while `Item`, `Close` and
/// `Runtime` lines always print. A close line and an item line leave the
/// memory alone.
///
/// # Example
///
/// ```ignore
/// let line = LineNode::Statement(Line::new("main.clo", 4));
/// ```
#[derive(Clone, Debug)]
pub enum LineNode {
    /// A line for a top-level item; always printed.
    Item(Line),
    /// A line inside a function body; skipped when it repeats the remembered
    /// statement line.
    Statement(Line),
    /// The line of a closing brace; always printed.
    Close(Line),
    /// The first line of a runtime shim file, named relative to
    /// `compiler/runtime/`.
    Runtime(&'static str),
}

/// One `case` or `default` clause of a `switch` statement.
///
/// A clause prints `case L: {` (or `default: {`), its body, and `}` at its own
/// indent. A `falls_through` clause also prints `/* fallthrough */` on its own
/// line after the closing brace.
///
/// # Example
///
/// ```ignore
/// let clause = CClause::new(4, Some(CExpr::integer(1)), vec![], true);
/// ```
#[derive(Clone, Debug)]
pub struct CClause {
    indent: usize,
    label: Option<CExpr>,
    body: Vec<CStmt>,
    falls_through: bool,
}

impl CClause {
    /// A clause at `indent` columns with an optional `case` label expression,
    /// a body, and whether a fallthrough comment follows it.
    ///
    /// `label` is `None` for `default`. The clause itself adds no level: its
    /// label and its statements count as children of the `switch`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let clause = CClause::new(4, None, vec![], false);
    /// assert!(clause.label().is_none());
    /// ```
    pub fn new(indent: usize, label: Option<CExpr>, body: Vec<CStmt>, falls_through: bool) -> Self {
        CClause {
            indent,
            label,
            body,
            falls_through,
        }
    }

    /// The clause's indentation in columns.
    pub(super) fn indent(&self) -> usize {
        self.indent
    }

    /// The `case` label expression, or `None` for `default`.
    pub(super) fn label(&self) -> Option<&CExpr> {
        self.label.as_ref()
    }

    /// The statements of the clause body.
    pub(super) fn body(&self) -> &[CStmt] {
        &self.body
    }

    /// Whether a `/* fallthrough */` comment follows the clause.
    pub(super) fn falls_through(&self) -> bool {
        self.falls_through
    }
}

/// The shape of a [`CStmt`], visible inside the tree module so the printer can
/// walk it.
#[derive(Clone, Debug)]
pub(super) enum StmtKind {
    /// An expression statement: `e;`.
    Expression(CExpr),
    /// A local declaration with an optional initializer.
    Declaration(CDeclarator, Option<CExpr>),
    /// A block-scope `static const` declaration with its initializer.
    Constant(CDeclarator, CExpr),
    /// A braced block of statements.
    Block(Vec<CStmt>),
    /// An `if` with block bodies: `if (c) { … }` or `if (c) { … } else { … }`.
    Branch(CExpr, Vec<CStmt>, Option<Vec<CStmt>>),
    /// A one-line `if` with an inline block: `if (c) { a; b; }`.
    InlineBranch(CExpr, Vec<CStmt>),
    /// A brace-less `if`: `if (c) break;` or `if (c) goto a; else goto b;`.
    ShortBranch(CExpr, CStmt, Option<CStmt>),
    /// A `while` loop with a block body.
    WhileLoop(CExpr, Vec<CStmt>),
    /// A `do { … } while (c);` loop.
    DoLoop(Vec<CStmt>, CExpr),
    /// A `for (start; condition; step) { … }` loop.
    ForLoop(Option<CExpr>, Option<CExpr>, Option<CExpr>, Vec<CStmt>),
    /// A `for (;;) { … }` loop.
    EndlessLoop(Vec<CStmt>),
    /// A `switch` with case clauses.
    Switch(CExpr, Vec<CClause>),
    /// A statement label at column 0: `name:`.
    Label(CIdent),
    /// A `goto label;` statement.
    Goto(CIdent),
    /// A `return;` or `return e;` statement.
    Ret(Option<CExpr>),
    /// A `break;` statement.
    Break,
    /// A `continue;` statement.
    Continue,
    /// A `#line` directive.
    Line(LineNode),
    /// One finished line of C from an emitter part that builds no nodes yet.
    Verbatim(String),
}

/// A C statement.
///
/// # Example
///
/// ```ignore
/// let statement = CStmt::ret(4, Some(CExpr::integer(0)));
/// assert_eq!(print::statements(&[statement], "f"), "    return 0;\n");
/// ```
#[derive(Clone, Debug)]
pub struct CStmt {
    kind: Box<StmtKind>,
    depth: u32,
    indent: usize,
}

impl CStmt {
    /// Builds a statement from its kind, depth and indentation.
    fn node(indent: usize, kind: StmtKind, depth: u32) -> Self {
        CStmt {
            kind: Box::new(kind),
            depth,
            indent,
        }
    }

    /// An expression statement: `value;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let statement = CStmt::expression(4, CExpr::name(CIdent::source_local("x", |_| false)));
    /// assert_eq!(print::statements(&[statement], "f"), "    x;\n");
    /// ```
    pub fn expression(indent: usize, value: CExpr) -> Self {
        let depth = 1 + value.depth();
        CStmt::node(indent, StmtKind::Expression(value), depth)
    }

    /// A local declaration with an optional initializer: `i32 x;` or
    /// `i32 x = 0;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::name(CTypeName::builtin("i32"));
    /// let decl = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
    /// let statement = CStmt::declaration(4, decl, Some(CExpr::integer(0)));
    /// assert_eq!(print::statements(&[statement], "f"), "    i32 x = 0;\n");
    /// ```
    pub fn declaration(indent: usize, declarator: CDeclarator, initializer: Option<CExpr>) -> Self {
        let depth = 1 + initializer.as_ref().map_or(0, CExpr::depth);
        CStmt::node(indent, StmtKind::Declaration(declarator, initializer), depth)
    }

    /// A block-scope constant declaration: `static const T x = value;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::array(CType::name(CTypeName::builtin("i32")), vec![4]);
    /// let decl = CDeclarator::named(ty, CIdent::source_local("t", |_| false));
    /// let value = CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]);
    /// let statement = CStmt::constant(4, decl, value);
    /// assert_eq!(print::statements(&[statement], "f"), "    static const i32 t[4] = {0};\n");
    /// ```
    pub fn constant(indent: usize, declarator: CDeclarator, initializer: CExpr) -> Self {
        let depth = 1 + initializer.depth();
        CStmt::node(indent, StmtKind::Constant(declarator, initializer), depth)
    }

    /// A braced block: `{` on its own line, the body statements, and `}` at
    /// the block's indent.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let inner = CStmt::expression(8, CExpr::integer(1));
    /// let block = CStmt::block(4, vec![inner]);
    /// assert_eq!(print::statements(&[block], "f"), "    {\n        1;\n    }\n");
    /// ```
    pub fn block(indent: usize, body: Vec<CStmt>) -> Self {
        let depth = 1 + statements_depth(&body);
        CStmt::node(indent, StmtKind::Block(body), depth)
    }

    /// An `if` with block bodies: `if (c) { … }`, optionally followed by
    /// `else { … }`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let then_body = vec![CStmt::ret(8, Some(CExpr::integer(1)))];
    /// let branch = CStmt::branch(4, CExpr::name(CIdent::runtime("c")), then_body, None);
    /// assert_eq!(print::statements(&[branch], "f"), "    if (c) {\n        return 1;\n    }\n");
    /// ```
    pub fn branch(
        indent: usize,
        condition: CExpr,
        then_body: Vec<CStmt>,
        else_body: Option<Vec<CStmt>>,
    ) -> Self {
        let mut depth = condition.depth().max(statements_depth(&then_body));
        if let Some(else_body) = &else_body {
            depth = depth.max(statements_depth(else_body));
        }
        CStmt::node(indent, StmtKind::Branch(condition, then_body, else_body), 1 + depth)
    }

    /// A one-line `if` with an inline block: `if (c) { a; b; }` or
    /// `if (c) { }`.
    ///
    /// Every child statement prints without its indentation, separated by one
    /// space. A line node or a block-form statement as a child is a
    /// programming error and panics when printed.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let body = vec![CStmt::ret(8, Some(CExpr::integer(1)))];
    /// let branch = CStmt::inline_branch(4, CExpr::name(CIdent::runtime("c")), body);
    /// assert_eq!(print::statements(&[branch], "f"), "    if (c) { return 1; }\n");
    /// ```
    pub fn inline_branch(indent: usize, condition: CExpr, body: Vec<CStmt>) -> Self {
        let depth = 1 + condition.depth().max(statements_depth(&body));
        CStmt::node(indent, StmtKind::InlineBranch(condition, body), depth)
    }

    /// A brace-less `if` whose branches are single statements: `if (c) break;`
    /// or `if (c) goto a; else goto b;`.
    ///
    /// A branch statement prints without its indentation, as in
    /// [`CStmt::inline_branch`]. A line node or a block-form statement as a
    /// branch is a programming error and panics when printed.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let branch = CStmt::short_branch(4, CExpr::name(CIdent::runtime("c")), CStmt::break_loop(8), None);
    /// assert_eq!(print::statements(&[branch], "f"), "    if (c) break;\n");
    /// ```
    pub fn short_branch(
        indent: usize,
        condition: CExpr,
        then_statement: CStmt,
        else_statement: Option<CStmt>,
    ) -> Self {
        let mut depth = condition.depth().max(then_statement.depth());
        if let Some(else_statement) = &else_statement {
            depth = depth.max(else_statement.depth());
        }
        CStmt::node(indent, StmtKind::ShortBranch(condition, then_statement, else_statement), 1 + depth)
    }

    /// A `while (c) { … }` loop.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let body = vec![CStmt::break_loop(8)];
    /// let loop_statement = CStmt::while_loop(4, CExpr::name(CIdent::runtime("c")), body);
    /// assert_eq!(print::statements(&[loop_statement], "f"), "    while (c) {\n        break;\n    }\n");
    /// ```
    pub fn while_loop(indent: usize, condition: CExpr, body: Vec<CStmt>) -> Self {
        let depth = 1 + condition.depth().max(statements_depth(&body));
        CStmt::node(indent, StmtKind::WhileLoop(condition, body), depth)
    }

    /// A `do { … } while (c);` loop.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let body = vec![CStmt::break_loop(8)];
    /// let loop_statement = CStmt::do_loop(4, body, CExpr::name(CIdent::runtime("c")));
    /// assert_eq!(print::statements(&[loop_statement], "f"), "    do {\n        break;\n    } while (c);\n");
    /// ```
    pub fn do_loop(indent: usize, body: Vec<CStmt>, condition: CExpr) -> Self {
        let depth = 1 + condition.depth().max(statements_depth(&body));
        CStmt::node(indent, StmtKind::DoLoop(body, condition), depth)
    }

    /// A `for (start; condition; step) { … }` loop; any of the three header
    /// parts may be absent.
    ///
    /// The space after each semicolon is written whether or not a part
    /// follows it: `for (; c; ) {`, `for (; ; s) {`. The fixed form without
    /// any part or space is [`CStmt::endless_loop`].
    ///
    /// # Example
    ///
    /// ```ignore
    /// let start = CExpr::assign(CExpr::name(CIdent::source_local("i", |_| false)), CExpr::integer(0));
    /// let condition = CExpr::binary(
    ///     BinaryToken::Less,
    ///     CExpr::name(CIdent::source_local("i", |_| false)),
    ///     CExpr::integer(3),
    /// );
    /// let loop_statement = CStmt::for_loop(4, Some(start), Some(condition), None, Vec::new());
    /// assert_eq!(print::statements(&[loop_statement], "f"), "    for (i = 0; i < 3; ) {\n    }\n");
    /// ```
    pub fn for_loop(
        indent: usize,
        start: Option<CExpr>,
        condition: Option<CExpr>,
        step: Option<CExpr>,
        body: Vec<CStmt>,
    ) -> Self {
        let mut depth = statements_depth(&body);
        if let Some(start) = &start {
            depth = depth.max(start.depth());
        }
        if let Some(condition) = &condition {
            depth = depth.max(condition.depth());
        }
        if let Some(step) = &step {
            depth = depth.max(step.depth());
        }
        CStmt::node(indent, StmtKind::ForLoop(start, condition, step, body), 1 + depth)
    }

    /// A `for (;;) { … }` loop, left only from its body.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let loop_statement = CStmt::endless_loop(4, vec![CStmt::break_loop(8)]);
    /// assert_eq!(print::statements(&[loop_statement], "f"), "    for (;;) {\n        break;\n    }\n");
    /// ```
    pub fn endless_loop(indent: usize, body: Vec<CStmt>) -> Self {
        let depth = 1 + statements_depth(&body);
        CStmt::node(indent, StmtKind::EndlessLoop(body), depth)
    }

    /// A `switch (value)` with its clauses: `switch (v)` and `{` on separate
    /// lines at the statement's indent, the clauses, and `}` at the same
    /// indent.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let clause = CClause::new(4, None, vec![CStmt::break_loop(8)], false);
    /// let switch = CStmt::switch(4, CExpr::name(CIdent::runtime("v")), vec![clause]);
    /// assert_eq!(
    ///     print::statements(&[switch], "f"),
    ///     "    switch (v)\n    {\n    default: {\n        break;\n    }\n    }\n"
    /// );
    /// ```
    pub fn switch(indent: usize, value: CExpr, clauses: Vec<CClause>) -> Self {
        let mut depth = value.depth();
        for clause in &clauses {
            if let Some(label) = clause.label() {
                depth = depth.max(label.depth());
            }
            for statement in clause.body() {
                depth = depth.max(statement.depth());
            }
        }
        CStmt::node(indent, StmtKind::Switch(value, clauses), 1 + depth)
    }

    /// A statement label: `name:` at column 0, regardless of its surroundings.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let label = CStmt::label(CIdent::cleanup_label(2));
    /// assert_eq!(print::statements(&[label], "f"), "__cl_c2:\n");
    /// ```
    pub fn label(name: CIdent) -> Self {
        CStmt::node(0, StmtKind::Label(name), 1)
    }

    /// A `goto label;` statement.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let jump = CStmt::goto(4, CIdent::cleanup_label(2));
    /// assert_eq!(print::statements(&[jump], "f"), "    goto __cl_c2;\n");
    /// ```
    pub fn goto(indent: usize, label: CIdent) -> Self {
        CStmt::node(indent, StmtKind::Goto(label), 1)
    }

    /// A `return;` or `return value;` statement.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::statements(&[CStmt::ret(4, Some(CExpr::integer(0)))], "f"), "    return 0;\n");
    /// assert_eq!(print::statements(&[CStmt::ret(4, None)], "f"), "    return;\n");
    /// ```
    pub fn ret(indent: usize, value: Option<CExpr>) -> Self {
        let depth = 1 + value.as_ref().map_or(0, CExpr::depth);
        CStmt::node(indent, StmtKind::Ret(value), depth)
    }

    /// A `break;` statement.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::statements(&[CStmt::break_loop(8)], "f"), "        break;\n");
    /// ```
    pub fn break_loop(indent: usize) -> Self {
        CStmt::node(indent, StmtKind::Break, 1)
    }

    /// A `continue;` statement.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::statements(&[CStmt::continue_loop(8)], "f"), "        continue;\n");
    /// ```
    pub fn continue_loop(indent: usize) -> Self {
        CStmt::node(indent, StmtKind::Continue, 1)
    }

    /// A `#line` directive at column 0.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let line = CStmt::line(LineNode::Statement(Line::new("main.clo", 4)));
    /// assert_eq!(print::statements(&[line], "f"), "#line 4 \"main.clo\"\n");
    /// ```
    pub fn line(node: LineNode) -> Self {
        CStmt::node(0, StmtKind::Line(node), 1)
    }

    /// One finished line of C, without its newline, printed as it is.
    ///
    /// Its nesting is not known, so it counts as a node without children.
    pub(super) fn verbatim(text: String) -> Self {
        CStmt::node(0, StmtKind::Verbatim(text), 1)
    }

    /// The kind this statement holds, for the printer.
    pub(super) fn kind(&self) -> &StmtKind {
        &self.kind
    }

    /// The indentation in columns this statement prints with.
    pub(super) fn indent(&self) -> usize {
        self.indent
    }

    /// The stored nesting depth: `1 + max(expression and statement children)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CStmt::ret(4, None).depth(), 1);
    /// assert_eq!(CStmt::ret(4, Some(CExpr::integer(0))).depth(), 2);
    /// ```
    pub(super) fn depth(&self) -> u32 {
        self.depth
    }
}

/// The largest stored depth among `statements`, or 0 for an empty slice.
///
/// A parent adds one to this value, so an empty body leaves the parent at
/// depth 1, matching the rule that a node with no children has depth 1.
fn statements_depth(statements: &[CStmt]) -> u32 {
    let mut depth = 0;
    for statement in statements {
        depth = depth.max(statement.depth());
    }
    depth
}

#[cfg(test)]
mod tests;
