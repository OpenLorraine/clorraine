//! The rendered text, address and byte count of a fixed-array store target.

/// The rendered sides of a fixed-array store.
///
/// `text` names the array for indexing and drops, `address` is the array's
/// address for a `memcpy`, and `bytes` is its byte count. A true array object
/// spells `&(name)` and `sizeof(name)`; a C-adjusted array parameter spells
/// only its name and takes the byte count from the element type, because
/// `sizeof` would measure the adjusted pointer.
pub(in crate::codegen) struct ArrayTarget {
    /// The C expression that names the array.
    pub(in crate::codegen) text: String,
    /// The C expression that is the array's address.
    pub(in crate::codegen) address: String,
    /// The C expression for the array's byte count.
    pub(in crate::codegen) bytes: String,
    /// True when the C storage is `volatile`-qualified.
    ///
    /// A `memcpy` into a volatile object discards the qualifier, so the
    /// nested fill copies such a target one leaf at a time. A local, a
    /// temporary, a parameter, and a return slot are never volatile.
    pub(super) is_volatile: bool,
}

impl ArrayTarget {
    /// The target of an array object named by `text`.
    pub(in crate::codegen) fn object(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            address: format!("&({text})"),
            bytes: format!("sizeof({text})"),
            is_volatile: false,
        }
    }

    /// The target of a C-adjusted array parameter named by `text`.
    ///
    /// The parameter is a pointer to the array's first element, so its name
    /// is already the address; `bytes` comes from the element type, because
    /// `sizeof` would measure the adjusted pointer.
    pub(in crate::codegen) fn parameter(text: &str, bytes: String) -> Self {
        Self {
            text: text.to_owned(),
            address: text.to_owned(),
            bytes,
            is_volatile: false,
        }
    }

    /// The target of one element or row inside this array object.
    pub(super) fn element(&self, index: usize) -> Self {
        Self {
            is_volatile: self.is_volatile,
            ..Self::object(&format!("{}[{}]", self.text, index))
        }
    }
}
