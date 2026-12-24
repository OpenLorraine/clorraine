//! Specification tests for the C the backend emits: the order and shape of its
//! type declarations, the names its calls resolve to, the spelling of zero
//! values, nulls and string literals, and its `#line` directives.
//!
//! Each case is one complete program. It is written into a scratch folder,
//! compiled with `clc`, built with the strict flags every shipped unit must
//! pass, and run; the observable is the C compiler's verdict, the program's
//! standard output and its exit status. A few cases also read the emitted C,
//! where the text itself is the contract: `#line` directives, and nulls of an
//! integer handle.
//!
//! The legs a case can name:
//!
//! - the host line (`-O0 -g -Wall -Wextra -Werror`), always;
//! - AddressSanitizer with leak detection beside every host run when
//!   `RDC_ASAN` is set, linked with `-no-pie` because the pinned container's
//!   sanitizer runtime is unstable for position-independent executables;
//! - `hosted-amiga` with m68k GCC and the same strict warnings, run under
//!   `vamos`;
//! - `hosted-amiga` with vbcc, build-only: only its exit status counts,
//!   because the NDK headers carry vbcc warnings of their own.
//!
//! The m68k and vbcc legs skip with a `skip:` note when their tools are not on
//! `PATH`, so the host legs always run.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long `clc` may take on one program.
const COMPILER_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a C compiler may take on one unit, where the case limits it.
const C_COMPILER_TIMEOUT: Duration = Duration::from_secs(10);

/// How long one built program may run.
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// How long any other tool run may take before the case fails as a hang.
const TOOL_TIMEOUT: Duration = Duration::from_secs(120);

/// How many lines of a failing tool's output a failure message quotes.
const EXCERPT_LINES: usize = 40;

/// The variable that adds the AddressSanitizer run to every host run.
const ASAN_VARIABLE: &str = "RDC_ASAN";

/// The SDK image's configuration for vbcc's `+aos68k` target. Named by its
/// path it is always read; the bare name is looked up at random when `VBCC` is
/// not set.
const VBCC_CONFIG: &str = "/opt/amiga/bin/aos68k";

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-typedc-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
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

/// Decodes tool output as text, dropping the carriage returns `vamos` writes.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\r', "")
}

/// The first lines of a tool's output, enough to explain a failure.
fn excerpt(output: &str) -> String {
    let lines: Vec<&str> = output.lines().collect();
    if lines.len() <= EXCERPT_LINES {
        return output.to_owned();
    }
    format!("{}\n... ({} more lines)", lines[..EXCERPT_LINES].join("\n"), lines.len() - EXCERPT_LINES)
}

/// True when `tool` is an executable file on `PATH`.
fn tool_available(tool: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()))
}

/// Runs a command in `dir` with its output captured in files, and fails the
/// case when it outlives `limit`.
///
/// The output goes to files because a killed child that wrote into a full pipe
/// would otherwise block the wait.
fn run_bounded(tag: &str, command: &mut Command, dir: &Path, limit: Duration) -> Output {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let stdout_path = dir.join(format!("run-{sequence}.out"));
    let stderr_path = dir.join(format!("run-{sequence}.err"));
    let create = |path: &Path| std::fs::File::create(path).unwrap_or_else(|error| panic!("{tag}: cannot create {}: {error}", path.display()));
    let mut child = command
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(create(&stdout_path))
        .stderr(create(&stderr_path))
        .spawn()
        .unwrap_or_else(|error| panic!("{tag}: cannot run {command:?}: {error}"));
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{tag}: {command:?} did not finish within {limit:?}");
            }
            Err(error) => panic!("{tag}: cannot wait for {command:?}: {error}"),
        }
    };
    let read = |path: &Path| std::fs::read(path).unwrap_or_else(|error| panic!("{tag}: cannot read {}: {error}", path.display()));
    Output { status, stdout: read(&stdout_path), stderr: read(&stderr_path) }
}

/// One case: its files in a scratch folder, the entry module first, and the C
/// files its `ffi` functions come from.
struct Case {
    tag: &'static str,
    scratch: ScratchDir,
    sources: Vec<String>,
    linked: Vec<&'static str>,
}

impl Case {
    /// Writes a program of one module.
    fn new(tag: &'static str, program: &str) -> Self {
        Self::of_modules(tag, &[("main.clo", program)])
    }

    /// Writes a program of several modules, in the order `clc` reads them.
    fn of_modules(tag: &'static str, modules: &[(&str, &str)]) -> Self {
        let scratch = ScratchDir::new(tag);
        for (name, program) in modules {
            std::fs::write(scratch.path().join(name), program).unwrap_or_else(|error| panic!("{tag}: cannot write {name}: {error}"));
        }
        Self { tag, scratch, sources: modules.iter().map(|(name, _)| (*name).to_owned()).collect(), linked: Vec::new() }
    }

    /// Adds the C file `name`, linked into every build of the case.
    fn linking(mut self, name: &'static str, text: &str) -> Self {
        std::fs::write(self.scratch.path().join(name), text).unwrap_or_else(|error| panic!("{}: cannot write {name}: {error}", self.tag));
        self.linked.push(name);
        self
    }

    /// Runs `clc` on the case with `args`, bounded in time.
    fn clc(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
        command.args(args).args(&self.sources);
        run_bounded(self.tag, &mut command, self.scratch.path(), COMPILER_TIMEOUT)
    }

    /// Emits the case for `profile` into `file` and returns the C. The front
    /// end must accept the program; warnings are allowed.
    fn emit(&self, profile: &str, file: &str) -> String {
        let output = self.clc(&["--profile", profile, "-o", file]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}: clc rejected the program for {profile}; stderr:\n{}",
            self.tag,
            excerpt(&text(&output.stderr))
        );
        std::fs::read_to_string(self.scratch.path().join(file)).unwrap_or_else(|error| panic!("{}: cannot read {file}: {error}", self.tag))
    }

    /// Runs one C compiler command and fails with its report when it rejects
    /// the unit.
    fn build(&self, leg: &str, command: &mut Command, limit: Duration) {
        let built = run_bounded(self.tag, command, self.scratch.path(), limit);
        assert!(
            built.status.success(),
            "{}: {leg} rejected the emitted C:\n{}",
            self.tag,
            excerpt(&format!("{}{}", text(&built.stdout), text(&built.stderr)))
        );
    }

    /// Checks one finished run: exactly `stdout`, then exit status 0.
    fn check_run(&self, leg: &str, run: &Output, stdout: &str) {
        let stderr = excerpt(&text(&run.stderr));
        assert_eq!(text(&run.stdout), stdout, "{}: {leg}: standard output; stderr:\n{stderr}", self.tag);
        assert_eq!(run.status.code(), Some(0), "{}: {leg}: exit status; stderr:\n{stderr}", self.tag);
    }

    /// Builds the case for the host under the strict flags and runs it; under
    /// `RDC_ASAN` a second, sanitized build must give the same run.
    fn runs_on_the_host(&self, stdout: &str) {
        self.emit("host", "host.c");
        self.build(
            "host GCC",
            Command::new("cc").args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o", "host-program", "host.c"]).args(&self.linked),
            TOOL_TIMEOUT,
        );
        let program = self.scratch.path().join("host-program");
        let run = run_bounded(self.tag, &mut Command::new(program), self.scratch.path(), RUN_TIMEOUT);
        self.check_run("host", &run, stdout);
        if std::env::var_os(ASAN_VARIABLE).is_some() {
            self.build(
                "host GCC with AddressSanitizer",
                Command::new("cc")
                    .args(["-std=c99", "-O0", "-g", "-fsanitize=address", "-no-pie", "-o", "asan-program", "host.c"])
                    .args(&self.linked),
                TOOL_TIMEOUT,
            );
            let program = self.scratch.path().join("asan-program");
            let run = run_bounded(self.tag, Command::new(program).env("ASAN_OPTIONS", "detect_leaks=1"), self.scratch.path(), RUN_TIMEOUT);
            self.check_run("asan", &run, stdout);
        }
    }

    /// Builds the case for `hosted-amiga` with m68k GCC under the strict
    /// warnings and runs it under `vamos`.
    fn runs_on_hosted_amiga(&self, stdout: &str) {
        if !tool_available("m68k-amigaos-gcc") || !tool_available("vamos") {
            eprintln!("skip: {}: m68k-amigaos-gcc or vamos is absent; the m68k leg did not run", self.tag);
            return;
        }
        self.emit("hosted-amiga", "amiga.c");
        self.build(
            "m68k GCC",
            m68k_gcc().args(["-o", "amiga-program", "amiga.c"]).args(&self.linked).args(["-lamiga", "-lm"]),
            TOOL_TIMEOUT,
        );
        let run = run_bounded(self.tag, Command::new("vamos").arg("amiga-program"), self.scratch.path(), TOOL_TIMEOUT);
        self.check_run("hosted-amiga", &run, stdout);
    }

    /// Compiles the case for `hosted-amiga` with m68k GCC under the strict
    /// warnings, without linking: for a unit that names a C function no
    /// library has.
    fn compiles_on_hosted_amiga(&self) {
        if !tool_available("m68k-amigaos-gcc") {
            eprintln!("skip: {}: m68k-amigaos-gcc is absent; the m68k leg did not run", self.tag);
            return;
        }
        self.emit("hosted-amiga", "amiga.c");
        self.build("m68k GCC", m68k_gcc().args(["-c", "-o", "amiga.o", "amiga.c"]), TOOL_TIMEOUT);
    }

    /// Builds the case for `hosted-amiga` with vbcc.
    fn builds_with_vbcc(&self) {
        if !tool_available("vc") {
            eprintln!("skip: {}: vc is absent; the vbcc leg did not run", self.tag);
            return;
        }
        self.emit("hosted-amiga", "vbcc.c");
        let config = if Path::new(VBCC_CONFIG).is_file() { VBCC_CONFIG } else { "aos68k" };
        self.build(
            "vbcc",
            Command::new("vc").arg(format!("+{config}")).args([
                "-c99",
                "-O2",
                "-cpu=68000",
                "-I/opt/amiga/m68k-amigaos/ndk-include",
                "-o",
                "vbcc-program",
                "vbcc.c",
                "-lamiga",
                "-lmieee",
            ]),
            TOOL_TIMEOUT,
        );
    }

    /// Builds and runs the case on the host and on `hosted-amiga`: exactly
    /// `stdout`, then exit status 0.
    fn runs(&self, stdout: &str) {
        self.runs_on_the_host(stdout);
        self.runs_on_hosted_amiga(stdout);
    }
}

/// m68k GCC with the strict warnings the driver's debug line uses.
fn m68k_gcc() -> Command {
    let mut command = Command::new("m68k-amigaos-gcc");
    command.args(["-std=c99", "-mcrt=nix20", "-m68000", "-fwrapv", "-O0", "-g", "-Wall", "-Wextra", "-Werror"]);
    command
}

/// The lines of the body of the function whose definition starts with
/// `header`, without its braces.
fn body_of<'a>(tag: &str, c: &'a str, header: &str) -> Vec<&'a str> {
    let definition = format!("{header}\n{{\n");
    let start = c.find(&definition).unwrap_or_else(|| panic!("{tag}: no definition of `{header}`")) + definition.len();
    let length = c[start..].find("\n}\n").unwrap_or_else(|| panic!("{tag}: `{header}` has no end"));
    c[start..start + length].lines().collect()
}

/// The line number a `#line` directive names, or `None` for any other line.
fn directive(line: &str) -> Option<u32> {
    line.strip_prefix("#line ")?.split(' ').next()?.parse().ok()
}

// ---------------------------------------------------------------------------
// Deep trees
// ---------------------------------------------------------------------------

/// The parser accepts 1,021 chained `~` in one expression. Each one costs
/// several levels of C, and the unit must still compile and build. An odd
/// number of complements is one complement: `~255` is 0 in a `u8`.
#[test]
fn should_build_the_deepest_complement_chain_the_parser_accepts() {
    let program = format!(
        "module m;\nfunc f(x: u8): u8 {{\n    return {}x;\n}}\nfunc main(): i32 {{\n    return i32(f(255));\n}}\n",
        "~".repeat(1021)
    );
    Case::new("deep-complement", &program).runs("");
}

// ---------------------------------------------------------------------------
// Declaration order
// ---------------------------------------------------------------------------

