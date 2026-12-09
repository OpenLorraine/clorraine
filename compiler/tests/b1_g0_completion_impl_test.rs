//! Implementation tests for the checker gaps, the small runtime fixes, and
//! the tooling fixes completed after the 1.5.0 release candidate.
//!
//! These pin the edges of the fixes that the specification cases do not
//! reach: alias imports and shadowing around imported enum members, the
//! header-macro list's alias filter, the C the dot forms of `assert` and
//! `panic` emit, and the runtime shims' guarded paths, read from the one
//! function body each guard lives in.
