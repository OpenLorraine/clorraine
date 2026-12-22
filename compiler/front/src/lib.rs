//! The Clorraine compiler front end.
//!
//! Lexing, parsing, module loading, name resolution, type checking, ownership
//! lowering and the IR, plus [`backend`], the facade through which the C
//! backend reads the checked and lowered program.

#![forbid(unsafe_code)]

pub mod analysis;
pub mod ast;
pub mod backend;
pub mod borrow;
pub mod consts;
pub mod diag;
pub mod ffi;
pub mod init_graph;
pub mod ir;
pub mod lex;
pub mod load;
pub mod ops;
pub mod own;
pub mod parse;
pub mod profile;
pub mod resolve;
pub mod sema;
pub mod span;
pub mod stack;
pub mod stdlib;
pub mod token;
pub mod types;