/// A slice of fixed-array rows that appears only in a function-pointer field
/// is declared before the struct that names it.
#[test]
fn should_declare_a_row_slice_before_the_struct_whose_function_field_names_it() {
    Case::new(
        "row-slice-field",
        "module m;\nstruct P { x: u8; }\nstruct S { f: func(P[][2]): u8; }\nfunc use(take s: S): u8 { return 1; }\nfunc main(): i32 { return 0; }\n",
    )
    .runs("");
}

/// A struct whose function-pointer field takes rows of the struct itself: the
/// row slice needs the struct complete, and the struct needs the slice's name.
#[test]
fn should_declare_a_row_slice_of_a_struct_that_names_the_slice() {
    let case = Case::new(
        "row-slice-cycle",
        "module m;\nstruct S { x: u8; f: func(S[][2]): u8; }\nfunc main(): i32 { return 0; }\n",
    );
    case.runs("");
    case.builds_with_vbcc();
}

/// The same cycle through two structs: `B` holds `A` by value, and `A` names
/// rows of `B`.
#[test]
fn should_declare_a_row_slice_cycle_through_two_structs() {
    let case = Case::new(
        "row-slice-long-cycle",
        "module m;\nstruct A { x: u8; f: func(B[][2]): u8; }\nstruct B { a: A; }\nfunc main(): i32 { return 0; }\n",
    );
    case.runs("");
    case.builds_with_vbcc();
}

/// A slice of slices is declared after the slice it holds.
#[test]
fn should_declare_a_slice_before_the_slice_that_holds_it() {
    Case::new(
        "slice-of-slices",
        r#"module Probe.Main;
import { println } from std.io;
import { String, stringOf, bytes } from std.text;
import { Array, arrayNew, push, get } from std.mem;
func main(): i32 {
    let s: String = stringOf("abc");
    let xs: Array<u8[]> = arrayNew<u8[]>();
    xs.push(bytes(s));
    println($"{xs.get(0)[0][1]}");
    return 0;
}
"#,
    )
    .runs("98\n");
}

/// A slice of function pointers is declared after the slice its functions
/// take, with no struct in the program.
#[test]
fn should_declare_a_slice_before_the_function_pointer_slice_that_takes_it() {
    Case::new(
        "function-slice",
        "module m;\nfunc f(fs: (func(i32[]): i32)[]): i32 { return i32(len(fs)); }\nfunc main(): i32 { return 0; }\n",
    )
    .runs("");
}

/// C needs the element of a fixed array complete even inside a function
/// pointer's parameter, so the element struct is defined first.
#[test]
fn should_define_a_struct_before_the_function_field_that_takes_an_array_of_it() {
    Case::new(
        "array-parameter-field",
        "module m;\nstruct A { f: func(B[2]): u8; }\nstruct B { x: u8; }\nfunc main(): i32 { return 0; }\n",
    )
    .runs("");
}

/// A pointer to a fixed array needs its element complete as well, so the
/// element struct is defined before a field that points to rows of it.
#[test]
fn should_define_a_struct_before_the_field_that_points_to_an_array_of_it() {
    Case::new(
        "row-pointer-field",
        r#"module m;
import { println } from std.io;
struct Z { x: i32; }
struct A<T> { p: raw T; }
func first(a: A<Z[2]>): i32 { return unsafe (*a.p)[0].x; }
func main(): i32 {
    let zs: Z[2] = [Z { x: 4 }, Z { x: 5 }];
    let a: A<Z[2]> = A<Z[2]> { p: unsafe &zs };
    println($"{first(a)}");
    return 0;
}
"#,
    )
    .runs("4\n");
}

/// A generic instance named only by a constant is declared.
#[test]
fn should_declare_a_generic_instance_that_only_a_constant_names() {
    Case::new(
        "constant-instance",
        r#"module m;
import { println } from std.io;
struct W<T> { v: T; }
const N: usize = sizeof(W<u8>);
func main(): i32 { println($"{N}"); return 0; }
"#,
    )
    .runs("1\n");
}

/// A generic instance named only by a module initializer is declared.
#[test]
fn should_declare_a_generic_instance_that_only_an_initializer_names() {
    Case::new(
        "initializer-instance",
        r#"module m;
import { println } from std.io;
struct W<T> { v: T; }
let n: usize = sizeof(W<u8>);
func main(): i32 { println($"{n}"); return 0; }
"#,
    )
    .runs("1\n");
}

/// So is one that an initializer only casts to a pointer to, or builds and takes
/// apart again.
#[test]
fn should_declare_a_generic_instance_that_an_initializer_casts_to_or_builds() {
    Case::new(
        "initializer-cast",
        r#"module m;
struct W<T> { v: T; n: i32; }
struct V<T> { v: T; }
struct U<T> { v: T; n: i32; }
let p: raw u8 = unsafe raw u8(raw W<u8>(null));
let q: bool = unsafe (raw V<u16>(null) == null);
let n: i32 = U<u16> { v: 1, n: 2 }.n;
func main(): i32 { return p == null && q ? n - 2 : 1; }
"#,
    )
    .runs("");
}

/// An instance that only a constant names brings the instances it needs
/// complete: a by-value field, a pointer to a type that grows without end
/// (which needs no definition), and the element of a row slice.
#[test]
fn should_declare_what_a_constant_instance_needs_complete() {
    for (tag, program) in [
        (
            "constant-by-value",
            "module m;\nstruct P<T> { v: T; }\nstruct B<T> { p: P<T>; }\nconst N: usize = sizeof(B<u8>);\nfunc main(): i32 { return i32(N) - 1; }\n",
        ),
        (
            "constant-growing-pointer",
            "module m;\nstruct L<T> { v: T; next: raw L<L<T>>; }\nconst N: usize = sizeof(L<u8>);\nfunc main(): i32 { return i32(N) - i32(N); }\n",
        ),
        (
            "constant-row-slice",
            "module m;\nstruct M<T> { v: T; }\nstruct G<T> { v: T; f: func(M<T>[][2]): u8; }\nconst N: usize = sizeof(G<u8>);\nfunc main(): i32 { return i32(N) - i32(N); }\n",
        ),
    ] {
        Case::new(tag, program).runs("");
    }
}

