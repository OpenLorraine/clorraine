//! Operators, scalar types and parameter modes: the plain words that the
//! syntax tree, the type checker, the IR and the C backend share.
//!
//! None of them holds a source position, a name or another node, so a stage
//! that needs only these words does not depend on the syntax tree.

/// A parameter or a call-site marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// No mode written.
    None,
    /// `const` read-only lend.
    Const,
    /// `borrow` writable lend.
    Borrow,
    /// `take` ownership transfer.
    Take,
}

/// The fixed-width scalar types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScalarType {
    /// `i8`
    I8,
    /// `i16`
    I16,
    /// `i32`
    I32,
    /// `u8`
    U8,
    /// `u16`
    U16,
    /// `u32`
    U32,
    /// `f32`
    F32,
    /// `f64`
    F64,
    /// `bool`
    Bool,
    /// `usize`
    Usize,
    /// `isize`
    Isize,
}

/// Prefix and postfix unary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    /// `!`
    Not,
    /// `~`
    BitNot,
    /// `-`
    Neg,
    /// `&` address-of
    AddressOf,
    /// `*` raw dereference
    Deref,
    /// `++` prefix
    PreIncrement,
    /// `--` prefix
    PreDecrement,
    /// `++` postfix
    PostIncrement,
    /// `--` postfix
    PostDecrement,
}

impl UnaryOp {
    /// True for the increment and decrement operators.
    ///
    /// These read and write their operand, so they carry a side effect while
    /// the other unary operators are pure.
    pub fn is_update(self) -> bool {
        matches!(
            self,
            Self::PreIncrement | Self::PreDecrement | Self::PostIncrement | Self::PostDecrement
        )
    }
}

/// Binary operators in precedence order from loosest to tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    /// `||`
    LogicalOr,
    /// `&&`
    LogicalAnd,
    /// `|`
    BitOr,
    /// `^`
    BitXor,
    /// `&`
    BitAnd,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
}

impl BinaryOp {
    /// Binding power of the operator; higher binds tighter.
    pub fn precedence(self) -> u8 {
        match self {
            Self::LogicalOr => 1,
            Self::LogicalAnd => 2,
            Self::BitOr => 3,
            Self::BitXor => 4,
            Self::BitAnd => 5,
            Self::Eq | Self::Ne => 6,
            Self::Lt | Self::Le | Self::Gt | Self::Ge => 7,
            Self::Shl | Self::Shr => 8,
            Self::Add | Self::Sub => 9,
            Self::Mul | Self::Div | Self::Rem => 10,
        }
    }
}

/// Assignment operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    /// `=`
    Assign,
    /// `+=`
    Add,
    /// `-=`
    Sub,
    /// `*=`
    Mul,
    /// `/=`
    Div,
    /// `%=`
    Rem,
    /// `&=`
    BitAnd,
    /// `|=`
    BitOr,
    /// `^=`
    BitXor,
    /// `<<=`
    Shl,
    /// `>>=`
    Shr,
}

impl AssignOp {
    /// The binary operator a compound assignment applies, or `None` for `=`.
    ///
    /// `x op= y` is equivalent to `x = x op y`, so the operator stage and the
    /// code generator both need the same mapping from the assignment spelling
    /// to the binary operation it performs.
    pub fn binary_op(self) -> Option<BinaryOp> {
        match self {
            Self::Assign => None,
            Self::Add => Some(BinaryOp::Add),
            Self::Sub => Some(BinaryOp::Sub),
            Self::Mul => Some(BinaryOp::Mul),
            Self::Div => Some(BinaryOp::Div),
            Self::Rem => Some(BinaryOp::Rem),
            Self::BitAnd => Some(BinaryOp::BitAnd),
            Self::BitOr => Some(BinaryOp::BitOr),
            Self::BitXor => Some(BinaryOp::BitXor),
            Self::Shl => Some(BinaryOp::Shl),
            Self::Shr => Some(BinaryOp::Shr),
        }
    }
}

/// The radix an integer literal was written in.
///
/// The value alone cannot say: `0xFFFFFFFF` and `4294967295` are the same
/// number, but only a decimal literal is held to its default `i32` type, while
/// a hex or binary literal keeps its full-width bit pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radix {
    /// Written in decimal, or built by the compiler.
    Decimal,
    /// Written with a `0x` prefix.
    Hex,
    /// Written with a `0b` prefix.
    Binary,
}
