//! Implementation tests for constant folding that the specification suite
//! cannot observe from a child process.
//!
//! A chain of module constants that name each other through a `sizeof` or
//! `offsetof` operand's extents, through an enum member's value, or beside a
//! `len` must fold without recursing once per link. The compiler thread
//! reserves far more stack than such a chain would need, so these tests run
//! the whole driver in-process on a thread with a small stack instead, where
//! a compiler that recursed along the chain overflows. An overflow aborts the
//! whole test process, so each chain shape is its own test.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use clc::stack::{spawn_with_stack, COMPILER_STACK_BYTES};

/// The fraction of the compiler stack each chain compiles on: 2 MiB.
const CHAIN_STACK_DIVISOR: usize = 256;

/// The number of links in a long chain: enough to overflow the reduced stack
/// when the folder recurses once per link.
const LONG_CHAIN: usize = 600;

/// The number of links in a control chain: too few to matter.
const SHORT_CHAIN: usize = 10;

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-fed-impl-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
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

/// A module whose `main` returns 0 after a chain of `length` constants of one
/// shape, each naming the previous one, written last link first so that
/// every link names a constant the folder has not reached yet:
///
/// - `'a'`: `const C_k: usize = sizeof(u8[C_{k-1}]);`
/// - `'b'`: `struct S_k { a: u8[C_{k-1}]; b: u8; }` and
///   `const C_k: usize = offsetof(S_k, b);`
/// - `'c'`: `enum E_k: i32 { a = C_{k-1} }` and
///   `const C_k: i32 = i32(E_k.a) + 1;`
/// - `'d'`: `const C_k: usize = C_{k-1} + len(G);` with a module
///   `let G: u8[4]`.
fn constant_chain(shape: char, length: usize) -> String {
    let mut source = String::from("module m;\n");
    match shape {
        'c' => source.push_str("const C0: i32 = 7;\n"),
        'd' => source.push_str("let G: u8[4] = [; 0];\nconst C0: usize = 7;\n"),
        _ => source.push_str("const C0: usize = 7;\n"),
    }
    for k in (1..=length).rev() {
        let previous = k - 1;
        let line = match shape {
            'a' => format!("const C{k}: usize = sizeof(u8[C{previous}]);\n"),
            'b' => format!("struct S{k} {{ a: u8[C{previous}]; b: u8; }}\nconst C{k}: usize = offsetof(S{k}, b);\n"),
            'c' => format!("enum E{k}: i32 {{ a = C{previous} }}\nconst C{k}: i32 = i32(E{k}.a) + 1;\n"),
            _ => format!("const C{k}: usize = C{previous} + len(G);\n"),
        };
        source.push_str(&line);
    }
    source.push_str(&format!("func main(): i32 {{ let last = C{length}; return 0; }}\n"));
    source
}

/// Compiles `source` with the whole driver on a thread with the reduced
/// stack; returns the exit status and whether C was emitted.
fn compile_on_reduced_stack(tag: &str, source: &str) -> (i32, bool) {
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
    let status = spawn_with_stack(COMPILER_STACK_BYTES / CHAIN_STACK_DIVISOR, move || clc::driver::run(args))
        .expect("start the reduced compiler thread");
    (status, c_path.exists())
}

/// Asserts that a chain of `shape` with `length` links compiles on the
/// reduced stack and emits C.
fn assert_chain_compiles(shape: char, length: usize) {
    let tag = format!("chain-{shape}-{length}");
    let (status, emitted) = compile_on_reduced_stack(&tag, &constant_chain(shape, length));
    assert_eq!(status, 0, "{tag}");
    assert!(emitted, "{tag}: C is emitted");
}

#[test]
fn should_fold_a_long_sizeof_extent_chain_on_the_reduced_stack() {
    assert_chain_compiles('a', LONG_CHAIN);
}

#[test]
fn should_fold_a_long_offsetof_chain_on_the_reduced_stack() {
    // The struct layout measures `offsetof` without folding the chain
    // recursively; this guards that it stays so.
    assert_chain_compiles('b', LONG_CHAIN);
}

#[test]
fn should_fold_a_long_enum_member_chain_on_the_reduced_stack() {
    assert_chain_compiles('c', LONG_CHAIN);
}

#[test]
fn should_fold_a_long_chain_beside_len_on_the_reduced_stack() {
    assert_chain_compiles('d', LONG_CHAIN);
}

#[test]
fn should_fold_short_chains_of_every_shape_on_the_reduced_stack() {
    // The control: the same pipeline on the same stack with chains too short
    // to matter, so a long chain fails only through its length.
    for shape in ['a', 'b', 'c', 'd'] {
        assert_chain_compiles(shape, SHORT_CHAIN);
    }
}
