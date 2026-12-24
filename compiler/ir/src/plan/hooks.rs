//! Planned synchronous FFI hook wrappers and their callback environments.
//!
//! A call that passes capturing closures to a synchronous C hook goes through
//! a generated wrapper: the wrapper receives the original `ffi` arguments
//! plus one environment pointer per capturing callback, pushes each
//! environment onto the caller frame, calls the C callee, and pops the frame.
//! The front end decides the wrapper and trampoline facts here, so the emitter
//! only spells the C declarations and bodies the plan names.

use crate::ops::Mode;
use crate::types::{ClosureTy, Ty};

/// One capturing callback a hook wrapper installs for a call.
#[derive(Clone, Debug)]
pub struct CallbackPlan {
    /// The callback's argument position in the `ffi` call.
    pub arg: usize,
    /// The capturing closure's ephemeral type and signature.
    pub closure: ClosureTy,
    /// The environment-stack id the trampoline looks up.
    pub hook_id: usize,
}

/// One generated wrapper around a synchronous `ffi` hook call.
#[derive(Clone, Debug)]
pub struct HookPlan {
    /// The wrapper's number: the lambda site of its first callback. One call
    /// site has one wrapper, however often it is lowered.
    pub id: usize,
    /// The original `ffi` C symbol the wrapper forwards to.
    pub callee: String,
    /// The original `ffi` parameter types in source order.
    pub params: Vec<Ty>,
    /// The original `ffi` parameter modes in source order.
    pub modes: Vec<Mode>,
    /// The checked result type in ABI terms.
    pub returns: Ty,
    /// The capturing callbacks in argument order.
    pub callbacks: Vec<CallbackPlan>,
}
