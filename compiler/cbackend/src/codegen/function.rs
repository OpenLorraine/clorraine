//! Function-body emission from the typed control-flow IR.
//!
//! This module owns the function prologue, the hoisted local declarations, the
//! statements with a run-time effect, and the local-read analysis used to mark
//! an unused local. The cleanup ladder and the block walk live in the sibling
//! [`super::cleanup`] module, the drop lowering in [`super::drop`], and the
//! structured control-flow walk in [`super::control`].
//!
//! Locals are hoisted to the top of the function with their empty-state
//! initializer, so a cleanup path may reference any of them. The type of every
//! place and value is read from the typed IR rather than re-inferred, and every
//! statement is attributed to its source line with a `#line` directive.



/// A byte fill covering at least this many slots is emitted as one memset.
const FILL_COMPACT_THRESHOLD: usize = 16;
/// A non-byte fill covering at least this many slots is emitted as one loop.
/// The loop saves code size but is slower than unrolled stores, so the
/// threshold is higher than the memset threshold.
const FILL_LOOP_THRESHOLD: usize = 64;


mod array_fill;
mod array_target;
mod array_store;
mod assign;
mod calls;
mod conditional_move;
mod entry;
mod queries;
mod statements;
mod struct_store;
mod take_moves;
mod unread;
mod views;
mod zero_fill;

pub(in crate::codegen) use array_target::ArrayTarget;
pub(in crate::codegen) use queries::{
    arm_has_storage_root, arm_is_projected_place, releases_place, target_object_text,
    value_moves_pointee,
};
