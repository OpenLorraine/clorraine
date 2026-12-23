//! C expressions with stored nesting depth and initializer list forms.
//!
//! Every expression node stores `1 + max(depth of its expression children)`, so
//! a public print entry point can reject a tree that is nested past the
//! printer's bound before it recurses. The kind is boxed to keep a node small;
//! a chain of 65,536 nodes must drop without overflowing the compiler thread's
//! stack.
//!
//! Operators are token enums rather than text: the printer writes the token
//! and the spacing the emitter uses (`a + b`, `&e`, `e++`), and grouping comes
//! only from [`CExpr::group`], never from a precedence guess.

use super::ident::CIdent;
use super::print;
use super::ty::CType;

/// A prefix unary operator: `!`, `-`, `~`, `&`, `*`, `++` or `--`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixToken {
    /// Logical not: `!e`.
    Not,
    /// Arithmetic negation: `-e`.
    Negate,
    /// Bitwise complement: `~e`.
    Complement,
    /// Address of: `&e`.
    AddressOf,
    /// Dereference: `*e`.
    Dereference,
    /// Pre-increment: `++e`.
    Increment,
    /// Pre-decrement: `--e`.
    Decrement,
}

/// A postfix unary operator: `++` or `--`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostfixToken {
    /// Post-increment: `e++`.
    Increment,
    /// Post-decrement: `e--`.
    Decrement,
}

/// A binary operator, written infix with one space on each side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryToken {
    /// Logical or: `||`.
    LogicalOr,
    /// Logical and: `&&`.
    LogicalAnd,
    /// Bitwise or: `|`.
    BitOr,
    /// Bitwise exclusive or: `^`.
    BitXor,
    /// Bitwise and: `&`.
    BitAnd,
    /// Equality: `==`.
    Equal,
    /// Inequality: `!=`.
    NotEqual,
    /// Less than: `<`.
    Less,
    /// Less than or equal: `<=`.
    LessEqual,
    /// Greater than: `>`.
    Greater,
    /// Greater than or equal: `>=`.
    GreaterEqual,
    /// Left shift: `<<`.
    ShiftLeft,
    /// Right shift: `>>`.
    ShiftRight,
    /// Addition: `+`.
    Add,
    /// Subtraction: `-`.
    Subtract,
    /// Multiplication: `*`.
    Multiply,
    /// Division: `/`.
    Divide,
    /// Remainder: `%`.
    Remainder,
}

/// The layout of a braced initializer list.
///
/// # Example
///
/// ```ignore
/// let tight = CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]);
/// assert_eq!(print::expr(&tight, "f"), "{0}");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListForm {
    /// No spaces inside the braces: `{0}`, `{0, 0}`, `{{0}}`.
    Tight,
    /// One space inside each brace: `{ 1, 2 }`.
    Spaced,
    /// One element row of eight per line, each row indented four columns past
    /// the enclosing statement and ending in a comma, then the closing brace
    /// at `indent` columns.
    Rows {
        /// The number of columns before the closing brace.
        indent: usize,
    },
}

/// The shape of a [`CExpr`], visible inside the tree module so the printer can
/// walk it.
#[derive(Clone, Debug)]
pub(super) enum ExprKind {
    /// A name: an identifier or a keyword such as `NULL`.
    Name(CIdent),
    /// A signed integer literal.
    Integer(i128),
    /// An integer literal with the unsigned suffix.
    UnsignedInteger(i128),
    /// A float literal, already formatted with a decimal point or exponent.
    Float(String),
    /// A program string literal, quotes and escaping included.
    String(String),
    /// A parenthesized expression.
    Group(CExpr),
    /// A prefix unary expression.
    Prefix(PrefixToken, CExpr),
    /// A postfix unary expression.
    Postfix(PostfixToken, CExpr),
    /// An infix binary expression.
    Binary(BinaryToken, CExpr, CExpr),
    /// An assignment: `target = value`.
    Assign(CExpr, CExpr),
    /// A conditional: `condition ? then_value : else_value`.
    Conditional(CExpr, CExpr, CExpr),
    /// A comma expression: `first, second`.
    Comma(CExpr, CExpr),
    /// A call: `callee(args...)`.
    Call(CExpr, Vec<CExpr>),
    /// An indexed access: `base[index]`.
    Index(CExpr, CExpr),
    /// A struct member access: `base.member`.
    Member(CExpr, CIdent),
    /// A pointer member access: `base->member`.
    Arrow(CExpr, CIdent),
    /// A cast: `(ctype)value`.
    Cast(CType, CExpr),
    /// `sizeof(value)`.
    SizeOf(CExpr),
    /// `sizeof(ctype)`.
    SizeOfType(CType),
    /// `offsetof(ctype, field)`.
    OffsetOf(CType, CIdent),
    /// A compound literal `(ctype)list`; the list is itself a [`CExpr`].
    Compound(CType, CExpr),
    /// A braced initializer list in its stored form.
    List(ListForm, Vec<CExpr>),
}

