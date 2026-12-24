//! Concrete bodies: every emitted function body with its instance types.
//!
//! A generic declaration is lowered once, and each instance refers to the one
//! lowered graph by index and stores only its own slot types: which body it is,
//! its type bindings, and the concrete type of every parameter, local and
//! compiler temporary. An operand of a graph is named by its site, which every
//! instance shares.

use std::collections::BTreeMap;

use crate::types::Ty;

mod site_index;
mod sites;

pub use site_index::SiteIndex;
pub use sites::{address_taken_roots, for_each_operand, statement_operands, terminator_operands, value_children, OperandSite, Position};

/// Where one concrete body comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A non-generic declared function.
    Declared {
        /// The dotted module the function is declared in.
        module: String,
        /// The declared name.
        name: String,
    },
    /// One recorded instance of a generic function.
    Instance {
        /// The dotted module the generic function is declared in.
        module: String,
        /// The declared name.
        name: String,
        /// The instance's position in the recorded instantiation order.
        ordinal: usize,
    },
    /// A lifted lambda.
    Lifted {
        /// The lambda site the function was lifted from.
        site: usize,
        /// The enclosing instance's symbol key when the lambda is emitted once
        /// per enclosing instance, or `None` for the single shared emission.
        enclosing: Option<String>,
    },
}

/// One emitted function body with its concrete slot types.
#[derive(Clone, Debug)]
pub struct ConcreteBody {
    pub(crate) origin: Origin,
    pub(crate) function: usize,
    pub(crate) key: Option<String>,
    pub(crate) bindings: BTreeMap<String, Ty>,
    pub(crate) substitution: BTreeMap<String, Ty>,
    pub(crate) params: Vec<Ty>,
    pub(crate) ret: Ty,
    pub(crate) locals: Vec<Ty>,
    pub(crate) temps: Vec<Ty>,
    pub(crate) frame_temps: Vec<Ty>,
    pub(crate) frame_bytes: usize,
    pub(crate) operands: BTreeMap<OperandSite, Ty>,
    pub(crate) calls: BTreeMap<OperandSite, Vec<Ty>>,
}

impl ConcreteBody {
    /// Where the body comes from.
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The index of the shared lowered graph in the ownership output's
    /// function list. Every instance of one declaration names the same graph.
    pub fn function(&self) -> usize {
        self.function
    }

    /// The symbol key the emitted body is named with, or `None` for a declared
    /// function and a shared lifted lambda.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// The type argument bound to each type parameter of the declaration.
    pub fn bindings(&self) -> &BTreeMap<String, Ty> {
        &self.bindings
    }

    /// The full substitution the body's types are resolved under: the
    /// declared bindings plus the derived placeholders (an element of a
    /// parameter, for example) the lowering records.
    pub fn substitution(&self) -> &BTreeMap<String, Ty> {
        &self.substitution
    }

    /// The concrete parameter types, in declaration order.
    pub fn param_types(&self) -> &[Ty] {
        &self.params
    }

    /// The concrete return type.
    pub fn return_type(&self) -> &Ty {
        &self.ret
    }

    /// The concrete local types, in the graph's local order.
    pub fn local_types(&self) -> &[Ty] {
        &self.locals
    }

    /// The concrete temporary types, by temporary id.
    ///
    /// A temporary whose recorded type is opaque takes the type of the first
    /// value that fills it, exactly as the C printer declares it; one with no
    /// resolving fill keeps its recorded type.
    pub fn temp_types(&self) -> &[Ty] {
        &self.temps
    }

    /// The types the body's stack frame is sized from: parameters, locals and
    /// temporaries after substitution, before a temporary is refined from its
    /// fill. An opaque temporary contributes nothing, so the frame-size
    /// warning is decided by the same sizes on every instance.
    pub fn frame_types(&self) -> Vec<&Ty> {
        self.params.iter().chain(&self.locals).chain(&self.frame_temps).collect()
    }

    /// The bytes the body's stack frame needs for its [`Self::frame_types`].
    ///
    /// A type whose size is unknown is left out rather than guessed, so it
    /// cannot hide the size of the others.
    pub fn frame_bytes(&self) -> usize {
        self.frame_bytes
    }

    /// The concrete type of an operand whose recorded type stays opaque after
    /// substitution and resolves through its base, its projections or its
    /// fill, or `None` when the substituted recorded type is already the
    /// operand's type.
    pub fn operand_type(&self, site: &OperandSite) -> Option<&Ty> {
        self.operands.get(site)
    }

    /// The concrete type arguments of a call, keyed by the call's site (the
    /// empty path for a call statement), or `None` when the call names none.
    ///
    /// A recorded argument that stays opaque after substitution (a member
    /// read on an element placeholder, for example) is inferred from the
    /// call's concrete argument types against the callee's declared
    /// parameters, so the arguments name the instance the program declares.
    pub fn call_type_args(&self, site: &OperandSite) -> Option<&[Ty]> {
        self.calls.get(site).map(Vec::as_slice)
    }
}

/// Every emitted body of a program, in emission order.
#[derive(Clone, Debug, Default)]
pub struct ConcreteProgram {
    pub(crate) bodies: Vec<ConcreteBody>,
}

impl ConcreteProgram {
    /// The bodies in emission order: declared functions in module and item
    /// order, then generic instances in recorded order, then lifted lambdas.
    pub fn bodies(&self) -> &[ConcreteBody] {
        &self.bodies
    }
}