/// An instance whose complete types grow without end is accepted, and the
/// compiler must still end: `clc` exits 0 within its limit.
#[test]
fn should_end_when_a_constant_instance_grows_without_end() {
    let case = Case::new(
        "constant-growing-array",
        "module m;\nstruct F<T> { v: T; f: func(F<F<T>>[2]): u8; }\nconst N: usize = sizeof(F<u8>);\nfunc main(): i32 { return i32(N) - i32(N); }\n",
    );
    case.emit("host", "host.c");
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// The standard library's own call to its C function `Write` is not captured
/// by a user function of that name.
#[test]
fn should_keep_the_library_call_when_a_user_function_has_its_name() {
    Case::new(
        "library-name",
        r#"module app;
import { println } from std.io;
func Write(n: i32): i32 { return n + 1; }
func main(): i32 {
    println($"v: {Write(1)}");
    return 0;
}
"#,
    )
    .runs("v: 2\n");
}

/// Each module's call reaches its own C function, also when another module gives
/// that name to a function or a function value of the same type, where the wrong
/// one would build.
#[test]
fn should_call_the_c_function_that_the_calling_module_declares() {
    const LIB: (&str, &str) = ("lib.clo", "module lib;\nffi c { func abs(n: i32): i32; }\nexport func via(n: i32): i32 { return abs(n); }\n");
    const MAIN: &str = "func main(): i32 { println($\"{abs(-5)} {via(-5)}\"); return 0; }\n";
    let app = |own: &str| format!("module app;\nimport {{ println }} from std.io;\nimport {{ via }} from lib;\n{own}\n{MAIN}");
    let function = app("func abs(n: i32): i32 { return n + 100; }");
    let value = app("func more(n: i32): i32 { return n + 100; }\nlet abs: func(i32): i32 = more;");
    for (tag, own) in [("own-function", function), ("own-value", value)] {
        Case::of_modules(tag, &[("app.clo", &own), LIB]).runs_on_the_host("95 5\n");
    }
    let other = ("other.clo", "module other;\nexport func abs(n: i32): i32 { return n + 100; }\n");
    let app = "module app;\nimport { println } from std.io;\nimport { abs as mine } from other;\nffi c { func abs(n: i32): i32; }\nfunc main(): i32 { println($\"{mine(-5)} {abs(-5)}\"); return 0; }\n";
    Case::of_modules("own-ffi", &[("app.clo", app), other]).runs_on_the_host("95 5\n");
}

/// A C function that a module uses as a value stays its own too: passed on,
/// stored, in an array, returned, and in a module's initializer.
#[test]
fn should_take_the_value_of_the_c_function_that_the_module_declares() {
    let app = "module app;\nimport { println } from std.io;\nimport { arg, store, arr, ret, tab } from lib;\n\
        func more(n: i32): i32 { return n + 100; }\nlet abs: func(i32): i32 = more;\n\
        func main(): i32 { let r: func(i32): i32 = ret(); println($\"{abs(-5)} {arg(-5)} {store(-5)} {arr(-5)} {r(-5)} {tab(-5)}\"); return 0; }\n";
    let lib = "module lib;\nffi c { func abs(n: i32): i32; }\nfunc ap(f: func(i32): i32, n: i32): i32 { return f(n); }\n\
        export let table: func(i32): i32 = abs;\nexport func arg(n: i32): i32 { return ap(abs, n); }\n\
        export func store(n: i32): i32 { let g: func(i32): i32 = abs; return g(n); }\n\
        export func arr(n: i32): i32 { let g: (func(i32): i32)[2] = [abs, abs]; return g[1](n); }\n\
        export func ret(): func(i32): i32 { return abs; }\nexport func tab(n: i32): i32 { return table(n); }\n";
    Case::of_modules("own-ffi-value", &[("app.clo", app), ("lib.clo", lib)]).runs_on_the_host("95 5 5 5 5 5\n");
}

/// A library's own C function is no instance of a generic function to which
/// another module gives its name.
#[test]
fn should_keep_the_library_call_when_a_generic_function_has_its_name() {
    Case::new(
        "library-name-generic",
        r#"module app;
import { println } from std.io;
struct S { x: i32; }
func Write<T>(f: T, n: i32, k: i32): i32 { return f.x + n + k; }
func main(): i32 { println($"{Write<S>(S { x: 3 }, 1, 2)}"); return 0; }
"#,
    )
    .runs("6\n");
}

/// The owner of a call's result does not depend on what another module gives the
/// name of the C function that is called: a function value or a function, each
/// with a writable lend that the C function does not have.
#[test]
fn should_plan_a_call_of_a_c_function_by_its_own_declaration() {
    let lib = "module lib;\nexport handle Port freedBy portFree;\nffi c {\n    func portNew(): Port;\n    func portFree(take q: Port): void;\n    func step(borrow q: Port): Port;\n}\n\
        export func mk(): Port { return portNew(); }\nexport func turn(c: bool): i32 { let q: Port = portNew(); q = c ? step(q) : portNew(); return 1; }\n\
        export func whole(): i32 { let q: Port = portNew(); q = step(q); return 1; }\n";
    let c = "#include <stdlib.h>\nvoid *portNew(void) { return malloc(4); }\nvoid portFree(void *q) { free(q); }\nvoid *step(void *q) { return q ? malloc(5) : NULL; }\n";
    let main = "func main(): i32 { return turn(true) + turn(false) + whole() - 3; }\n";
    let value = format!("module app;\nimport {{ turn, whole, Port, mk }} from lib;\nfunc other(borrow q: Port): Port {{ return mk(); }}\nlet step: func(borrow Port): Port = other;\n{main}");
    let function = format!("module app;\nimport {{ turn, whole, Port, mk }} from lib;\nfunc step(borrow q: Port): Port {{ return mk(); }}\n{main}");
    for (tag, app) in [("ffi-modes-value", value), ("ffi-modes-function", function)] {
        Case::of_modules(tag, &[("app.clo", &app), ("lib.clo", lib)]).linking("port.c", c).runs("");
    }
}

/// A dot call reaches the function its checker found: one that the module of the
/// receiver's type exports, with its own parameter modes, whatever a third module
/// gives its name and also where the caller has a C function of that name.
#[test]
fn should_call_the_function_of_the_receivers_module() {
    let app = r#"module app;
import { println } from std.io;
import { P, W, H, mk, held } from geo;
import { U } from zother;
ffi c { func size(const v: P): i32; func tick(): i32; }
let first: i32 = mk(7).norm();
func inner<T>(x: T, p: P): i32 { return p.norm(); }
func main(): i32 {
    let p: P = mk(3);
    let w: W = W { p: p };
    let h: H = held(1);
    let u: U = U { y: 9 };
    let f: func(i32): i32 = (n: i32) => mk(n).norm();
    println($"{p.norm()} {mk(4).norm()} {w.p.norm()} {inner<i32>(1, p)} {f(6)} {first} {p.addTo(2)} {h.bump() + h.bump()}");
    println($"{p.size()} {size(p)} {u.size()} {p.tick()}");
    return 0;
}
"#;
    let geo = "module geo;\nimport { String, stringOf } from std.text;\nexport struct P { x: i32; }\nexport struct W { p: P; }\nexport struct H { s: String; n: i32; }\nexport func held(n: i32): H { return H { s: stringOf(\"h\"), n: n }; }\nexport func norm(p: P): i32 { return p.x; }\n\
        export func addTo(p: P, n: i32): i32 { return p.x + n; }\nexport func bump(borrow h: H): i32 { h.n += 1; return h.n; }\nexport func mk(x: i32): P { return P { x: x }; }\nexport func size(p: P): i32 { return p.x; }\nexport func tick(p: P): i32 { return p.x + 1; }\n";
    let other = "module zother;\nimport { P } from geo;\nimport { String } from std.text;\nfunc big(p: P): i32 { return p.x + 1000; }\nlet norm: func(P): i32 = big;\n\
        func addTo(take n: P, m: i32): i32 { return m; }\nfunc bump(take s: String): i32 { return 1; }\n\
        export struct U { y: i32; }\nexport func size(u: U): i32 { return u.y; }\n";
    Case::of_modules("receiver-module", &[("app.clo", app), ("geo.clo", geo), ("zother.clo", other)])
        .linking("size.c", "#include <stdint.h>\nstruct p { int32_t x; };\nint32_t size(struct p v) { return v.x + 1000; }\nint32_t tick(void) { return 5; }\n")
        .runs("3 4 3 3 6 7 5 5\n3 1003 9 4\n");
}

/// The name of an `ffi` block is no function: a method and an array operation of
/// that name keep their own modes and instances.
#[test]
fn should_not_take_the_name_of_an_ffi_block_for_a_function() {
    let app = r#"module app;
import { println } from std.io;
import { H, held } from geo;
ffi renew { func abs(n: i32): i32; }
func turn(c: bool): i32 { let h: H = held(4); h = c ? h.renew() : held(2); return h.n; }
func turns<T>(x: T, c: bool): i32 { let h: H = held(4); h = c ? h.renew() : held(2); return h.n; }
func main(): i32 { println($"{turn(true)} {turn(false)} {turns<i32>(1, true)} {abs(-2)}"); return 0; }
"#;
    let geo = "module geo;\nimport { String, stringOf } from std.text;\nexport struct H { s: String; n: i32; }\n\
        export func held(n: i32): H { return H { s: stringOf(\"held\"), n: n }; }\n\
        export func renew(borrow h: H): H { h.s = stringOf(\"new\"); return H { s: stringOf(\"ret\"), n: h.n + 1 }; }\n";
    Case::of_modules("block-name-method", &[("app.clo", app), ("geo.clo", geo)]).runs_on_the_host("5 2 5 2\n");
    Case::new(
        "block-name-array",
        r#"module app;
import { println } from std.io;
import { Array, arrayNew } from std.mem;
ffi get { func abs(n: i32): i32; }
func nums(): Array<i32> { let a = arrayNew<i32>(); a.push(4); a.push(5); return a; }
let first: i32 = nums().get(0)[0];
func main(): i32 { println($"{first} {nums().get(1)[0]} {abs(-2)}"); return 0; }
"#,
    )
    .runs_on_the_host("4 5 2\n");
}

/// A dot call on a member of a type parameter's value reaches the function of
/// the instance's type too: not a C function of the caller, and not a function
/// or a function value that an unrelated module keeps to itself.
#[test]
fn should_call_the_function_of_the_receivers_module_at_an_instance() {
    let geo = ("geo.clo", "module geo;\nexport struct P { x: i32; }\nexport func mk(x: i32): P { return P { x: x }; }\nexport func size(p: P): i32 { return p.x; }\n");
    let app = |own: &str| {
        format!("module app;\nimport {{ println }} from std.io;\nimport {{ P, mk }} from geo;\n{own}struct W<T> {{ v: T; }}\nfunc path<C>(c: C): i32 {{ return c.v.size(); }}\nfunc main(): i32 {{ println($\"{{path<W<P>>(W<P> {{ v: mk(3) }})}}\"); return 0; }}\n")
    };
    let value = ("zz.clo", "module zz;\nimport { P } from geo;\nfunc big(p: P): i32 { return p.x + 1000; }\nlet size: func(P): i32 = big;\n");
    let function = ("zz.clo", "module zz;\nstruct Q { y: i32; }\nfunc size(q: Q): i32 { return q.y; }\n");
    let plain = app("");
    Case::of_modules("instance-method-value", &[("app.clo", &plain), geo, value]).runs("3\n");
    Case::of_modules("instance-method-function", &[("app.clo", &plain), geo, function]).runs("3\n");
    Case::of_modules("instance-method-ffi", &[("app.clo", &app("ffi c { func size(const v: P): i32; }\n")), geo])
        .linking("size.c", "#include <stdint.h>\nstruct p { int32_t x; };\nint32_t size(struct p v) { return v.x + 1000; }\n")
        .runs("3\n");
    // Only the function of the type's own module is reached by the type: not one
    // that another module exports for it, and not one for another type.
    let second = ("aaa.clo", "module aaa;\nimport { P } from geo;\nexport func size(p: P): i32 { return p.x + 1000; }\n");
    Case::of_modules("instance-method-second", &[("app.clo", &plain), geo, second]).runs("3\n");
    let third = ("aaa.clo", "module aaa;\nexport struct Q { y: i32; }\nexport func size(q: Q): i32 { return q.y; }\n");
    // With two of those nothing here can choose: the C names a function that no
    // module has, so no wrong one runs.
    let undecided = Case::of_modules("instance-method-undecided", &[("app.clo", &plain), geo, third]).emit("host", "undecided.c");
    assert!(undecided.contains("$cl_undecided__size("), "{undecided}");
}

/// A dot call whose receiver is written with its module reaches that module's
/// function, in a body and in an initializer: not a C function or a function of
/// the caller, and not one of the type's module.
#[test]
fn should_call_the_function_of_the_module_a_receiver_is_written_with() {
    let geo = "module geo;\nimport { String, stringOf } from std.text;\nexport struct P { x: i32; }\nexport struct H { s: String; n: i32; }\n\
        export func mk(x: i32): P { return P { x: x }; }\nexport func held(n: i32): H { return H { s: stringOf(\"held\"), n: n }; }\n\
        export func size(take p: P): i32 { return p.x; }\n";
    let lib = "module lib;\nimport { P, H, mk } from geo;\nexport let count: i32 = 3;\nexport let first: P = mk(3);\n\
        export func twice(take n: i32): i32 { return n * 2; }\nexport func size(take p: P): i32 { return p.x + 1000; }\n\
        export func join(take n: i32, take h: H): i32 { return n * 100 + h.n; }\nexport func look(take n: i32, h: H): i32 { return n * 100 + h.n; }\n";
    let app = |own: &str| {
        format!(
            "module app;\nimport {{ println }} from std.io;\nimport {{ held }} from geo;\n{own}let early: i32 = lib.count.twice();\n\
            let sized: i32 = lib.first.size();\nlet joined: i32 = lib.count.join(held(4));\nlet looked: i32 = lib.count.look(held(8));\n\
            func main(): i32 {{ println($\"{{early}} {{sized}} {{joined}} {{looked}} {{lib.count.twice()}} {{lib.first.size()}} {{lib.count.join(held(5))}}\"); return 0; }}\n"
        )
    };
    let expected = "6 1003 304 308 6 1003 305\n";
    let c_functions = app("ffi c { func twice(n: i32): i32; func join(n: i32): i32; func look(n: i32): i32; }\n");
    Case::of_modules("written-module-ffi", &[("app.clo", &c_functions), ("lib.clo", lib), ("geo.clo", geo)])
        .linking("own.c", "#include <stdint.h>\nint32_t twice(int32_t n) { return n + 7000; }\nint32_t join(int32_t n) { return n + 7000; }\nint32_t look(int32_t n) { return n + 7000; }\n")
        .runs(expected);
    let functions = app("import { H } from geo;\nfunc twice(n: i32): i32 { return n + 500; }\nfunc join(n: i32, h: H): i32 { return n + h.n; }\nfunc look(n: i32, take h: H): i32 { return n + h.n; }\n");
    Case::of_modules("written-module-own", &[("app.clo", &functions), ("lib.clo", lib), ("geo.clo", geo)]).runs(expected);
    // The receiver may be reached through a raw pointer, or be a view's member.
    let lib = "module lib;\nexport struct N { x: i32; }\nlet store: N = N { x: 4 };\nexport let node: raw N = unsafe raw N(&store);\n\
        export const TITLE: str = \"title\";\nexport func twice(take n: i32): i32 { return n * 2; }\nexport func size(take n: usize): i32 { return 90; }\n";
    let app = "module app;\nimport { println } from std.io;\nfunc twice(take n: i32): i32 { return n + 500; }\nfunc size(take n: usize): i32 { return 500; }\n\
        let early: i32 = unsafe lib.node.x.twice();\nlet sized: i32 = lib.TITLE.len.size();\n\
        func main(): i32 { let late: i32 = 0; unsafe { late = lib.node.x.twice(); } println($\"{early} {sized} {late} {lib.TITLE.len.size()}\"); return 0; }\n";
    Case::of_modules("written-module-members", &[("app.clo", app), ("lib.clo", lib)]).runs("8 90 8 90\n");
}

/// A parameter or a local shadows a module of its name, also as the head of a dot
/// call's receiver.
#[test]
fn should_read_a_shadowed_module_name_as_the_local() {
    let lib = "module lib;\nexport let count: i32 = 3;\nexport func twice(take n: i32): i32 { return n * 2; }\n";
    let app = "module app;\nimport { println } from std.io;\nstruct L { count: i32; }\nfunc twice(take n: i32, k: i32): i32 { return n + k; }\n\
        func parameter(lib: L): i32 { return lib.count.twice(500); }\n\
        func local(): i32 { let lib: L = L { count: 9 }; return lib.count.twice(1); }\n\
        func global(): i32 { return lib.count.twice(); }\n\
        func main(): i32 { println($\"{parameter(L { count: 7 })} {local()} {global()}\"); return 0; }\n";
    Case::of_modules("shadowed-module", &[("app.clo", app), ("lib.clo", lib)]).runs("507 10 6\n");
    let app = "module app;\nstruct L { count: i32; }\nfunc parameter(lib: L): i32 { return lib.count.twice(); }\nfunc main(): i32 { return parameter(L { count: 7 }); }\n";
    let output = Case::of_modules("shadowed-module-reported", &[("app.clo", app), ("lib.clo", lib)]).clc(&["--profile", "host", "-o", "shadow.c"]);
    assert!(text(&output.stderr).contains("E10212: 'twice' is not a member of 'i32'"), "{}", text(&output.stderr));
}

/// A generic function called by its module's full name, or on a receiver written
/// with it, has its instance also when only an initializer calls it.
#[test]
fn should_emit_the_instance_an_initializer_calls_by_a_full_name() {
    Case::new(
        "initializer-full-name",
        r#"module app;
import { println } from std.io;
import { Array, arrayNew } from std.mem;
struct S { n: u8; }
let n: i32 = 7;
let s: S = S { n: 8 };
func id<T>(take x: T): T { return x; }
func pick<T>(take x: T, take y: T): T { return y; }
func plain<T>(take x: T): T { return x; }
let a: i32 = app.n.id();
let b: u8 = app.s.n.id();
let c: i32 = app.n.pick(5);
let d: i32 = app.plain(n);
func nums(): Array<i32> { let a = arrayNew<i32>(); a.push(6); return a; }
let e: i32 = std.mem.get(nums(), 0)[0];
func main(): i32 { println($"{a} {b} {c} {d} {e}"); return 0; }
"#,
    )
    .runs("7 8 5 7 6\n");
    // A binding has the name of a module, and its field that of a function there.
    let app = "module app;\nimport { println } from std.io;\nstruct S { b: i32; }\nlet a: S = S { b: 7 };\n\
        func id<T>(take x: T): T { return x; }\nlet c: i32 = a.b.id();\nfunc main(): i32 { println($\"{c}\"); return 0; }\n";
    let module = "module a;\nexport func b(): i32 { return 1; }\n";
    Case::of_modules("initializer-binding-as-module", &[("app.clo", app), ("a.clo", module)]).runs("7\n");
}

/// An array call in a module initializer is the library's beside a C function of
/// its name.
#[test]
fn should_call_the_array_operation_in_an_initializer_beside_a_c_function() {
    Case::new(
        "initializer-array-ffi",
        r#"module app;
import { println } from std.io;
import { Array, arrayNew } from std.mem;
ffi c { func get(n: i32): i32; }
func nums(): Array<i32> { let a = arrayNew<i32>(); a.push(4); a.push(5); return a; }
let n: i32 = nums().get(1)[0];
func main(): i32 { println($"{n}"); return 0; }
"#,
    )
    .linking("get.c", "#include <stdint.h>\nint32_t get(int32_t n) { return n; }\n")
    .runs("5\n");
}

/// A message names the function of a dot call as it is written, also where the
/// call needs its full path because another module has the name.
#[test]
fn should_name_the_function_of_a_dot_call_as_written() {
    let app = "module app;\nimport { P } from geo;\nfunc eat(s: cstring): i32 { return 0; }\n\
        func main(): i32 { let p: P = P { x: 1 }; let q: P = P { x: 2 }; let r: i32 = p.add(take q); return r + eat(p.name()); }\n";
    let geo = "module geo;\nexport struct P { x: i32; }\nexport func name(p: P): cstring? { return null; }\nexport func add(p: P, borrow q: P): i32 { return p.x; }\n";
    let other = "module zz;\nfunc name(n: i32): i32 { return n; }\nfunc add(n: i32): i32 { return n; }\n";
    let output = Case::of_modules("shown-name", &[("app.clo", app), ("geo.clo", geo), ("zz.clo", other)]).clc(&["--profile", "host", "-o", "shown.c"]);
    let shown = text(&output.stderr);
    assert!(shown.contains("call-site marker does not match the declaration of 'add'"), "{shown}");
    assert!(shown.contains("value 'name()' may be null here"), "{shown}");
    let app = "module app;\nimport { mk } from geo;\nlet n: i32 = mk(1).add(take mk(2));\nfunc main(): i32 { return n; }\n";
    let geo = "module geo;\nexport struct P { x: i32; }\nexport func mk(x: i32): P { return P { x: x }; }\nexport func add(p: P, borrow q: P): i32 { return p.x + q.x; }\n";
    let output = Case::of_modules("shown-initializer-name", &[("app.clo", app), ("geo.clo", geo), ("zz.clo", other)]).clc(&["--profile", "host", "-o", "shown.c"]);
    let shown = text(&output.stderr);
    assert!(shown.contains("call-site marker does not match the declaration of 'add'"), "{shown}");
}

/// An operation of a growable array is the library's, also where an import gives
/// its name to another function.
#[test]
fn should_call_the_array_operation_when_an_import_has_its_name() {
    let app = "module app;\nimport { println } from std.io;\nimport { Array, arrayNew } from std.mem;\nimport { other as push } from o;\n\
        func main(): i32 { let xs: Array<i32> = arrayNew<i32>(); xs.push(3); println($\"{len(xs)} {push(1, 2)}\"); return 0; }\n";
    let other = "module o;\nexport func other(a: i32, b: i32): i32 { return a + b; }\n";
    Case::of_modules("array-operation", &[("app.clo", app), ("o.clo", other)]).runs("1 3\n");
}

/// The entry stub calls the program's checked `main`, not a function that the
/// last module imports under that name.
#[test]
fn should_enter_the_checked_main_when_another_module_imports_a_function_as_main() {
    Case::of_modules(
        "entry-alias",
        &[
            ("app.clo", "module app;\nimport { z } from zlast;\nfunc main(): i32 { return z() - 3; }\n"),
            ("zlast.clo", "module zlast;\nimport { helper as main } from other;\nexport func z(): i32 { return main(); }\n"),
            ("other.clo", "module other;\nexport func helper(): i32 { return 3; }\n"),
        ],
    )
    .runs("");
}

/// A user function named like the generated allocation helper of a box does
/// not capture the allocation.
#[test]
fn should_keep_the_box_allocation_when_a_user_function_has_its_name() {
    Case::new(
        "box-allocation-name",
        r#"module m;
import { println } from std.io;
import { boxNew } from std.mem;
func cl_box_alloc__i32(): raw u8 { println("captured"); return null; }
func main(): i32 {
    let b: Box<i32> = boxNew<i32>(41);
    return 0;
}
"#,
    )
    .runs("");
}

// ---------------------------------------------------------------------------
// Zero values, nulls and literals
// ---------------------------------------------------------------------------

/// A zero literal builds under the strict warnings whatever its fields hold:
/// nested arrays, structs of structs, float pairs, and a struct that starts
/// with a string; and every field reads zero.
#[test]
fn should_spell_a_nested_zero_value_that_strict_compilers_accept() {
    let case = Case::new(
        "nested-zero",
        r#"module m;
struct S { m: u8[8][3]; }
struct A { a: i32; b: i32; }
struct B { a: A; b: A; }
struct C { a: B; b: B; }
struct P { x: f32; y: f32; }
struct Line { a: P; b: P; }
struct Named { name: static str; n: i32; }
struct Holder { first: Named; k: i32; }
func main(): i32 {
    let s: S = S {};
    let c: C = C {};
    let l: Line = Line {};
    let h: Holder = Holder {};
    if (s.m[0][0] != 0 || s.m[7][2] != 0) { return 1; }
    if (c.a.a.a != 0 || c.a.b.b != 0 || c.b.a.a != 0 || c.b.b.b != 0) { return 2; }
    if (l.a.x != 0.0 || l.a.y != 0.0 || l.b.x != 0.0 || l.b.y != 0.0) { return 3; }
    if (len(h.first.name) != 0 || h.first.n != 0 || h.k != 0) { return 4; }
    return 0;
}
"#,
    );
    case.runs("");
    case.builds_with_vbcc();
}

/// `T {}` in a generic body is the zero of the type the instance has for `T`:
/// an enum, a scalar, a struct and a fixed array.
#[test]
fn should_spell_the_zero_of_a_type_parameter_from_its_instance() {
    Case::new(
        "type-parameter-zero",
        r#"module m;
enum E: u8 { a, b }
struct S { v: i32; }
func make<T>(): i32 { let w: T = T {}; return 0; }
func main(): i32 { return make<E>() + make<i32>() + make<S>() + make<i32[3]>(); }
"#,
    )
    .runs("");
}

/// A struct that needs many zeros still has them written out: 128 zeros in 127
/// brace lists.
#[test]
fn should_write_out_the_zeros_of_a_wide_struct() {
    let nest: String = (1..=6).map(|level| format!("struct S{level} {{ a: S{0}; b: S{0}; }}\n", level - 1)).collect();
    let program = format!("module m;\nstruct S0 {{ a: f32; b: i32; }}\n{nest}struct T {{ s: S6; n: i32; }}\nfunc main(): i32 {{ let t: T = T {{}}; return t.n + t.s.b.b.b.b.b.b.b; }}\n");
    Case::new("wide-zero", &program).runs("");
}

/// An inferred conditional with two null arms builds where the profile spells
/// null as `0`.
#[test]
fn should_build_a_conditional_of_two_nulls_on_hosted_amiga() {
    let case = Case::new(
        "null-conditional",
        r#"module spec.tpriii.bothnull;
import { println } from std.io;
func main(): i32 {
    let c: bool = true;
    let z = c ? null : null;
    if (z == null) { println("n"); }
    return 0;
}
"#,
    );
    case.runs("n\n");
    case.builds_with_vbcc();
}

/// The same conditional builds where its value goes to a pointer the program
/// declares: a returned `String?` and `Box<i32>?`, an argument, and a struct
/// field whether the literal lists its fields in order or not.
#[test]
fn should_type_two_null_arms_by_the_declared_pointer_they_reach() {
    let case = Case::new(
        "null-conditional-destinations",
        r#"module m;
import { println } from std.io;
import { String } from std.text;
struct H { a: i32; f: String?; }
func text(c: bool): String? { return c ? null : null; }
func boxed(c: bool): Box<i32>? { return c ? null : null; }
func empty(s: String?): i32 { if (s == null) { return 1; } return 0; }
func main(): i32 {
    let c: bool = true;
    let t: String? = text(c);
    let b: Box<i32>? = boxed(c);
    let h: H = H { a: 1, f: c ? null : null };
    let k: H = H { f: c ? null : null, a: 1 };
    let n: i32 = empty(c ? null : null);
    if (t == null && b == null && h.f == null && k.f == null) { println($"{n} {h.a} {k.a}"); }
    return 0;
}
"#,
    );
    case.runs("1 1 1\n");
    case.builds_with_vbcc();
}

/// A `File` is an integer on hosted-amiga, so its null stays `0` in a
/// comparison and as an `ffi` argument.
#[test]
fn should_keep_an_integer_handles_null_in_comparisons_and_ffi_arguments() {
    let case = Case::new(
        "integer-handle-null",
        r#"module m;
import { File } from std.io;
ffi amiga { func Probe(f: File?): i32; }
func main(): i32 {
    let f: File? = null;
    if (f == null) { let r: i32 = unsafe Probe(null); return r; }
    return 0;
}
"#,
    );
    let c = case.emit("hosted-amiga", "text.c");
    let body = body_of(case.tag, &c, "static i32 cl_m_main(void)").join("\n");
    assert!(body.contains("(f == 0)"), "the comparison with null:\n{body}");
    assert!(body.contains("Probe(0)"), "the null argument:\n{body}");
    case.compiles_on_hosted_amiga();
}

/// A conditional of two nulls whose destination is a `File` keeps `0` arms on
/// hosted-amiga: as a returned value, as an argument, and as a field in both
/// orders of a struct literal.
#[test]
fn should_keep_integer_null_arms_when_the_destination_is_an_integer_handle() {
    let case = Case::new(
        "integer-handle-conditional",
        r#"module m;
import { File } from std.io;
struct H { a: i32; f: File?; }
func back(c: bool): File? { return c ? null : null; }
func eat(f: File?): i32 { if (f == null) { return 1; } return 0; }
func main(): i32 {
    let c: bool = true;
    let r: File? = back(c);
    let h: H = H { a: 1, f: c ? null : null };
    let k: H = H { f: c ? null : null, a: 1 };
    let n: i32 = eat(c ? null : null);
    if (r == null && h.f == null && k.f == null) { return n - 1; }
    return 1;
}
"#,
    );
    let c = case.emit("hosted-amiga", "text.c");
    let back = body_of(case.tag, &c, "static BPTR cl_m_back(bool c)").join("\n");
    assert!(back.contains("return (c ? 0 : 0);"), "the returned conditional:\n{back}");
    let main = body_of(case.tag, &c, "static i32 cl_m_main(void)").join("\n");
    for line in ["h = (ClH){ 1, (c ? 0 : 0) };", "k.f = (c ? 0 : 0);", "n = cl_m_eat((c ? 0 : 0));"] {
        assert!(main.contains(line), "no `{line}` in:\n{main}");
    }
    case.runs_on_hosted_amiga("");
}

/// The conditional of two nulls is a `File`'s `0` too when a temporary holds it:
/// a later field with a call in an arm makes the literal evaluate its fields
/// one by one.
#[test]
fn should_store_a_null_a_temporary_holds_in_an_integer_handle_field() {
    Case::new(
        "integer-handle-temporary",
        r#"module m;
import { println } from std.io;
import { File } from std.io;
import { String, stringOf } from std.text;
struct H { a: i32; f: File?; s: String?; }
func text(): String { println("text"); return stringOf("t"); }
func made(c: bool): i32 {
    let h: H = H { a: 1, f: c ? null : null, s: c ? null : text() };
    return h.f == null && h.s == null ? h.a : 0;
}
func main(): i32 { println($"{made(true)} {made(false)}"); return 0; }
"#,
    )
    .runs("text\n1 0\n");
}

/// `volatile` on a pointer qualifies the pointer: C reads the word in front of
/// the declaration as part of what the pointer points at, and may then drop a
/// store to the register.
#[test]
fn should_qualify_a_volatile_pointer_itself() {
    let case = Case::new(
        "volatile-pointer",
        r#"module m;
import { println } from std.io;
struct Regs {
    list: volatile raw u8;
    ctl: volatile u16;
    rows: volatile raw u8[2];
    call: volatile func(i32): i32;
    name: volatile cstring;
}
volatile let last: raw u8 = null;
volatile let hook: func(i32): i32 = twice;
func twice(n: i32): i32 { return n * 2; }
func start(p: raw Regs, a: raw u8, b: raw u8): raw u8 {
    unsafe {
        (*p).list = a;
        (*p).list = b;
        (*p).rows[1] = a;
        (*p).call = twice;
        return (*p).list;
    }
}
func set(a: raw u8, b: raw u8): raw u8 { last = a; last = b; return last; }
func main(): i32 {
    let bytes: u8[4] = [1, 2, 3, 4];
    let space: usize[16] = [; 0];
    unsafe {
        let p: raw u8 = &bytes[0];
        let q: raw u8 = &bytes[1];
        let r: raw Regs = raw Regs(&space[0]);
        println($"{*start(r, p, q)} {*set(p, q)} {*(*r).rows[1]} {(*r).call(4)} {hook(5)}");
    }
    return 0;
}
"#,
    );
    let c = case.emit("host", "text.c");
    for declaration in [
        "    u8 *volatile list;\n    volatile u16 ctl;\n    u8 *volatile rows[2];\n    i32 (*volatile call)(i32);\n    char *volatile name;\n",
        "static u8 *volatile cl_m_last = ",
        "static i32 (*volatile cl_m_hook)(i32) = ",
    ] {
        assert!(c.contains(declaration), "no `{declaration}` in:\n{c}");
    }
    case.runs("2 2 1 8 10\n");
}

/// Nulls passed to a lambda with captures, or through a function value, are typed
/// by the parameter as in any other call.
#[test]
fn should_type_the_nulls_a_function_value_or_a_lambda_takes() {
    for (at, ty) in ["String?", "raw u8?", "File?", "str?", "i32[]?"].iter().enumerate() {
        let program = format!(
            r#"module m;
import {{ println }} from std.io;
import {{ File }} from std.io;
import {{ String }} from std.text;
let turns: i32 = 0;
func turn(): bool {{ turns += 1; return turns > 1; }}
func seen(): i32 {{ return turns; }}
func ap<F: func({ty}, i32): i32>(f: F): i32 {{ return f(turn() ? null : null, seen()) + f(null, 10); }}
func plain(x: {ty}, n: i32): i32 {{ return x == null ? n : 0; }}
func main(): i32 {{
    let k: i32 = 100;
    let value: func({ty}, i32): i32 = plain;
    println($"{{ap([k] (x: {ty}, n: i32) => x == null ? n + k : 0)}} {{value(turn() ? null : null, 5)}}");
    return 0;
}}
"#
        )
        .replace("import { File } from std.io;\n", if *ty == "File?" { "import { File } from std.io;\n" } else { "" })
        .replace("import { String } from std.text;\n", if *ty == "String?" { "import { String } from std.text;\n" } else { "" });
        const TAGS: [&str; 5] = ["null-string", "null-raw", "null-file", "null-text", "null-slice"];
        Case::new(TAGS[at], &program).runs("211 5\n");
    }
    Case::new(
        "null-box",
        "module m;\nfunc g(x: Box<i32>?): i32 { return x == null ? 0 : 1; }\nfunc main(): i32 { let h: func(Box<i32>?): i32 = g; let c: bool = h(null) == 0; return h(c ? null : null) + g(c ? null : null); }\n",
    )
    .runs("");
}

/// A trigraph in a program string or a template literal prints as written:
/// every C compiler reads the unit with trigraphs enabled.
#[test]
fn should_print_a_trigraph_in_a_literal_as_written() {
    Case::new(
        "trigraph",
        r#"module m;
import { println } from std.io;
func main(): i32 {
    let n: i32 = 7;
    println("a??=b");
    println($"x??/{n}");
    return 0;
}
"#,
    )
    .runs("a??=b\nx??/7\n");
}

/// An update through a dereferenced box yields the boxed value and stores the
/// new one, and the box still releases its storage once.
#[test]
#[ignore = "a dereferenced box is not typed as its element (issue #114)"]
fn should_update_the_value_a_box_holds() {
    Case::new(
        "box-update",
        r#"module m;
import { println } from std.io;
import { boxNew } from std.mem;
func main(): i32 {
    let b: Box<i32> = boxNew<i32>(41);
    let u: i32 = unsafe (*b)++;
    let v: i32 = unsafe *b;
    println($"{u} {v}");
    return 0;
}
"#,
    )
    .runs("41 42\n");
}

/// A `static str?` field is a pointer and a length in C, so its null is a whole
/// struct: in every place a literal can stand, the fields after a null text
/// keep their values.
#[test]
fn should_keep_the_fields_after_a_null_text_field_of_a_struct_literal() {
    Case::new(
        "null-text-field",
        r#"module m;
import { println } from std.io;
import { String, stringOf } from std.text;
struct T { v: static str?; n: i32; }
struct Two { a: T; b: T; k: i32; }
struct Owner { v: static str?; s: String; n: i32; }
struct Pair<A> { v: static str?; a: A; n: i32; }
let early: T = T { v: null, n: 7 };
func show(t: T): void { println($"{t.v == null} {t.n}"); }
func make(n: i32): T { return T { v: null, n: n }; }
func pick(c: bool): T { return T { v: c ? null : "ab", n: 5 }; }
func pair<A>(a: A): Pair<A> { return Pair<A> { v: null, a: a, n: 6 }; }
func main(): i32 {
    let first: T = early;
    show(first);
    let t: T = T { v: null, n: 1 };
    show(t);
    t = T { v: "ab", n: 2 };
    t = T { v: null, n: 3 };
    show(t);
    show(make(4));
    show(pick(true));
    show(pick(false));
    let two: Two = Two { a: T { v: null, n: 8 }, b: T { v: "x", n: 9 }, k: 10 };
    show(two.a);
    println($"{two.b.v == null} {two.b.n} {two.k}");
    let ts: T[2] = [T { v: null, n: 11 }, T { v: null, n: 12 }];
    show(ts[0]);
    show(ts[1]);
    let o: Owner = Owner { v: null, s: stringOf("s"), n: 13 };
    println($"{o.v == null} {o.s} {o.n}");
    let p: Pair<i32> = pair<i32>(14);
    println($"{p.v == null} {p.a} {p.n}");
    let none = null;
    show(T { v: none, n: 15 });
    let made: T = ((n: i32) => T { v: null, n: n })(16);
    show(made);
    return 0;
}
"#,
    )
    .runs(
        "true 7\ntrue 1\ntrue 3\ntrue 4\ntrue 5\nfalse 5\ntrue 8\nfalse 9 10\ntrue 11\ntrue 12\ntrue s 13\ntrue 14 6\ntrue 15\ntrue 16\n",
    );
}

// ---------------------------------------------------------------------------
// Stores that may name their own source
// ---------------------------------------------------------------------------

/// The C side of a handle that counts its releases.
const TOKENS_C: &str = r#"#include <stdint.h>
#include <stdlib.h>
static int32_t released;
void *tok_new(int32_t id) { int32_t *token = malloc(sizeof(*token)); if (token) *token = id; return token; }
void tok_free(void *token) { if (token) { released++; free(token); } }
int32_t tok_released(void) { return released; }
"#;

/// The program side: an owned value with a number to tell it by.
const TOKENS: &str = r#"module m;
import { println } from std.io;
handle Tok freedBy freeTok;
ffi tokens {
    func tok_new(id: i32): Tok;
    func tok_free(take t: Tok): void;
    func tok_released(): i32;
}
func freeTok(take t: Tok): void { tok_free(take t); }
struct Elem { t: Tok; n: i32; }
struct Pair { a: Elem; b: Elem; }
struct Rows { r: Elem[2][2]; }
func elem(n: i32): Elem { return Elem { t: tok_new(n), n: n }; }
func renew(borrow e: Elem): Elem { e.t = tok_new(8); e.n = 8; return elem(9); }
func at(n: i32): i32 { return n; }
"#;

/// Runs `body`, which declares `run(own: bool)`: first with the store that
/// names its own source, then with the one that does not. `run` prints the
/// destination and how many values are released so far; `main` prints the total
/// at the end, which is every value the program made, once each.
fn stores(tag: &'static str, body: &str, stdout: &str) {
    let program = format!("{TOKENS}{body}\nfunc main(): i32 {{ run(true); run(false); println($\"{{tok_released()}}\"); return 0; }}\n");
    Case::new(tag, &program).linking("tokens.c", TOKENS_C).runs(stdout);
}

/// An arm that names the destination leaves the value where it is; the other
/// arm replaces it, and the old value is released once.
#[test]
fn should_keep_a_place_that_a_conditional_assigns_to_itself() {
    stores(
        "own-arm-local",
        r#"func run(own: bool): void {
    let e: Elem = elem(1);
    let u: Elem = elem(2);
    e = own ? e : u;
    println($"{e.n} {tok_released()}");
}"#,
        "1 0\n2 3\n4\n",
    );
    stores(
        "own-arm-element",
        r#"func run(own: bool): void {
    let a: Elem[2] = [elem(1), elem(2)];
    a[1] = own ? a[1] : elem(3);
    println($"{a[1].n} {tok_released()}");
}"#,
        "2 0\n3 3\n5\n",
    );
}