/// A C expression.
///
/// # Example
///
/// ```ignore
/// let sum = CExpr::binary(
///     BinaryToken::Add,
///     CExpr::name(CIdent::source_local("a", |_| false)),
///     CExpr::integer(1),
/// );
/// assert_eq!(print::expr(&sum, "f"), "a + 1");
/// ```
#[derive(Clone, Debug)]
pub struct CExpr {
    kind: Box<ExprKind>,
    depth: u32,
}

impl CExpr {
    /// Builds a node from its kind and its cached depth.
    fn node(kind: ExprKind, depth: u32) -> Self {
        CExpr {
            kind: Box::new(kind),
            depth,
        }
    }

    /// A name expression.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let name = CExpr::name(CIdent::runtime("NULL"));
    /// assert_eq!(print::expr(&name, "f"), "NULL");
    /// ```
    pub fn name(name: CIdent) -> Self {
        CExpr::node(ExprKind::Name(name), 1)
    }

    /// An integer literal: `-5`, `41`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::expr(&CExpr::integer(-5), "f"), "-5");
    /// ```
    pub fn integer(value: i128) -> Self {
        CExpr::node(ExprKind::Integer(value), 1)
    }

    /// An integer literal with the unsigned suffix: `41u`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::expr(&CExpr::unsigned_integer(41), "f"), "41u");
    /// ```
    pub fn unsigned_integer(value: i128) -> Self {
        CExpr::node(ExprKind::UnsignedInteger(value), 1)
    }

    /// A float literal, formatted with a decimal point or exponent.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::expr(&CExpr::float(2.0), "f"), "2.0");
    /// ```
    pub fn float(value: f64) -> Self {
        CExpr::node(ExprKind::Float(print::float_literal(value)), 1)
    }

    /// A program string literal, escaped for C with its quotes included.
    ///
    /// Quotes, backslashes, newline, carriage return and tab use their short
    /// C escapes; other control bytes and bytes from `0x7f` up use three octal
    /// digits so a following digit cannot extend the escape.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let literal = CExpr::string(b"a\nb");
    /// assert_eq!(print::expr(&literal, "f"), "\"a\\nb\"");
    /// ```
    pub fn string(bytes: &[u8]) -> Self {
        CExpr::node(ExprKind::String(print::escape_c_string(bytes)), 1)
    }

    /// A parenthesized expression: `(inner)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let grouped = CExpr::group(CExpr::integer(1));
    /// assert_eq!(print::expr(&grouped, "f"), "(1)");
    /// ```
    pub fn group(inner: CExpr) -> Self {
        let depth = 1 + inner.depth;
        CExpr::node(ExprKind::Group(inner), depth)
    }

    /// A prefix unary expression: `!e`, `-e`, `~e`, `&e`, `*e`, `++e`, `--e`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let pointee = CExpr::prefix(PrefixToken::Dereference, CExpr::name(CIdent::source_local("p", |_| false)));
    /// assert_eq!(print::expr(&pointee, "f"), "*p");
    /// ```
    pub fn prefix(token: PrefixToken, operand: CExpr) -> Self {
        let depth = 1 + operand.depth;
        CExpr::node(ExprKind::Prefix(token, operand), depth)
    }

