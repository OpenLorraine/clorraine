//! Planned call targets, closure identities and panic message forms.
//!
//! A call's C shape depends on what the front end lowered: a named function
//! or helper, a function-pointer value, a closure parameter's two-word value,
//! or a closure literal whose lifted function may exist once per enclosing
//! instance. Recording that decision per call site and the lifted lambda per
//! closure value lets the emitter render the call form
//! without re-deriving it from operand types or value shapes. A generic
//! `panic` message likewise keeps one operand in the shared graph and records
//! how the concrete instance reads its pointer and length.

/// How one call operand is invoked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallForm {
    /// A direct named user function, FFI function, or compiler helper.
    Named,
    /// A call through a `func`-typed value binding or callable receiver.
    FuncValue,
    /// A call through a closure-typed parameter stored as a two-word value.
    ClosureParam,
    /// A call through an ephemeral closure literal's lifted function.
    ClosureLiteral,
    /// A call through a non-literal closure value's function pointer field.
    ClosureValue,
}

/// One emitted lifted lambda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LambdaId {
    /// The lambda site the function was lifted from.
    pub site: usize,
    /// The enclosing instance's symbol key when the lambda is emitted once per
    /// enclosing instance, or `None` for the single shared emission.
    pub instance: Option<String>,
}

/// The lifted lambda one closure value names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureForm {
    /// The lifted lambda.
    pub lambda: LambdaId,
    /// The concrete parameter types of the lifted callable in order.
    pub params: Vec<crate::types::Ty>,
}

/// The concrete message representation of one generic `panic` call.
///
/// The shared graph keeps the message as one operand because a type parameter
/// has no concrete text representation there; the concrete-instance plan
/// selects how the emitter reads its pointer and length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanicForm {
    /// An owned `String` handle, read through `cl_string_ptr` and `cl_string_len`.
    String,
    /// A `str` or `static str` view, read through its `ptr` and `len` fields.
    Str,
    /// A `cstring` or raw pointer, read through `cl_cstring_len`.
    CString,
    /// A value with no pointer-length representation; the runtime gets zeroes.
    None,
}
