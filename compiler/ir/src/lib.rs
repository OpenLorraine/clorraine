//! The Clorraine compiler's intermediate representation.
//!
//! The front end lowers a checked program into these records, and the C
//! backend writes C from them. The crate holds data and the questions the data
//! answers by itself; checking, lowering and planning live in the front end.

#![forbid(unsafe_code)]

pub mod build;
pub mod concrete;
pub mod decls;
pub mod diag;
pub mod graph;
pub mod ops;
pub mod plan;
pub mod profile;
pub mod span;
pub mod types;