    /// A postfix unary expression: `e++`, `e--`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let step = CExpr::postfix(PostfixToken::Increment, CExpr::name(CIdent::source_local("i", |_| false)));
    /// assert_eq!(print::expr(&step, "f"), "i++");
    /// ```
    pub fn postfix(token: PostfixToken, operand: CExpr) -> Self {
        let depth = 1 + operand.depth;
        CExpr::node(ExprKind::Postfix(token, operand), depth)
    }

    /// A binary expression: `left op right`.
    ///
    /// The printer adds no grouping; wrap an operand in [`CExpr::group`] when
    /// its precedence or associativity needs parentheses.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let sum = CExpr::binary(BinaryToken::Add, CExpr::integer(1), CExpr::integer(2));
    /// assert_eq!(print::expr(&sum, "f"), "1 + 2");
    /// ```
    pub fn binary(token: BinaryToken, left: CExpr, right: CExpr) -> Self {
        let depth = 1 + left.depth.max(right.depth);
        CExpr::node(ExprKind::Binary(token, left, right), depth)
    }

    /// An assignment: `target = value`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let assign = CExpr::assign(CExpr::name(CIdent::temp(0)), CExpr::integer(1));
    /// assert_eq!(print::expr(&assign, "f"), "__cl_tmp0 = 1");
    /// ```
    pub fn assign(target: CExpr, value: CExpr) -> Self {
        let depth = 1 + target.depth.max(value.depth);
        CExpr::node(ExprKind::Assign(target, value), depth)
    }

    /// A conditional expression: `condition ? then_value : else_value`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let pick = CExpr::conditional(CExpr::name(CIdent::source_local("c", |_| false)), CExpr::integer(1), CExpr::integer(2));
    /// assert_eq!(print::expr(&pick, "f"), "c ? 1 : 2");
    /// ```
    pub fn conditional(condition: CExpr, then_value: CExpr, else_value: CExpr) -> Self {
        let depth = 1 + condition.depth.max(then_value.depth).max(else_value.depth);
        CExpr::node(ExprKind::Conditional(condition, then_value, else_value), depth)
    }

    /// A comma expression: `first, second`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let both = CExpr::comma(CExpr::integer(1), CExpr::integer(2));
    /// assert_eq!(print::expr(&both, "f"), "1, 2");
    /// ```
    pub fn comma(first: CExpr, second: CExpr) -> Self {
        let depth = 1 + first.depth.max(second.depth);
        CExpr::node(ExprKind::Comma(first, second), depth)
    }

    /// A call: `callee(args...)`, with `()` when there are no arguments.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let call = CExpr::call(CExpr::name(CIdent::runtime("f")), vec![CExpr::integer(1)]);
    /// assert_eq!(print::expr(&call, "f"), "f(1)");
    /// ```
    pub fn call(callee: CExpr, args: Vec<CExpr>) -> Self {
        let mut depth = callee.depth;
        for arg in &args {
            depth = depth.max(arg.depth);
        }
        CExpr::node(ExprKind::Call(callee, args), 1 + depth)
    }

    /// An indexed access: `base[index]`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let element = CExpr::index(CExpr::name(CIdent::source_local("a", |_| false)), CExpr::integer(0));
    /// assert_eq!(print::expr(&element, "f"), "a[0]");
    /// ```
    pub fn index(base: CExpr, index: CExpr) -> Self {
        let depth = 1 + base.depth.max(index.depth);
        CExpr::node(ExprKind::Index(base, index), depth)
    }

    /// A member access: `base.member`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let field = CExpr::member(CExpr::name(CIdent::source_local("s", |_| false)), CIdent::member("x"));
    /// assert_eq!(print::expr(&field, "f"), "s.x");
    /// ```
    pub fn member(base: CExpr, member: CIdent) -> Self {
        let depth = 1 + base.depth;
        CExpr::node(ExprKind::Member(base, member), depth)
    }

