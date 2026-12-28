//! The name, address and byte count of a fixed-array store target.

use super::super::ctree::expr::CExpr;
use super::super::render::address_of;

/// The target of a fixed-array store.
///
/// `text` names the array for indexing and drops, `address` is the array's
/// address for a `memcpy`, and `bytes` is its byte count. A true array object
/// spells `&(name)` and `sizeof(name)`; a C-adjusted array parameter spells
/// only its name and takes the byte count from the element type, because
/// `sizeof` would measure the adjusted pointer.
pub(in crate::codegen) struct ArrayTarget {
    /// The C expression that names the array.
    pub(in crate::codegen) text: CExpr,
    /// The C expression that is the array's address.
    pub(in crate::codegen) address: CExpr,
    /// The C expression for the array's byte count.
    pub(in crate::codegen) bytes: CExpr,
    /// True when the C storage is `volatile`-qualified.
    ///
    /// A `memcpy` into a volatile object discards the qualifier, so the
    /// nested fill copies such a target one leaf at a time. A local, a
    /// temporary, a parameter, and a return slot are never volatile.
    pub(in crate::codegen) is_volatile: bool,
}

impl ArrayTarget {
    /// The target of an array object named by `text`.
    pub(in crate::codegen) fn object(text: CExpr) -> Self {
        Self {
            address: address_of(text.clone()),
            bytes: CExpr::size_of(text.clone()),
            text,
            is_volatile: false,
        }
    }

    /// The target of a C-adjusted array parameter named by `text`.
    ///
    /// The parameter is a pointer to the array's first element, so its name
    /// is already the address; `bytes` comes from the element type, because
    /// `sizeof` would measure the adjusted pointer.
    pub(in crate::codegen) fn parameter(text: CExpr, bytes: CExpr) -> Self {
        Self {
            address: text.clone(),
            text,
            bytes,
            is_volatile: false,
        }
    }

    /// The target of one element or row inside this array object.
    pub(super) fn element(&self, index: usize) -> Self {
        Self {
            is_volatile: self.is_volatile,
            ..Self::object(CExpr::index(self.text.clone(), CExpr::integer(index as i128)))
        }
    }
}