/// An arm that lends the destination writably can replace what it holds. What
/// is released afterwards is the value the arm left there, not the one from
/// before.
#[test]
fn should_release_the_value_an_arm_left_in_the_destination() {
    stores(
        "changed-destination",
        r#"func run(own: bool): void {
    let e: Elem = elem(1);
    e = own ? renew(borrow e) : elem(2);
    println($"{e.n} {tok_released()}");
}"#,
        "9 2\n2 4\n5\n",
    );
    stores(
        "changed-part",
        r#"func run(own: bool): void {
    let p: Pair = Pair { a: elem(1), b: elem(2) };
    p = own ? Pair { a: own ? renew(borrow p.b) : elem(3), b: elem(4) } : p;
    println($"{p.a.n} {p.b.n} {tok_released()}");
}"#,
        "9 4 3\n1 2 5\n7\n",
    );
}

/// The same for a whole array, named directly and through a pointer.
#[test]
fn should_keep_an_array_that_a_conditional_assigns_to_itself() {
    stores(
        "own-arm-array",
        r#"func run(own: bool): void {
    let a: Elem[2] = [elem(1), elem(2)];
    let b: Elem[2] = [elem(3), elem(4)];
    a = own ? a : b;
    println($"{a[0].n} {a[1].n} {tok_released()}");
}"#,
        "1 2 0\n3 4 6\n8\n",
    );
    stores(
        "own-arm-row",
        r#"func store(p: raw Rows, own: bool): void {
    unsafe { *(&(*p).r[1]) = own ? (*p).r[1] : [elem(5), elem(6)]; }
}
func run(own: bool): void {
    let w: Rows = Rows { r: [[elem(1), elem(2)], [elem(3), elem(4)]] };
    store(unsafe &w, own);
    println($"{w.r[1][0].n} {w.r[1][1].n} {tok_released()}");
}"#,
        "3 4 0\n5 6 6\n10\n",
    );
}

