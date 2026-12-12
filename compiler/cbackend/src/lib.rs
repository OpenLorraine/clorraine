//! The Clorraine C backend.
//!
//! [`codegen`] writes one C99 translation unit from the checked and lowered
//! program, which it reads only through the front end's facade
//! (`clc_front::backend`); [`shim`] holds the runtime shims each profile
//! embeds.

#![forbid(unsafe_code)]

pub mod abi;
pub mod codegen;
pub mod shim;
