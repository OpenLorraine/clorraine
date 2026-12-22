//! Specification tests for fixed arrays of pointers whose target is itself a
//! fixed array or a function, and for pointers to such pointers.
//!
//! A generic body can write `raw T[2]` or `raw T` and be instantiated with a
//! fixed array or a function type. The size of such a type is the size of all
//! its pointers, and every declaration of it must be C that a strict compiler
//! accepts. Each case is one program, built for the host with the strict flags
//! and run; with m68k GCC and `vamos` on `PATH` it also runs on
//! `hosted-amiga`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The size of a pointer on `hosted-amiga`, in bytes.
const AMIGA_POINTER: usize = 4;

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir(PathBuf);

impl ScratchDir {
    /// Creates a unique directory for one test process.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-ptrarray-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// True when `tool` is an executable file on `PATH`.
fn tool_available(tool: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()))
}

/// Runs a tool in `dir` and fails with its output when it does not succeed.
fn succeed(what: &str, dir: &Path, command: &mut Command) -> Output {
    let output = command.current_dir(dir).output().unwrap_or_else(|error| panic!("{what}: cannot run {command:?}: {error}"));
    assert!(
        output.status.success(),
        "{what} failed ({:?}):\n{}{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Builds and runs `program` on the host and, when the tools are present, on
/// hosted-amiga, and checks what each run prints.
fn runs(program: &str, host: &str, amiga: &str) {
    let scratch = ScratchDir::new();
    let dir = scratch.0.as_path();
    std::fs::write(dir.join("main.clo"), program).expect("write the program");
    let clc = |profile: &str| {
        succeed("clc", dir, Command::new(env!("CARGO_BIN_EXE_clc")).args(["--profile", profile, "-o", "out.c", "main.clo"]));
    };
    let strict = ["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o", "program", "out.c"];
    clc("host");
    succeed("host GCC", dir, Command::new("cc").args(strict));
    let run = succeed("the host program", dir, &mut Command::new(dir.join("program")));
    assert_eq!(String::from_utf8_lossy(&run.stdout), host, "host output");
    if !tool_available("m68k-amigaos-gcc") || !tool_available("vamos") {
        eprintln!("skip: m68k-amigaos-gcc or vamos is absent; the m68k leg did not run");
        return;
    }
    clc("hosted-amiga");
    let m68k = ["-mcrt=nix20", "-m68000", "-fwrapv"];
    succeed("m68k GCC", dir, Command::new("m68k-amigaos-gcc").args(m68k).args(strict).args(["-lamiga", "-lm"]));
    let run = succeed("the hosted-amiga program", dir, Command::new("vamos").arg("program"));
    assert_eq!(String::from_utf8_lossy(&run.stdout).replace('\r', ""), amiga, "hosted-amiga output");
}

/// `sizeof` of an array of pointers counts every pointer, whatever the pointer
/// addresses: a scalar, a row, or a function.
#[test]
fn should_measure_every_pointer_of_an_array_of_pointers() {
    let sized = |pointer: usize| format!("{0} {0} {0} {1}\n", 2 * pointer, 6 * pointer);
    runs(
        r#"module m;
import { println } from std.io;
func two<T>(): usize { return sizeof(raw T[2]); }
func grid<T>(): usize { return sizeof(raw T[2][3]); }
func main(): i32 {
    println($"{two<i32>()} {two<i32[3]>()} {two<func(i32): i32>()} {grid<i32[3]>()}");
    return 0;
}
"#,
        &sized(std::mem::size_of::<*const u8>()),
        &sized(AMIGA_POINTER),
    );
}

/// The address of an array of function pointers or of row pointers is declared
/// around its name, as a local, as a lent row of a loop, as a borrowed capture
/// and as the pointer inside a slice.
#[test]
fn should_declare_a_pointer_to_an_array_of_such_pointers() {
    runs(
        r#"module m;
import { println } from std.io;
func one(x: i32): i32 { return x + 1; }
func two(x: i32): i32 { return x + 2; }
func rows<T>(p: raw T): i32 {
    let grid: raw T[2][2] = [[p, p], [p, p]];
    let same: i32 = 0;
    for (borrow r in grid) { if (r[0] == r[1]) { same++; } }
    return same;
}
func main(): i32 {
    let fs: (func(i32): i32)[2] = [one, two];
    let p = unsafe &fs;
    let grid: (func(i32): i32)[2][2] = [[one, two], [two, one]];
    let sum: i32 = 0;
    for (borrow r in grid) { sum += r[0](0); }
    let last = ([borrow fs] (x: i32) => fs[1](x))(5);
    let row: i32[3] = [1, 2, 3];
    let slices: bool = sizeof((func(i32): i32)[][2]) > sizeof(usize);
    println($"{unsafe (*p)[1](4)} {sum} {last} {rows<i32[3]>(unsafe &row)} {slices}");
    return 0;
}
"#,
        "6 3 7 2 true\n",
        "6 3 7 2 true\n",
    );
}

/// A field, a parameter of a function type and a local can hold an array of
/// pointers to rows, and a field can hold a pointer to such a pointer.
#[test]
fn should_declare_pointers_to_rows_inside_other_types() {
    runs(
        r#"module m;
import { println } from std.io;
struct Row<T> { p: raw T[2]; f: func(raw T[2]): u8; }
struct Link<T> { p: raw T; }
func pick<T>(p: raw T): i32 {
    let both: raw T[2] = [p, p];
    if (both[0] == both[1] && sizeof(Row<T>) > 0 && sizeof(Link<raw T>) > 0) { return 1; }
    return 0;
}
func main(): i32 {
    let row: i32[3] = [1, 2, 3];
    println($"{pick<i32[3]>(unsafe &row)} {pick<i32>(unsafe &row[0])}");
    return 0;
}
"#,
        "1 1\n",
        "1 1\n",
    );
}
