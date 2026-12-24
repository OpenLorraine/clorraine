//! The types of the lowered program.
//!
//! A [`Ty`] is a checked type with its nullability. This module holds the
//! types, the questions a type answers by its shape alone, their names in
//! generated symbols, and the graph the dependency orders are read from. The
//! type table and the typing rules belong to the front end.

pub mod graph;
mod keys;
mod ty;

pub use keys::{closure_key, type_component, type_key, view_element, view_type};
pub use ty::{
    contains_closure, contains_param, element_param, index_element, instance_bindings, is_float_scalar, is_integer_scalar,
    is_null_shaped, is_signed_scalar, is_view, is_view_like, scalar_bits, scalar_name, substitute, substitute_instance,
    view_member_ty, ClosureTy, FuncParam, FuncTy, Ty, TyKind,
};
