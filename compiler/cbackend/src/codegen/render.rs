//! Small pure pieces of the expression emitter.
//!
//! These functions turn parts of the typed IR into parts of the C tree and
//! read no emitter state: indexed accesses, operator tokens, and the unsigned
//! types signed arithmetic runs through.

use clc_front::backend::ast::{BinaryOp, ScalarType};
use clc_front::backend::types::{Ty, TyKind};

use super::ctree::expr::{BinaryToken, CExpr, PrefixToken};
use super::ctree::ident::{CIdent, CTypeName};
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

/// The address of an object: `&(object)`.
pub(super) fn address_of(object: CExpr) -> CExpr {
    CExpr::prefix(PrefixToken::AddressOf, CExpr::group(object))
}

/// Whether two addresses are the same: `((void *)(a)) == ((void *)(b))`.
///
/// The two can have different pointer types, as an array's address and an array
/// parameter do, which C compares only as `void *`.
pub(super) fn same_address(left: CExpr, right: CExpr) -> CExpr {
    let untyped = |address| CExpr::group(void_pointer(CExpr::group(address)));
    CExpr::binary(BinaryToken::Equal, untyped(left), untyped(right))
}

/// A pointer value as a `void *`.
pub(super) fn void_pointer(pointer: CExpr) -> CExpr {
    CExpr::cast(CType::pointer(CType::name(CTypeName::builtin("void"))), pointer)
}

/// The object a pointer names: `*(pointer)`.
pub(super) fn pointee(pointer: CExpr) -> CExpr {
    CExpr::prefix(PrefixToken::Dereference, CExpr::group(pointer))
}

/// A pointer value as the mutable byte pointer `u8 *` its destination holds.
pub(super) fn byte_pointer(pointer: CExpr) -> CExpr {
    CExpr::cast(CType::pointer(CType::name(CTypeName::builtin("u8"))), CExpr::group(pointer))
}

/// A pointer value as the `char *` a `cstring` destination holds.
pub(super) fn char_pointer(pointer: CExpr) -> CExpr {
    CExpr::cast(CType::pointer(CType::name(CTypeName::builtin("char"))), CExpr::group(pointer))
}

/// Widens an owned `String` of type `value_ty` to the text view `target` is.
///
/// An owned `String` widens implicitly to the `str` view in a value position,
/// through the shim's view constructor. A store and a conditional arm both
/// need it: one C `?:` must carry one type in both arms, so the owned arm takes
/// the same shape the store takes. Every other pair keeps the value.
pub(super) fn widen_text_view(value: CExpr, value_ty: &Ty, target: &Ty) -> CExpr {
    if matches!(target.kind, TyKind::Str | TyKind::StaticStr)
        && matches!(&value_ty.kind, TyKind::Handle(name) if name == "String")
    {
        return runtime_call("cl_string_view", vec![value]);
    }
    value
}
