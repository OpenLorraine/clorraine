//! The Clorraine C backend.
//!
//! [`codegen`] writes one C99 translation unit from the checked, lowered and
//! planned program, which it reads from the IR crate alone; [`shim`] holds the
//! runtime shims each profile embeds.

#![forbid(unsafe_code)]

pub mod abi;
pub mod codegen;
pub mod shim;
