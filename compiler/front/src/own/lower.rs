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
mod stability;
pub(crate) mod checks;
mod value;
mod view_arms;

pub(super) use stability::{contains_update, fixed_array_extent, is_pure_value, mentions_type_param};