/// An arm that builds a new array in place replaces every old element, which is
/// released once: with elements that are chosen, called for or moved in, in a
/// struct field, in a row chosen at run time and in a generic body.
#[test]
fn should_release_the_old_elements_once_when_an_arm_builds_the_array() {
    stores(
        "built-elements",
        r#"func run(own: bool): void {
    let a: Elem[2] = [elem(1), elem(2)];
    let b: Elem[2] = [elem(3), elem(4)];
    let c: Elem = elem(5);
    let d: Elem = elem(6);
    a = own ? [own ? c : d, elem(7)] : b;
    println($"{a[0].n} {a[1].n} {tok_released()}");
}"#,
        "5 7 2\n3 4 9\n13\n",
    );
    stores(
        "built-rows",
        r#"func row(n: i32): Elem[2] { return [elem(n), elem(n + 1)]; }
func run(own: bool): void {
    let a: Elem[2][2] = [row(1), row(3)];
    let moved: Elem[2] = row(5);
    a = own ? [row(7), moved] : [row(9), [elem(11), own ? elem(12) : elem(13)]];
    println($"{a[0][0].n} {a[0][1].n} {a[1][0].n} {a[1][1].n} {tok_released()}");
}"#,
        "7 8 5 6 4\n9 10 11 13 12\n18\n",
    );
    stores(
        "built-fields",
        r#"func run(own: bool): void {
    let a: Pair[2] = [Pair { a: elem(1), b: elem(2) }, Pair { a: elem(3), b: elem(4) }];
    let b: Pair[2] = [Pair { a: elem(5), b: elem(6) }, Pair { a: elem(7), b: elem(8) }];
    a = own ? [Pair { a: own ? elem(9) : elem(10), b: elem(11) }, Pair { b: elem(12), a: elem(13) }] : b;
    println($"{a[0].a.n} {a[0].b.n} {a[1].a.n} {a[1].b.n} {tok_released()}");
}"#,
        "9 11 13 12 4\n5 6 7 8 16\n20\n",
    );
    stores(
        "built-slot",
        r#"func run(own: bool): void {
    let a: Elem[2][2] = [[elem(1), elem(2)], [elem(3), elem(4)]];
    let i: i32 = at(1);
    a[i] = own ? [own ? elem(5) : elem(6), elem(7)] : [elem(8), own ? elem(9) : elem(10)];
    println($"{a[0][0].n} {a[1][0].n} {a[1][1].n} {tok_released()}");
}"#,
        "1 5 7 2\n1 8 10 8\n12\n",
    );
    stores(
        "built-generic",
        r#"func pick<T>(take a: T, take b: T, take c: T, take d: T, take e: T, own: bool): T[2] {
    let both: T[2] = [a, b];
    both = own ? [own ? c : d, e] : both;
    return both;
}
func run(own: bool): void {
    let e: Elem[2] = pick<Elem>(elem(1), elem(2), elem(3), elem(4), elem(5), own);
    println($"{e[0].n} {e[1].n} {tok_released()}");
}"#,
        "3 5 3\n1 2 8\n10\n",
    );
}

