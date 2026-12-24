//! The Clorraine compiler front end.
//!
//! Lexing, parsing, module loading, name resolution, type checking, ownership
//! lowering and planning. The result is the lowered program of the IR crate
//! (`clc-ir`), which the C backend reads; the modules of that crate the front
//! end uses throughout are re-exported here under their usual paths.

#![forbid(unsafe_code)]

pub use clc_ir::{diag, ops, profile, span};

pub mod analysis;
pub mod ast;
pub mod borrow;
pub mod consts;
pub mod ffi;
pub mod init_graph;
pub mod ir;
pub mod lex;
pub mod load;
pub mod own;
pub mod parse;
pub mod resolve;
pub mod sema;
pub mod stack;
pub mod stdlib;
pub mod token;
pub mod types;
