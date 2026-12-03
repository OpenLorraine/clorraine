//! Implementation tests for the 1.4.1 fixes that the specification suite
//! cannot observe from a child process.
//!
//! A chain of module constants must fold without recursing once per link.
//! The compiler thread reserves far more stack than such a chain would need,
//! so the specification suite cannot see the recursion; these tests run the
//! whole driver in-process on a thread with a small stack instead, where a
//! compiler that recursed along the chain overflows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use clc::stack::{spawn_with_stack, COMPILER_STACK_BYTES};

/// The fraction of the compiler stack the constant chain compiles on: 2 MiB.
///
/// A compiler that folded the chain recursively needed about 24 MB of stack
/// for 5,000 constants on a debug build, twelve times this bound.
const CONST_CHAIN_STACK_DIVISOR: usize = 256;

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clc-v141-impl-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }

    /// Path of the scratch directory.
    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A module of `length` constants, each naming the previous one, whose
/// `main` returns the last one minus `length`.
fn const_chain(length: usize) -> String {
    let mut source = String::from("module m;\nconst C0: i32 = 0;\n");
    for index in 1..=length {
        source.push_str(&format!("const C{index}: i32 = C{} + 1;\n", index - 1));
    }
    source.push_str(&format!("func main(): i32 {{ return C{length} - {length}; }}\n"));
    source
}

/// Compiles `source` with the whole driver on a thread with `1 / divisor` of
/// the compiler stack; returns the exit status and whether C was emitted.
fn compile_on_reduced_stack(tag: &str, source: &str, divisor: usize) -> (i32, bool) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let args = vec![
        "--profile".to_owned(),
        "host".to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
        source_path.display().to_string(),
    ];
    let status = spawn_with_stack(COMPILER_STACK_BYTES / divisor, move || clc::driver::run(args))
        .expect("start the reduced compiler thread");
    (status, c_path.exists())
}

#[test]
fn should_compile_a_short_constant_chain_on_the_reduced_stack() {
    // The control: the same pipeline on the same stack with a chain too short
    // to matter, so the long chain below fails only through its length.
    let (status, emitted) = compile_on_reduced_stack("const-control", &const_chain(10), CONST_CHAIN_STACK_DIVISOR);
    assert_eq!(status, 0);
    assert!(emitted, "the control emits C");
}

#[test]
fn should_compile_a_long_constant_chain_on_the_reduced_stack() {
    let (status, emitted) = compile_on_reduced_stack("const-chain", &const_chain(5000), CONST_CHAIN_STACK_DIVISOR);
    assert_eq!(status, 0);
    assert!(emitted, "the chain emits C");
}
