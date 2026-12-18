//! Planned lambda closure sites and their capture environments.
//!
//! A capturing lambda is represented by a two-word callable: a lifted
//! function pointer and a stack environment holding its captures. The type
//! stage decides each capture's mode and the lambda's signature; the action
//! plan carries those facts so the emitter spells environment layouts,
//! lifted signatures, closure calls, and source-line directives without
//! reading semantic records.

use crate::span::Span;
use crate::types::Ty;

/// How a planned closure holds one captured binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    /// A duplicable value copied into the environment.
    Copy,
    /// A non-duplicable value borrowed read-only through a pointer.
    ReadOnlyBorrow,
    /// A writable `[borrow x]` capture borrowed through a pointer.
    WriteBorrow,
}

/// One binding a planned closure captures.
#[derive(Clone, Debug)]
pub struct CapturePlan {
    /// The captured binding's name.
    pub name: String,
    /// The captured binding's checked type.
    pub ty: Ty,
    /// How the binding is captured.
    pub mode: CaptureKind,
}

/// One capturing lambda site's planned environment and signature.
#[derive(Clone, Debug)]
pub struct ClosurePlan {
    /// Stable lambda-site index.
    pub id: usize,
    /// Parameter types in order.
    pub params: Vec<Ty>,
    /// Return type.
    pub returns: Ty,
    /// The bindings captured by the lambda, in environment field order.
    pub captures: Vec<CapturePlan>,
    /// Source span of the lambda expression, when recorded.
    pub span: Option<Span>,
}