/// Functions that take one owned value out of a struct literal and drop the
/// rest: in a chosen arm, returned, passed on, out of a nested literal, behind
/// `&&`, and into an element chosen at run time.
const LITERAL_FIELDS: &str = r#"struct Both<A> { x: A; y: A; }
struct Only<A> { x: A; }
struct Deep<A> { part: Both<A>; k: i32; }
func eat<T>(take v: T): bool { return true; }
func same<T>(take v: T): T { return v; }
func chosen<T>(take a: T, take b: T, take c: T, own: bool): T { let v: T = own ? Both<T> { x: a, y: b }.x : c; return v; }
func returned<T>(take a: T, take b: T, take c: T, own: bool): T { return own ? Both<T> { x: a, y: b }.y : c; }
func passed<T>(take a: T, take b: T, take c: T, own: bool): T { return same<T>(own ? Only<T> { x: a }.x : c); }
func nested<T>(take a: T, take b: T, take c: T, own: bool): T { let v: T = own ? Deep<T> { part: Both<T> { x: a, y: b }, k: 1 }.part.y : c; return v; }
func behind<T>(take a: T, take b: T, take c: T, own: bool): T { if (own && eat<T>(Both<T> { x: a, y: b }.x)) { return c; } return c; }
func slot<T>(take a: T, take b: T, take c: T, take d: T): T[2] { let r: T[2] = [c, d]; let i: i32 = at(1); r[i] = Both<T> { x: a, y: b }.y; return r; }
func run(own: bool): void {
    let a: Elem = chosen<Elem>(elem(1), elem(2), elem(3), own);
    println($"{a.n} {tok_released()}");
    let b: Elem = returned<Elem>(elem(1), elem(2), elem(3), own);
    println($"{b.n} {tok_released()}");
    let c: Elem = passed<Elem>(elem(1), elem(2), elem(3), own);
    println($"{c.n} {tok_released()}");
    let d: Elem = nested<Elem>(elem(1), elem(2), elem(3), own);
    println($"{d.n} {tok_released()}");
    let e: Elem = behind<Elem>(elem(1), elem(2), elem(3), own);
    println($"{e.n} {tok_released()}");
    let r: Elem[2] = slot<Elem>(elem(1), elem(2), elem(3), elem(4));
    println($"{r[0].n} {r[1].n} {tok_released()}");
}"#;

/// What [`LITERAL_FIELDS`] prints: every value is released once, those a
/// function drops when it returns and the others at the end of `run`.
const LITERAL_FIELDS_OUTPUT: &str = "1 2\n2 4\n1 6\n2 8\n3 10\n3 2 12\n3 21\n3 23\n3 25\n3 27\n3 29\n3 2 31\n38\n";

/// A struct literal owns what is moved into it. A field read straight from it
/// moves that field on, and the literal releases the others, once each: for a
/// type parameter and for a written type alike.
#[test]
fn should_move_one_field_out_of_a_struct_literal_and_release_the_others_once() {
    stores("literal-fields-generic", LITERAL_FIELDS, LITERAL_FIELDS_OUTPUT);
    let concrete = LITERAL_FIELDS
        .replace("<T>(", "(")
        .replace("<Elem>(", "(")
        .replace("<T>", "<Elem>")
        .replace(": T", ": Elem");
    assert!(!concrete.contains("<T>") && concrete.contains("func slot(take a: Elem"), "the program names its type:\n{concrete}");
    stores("literal-fields-concrete", &concrete, LITERAL_FIELDS_OUTPUT);
}

/// An array assigned to itself needs no copy, and C compilers reject one; an
/// array assigned to another is copied.
#[test]
fn should_copy_an_array_only_into_another_one() {
    stores(
        "own-array",
        r#"func run(own: bool): void {
    let a: i32[2] = [1, 2];
    let b: i32[2] = [3, 4];
    if (own) { a = a; } else { a = b; }
    println($"{a[0]} {a[1]}");
}"#,
        "1 2\n3 4\n0\n",
    );
}

/// A row stored into a volatile array is copied element by element.
#[test]
fn should_copy_a_row_into_a_volatile_array() {
    stores(
        "volatile-row",
        r#"volatile let v: i32[3][2] = [; [; 0]];
func run(own: bool): void {
    let row: i32[2] = [7, 8];
    if (own) { v = [row; [1, 9]]; } else { v = [[3, 4]; row]; }
    println($"{v[0][0]} {v[0][1]} {v[2][1]}");
}"#,
        "7 8 9\n3 4 8\n0\n",
    );
}

/// A row chosen at run time takes another array: the old row is released and
/// the new one moved in.
#[test]
fn should_move_an_array_into_a_row_chosen_at_run_time() {
    stores(
        "row-store",
        r#"func run(own: bool): void {
    let r: Elem[2][2] = [[elem(1), elem(2)], [elem(3), elem(4)]];
    let v: Elem[2] = [elem(5), elem(6)];
    let i: i32 = at(1);
    if (!own) { r[i] = v; }
    println($"{r[1][0].n} {r[1][1].n} {tok_released()}");
}"#,
        "3 4 0\n5 6 8\n12\n",
    );
    stores(
        "plain-row-store",
        r#"func run(own: bool): void {
    let r: i32[2][2] = [[1, 2], [3, 4]];
    let v: i32[2] = [5, 6];
    let i: i32 = at(1);
    if (own) { r[i] = r[i]; } else { r[i] = v; }
    println($"{r[1][0]} {r[1][1]}");
}"#,
        "3 4\n5 6\n0\n",
    );
}

/// An element chosen at run time takes another growable array: the old one's
/// elements and buffer are released, and the new one moves in.
#[test]
fn should_move_a_growable_array_into_an_element_chosen_at_run_time() {
    let tokens = TOKENS.replacen("import ", "import { Array, arrayNew, push } from std.mem;\nimport ", 1);
    let program = format!(
        "{tokens}{}",
        r#"
func fill(first: i32, count: i32): Array<Tok> {
    let a = arrayNew<Tok>();
    for (let i: i32 = 0; i < count; i += 1) { a.push(tok_new(first + i)); }
    return a;
}
func run(own: bool): void {
    let xs: Array<Tok>[2] = [fill(1, 3), fill(4, 1)];
    let i: i32 = at(1);
    if (!own) {
        let fresh: Array<Tok> = fill(5, 2);
        xs[i] = fresh;
        xs[i - 1] = fill(7, 4);
    }
    println($"{xs[0].count} {xs[1].count} {tok_released()}");
}
func main(): i32 { run(true); run(false); println($"{tok_released()}"); return 0; }
"#
    );
    Case::new("growable-element-store", &program).linking("tokens.c", TOKENS_C).runs("3 1 0\n4 2 8\n14\n");
}

/// A growable array in a generic body whose element is a fixed array releases
/// every value of every element, whatever the element's size: large ones go
/// through a helper that takes the whole array.
#[test]
fn should_release_a_growable_array_of_fixed_arrays_once() {
    let tokens = TOKENS.replacen("import ", "import { arrayNew, push } from std.mem;\nimport ", 1);
    let program = format!(
        "{tokens}{}",
        r#"
func keep<T>(take v: T, take w: T, take x: T): usize {
    let a = arrayNew<T>();
    a.push(v);
    a.push(w);
    a.push(x);
    return a.count;
}
func two(n: i32): Tok[2] { return [tok_new(n), tok_new(n + 1)]; }
func row(n: i32): Tok[13] {
    return [tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n), tok_new(n)];
}
func big(n: i32): Tok[5][13] { return [row(n), row(n), row(n), row(n), row(n)]; }
func main(): i32 {
    let small: usize = keep<Tok[2]>(two(1), two(3), two(5));
    println($"{small} {tok_released()}");
    let rows: usize = keep<Tok[2][2]>([two(1), two(3)], [two(1), two(3)], [two(1), two(3)]);
    println($"{rows} {tok_released()}");
    let large: usize = keep<Tok[5][13]>(big(1), big(2), big(3));
    println($"{large} {tok_released()}");
    println($"{keep<i32[3]>([1, 2, 3], [4, 5, 6], [7, 8, 9])}");
    return 0;
}
"#
    );
    Case::new("growable-of-arrays", &program).linking("tokens.c", TOKENS_C).runs("3 6\n3 18\n3 213\n3\n");
}

/// `T {}` stored over an owning fixed array releases what was there, once:
/// through a pointer, into an element chosen at run time, in a loop, from an arm
/// of a conditional, and as an element or a field of a literal or a result.
#[test]
fn should_release_the_array_that_the_zero_of_a_type_parameter_replaces() {
    let program = format!(
        "{TOKENS}{}",
        r#"
struct G<T> { v: T; n: i32; }
func mk(n: i32): Tok[2] { return [tok_new(n), tok_new(n)]; }
func eat<T>(take x: T): void { }
func element<T>(take u: T, take w: T): void { let xs: T[2] = [u, w]; xs[at(1)] = T {}; println($"{tok_released()}"); }
func pointer<T>(take u: T): void { let x: T = u; unsafe { let p: raw T = &x; *p = T {}; } println($"{tok_released()}"); }
func field<T>(take u: T): void { let g: G<T> = G<T> { v: u, n: 1 }; unsafe { let p: raw G<T> = &g; (*p).v = T {}; } println($"{tok_released()}"); }
func loops<T>(take u: T, take w: T): void {
    let xs: T[2] = [u, w];
    for (let i: i32 = 0; i < 4; i += 1) { xs[i % 2] = T {}; }
    println($"{tok_released()}");
}
func arm<T>(own: bool, take u: T, take w: T): void { let x: T = u; x = own ? T {} : w; println($"{tok_released()}"); }
func result<T>(): T { return T {}; }
func pair<T>(take u: T): T[2] { return [T {}, u]; }
func held<T>(): G<T> { return G<T> { v: T {}, n: 2 }; }
func main(): i32 {
    element<Tok[2]>(mk(1), mk(2));
    pointer<Tok[2]>(mk(3));
    field<Tok[2]>(mk(4));
    loops<Tok[2]>(mk(5), mk(6));
    arm<Tok[2]>(true, mk(7), mk(8));
    arm<Tok[2]>(false, mk(9), mk(10));
    eat<Tok[2]>(result<Tok[2]>());
    eat(pair<Tok[2]>(mk(11)));
    let g: G<Tok[2]> = held<Tok[2]>();
    println($"{tok_released()} {g.n}");
    return 0;
}
"#
    );
    Case::new("zero-over-array", &program).linking("tokens.c", TOKENS_C).runs("2\n6\n8\n12\n14\n18\n22 2\n");
}

