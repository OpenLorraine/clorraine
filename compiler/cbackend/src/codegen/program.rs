//! Program-level emission: typedefs, aggregates, prototypes, globals,
//! module initializers, function bodies, and the entry stub.
//!
//! These phases walk the whole program rather than one function body, so they
//! are split from the per-function statement emitter. Each method is a method
//! on [`super::Emitter`] and reads the same collected tables.


use clc_front::backend::ir::Value;



mod bodies;
mod constant_arrays;
mod declarations;
mod global_init;
mod global_intrinsics;
mod global_lower;
mod init_functions;
mod init_helpers;
mod init_pins;
mod init_templates;
mod init_literal;
mod init_materialize;
mod init_views;
mod operand_classes;
mod struct_units;
mod typedefs;

/// One constant step from a global initializer's literal root to the stored
/// view. A run-time index or a non-literal root produces no path at all.
#[derive(Clone, Debug)]
pub(super) enum InitStep {
    Field(String),
    Index(usize),
}

/// How much of a literal's view backing the current initializer stores.
///
/// `Whole` preserves the previous retention behavior: every backing stays
/// inline and is reachable through the destination. `Path` names the one
/// constant position the destination stores, so sibling positions can release
/// their backing. `Unselected` means nothing in the subtree is stored, so every
/// fresh fill root may be registered for release.
#[derive(Clone, Debug)]
pub(super) enum ViewSelect {
    Whole,
    Path(Vec<InitStep>),
    Unselected,
}

impl ViewSelect {
    /// The selection for a named field below the current position.
    fn field(&self, name: &str) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.split_first() {
                Some((InitStep::Field(field), rest)) if field.as_str() == name => {
                    Self::from_rest(rest)
                }
                _ => Self::Unselected,
            },
        }
    }

    /// The selection for one constant index below the current position.
    fn index(&self, index: usize) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.split_first() {
                Some((InitStep::Index(position), rest)) if *position == index => {
                    Self::from_rest(rest)
                }
                _ => Self::Unselected,
            },
        }
    }

    /// The selection for a fill value that covers every index at or above
    /// `prefix`.
    ///
    /// A fill repeats one value across the omitted tail, so a path that points
    /// into that tail stores the fill's backing; any other path does not.
    fn fill(&self, prefix: usize) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.first() {
                None => Self::Whole,
                Some(InitStep::Index(position)) if *position >= prefix => Self::Whole,
                _ => Self::Unselected,
            },
        }
    }

    /// The selection represented by the remaining path.
    fn from_rest(steps: &[InitStep]) -> Self {
        if steps.is_empty() {
            Self::Whole
        } else {
            Self::Path(steps.to_vec())
        }
    }
}

/// One step in a fresh projection chain.
///
/// A member read keeps its field name. An index keeps the exact IR value the
/// source evaluated, so a run-time index is shared by the read and the
/// post-store move-out instead of being evaluated twice.
#[derive(Clone, Debug)]
enum ProjectionAccessor {
    Member(String),
    Index(Value),
}


pub(in crate::codegen) use struct_units::StructUnit;
#[cfg(feature = "test-support")]
pub(in crate::codegen) use struct_units::order_struct_units;
pub(in crate::codegen) use init_helpers::{init_operand_is_pure, init_source_position};
