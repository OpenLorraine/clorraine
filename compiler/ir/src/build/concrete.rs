//! The constructors of concrete bodies.

use std::collections::BTreeMap;

use crate::concrete::{ConcreteBody, ConcreteProgram, OperandSite, Origin};
use crate::types::Ty;

/// Everything one [`ConcreteBody`] records.
#[derive(Clone, Debug)]
pub struct BodyParts {
    /// Where the body comes from.
    pub origin: Origin,
    /// The index of the shared lowered graph in the program's function list.
    pub function: usize,
    /// The instance's symbol key.
    pub key: Option<String>,
    /// The type argument bound to each type parameter of the declaration.
    pub bindings: BTreeMap<String, Ty>,
    /// The full substitution: the bindings and the derived placeholders.
    pub substitution: BTreeMap<String, Ty>,
    /// The parameter types.
    pub params: Vec<Ty>,
    /// The return type.
    pub ret: Ty,
    /// The local types, in the graph's local order.
    pub locals: Vec<Ty>,
    /// The temporary types, by temporary id, refined from their fills.
    pub temps: Vec<Ty>,
    /// The temporary types before they are refined, which size the frame.
    pub frame_temps: Vec<Ty>,
    /// The bytes of the stack frame.
    pub frame_bytes: usize,
    /// The types of operands whose recorded type stays opaque.
    pub operands: BTreeMap<OperandSite, Ty>,
    /// The type arguments of each generic call.
    pub calls: BTreeMap<OperandSite, Vec<Ty>>,
}

/// The concrete body with the given parts.
pub fn concrete_body(parts: BodyParts) -> ConcreteBody {
    let BodyParts { origin, function, key, bindings, substitution, params, ret, locals, temps, frame_temps, frame_bytes, operands, calls } = parts;
    ConcreteBody { origin, function, key, bindings, substitution, params, ret, locals, temps, frame_temps, frame_bytes, operands, calls }
}

/// The program whose emitted bodies are `bodies`, in emission order.
pub fn concrete_program(bodies: Vec<ConcreteBody>) -> ConcreteProgram {
    ConcreteProgram { bodies }
}
