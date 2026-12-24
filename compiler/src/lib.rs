//! Compiler library behind the `clc` command.
//!
//! The binaries in `main.rs`, `clorraine_main.rs` and `lsp_main.rs` are thin
//! wrappers. The IR (`clc-ir`), the front end (`clc-front`) and the C backend
//! (`clc-cbackend`) are their own crates; this crate joins them in the driver,
//! holds the `clorraine` developer driver and the language server, and
//! re-exports the modules of the front end and the backend under their usual
//! `clc::` paths.

#![forbid(unsafe_code)]

pub use clc_cbackend::{abi, codegen, shim};
pub use clc_front::{
    analysis, ast, borrow, consts, diag, ffi, init_graph, ir, lex, load, ops, own, parse, profile, resolve, sema, span,
    stack, stdlib, token, types,
};

pub mod clorraine;
pub mod driver;
pub mod lsp;