/// A call whose result is a fixed array only at the instance fills an element
/// or a field of a literal: through a function value or by name, in a
/// declaration, a store, an argument, a result and an arm.
#[test]
fn should_fill_a_literal_from_calls_that_return_an_array_at_the_instance() {
    let program = format!(
        "{TOKENS}{}",
        r#"
struct G<T> { v: T; n: i32; }
func mk(n: i32): Tok[2] { return [tok_new(n), tok_new(n)]; }
func eat<T>(take x: T): void { }
func id<T>(take x: T): T { return x; }
func literals<T>(own: bool, take u: T, f: func(i32): T): void {
    let xs: T[2] = [f(1), id<T>(f(2))];
    xs = [f(3), f(4)];
    let g: G<T> = G<T> { v: f(5), n: 1 };
    g = G<T> { v: own ? f(6) : f(7), n: 2 };
    let ys: T[2] = [own ? f(8) : u, f(9)];
    eat<T[1]>([f(10)]);
    for (let i: i32 = 0; i < 2; i += 1) { eat<G<T>>(G<T> { v: f(11), n: i }); }
}
func rows<T>(f: func(i32): T): T[2] { return [f(12), f(13)]; }
func main(): i32 {
    literals<Tok[2]>(true, mk(0), mk);
    println($"{tok_released()}");
    literals<Tok[2]>(false, mk(0), mk);
    println($"{tok_released()}");
    eat(rows<Tok[2]>(mk));
    println($"{tok_released()}");
    let n: i32[2][3] = rows<i32[3]>((n: i32) => [n, n + 1, n + 2]);
    println($"{n[0][2]} {n[1][0]}");
    return 0;
}
"#
    );
    Case::new("array-calls-in-literals", &program).linking("tokens.c", TOKENS_C).runs("24\n46\n50\n14 13\n");
}

/// Two pointers may name one object, in the text or only at run time. The value
/// then stays; through different objects it moves.
#[test]
fn should_move_between_pointers_only_when_they_name_two_objects() {
    stores(
        "one-object-at-run-time",
        r#"func run(own: bool): void {
    let s: Elem = elem(1);
    let u: Elem = elem(2);
    unsafe { let p: raw Elem = &s; let q: raw Elem = own ? &s : &u; *p = *q; }
    println($"{s.n} {tok_released()}");
}"#,
        "1 0\n2 3\n4\n",
    );
    stores(
        "one-pointer",
        r#"func run(own: bool): void {
    let s: Elem = elem(1);
    let u: Elem = elem(2);
    unsafe { let p: raw Elem = &s; let q: raw Elem = &u; if (own) { *p = *p; } else { *p = *q; } }
    println($"{s.n} {tok_released()}");
}"#,
        "1 0\n2 3\n4\n",
    );
}

/// A field assigned to itself keeps its value; from another field it moves.
#[test]
fn should_move_a_field_only_from_another_one() {
    stores(
        "own-field",
        r#"func run(own: bool): void {
    let p: Pair = Pair { a: elem(1), b: elem(2) };
    if (own) { p.a = p.a; } else { p.a = p.b; }
    println($"{p.a.n} {tok_released()}");
}"#,
        "1 0\n2 3\n4\n",
    );
}

/// An arm may take the destination or another object through a pointer. Only
/// when it took the destination is the old value gone already; otherwise it is
/// still to be released.
#[test]
fn should_release_the_old_value_unless_an_arm_took_it() {
    stores(
        "taken-through-a-pointer",
        r#"func run(own: bool): void {
    let v: Elem = elem(1);
    let y: Elem = elem(2);
    let z: Elem = elem(3);
    unsafe { let p: raw Elem = &v; let q: raw Elem = &z; v = own ? (*p) : (*q); }
    println($"{v.n} {y.n} {tok_released()}");
}"#,
        "1 2 0\n3 2 4\n6\n",
    );
}

/// A quotient of two sizes builds under the strict warnings, which take one of
/// an array and another type for a mistake.
#[test]
fn should_divide_one_size_by_another() {
    Case::new(
        "size-quotient",
        r#"module m;
import { println } from std.io;
struct R { a: u32; b: u32; }
func count<T>(borrow x: T): usize { return sizeof(T) / sizeof(u8) + sizeof(T) / sizeof(T); }
func main(): i32 {
    let n: usize = sizeof(R[4]) / sizeof(u32);
    let words: usize = sizeof(raw u8) / sizeof(raw i32);
    let a: i32[3] = [1, 2, 3];
    println($"{n} {words} {sizeof(R[4]) / sizeof(R)} {count<i32[3]>(a)}");
    return 0;
}
"#,
    )
    .runs("8 1 4 13\n");
}

// ---------------------------------------------------------------------------
// Values a statement discards
// ---------------------------------------------------------------------------

/// A generic call as a statement whose result is a fixed array only at its
/// instance has a destination of its own, and the elements that own something
/// are released there, once. The type parameter of the calling body may have
/// the name of the called one's.
#[test]
fn should_discard_a_generic_call_whose_result_is_an_array_at_the_instance() {
    stores(
        "generic-array-discard",
        r#"func id<T>(take x: T): T { return x; }
func two<T>(a: T, b: T): T[2] { return [a, b]; }
func pair<T>(take a: T, take b: T): T[2] { return [a, b]; }
func grid<T>(a: T): T[2][3] { return [[a, a, a], [a, a, a]]; }
func both<T>(take v: T, w: i32[4]): void { id<i32[4]>(w); id<T>(v); }
func run(own: bool): void {
    let p: i32[4] = [1, 2, 3, 4];
    if (own) {
        pair<Elem>(elem(1), elem(2));
        id<Elem[2]>([elem(3), elem(4)]);
        both<Elem>(elem(5), p);
        both<Elem[2]>([elem(6), elem(7)], p);
    } else {
        id<i32[4]>(p);
        id(p);
        two<i32>(1, 2);
        two(3, 4);
        grid<bool>(true);
        both<i32[4]>(p, p);
    }
    println($"{p[0]} {tok_released()}");
}"#,
        "1 7\n1 7\n7\n",
    );
}

/// A lambda in a discarded conditional is a value with nothing to run: the
/// calls beside it still run, and only on the chosen path.
#[test]
fn should_discard_a_conditional_with_a_lambda_in_an_arm() {
    Case::new(
        "lambda-arm-discard",
        r#"module m;
import { println } from std.io;
func g(n: i32): func(i32): i32 { println($"g{n}"); return (z: i32) => z * 2; }
func f(c: bool, d: bool, e: bool): i32 {
    let p: func(i32): i32 = g(1);
    let q: func(i32): i32 = g(2);
    c ? (d ? p : (e ? (z: i32) => z + 1 : g(3))) : q;
    c ? (z: i32) => z + 7 : q;
    return p(3) + q(4);
}
func main(): i32 {
    println($"{f(true, false, true)}");
    println($"{f(true, false, false)}");
    println($"{f(false, false, false)}");
    return 0;
}
"#,
    )
    .runs("g1\ng2\n14\ng1\ng2\ng3\n14\ng1\ng2\n14\n");
}

// ---------------------------------------------------------------------------
// Line directives
// ---------------------------------------------------------------------------

/// The implicit return of a function belongs to its last statement's line, so
/// after the directive of the closing brace that line is named again.
#[test]
fn should_name_a_statements_line_again_after_a_closing_line() {
    let case = Case::new(
        "line-after-close",
        r#"module probe.line_attr;
import { println } from std.io;
func helper(): void {
    println("hi");
}
func main(): i32 {
    helper();
    return 0;
}
"#,
    );
    let c = case.emit("host", "text.c");
    let body = body_of(case.tag, &c, "static void cl_probe_line_attr_helper(void)");
    let lines: Vec<u32> = body.iter().copied().filter_map(directive).collect();
    assert_eq!(lines, [4, 5, 4], "the directives of the body:\n{}", body.join("\n"));
    let last = body.iter().rposition(|line| directive(line).is_some()).expect("a directive");
    assert_eq!(body.get(last + 1).map(|line| line.trim()), Some("return;"), "after the last directive:\n{}", body.join("\n"));
}

/// The branch of an `else if` belongs to its own line, not to the last statement
/// of the arm before it.
#[test]
fn should_name_the_line_of_an_else_if() {
    let program = "module m;\nlet n: i32 = 0;\nfunc f(k: i32): void {\n    if (k > 9) {\n        n = 1;\n    }\n    else if (k > 5) {\n        n = 2;\n    }\n}\nfunc main(): i32 { f(6); return n - 2; }\n";
    let case = Case::new("else-if-line", program);
    let c = case.emit("host", "text.c");
    assert!(c.contains("#line 7 \"main.clo\"\n    if ((k > 5)) {\n"), "{c}");
    case.runs("");
}

/// A statement on the line of a closing brace has its own directive after the
/// block's cleanup, although the brace named the same line.
#[test]
fn should_name_the_line_of_a_statement_that_shares_a_closing_braces_line() {
    let case = Case::new(
        "line-shared-with-close",
        r#"module m;
import { println } from std.io;
import { String, stringOf } from std.text;
func foo(): void { println("foo"); }
func main(): i32 {
    if (true) {
        let s: String = stringOf("abc");
        println(s);
    } foo();
    return 0;
}
"#,
    );
    let c = case.emit("host", "text.c");
    let body = body_of(case.tag, &c, "static i32 cl_m_main(void)");
    let shown = body.join("\n");
    let call = body.iter().position(|line| line.trim() == "cl_m_foo();").unwrap_or_else(|| panic!("no call of foo:\n{shown}"));
    assert_eq!(directive(body[call - 1]), Some(9), "directly before the call:\n{shown}");
    let release = body.iter().rposition(|line| line.contains("FreeString(s)")).unwrap_or_else(|| panic!("no cleanup of s:\n{shown}"));
    assert!(release < call - 1, "the block's cleanup comes before the directive:\n{shown}");
    case.runs("abc\nfoo\n");
}

// ---------------------------------------------------------------------------
// Controls for shapes that already build
// ---------------------------------------------------------------------------

/// A fixed-array literal in a module initializer is stored before a call takes
/// it or an index reads it.
#[test]
fn should_store_an_array_literal_a_module_initializer_passes_or_indexes() {
    Case::new(
        "initializer-literal",
        r#"module Probe.Main;
import { println } from std.io;
func sum3(xs: i32[3]): i32 { return xs[0] * 100 + xs[1] * 10 + xs[2]; }
let g: i32 = sum3([1, 2, 3]);
let h: i32 = [1, 2, 3][1];
func main(): i32 { println($"{g} {h}"); return 0; }
"#,
    )
    .runs("123 2\n");
}

/// A member or an element read from a struct literal builds with vbcc, and the
/// fields are evaluated in source order.
#[test]
fn should_read_a_member_of_a_struct_literal_on_every_compiler() {
    let member = Case::new(
        "literal-member",
        r#"module Probe.Main;
import { println } from std.io;
struct P { a: i32; b: i32; }
let counter: i32 = 0;
func next(): i32 { counter = counter + 1; return counter; }
func main(): i32 {
    let x: i32 = P { a: counter, b: next() }.a;
    println($"{x}");
    return 0;
}
"#,
    );
    member.runs("0\n");
    member.builds_with_vbcc();
    let element = Case::new(
        "literal-element",
        r#"module Probe.Main;
import { println } from std.io;
struct Inner { row: i32[2]; }
func main(): i32 {
    let x: i32 = Inner { row: [3, 4] }.row[0];
    println($"{x}");
    return 0;
}
"#,
    );
    element.runs("3\n");
    element.builds_with_vbcc();
}

/// A chain of 1,000 structs that only a `take` parameter uses has no zero
/// helper per level, so the C builds in time close to linear in its size.
#[test]
fn should_build_a_deep_struct_chain_within_its_limit() {
    let mut program = String::from("module m;\nimport { String } from std.text;\nstruct S0 { s: String; }\n");
    for level in 1..=1000 {
        program.push_str(&format!("struct S{level} {{ a: S{}; }}\n", level - 1));
    }
    program.push_str("func eat(take x: S1000): void { }\nfunc main(): i32 { return 0; }\n");
    let case = Case::new("deep-chain", &program);
    case.emit("host", "chain.c");
    case.build(
        "host GCC",
        Command::new("cc").args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-c", "-o", "chain.o", "chain.c"]),
        C_COMPILER_TIMEOUT,
    );
}

// ---------------------------------------------------------------------------
// Diagnostics the backend reports
// ---------------------------------------------------------------------------

/// The first file of the clashing program: two `ffi` names the unit already
/// uses, written in the opposite of their name order, and a generic function.
const CLASH_MAIN: &str = r#"module m;
ffi c {
    func cl_str(a: i32): i32;
    func EOF(a: i32): i32;
}
func pick<T>(v: T): i32 { return 1; }
func main(): i32 { return pick<i32>(2); }
"#;

