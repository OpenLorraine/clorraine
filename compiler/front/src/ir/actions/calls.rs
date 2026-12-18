//! Planned call targets and closure environment spellings.
//!
//! A call's C shape depends on what the front end lowered: a named function
//! or helper, a function-pointer value, a closure parameter's two-word value,
//! or a closure literal whose lifted function and environment type carry an
//! instance suffix. Recording that decision per call site and the lifted
//! closure spellings per closure value lets the emitter render the call form
//! without re-deriving it from operand types or value shapes.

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

/// The concrete C names of one closure value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureForm {
    /// The lifted function symbol, including any instance suffix.
    pub symbol: String,
    /// The two-word closure struct name, or `None` for a capture-less lambda.
    pub closure_type: Option<String>,
    /// The environment struct name, or `None` for a capture-less lambda.
    pub environment_type: Option<String>,
    /// The concrete parameter types of the lifted callable in order.
    pub params: Vec<crate::types::Ty>,
}