    /// A pointer member access: `base->member`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let field = CExpr::arrow(CExpr::name(CIdent::source_local("p", |_| false)), CIdent::member("x"));
    /// assert_eq!(print::expr(&field, "f"), "p->x");
    /// ```
    pub fn arrow(base: CExpr, member: CIdent) -> Self {
        let depth = 1 + base.depth;
        CExpr::node(ExprKind::Arrow(base, member), depth)
    }

    /// A cast: `(ctype)value`, with no space after the closing parenthesis.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let cast = CExpr::cast(CType::name(CTypeName::builtin("i32")), CExpr::integer(1));
    /// assert_eq!(print::expr(&cast, "f"), "(i32)1");
    /// ```
    pub fn cast(ctype: CType, value: CExpr) -> Self {
        let depth = 1 + value.depth;
        CExpr::node(ExprKind::Cast(ctype, value), depth)
    }

    /// `sizeof(value)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let size = CExpr::size_of(CExpr::name(CIdent::source_local("x", |_| false)));
    /// assert_eq!(print::expr(&size, "f"), "sizeof(x)");
    /// ```
    pub fn size_of(value: CExpr) -> Self {
        let depth = 1 + value.depth;
        CExpr::node(ExprKind::SizeOf(value), depth)
    }

    /// `sizeof(ctype)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let size = CExpr::size_of_type(CType::name(CTypeName::builtin("i32")));
    /// assert_eq!(print::expr(&size, "f"), "sizeof(i32)");
    /// ```
    pub fn size_of_type(ctype: CType) -> Self {
        CExpr::node(ExprKind::SizeOfType(ctype), 1)
    }

    /// `offsetof(ctype, field)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let offset = CExpr::offset_of(CType::name(CTypeName::nominal("S")), CIdent::member("a"));
    /// assert_eq!(print::expr(&offset, "f"), "offsetof(ClS, a)");
    /// ```
    pub fn offset_of(ctype: CType, field: CIdent) -> Self {
        CExpr::node(ExprKind::OffsetOf(ctype, field), 1)
    }

    /// A compound literal `(ctype)list`.
    ///
    /// `list` must be a node built by [`CExpr::list`]; any other expression is
    /// a programming error and panics with an internal compiler error.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let point = CType::name(CTypeName::nominal("Point"));
    /// let list = CExpr::list(ListForm::Spaced, vec![CExpr::integer(1), CExpr::integer(2)]);
    /// let literal = CExpr::compound(point, list);
    /// assert_eq!(print::expr(&literal, "f"), "(ClPoint){ 1, 2 }");
    /// ```
    pub fn compound(ctype: CType, list: CExpr) -> Self {
        if !matches!(list.kind.as_ref(), ExprKind::List(..)) {
            panic!("internal compiler error: C compound literal needs an initializer list");
        }
        let depth = 1 + list.depth;
        CExpr::node(ExprKind::Compound(ctype, list), depth)
    }

    /// A braced initializer list in the given form.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let list = CExpr::list(ListForm::Spaced, vec![CExpr::integer(1), CExpr::integer(2)]);
    /// assert_eq!(print::expr(&list, "f"), "{ 1, 2 }");
    /// ```
    pub fn list(form: ListForm, elements: Vec<CExpr>) -> Self {
        let mut depth = 0;
        for element in &elements {
            depth = depth.max(element.depth);
        }
        CExpr::node(ExprKind::List(form, elements), 1 + depth)
    }

    /// The name `name` as an expression.
    pub(in crate::codegen) fn named(name: &CIdent) -> Self {
        CExpr::name(name.clone())
    }

    /// This expression as the base of a member or element selection.
    ///
    /// A selection binds tighter than a prefix operator, so a dereference or an
    /// address is grouped first: `(*p).x`. Every other base stands as it is.
    pub(in crate::codegen) fn suffixable(self) -> Self {
        if matches!(self.kind(), ExprKind::Prefix(PrefixToken::Dereference | PrefixToken::AddressOf, _)) {
            CExpr::group(self)
        } else {
            self
        }
    }