/// The second file: a generic function of the same name as the first one's.
const CLASH_OTHER: &str = r#"module other;
func pick<T>(v: T): i32 { return 2; }
export func second(): i32 { return pick<i32>(3); }
"#;

const CLASH_HUMAN_FIRST: &str = "\
error E11101: duplicate declaration of 'EOF' in module 'm'
  --> main.clo:4:10
  help: the target's C headers define this name as a macro, so it cannot be bound with ffi; call it through a standard-library module or a runtime helper
";

const CLASH_HUMAN_REST: &str = "\
error E11101: duplicate declaration of 'cl_str' in module 'm'
  --> main.clo:3:10
  help: the compiler generates a C symbol of this name for this program (a generic instance or a generated helper), so a C function of this name cannot be bound
error E11101: duplicate declaration of 'pick' in module 'other'
  --> other.clo:2:6
  help: rename one declaration; generic instances share one symbol
";

const CLASH_JSON_FIRST: &str = r#"{"code":"E11101","severity":"error","message":"duplicate declaration of 'EOF' in module 'm'","help":"the target's C headers define this name as a macro, so it cannot be bound with ffi; call it through a standard-library module or a runtime helper","file":"main.clo","line":4,"column":10,"endLine":4,"endColumn":13}
"#;

const CLASH_JSON_REST: &str = r#"{"code":"E11101","severity":"error","message":"duplicate declaration of 'cl_str' in module 'm'","help":"the compiler generates a C symbol of this name for this program (a generic instance or a generated helper), so a C function of this name cannot be bound","file":"main.clo","line":3,"column":10,"endLine":3,"endColumn":16}
{"code":"E11101","severity":"error","message":"duplicate declaration of 'pick' in module 'other'","help":"rename one declaration; generic instances share one symbol","file":"other.clo","line":2,"column":6,"endLine":2,"endColumn":10}
"#;

/// The backend reports every clash of the program, in a fixed order and with
/// fixed text, as text and as JSON; `--max-errors=1` keeps the first. No form
/// writes a C file.
#[test]
fn should_report_every_name_clash_in_order_and_write_no_c() {
    let case = Case::of_modules("name-clashes", &[("main.clo", CLASH_MAIN), ("other.clo", CLASH_OTHER)]);
    let human = format!("{CLASH_HUMAN_FIRST}{CLASH_HUMAN_REST}");
    let json = format!("{CLASH_JSON_FIRST}{CLASH_JSON_REST}");
    let forms: [(&[&str], &str); 4] = [
        (&[], &human),
        (&["--diagnostics=json"], &json),
        (&["--max-errors=1"], CLASH_HUMAN_FIRST),
        (&["--diagnostics=json", "--max-errors=1"], CLASH_JSON_FIRST),
    ];
    for (form, expected) in forms {
        let mut args = vec!["--profile", "host", "-o", "clash.c"];
        args.extend(form);
        let output = case.clc(&args);
        assert_eq!(text(&output.stderr), expected, "{form:?}: standard error");
        assert_eq!(text(&output.stdout), "", "{form:?}: standard output");
        assert_eq!(output.status.code(), Some(1), "{form:?}: exit status");
        assert!(!case.scratch.path().join("clash.c").exists(), "{form:?}: a C file was written");
    }
}

/// Two modules may bind one C function when their prototypes agree in C. With
/// different types the second binding is an error that names the first's module.
#[test]
fn should_report_a_c_function_that_two_modules_bind_with_different_types() {
    let modules = |second: &'static str| {
        [
            ("main.clo", "module m;\nimport { fa } from a;\nimport { fb } from b;\nfunc main(): i32 { return fa() + fb() - 6; }\n"),
            ("a.clo", "module a;\nffi c { func triple(n: i32): i32; }\nexport func fa(): i32 { return triple(1); }\n"),
            ("b.clo", second),
        ]
    };
    let other = Case::of_modules("bound-twice", &modules("module b;\nffi c { func triple(n: u8): i32; }\nexport func fb(): i32 { return triple(1); }\n"));
    let output = other.clc(&["--profile", "host", "-o", "bound.c"]);
    let expected = "\
error E11101: duplicate declaration of 'triple' in module 'b'
  --> b.clo:2:14
  help: module 'a' binds this C function with another type; bind it once and call it through an exported function of that module
";
    assert_eq!(text(&output.stderr), expected);
    assert_eq!(output.status.code(), Some(1));
    Case::of_modules("bound-alike", &modules("module b;\nffi c { func triple(n: i32): i32; }\nexport func fb(): i32 { return triple(1); }\n"))
        .linking("triple.c", "#include <stdint.h>\nint32_t triple(int32_t n) { return 3 * n; }\n")
        .runs("");
    // Which scalars share a type is the profile's: a `bool` is an `int` on the
    // host and a `short` on the Amiga.
    let flags = Case::of_modules("bound-flags", &modules("module b;\nffi c { func triple(n: bool): i32; }\nexport func fb(): i32 { return triple(true); }\n"));
    assert_eq!(flags.clc(&["--profile", "host", "-o", "flags.c"]).status.code(), Some(0));
    assert_eq!(flags.clc(&["--profile", "hosted-amiga", "-o", "flags.c"]).status.code(), Some(1));
    // A file handle is a pointer on the host and a `long` on the Amiga.
    let files = |other: &str| {
        let a = "module a;\nimport { File } from std.io;\nffi c { func look(const f: File): i32; }\nexport func fa(f: File): i32 { return look(f); }\n";
        let b = format!("module b;\nffi c {{ func look(f: {other}): i32; }}\nexport func fb(f: {other}): i32 {{ unsafe {{ return look(f); }} }}\n");
        let case = Case::of_modules("bound-files", &[("main.clo", "module m;\nfunc main(): i32 { return 0; }\n"), ("a.clo", a), ("b.clo", &b)]);
        ["host", "hosted-amiga"].map(|profile| case.clc(&["--profile", profile, "-o", "files.c"]).status.code())
    };
    assert_eq!(files("raw u8"), [Some(0), Some(1)]);
    assert_eq!(files("i32"), [Some(1), Some(0)]);
    // An opaque handle, another module's handle and an untyped pointer are one
    // type in C.
    let main = "module m;\nimport { fa } from a;\nimport { fb } from b;\nimport { fc } from c;\nfunc main(): i32 { return fa() + fb() + fc(); }\n";
    let a = "module a;\nexport handle Foo freedBy fooFree;\nffi c { func fooNew(): Foo; func fooFree(take f: Foo): void; }\nexport func fa(): i32 { let f: Foo = fooNew(); return 0; }\n";
    let b = "module b;\nexport handle Bar freedBy fooFree;\nffi c { func fooNew(): Bar; func fooFree(take f: Bar): void; }\nexport func fb(): i32 { let f: Bar = fooNew(); return 0; }\n";
    let c = "module c;\nffi c { func fooNew(): raw u8; func fooFree(p: raw u8): void; }\nexport func fc(): i32 { unsafe { fooFree(fooNew()); } return 0; }\n";
    Case::of_modules("bound-as-handles", &[("main.clo", main), ("a.clo", a), ("b.clo", b), ("c.clo", c)])
        .linking("foo.c", "#include <stdlib.h>\nvoid *fooNew(void) { return malloc(4); }\nvoid fooFree(void *p) { free(p); }\n")
        .runs("");
}

/// The variable that lowers the printer's nesting bound in a debug build.
const FORCE_C_NESTING: &str = "CLORRAINE_FORCE_C_NESTING";

/// C nested deeper than the printer's bound stops the compiler with its
/// internal error, which names the function, and writes no file. The first
/// function of every unit is the prelude's `cl_str`.
#[test]
fn should_stop_at_the_nesting_bound_and_write_no_c() {
    let case = Case::new("nesting-bound", "module m;\nfunc main(): i32 { return 0; }\n");
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command.args(["--profile", "host", "-o", "bound.c"]).args(&case.sources).env(FORCE_C_NESTING, "1");
    let stopped = run_bounded(case.tag, &mut command, case.scratch.path(), COMPILER_TIMEOUT);
    let stderr = text(&stopped.stderr);
    assert!(
        stderr.contains("internal compiler error: C printer: nesting deeper than 1 levels in cl_str\n"),
        "standard error:\n{}",
        excerpt(&stderr)
    );
    assert_eq!(stopped.status.code(), Some(101), "exit status; stderr:\n{}", excerpt(&stderr));
    assert!(!case.scratch.path().join("bound.c").exists(), "a C file was written");
    case.emit("host", "bound.c");
}

/// A C library whose function returns a pointer to one of its functions.
const PICKED_FUNCTION_C: &str = "\
static int twice(int value) { return 2 * value; }
int (*pick(int which))(int);
int (*pick(int which))(int) { return which == 1 ? twice : 0; }
";

/// An enum crosses the boundary as its backing type, also under the name an
/// import gives it, as a parameter and as a result.
#[test]
fn should_pass_an_enum_named_by_an_import_alias_as_its_backing_type() {
    Case::of_modules(
        "ffi-aliased-enum",
        &[
            ("main.clo", "module m;\nimport { println } from std.io;\nimport { Color as Tint } from colors;\nffi lib { func mix(a: Tint, b: Tint): Tint; }\nfunc main(): i32 { println($\"{i32(mix(Tint.red, Tint.green))}\"); return 0; }\n"),
            ("colors.clo", "module colors;\nexport enum Color: u8 { red = 1, green = 2, blue = 3, }\n"),
        ],
    )
    .linking("mix.c", "#include <stdint.h>\nuint8_t mix(uint8_t a, uint8_t b) { return (uint8_t)(a + b); }\n")
    .runs("3\n");
}

/// A handle or struct keeps the name of its own type in an `ffi` prototype
/// when that name has a `_` or a `Q`, which the C type name escapes.
#[test]
fn should_name_an_escaped_handle_or_struct_in_an_ffi_prototype() {
    Case::new(
        "ffi-escaped-names",
        r#"module m;
import { println } from std.io;
export handle Queue freedBy queueFree;
handle Event_Port freedBy portFree;
struct My_Node { n: i32; next: raw u8; }
ffi lib {
    func queueNew(): Queue;
    func queueFree(take q: Queue): void;
    func portNew(borrow q: Queue): Event_Port;
    func portFree(take p: Event_Port): void;
    func nodeNew(n: i32): My_Node;
    func freed(): i32;
}
func use(): i32 {
    let q: Queue = queueNew();
    let p: Event_Port = portNew(q);
    let node: My_Node = nodeNew(4);
    return node.n;
}
func main(): i32 { println($"{use()} {freed()}"); return 0; }
"#,
    )
    .linking(
        "queue.c",
        "#include <stdint.h>\n#include <stdlib.h>\nstatic int32_t count;\nvoid *queueNew(void) { return malloc(4); }\nvoid queueFree(void *q) { if (q) { count++; free(q); } }\nvoid *portNew(void *q) { return q ? malloc(8) : 0; }\nvoid portFree(void *p) { if (p) { count++; free(p); } }\nint32_t freed(void) { return count; }\nstruct node { int32_t n; uint8_t *next; };\nstruct node nodeNew(int32_t n) { struct node made = { n, 0 }; return made; }\n",
    )
    .runs("4 2\n");
}

/// An `ffi` function that returns a function pointer has a prototype C can
/// read, and the pointer it returns can be called.
#[test]
fn should_declare_an_ffi_function_that_returns_a_function_pointer() {
    let case = Case::new(
        "returned-function-pointer",
        "module m;\nffi c { func pick(which: i32): func(i32): i32; }\n\
         func main(): i32 {\n    let chosen: func(i32): i32 = unsafe pick(1);\n    return chosen(21) - 42;\n}\n",
    )
    .linking("picked.c", PICKED_FUNCTION_C);
    assert!(case.emit("host", "picked-unit.c").contains("LONG (*pick(LONG))(LONG);\n"), "the prototype");
    case.runs_on_the_host("");
}

/// So does one that takes such a pointer: a parameter whose own type returns a
/// function pointer.
#[test]
fn should_declare_an_ffi_function_that_takes_a_function_returning_a_function_pointer() {
    let case = Case::new(
        "taken-function-pointer",
        "module m;\nffi c { func visit(f: func(func(i32): i32): func(i32): i32): void; }\nfunc main(): i32 { return 0; }\n",
    );
    let prototype = "void visit(LONG (*(*)(LONG (*)(LONG)))(LONG));\n";
    assert!(case.emit("host", "visit-unit.c").contains(prototype), "the prototype");
    case.runs("");
}
