//! Expression lowering and temporary materialization for the ownership stage.
//!
//! The lowering turns a typed expression into the typed control-flow IR value
//! the emitter renders. A side-effecting guarded operand is stored in a
//! compiler temporary so the guard and the operation read the same value, and
//! an owned call result the callee only borrows is bound to a scope local so
//! the scope cleanup releases it.

use super::place::deref_rooted;
use super::*;


mod arguments;
mod cfg_checks;
mod conditionals;
mod consume;
mod discards;
mod initializer_checks;
mod lambdas;
mod materialize;
mod owners;
mod ownership;
mod pins;
mod reads;
mod roots;
mod sequence;
pub(super) mod stability;
mod target_pointers;
pub(crate) mod checks;
mod value;
mod view_arms;

pub(super) use stability::{contains_update, fixed_array_extent, is_pure_value, mentions_type_param};

/// True when `value` is the synthetic call that builds a template string.
pub(super) fn is_template_call(value: &Value) -> bool {
    matches!(&value.kind, ValueKind::Call { callee, .. } if callee == "$cl_template__")
}

/// One part of a template being lowered to an ordinary call.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TemplatePart {
    /// Literal text between placeholders.
    Literal(Vec<u8>),
    /// A placeholder value and whether it is an owned copy adopted by the
    /// builder.
    Placeholder {
        /// The lowered placeholder value.
        value: Value,
        /// True when `value` is an owned `String` copy made at the
        /// placeholder's source position.
        owned: bool,
    },
}
