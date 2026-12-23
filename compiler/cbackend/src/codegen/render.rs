//! Small pure pieces of the expression emitter.
//!
//! These functions turn parts of the typed IR into parts of the C tree and
//! read no emitter state: indexed accesses, operator tokens, and the unsigned
//! types signed arithmetic runs through.

use clc_front::backend::ast::{BinaryOp, ScalarType};
use clc_front::backend::types::{Ty, TyKind};

use super::ctree::expr::{BinaryToken, CExpr};
use super::ctree::ident::{CIdent, CTypeName};
use super::ctree::print;
use super::ctree::ty::CType;
use super::types::scalar_c_type;

/// An indexed access into `base`, an object of type `ty`.
///
/// A string view and a slice view are structs whose `ptr` field addresses the
/// view's element; for a slice of rows that pointer already carries the row
/// extents, so an indexed access yields a whole row. Any other base is array
/// or pointer storage indexed directly.
pub(super) fn indexed(ty: &Ty, base: CExpr, index: CExpr) -> CExpr {
    let storage = match &ty.kind {
        TyKind::Str | TyKind::StaticStr => view_pointer(base),
        TyKind::Array { extents, .. } if extents.iter().any(Option::is_none) => view_pointer(base),
        _ => base,
    };
    CExpr::index(storage, index)
}

/// The pointer member of a view: `(view).ptr`.
pub(super) fn view_pointer(view: CExpr) -> CExpr {
    CExpr::member(CExpr::group(view), CIdent::runtime("ptr"))
}

/// The length member of a view: `(view).len`.
pub(super) fn view_length(view: CExpr) -> CExpr {
    CExpr::member(CExpr::group(view), CIdent::runtime("len"))
}

/// A call of a function the runtime or C itself defines.
pub(super) fn runtime_call(name: &'static str, arguments: Vec<CExpr>) -> CExpr {
    CExpr::call(CExpr::name(CIdent::runtime(name)), arguments)
}

/// A cast to a type the runtime or C itself defines: `(name)value`.
pub(super) fn builtin_cast(name: &'static str, value: CExpr) -> CExpr {
    CExpr::cast(CType::name(CTypeName::builtin(name)), value)
}

/// The element one indexing step binds.
///
/// The shared rule lives in [`clc_front::backend::types::index_element`], so the emitter's
/// place and value resolvers, the walk's key derivation, and the audits all
/// name the same element for a given base.
pub(super) fn element_type(ty: &Ty) -> Ty {
    clc_front::backend::types::index_element(ty)
}

/// The unsigned scalar of the same width as a signed scalar.
pub(super) fn unsigned_scalar(scalar: ScalarType) -> ScalarType {
    match scalar {
        ScalarType::I8 => ScalarType::U8,
        ScalarType::I16 => ScalarType::U16,
        ScalarType::I32 => ScalarType::U32,
        ScalarType::Isize => ScalarType::Usize,
        other => other,
    }
}

/// The C type the arithmetic of `scalar` runs through: the unsigned type of the
/// same width, or the scalar itself when it is not a signed integer.
pub(super) fn unsigned_type(scalar: ScalarType) -> CType {
    CType::name(CTypeName::builtin(scalar_c_type(unsigned_scalar(scalar))))
}

/// The C typedef of an unsigned scalar, for a part of the emitter that builds
/// no nodes.
pub(super) fn unsigned_c(scalar: ScalarType) -> &'static str {
    scalar_c_type(scalar)
}

/// The C token of a binary operator.
pub(super) fn binary_token(op: BinaryOp) -> BinaryToken {
    match op {
        BinaryOp::LogicalOr => BinaryToken::LogicalOr,
        BinaryOp::LogicalAnd => BinaryToken::LogicalAnd,
        BinaryOp::BitOr => BinaryToken::BitOr,
        BinaryOp::BitXor => BinaryToken::BitXor,
        BinaryOp::BitAnd => BinaryToken::BitAnd,
        BinaryOp::Eq => BinaryToken::Equal,
        BinaryOp::Ne => BinaryToken::NotEqual,
        BinaryOp::Lt => BinaryToken::Less,
        BinaryOp::Le => BinaryToken::LessEqual,
        BinaryOp::Gt => BinaryToken::Greater,
        BinaryOp::Ge => BinaryToken::GreaterEqual,
        BinaryOp::Shl => BinaryToken::ShiftLeft,
        BinaryOp::Shr => BinaryToken::ShiftRight,
        BinaryOp::Add => BinaryToken::Add,
        BinaryOp::Sub => BinaryToken::Subtract,
        BinaryOp::Mul => BinaryToken::Multiply,
        BinaryOp::Div => BinaryToken::Divide,
        BinaryOp::Rem => BinaryToken::Remainder,
    }
}

/// The text of `(left op right)`, for a part of the emitter that builds no
/// nodes.
pub(super) fn binary_text(op: BinaryOp, left: String, right: String) -> String {
    let whole = CExpr::binary(binary_token(op), CExpr::verbatim(left), CExpr::verbatim(right));
    print::expr(&CExpr::group(whole), "an operator")
}

pub(super) use super::ctree::print::escape_c_string;