    /// The kind this expression holds, for the printer.
    pub(super) fn kind(&self) -> &ExprKind {
        &self.kind
    }

    /// The nesting depth stored on this node: `1 + max(children)`.
    ///
    /// An expression with no expression children has depth 1. Groups,
    /// initializer lists and compound literals are expression nodes and count.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CExpr::integer(1).depth(), 1);
    /// assert_eq!(CExpr::group(CExpr::integer(1)).depth(), 2);
    /// ```
    pub(super) fn depth(&self) -> u32 {
        self.depth
    }
}

/// An expression reads as its text in the parts of the emitter that build no
/// statement nodes yet.
impl std::fmt::Display for CExpr {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&print::expr(self, "an expression"))
    }
}

/// True when both expressions print the same C text.
///
/// Equality is defined on the printed text, not on the tree shape: a negative
/// integer literal and a negated positive literal print the same text and are
/// the same C, while a grouped name and a bare name are not.
///
/// Both sides are printed, so a tree past the nesting bound panics here as it
/// would in the printer.
///
/// # Example
///
/// ```ignore
/// assert!(same_c(&CExpr::integer(-5), &CExpr::prefix(PrefixToken::Negate, CExpr::integer(5))));
/// ```
pub fn same_c(left: &CExpr, right: &CExpr) -> bool {
    print::expr(left, "same_c") == print::expr(right, "same_c")
}

/// The object a rendered target addresses when the target spells its address.
///
/// An element target rendered from its address (`*(&(a[i]))`) names the same
/// object as the bare lvalue (`a[i]`), so the branch compares against the
/// object instead of emitting an address comparison the C compiler folds to a
/// tautology.
fn target_object_text(target_c: &str) -> &str {
    let mut text = target_c;
    loop {
        if let Some(inner) = text
            .strip_prefix("*(&(")
            .and_then(|rest| rest.strip_suffix("))"))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix("&(")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix('(')
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        return text;
    }
}

/// True when both expressions print the same C text after peeling address and
/// grouping spellings from both sides.
///
/// The peel is exactly the one used to recognize a target rendered from its
/// address (`*(&(a[i]))`) as the bare lvalue (`a[i]`). It works on the text and
/// does not match parentheses, so it is a comparison of spellings and not of C
/// semantics.
///
/// Both sides are printed, so a tree past the nesting bound panics here as it
/// would in the printer.
///
/// # Example
///
/// ```ignore
/// let element = CExpr::index(CExpr::name(CIdent::source_local("a", |_| false)), CExpr::integer(0));
/// let through_address = CExpr::prefix(
///     PrefixToken::Dereference,
///     CExpr::group(CExpr::prefix(PrefixToken::AddressOf, CExpr::group(element.clone()))),
/// );
/// assert!(same_object(&element, &through_address));
/// ```
pub fn same_object(left: &CExpr, right: &CExpr) -> bool {
    let left = print::expr(left, "same_object");
    let right = print::expr(right, "same_object");
    target_object_text(&left) == target_object_text(&right)
}

/// True when `arm`'s unpeeled text equals `target`'s peeled text.
///
/// One side is peeled only: the arm is compared as written, while the target
/// is reduced to the object it addresses.
///
/// Both sides are printed, so a tree past the nesting bound panics here as it
/// would in the printer.
///
/// # Example
///
/// ```ignore
/// let element = CExpr::index(CExpr::name(CIdent::source_local("a", |_| false)), CExpr::integer(0));
/// let through_address = CExpr::prefix(
///     PrefixToken::Dereference,
///     CExpr::group(CExpr::prefix(PrefixToken::AddressOf, CExpr::group(element.clone()))),
/// );
/// assert!(names_object(&element, &through_address));
/// assert!(!names_object(&through_address, &element));
/// ```
pub fn names_object(arm: &CExpr, target: &CExpr) -> bool {
    let arm = print::expr(arm, "names_object");
    let target = print::expr(target, "names_object");
    arm == target_object_text(&target)
}

#[cfg(test)]
mod tests;
