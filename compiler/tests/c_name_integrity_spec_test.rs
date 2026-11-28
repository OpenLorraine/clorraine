//! Specification tests for C name integrity.
//!
//! Clorraine identifiers follow the Clorraine lexical rules, not C's. A name
//! that is legal in Clorraine can still be a C keyword (`int`, `restrict`,
//! `_Bool`), an identifier C reserves for the implementation (`__LINE__`,
//! `_Pragma`), or a name that the emitted translation unit's own headers and
//! runtime define or declare (`NULL`, `errno`, `memcpy`, `SysBase`,
//! `FreeString`). The backend must still write valid C99 for every such
//! program, and the program must print exactly what its source says on every
//! profile of the compile matrix: the host build, and `hosted-amiga` and
//! `hosted-amiga-13` under `vamos`, each with the strict warning flags. Some
//! cases also build the `hosted-amiga` unit with vbcc, the second m68k
//! toolchain.
//!
//! The same holds in every other position a source name reaches C. A struct
//! field or a closure-capture field spelled like a C keyword or a header name
//! builds and reads back exactly what was stored. An enum member is an
//! emitted constant, never a C macro, so an `<Enum>_<Member>` spelling that
//! equals a header macro, a local, or another enum's constant still builds
//! and prints the member's value. One enum case also builds with the release
//! line of the compile matrix, where a redefined macro is only a warning and
//! would silently change a value.
//!
//! Functions and generic instances share one C namespace with the symbols the
//! backend generates for itself. A user function is `cl_<module>_<name>` and a
//! generic instance is `cl_<function>__<typekey>`, while the per-type Box
//! allocation and drop helpers, the struct zero helpers, the lifted-lambda
//! specializations, and the fixed string helpers such as `cl_string_view`
//! carry the same `cl_` prefix. A program whose function, module name, or
//! generic instance spells the same symbol as a generated helper, or two of
//! whose instances spell the same symbol, still builds with one C definition
//! per symbol and prints exactly what its source says.
//!
//! Every fixture is a valid program. The front end must accept it with no
//! diagnostic at all, so a failure always comes from the emitted C or from the
//! program's output, never from a rejected source. A program of several files
//! keeps them in a fixture directory of its own, and every file is passed on
//! one compiler command line with the entry file first.
//!
//! Three guards pin behaviour that must not change: a name outside every
//! escape class keeps its exact source spelling and the emission stays
//! byte-identical, an `ffi` function used as a function value still calls the
//! real C symbol, and a function that collides with nothing keeps its ordinary
//! `cl_<module>_<name>` symbol.
//!
//! The m68k legs need `m68k-amigaos-gcc` and `vamos`, and the vbcc leg needs
//! `vc`. Each leg skips itself with a `skip:` note when its tools are absent,
//! so the host leg always runs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long one host program may run before its leg fails as a hang.
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// How many seconds `timeout` lets one `vamos` run take.
const VAMOS_TIMEOUT_SECS: &str = "120";

/// How many lines of a failing tool's output a failure message quotes.
const EXCERPT_LINES: usize = 40;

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
            "clc-cnames-{}-{tag}-{sequence}",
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

/// Path of one program in this suite's fixture directory.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/c_name_integrity")
        .join(name)
}

/// The files of a multi-file program in the fixture directory `dir`, in the
/// order given; the entry file comes first.
fn fixture_program(dir: &str, files: &[&str]) -> Vec<PathBuf> {
    files.iter().map(|file| fixture(&format!("{dir}/{file}"))).collect()
}

/// Decodes tool output as text, dropping the carriage returns `vamos` writes.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\r', "")
}

/// The first lines of a tool's output, enough to name the first error.
fn excerpt(output: &str) -> String {
    let lines: Vec<&str> = output.lines().collect();
    if lines.len() <= EXCERPT_LINES {
        return lines.join("\n");
    }
    format!(
        "{}\n... ({} more lines)",
        lines[..EXCERPT_LINES].join("\n"),
        lines.len() - EXCERPT_LINES
    )
}

/// True when `tool` names a file in one of the PATH directories.
fn tool_available(tool: &str) -> bool {
    match std::env::var_os("PATH") {
        Some(path) => std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()),
        None => false,
    }
}

/// A target profile of the compile matrix.
#[derive(Clone, Copy, Debug)]
enum Profile {
    Host,
    HostedAmiga,
    HostedAmiga13,
}

impl Profile {
    /// The spelling `clc --profile` accepts.
    fn name(self) -> &'static str {
        match self {
            Profile::Host => "host",
            Profile::HostedAmiga => "hosted-amiga",
            Profile::HostedAmiga13 => "hosted-amiga-13",
        }
    }
}

/// The line of the compile matrix a run leg builds the emitted C with.
#[derive(Clone, Copy, Debug)]
enum Build {
    /// The debug line: `-O0 -g` with the strict warnings as errors.
    Debug,
    /// The release line: `-O2`, unused sections collected, and stripped, with
    /// no `-Werror`, so a warning the debug line rejects reaches the program.
    Release,
}

impl Build {
    /// The optimization, warning, and link flags of this line; they follow
    /// `-std=c99` and the target flags.
    fn flags(self) -> &'static [&'static str] {
        match self {
            Build::Debug => &["-O0", "-g", "-Wall", "-Wextra", "-Werror"],
            Build::Release => &["-O2", "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections", "-s"],
        }
    }

    /// The suffix that keeps this line's files and leg names apart.
    fn suffix(self) -> &'static str {
        match self {
            Build::Debug => "",
            Build::Release => "-release",
        }
    }
}

/// One leg of the compile matrix a case is checked on.
#[derive(Clone, Copy, Debug)]
enum Leg {
    /// Build with the host C compiler under the strict flags, run, and compare.
    Host,
    /// Build `hosted-amiga` with m68k GCC and libnix 2.0, run under `vamos`.
    HostedAmiga,
    /// Build `hosted-amiga-13` with m68k GCC and libnix 1.3, run under `vamos`.
    HostedAmiga13,
    /// Build the `hosted-amiga` unit with vbcc; build-only.
    Vbcc,
    /// The host leg built with the release line.
    HostRelease,
    /// The `hosted-amiga` leg built with the release line.
    HostedAmigaRelease,
    /// The `hosted-amiga-13` leg built with the release line.
    HostedAmiga13Release,
}

/// The three profiles every run case builds and runs on.
const RUN_LEGS: &[Leg] = &[Leg::Host, Leg::HostedAmiga, Leg::HostedAmiga13];

/// The three run legs built with the release line instead of the debug line.
const RELEASE_RUN_LEGS: &[Leg] = &[Leg::HostRelease, Leg::HostedAmigaRelease, Leg::HostedAmiga13Release];

/// The three run legs plus the vbcc build of the `hosted-amiga` unit.
const RUN_AND_VBCC_LEGS: &[Leg] = &[Leg::Host, Leg::HostedAmiga, Leg::HostedAmiga13, Leg::Vbcc];

/// Emits one translation unit for `profile` from `sources` into `c_path`.
///
/// The first source is the entry; the rest follow in order, exactly as a
/// multi-file program is compiled. The front end must accept the program with
/// exit status 0 and print nothing; anything else fails the case here, before
/// any C compiler runs, so a rejected fixture is never mistaken for a backend
/// failure.
fn emit(tag: &str, profile: Profile, sources: &[PathBuf], c_path: &Path) {
    assert!(!sources.is_empty(), "{tag}: no source file");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile.name(), "-o"])
        .arg(c_path)
        .args(sources)
        .output()
        .expect("failed to spawn the compiler binary");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{tag}: the front end rejected the fixture on {}; stderr:\n{}",
        profile.name(),
        text(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{tag}: the fixture must compile with zero diagnostics on {}; stderr:\n{}",
        profile.name(),
        text(&output.stderr)
    );
}

/// Emits `sources` for `profile` into `c_path` and returns the unit's bytes.
fn emit_bytes(tag: &str, profile: Profile, sources: &[PathBuf], c_path: &Path) -> Vec<u8> {
    emit(tag, profile, sources, c_path);
    std::fs::read(c_path)
        .unwrap_or_else(|err| panic!("{tag}: cannot read {}: {err}", c_path.display()))
}

/// Checks one finished run: exit status 0 and exactly the expected stdout.
fn check_run(leg: &str, code: Option<i32>, stdout: &str, stderr: &str, expected: &str) -> Result<(), String> {
    if stdout != expected {
        return Err(format!(
            "{leg}: wrong output: expected {expected:?}, got {stdout:?}; exit {code:?}; stderr:\n{}",
            excerpt(stderr)
        ));
    }
    if code != Some(0) {
        return Err(format!(
            "{leg}: expected exit status 0, got {code:?}; stderr:\n{}",
            excerpt(stderr)
        ));
    }
    Ok(())
}

/// Runs a built host program in `dir` and stops it if it outlives the limit.
fn run_bounded(program: &Path, dir: &Path) -> Result<Output, String> {
    let mut child = Command::new(program)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("host: cannot run the program: {err}"))?;
    let deadline = Instant::now() + RUN_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("host: the program did not finish within {RUN_TIMEOUT:?}"));
            }
            Err(err) => return Err(format!("host: cannot wait for the program: {err}")),
        }
    }
    child
        .wait_with_output()
        .map_err(|err| format!("host: cannot collect the program output: {err}"))
}

/// The host leg: emit, build with `cc -std=c99` and the flags of `build`
/// (`-O0 -g -Wall -Wextra -Werror` for the debug line), run, and compare
/// stdout and the exit status.
fn host_leg(
    scratch: &ScratchDir,
    tag: &str,
    build: Build,
    sources: &[PathBuf],
    expected: &str,
) -> Result<(), String> {
    let leg = format!("host{}", build.suffix());
    let c_path = scratch.path().join(format!("{leg}.c"));
    emit(tag, Profile::Host, sources, &c_path);
    let program = scratch.path().join(format!("{leg}-program"));
    let built = Command::new("cc")
        .arg("-std=c99")
        .args(build.flags())
        .arg("-o")
        .arg(&program)
        .arg(&c_path)
        .output()
        .expect("failed to spawn the host C compiler");
    if !built.status.success() {
        return Err(format!(
            "{leg}: the C compiler rejected the emitted C:\n{}",
            excerpt(&text(&built.stderr))
        ));
    }
    let run = run_bounded(&program, scratch.path())?;
    check_run(&leg, run.status.code(), &text(&run.stdout), &text(&run.stderr), expected)
}

/// An m68k leg: emit for `profile`, build with the `build` line of the
/// compile matrix and the given libnix runtime, run under a bounded `vamos`
/// in the program's directory, and compare stdout and the exit status.
fn m68k_leg(
    scratch: &ScratchDir,
    tag: &str,
    profile: Profile,
    crt: &str,
    build: Build,
    sources: &[PathBuf],
    expected: &str,
) -> Result<(), String> {
    let leg = format!("{}{}", profile.name(), build.suffix());
    let c_path = scratch.path().join(format!("{leg}.c"));
    emit(tag, profile, sources, &c_path);
    let binary = scratch.path().join(format!("{leg}-program"));
    let built = Command::new("m68k-amigaos-gcc")
        .arg("-std=c99")
        .arg(format!("-mcrt={crt}"))
        .args(["-m68000", "-fwrapv"])
        .args(build.flags())
        .arg("-o")
        .arg(&binary)
        .arg(&c_path)
        .args(["-lamiga", "-lm"])
        .output()
        .expect("failed to spawn m68k-amigaos-gcc");
    if !built.status.success() {
        return Err(format!(
            "{leg}: m68k-amigaos-gcc rejected the emitted C:\n{}",
            excerpt(&text(&built.stderr))
        ));
    }
    let run = Command::new("timeout")
        .arg(VAMOS_TIMEOUT_SECS)
        .arg("vamos")
        .arg(&binary)
        .current_dir(scratch.path())
        .stdin(Stdio::null())
        .output()
        .expect("failed to spawn vamos");
    check_run(&leg, run.status.code(), &text(&run.stdout), &text(&run.stderr), expected)
}

/// The vbcc leg: emit for `hosted-amiga` and build it with the vbcc line of
/// the compile matrix. Only the exit status counts, because the NDK headers
/// carry vbcc warnings of their own. vbcc sometimes reports `No config file!`
/// on its first run in a fresh container; that failure is retried once.
fn vbcc_leg(scratch: &ScratchDir, tag: &str, sources: &[PathBuf]) -> Result<(), String> {
    let c_path = scratch.path().join("vbcc.c");
    emit(tag, Profile::HostedAmiga, sources, &c_path);
    let binary = scratch.path().join("vbcc-program");
    let attempt = || {
        Command::new("vc")
            .args([
                "+aos68k",
                "-c99",
                "-O2",
                "-cpu=68000",
                "-I/opt/amiga/m68k-amigaos/ndk-include",
                "-o",
            ])
            .arg(&binary)
            .arg(&c_path)
            .args(["-lamiga", "-lmieee"])
            .current_dir(scratch.path())
            .stdin(Stdio::null())
            .output()
            .expect("failed to spawn vc")
    };
    let combined = |output: &Output| format!("{}{}", text(&output.stdout), text(&output.stderr));
    let mut built = attempt();
    if !built.status.success() && combined(&built).contains("No config file!") {
        built = attempt();
    }
    if built.status.success() {
        return Ok(());
    }
    Err(format!(
        "vbcc: vc rejected the emitted hosted-amiga C:\n{}",
        excerpt(&combined(&built))
    ))
}

/// Checks `sources` on every leg in `legs` and returns one message per
/// failing leg.
///
/// A run leg must build with its line of the compile matrix, exit 0, and
/// print exactly `expected`; the vbcc leg must build. The m68k legs skip with
/// a `skip:` note when `m68k-amigaos-gcc` or `vamos` is absent, and the vbcc
/// leg when `vc` is absent. Every leg runs even after an earlier one fails, so
/// the result names every leg the case breaks on.
fn leg_failures(tag: &str, sources: &[PathBuf], expected: &str, legs: &[Leg]) -> Vec<String> {
    let scratch = ScratchDir::new(tag);
    let m68k = tool_available("m68k-amigaos-gcc") && tool_available("vamos");
    let vbcc = tool_available("vc");
    let mut failures = Vec::new();
    for &leg in legs {
        let outcome = match leg {
            Leg::Host => host_leg(&scratch, tag, Build::Debug, sources, expected),
            Leg::HostRelease => host_leg(&scratch, tag, Build::Release, sources, expected),
            Leg::HostedAmiga
            | Leg::HostedAmiga13
            | Leg::HostedAmigaRelease
            | Leg::HostedAmiga13Release
                if !m68k =>
            {
                eprintln!("skip: {tag}: m68k-amigaos-gcc or vamos is absent; the {leg:?} leg did not run");
                Ok(())
            }
            Leg::HostedAmiga => {
                m68k_leg(&scratch, tag, Profile::HostedAmiga, "nix20", Build::Debug, sources, expected)
            }
            Leg::HostedAmiga13 => {
                m68k_leg(&scratch, tag, Profile::HostedAmiga13, "nix13", Build::Debug, sources, expected)
            }
            Leg::HostedAmigaRelease => {
                m68k_leg(&scratch, tag, Profile::HostedAmiga, "nix20", Build::Release, sources, expected)
            }
            Leg::HostedAmiga13Release => {
                m68k_leg(&scratch, tag, Profile::HostedAmiga13, "nix13", Build::Release, sources, expected)
            }
            Leg::Vbcc if !vbcc => {
                eprintln!("skip: {tag}: vc is absent; the vbcc leg did not run");
                Ok(())
            }
            Leg::Vbcc => vbcc_leg(&scratch, tag, sources),
        };
        if let Err(message) = outcome {
            failures.push(message);
        }
    }
    failures
}

/// Checks `sources` on every leg in `legs`, as `leg_failures` does, and fails
/// with every failing leg.
fn assert_legs(tag: &str, sources: &[PathBuf], expected: &str, legs: &[Leg]) {
    let failures = leg_failures(tag, sources, expected, legs);
    assert!(
        failures.is_empty(),
        "{tag}: {} of {} legs failed:\n\n{}",
        failures.len(),
        legs.len(),
        failures.join("\n\n")
    );
}

/// The identifier tokens of a C text: maximal runs of letters, digits, and
/// `_` that do not start with a digit.
fn identifier_tokens(c: &str) -> HashSet<&str> {
    c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .filter(|token| token.chars().next().is_some_and(|first| !first.is_ascii_digit()))
        .collect()
}

/// The names of the macros a C text defines: the identifier after `define`
/// on every `#define` directive line, whatever the spacing around the `#`.
fn defined_macros(c: &str) -> Vec<&str> {
    c.lines()
        .filter_map(|line| {
            let directive = line.trim_start().strip_prefix('#')?.trim_start();
            let rest = directive.strip_prefix("define")?;
            if !rest.starts_with(|ch: char| ch == ' ' || ch == '\t') {
                return None;
            }
            let rest = rest.trim_start();
            let end = rest
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                .unwrap_or(rest.len());
            Some(&rest[..end])
        })
        .collect()
}

/// Emits `sources` for every profile and returns one message per `#define`
/// that turns an enum member into a C macro: a macro named exactly like a
/// header macro in `header_macros`, which redefines that header macro, or a
/// macro whose name starts with an enum constant spelling in `constants`,
/// under any suffix.
fn enum_macro_failures(tag: &str, sources: &[PathBuf], header_macros: &[&str], constants: &[&str]) -> Vec<String> {
    let mut failures = Vec::new();
    for profile in [Profile::Host, Profile::HostedAmiga, Profile::HostedAmiga13] {
        let leg = format!("{tag}-emit-{}", profile.name());
        let scratch = ScratchDir::new(&leg);
        let c_path = scratch.path().join("out.c");
        let bytes = emit_bytes(&leg, profile, sources, &c_path);
        let c = String::from_utf8_lossy(&bytes);
        for name in defined_macros(&c) {
            if header_macros.contains(&name) {
                failures.push(format!(
                    "{}: the emitted C redefines the header macro `{name}` for an enum member",
                    profile.name()
                ));
            }
            if let Some(constant) = constants.iter().find(|constant| name.starts_with(**constant)) {
                failures.push(format!(
                    "{}: the emitted C writes the enum constant `{constant}` as the C macro `{name}`",
                    profile.name()
                ));
            }
        }
    }
    failures
}

// ---------------------------------------------------------------------------
// Names that C reserves or that the emitted unit already declares
// ---------------------------------------------------------------------------

/// Locals spelled like C keywords (`int`, `char`, `restrict`, `inline`,
/// `union`, `_Bool`, ...) and a function `register` with a parameter `auto`
/// are ordinary Clorraine names; the program sums them and prints 121.
#[test]
fn should_build_and_run_on_every_leg_when_locals_are_named_after_c_keywords() {
    assert_legs(
        "keywords",
        &[fixture("keywords_as_names.clo")],
        "121\n",
        RUN_AND_VBCC_LEGS,
    );
}

/// Locals spelled like C library and NDK macros, typedefs, and globals
/// (`NULL`, `EOF`, `errno`, `stdout`, `INT_MAX`, `MEMF_CHIP`, `BYTE`, `APTR`,
/// `ULONG`, `SysBase`, `IntuitionBase`, ...) print their sum, 120.
#[test]
fn should_build_and_run_on_every_leg_when_locals_are_named_after_header_macros_and_globals() {
    assert_legs(
        "header-names",
        &[fixture("header_macro_names.clo")],
        "120\n",
        RUN_AND_VBCC_LEGS,
    );
}

/// Locals spelled like identifiers C reserves for the implementation
/// (`__LINE__`, `__func__`, `__STDC__`, `_Pragma`, `__chip`, `_Complex`,
/// `_Imaginary`) print their sum, 28.
#[test]
fn should_build_and_run_on_every_leg_when_locals_use_c_reserved_identifiers() {
    assert_legs(
        "reserved",
        &[fixture("reserved_identifiers.clo")],
        "28\n",
        RUN_AND_VBCC_LEGS,
    );
}

/// Locals named `memcpy`, `memset`, and `strlen` sit in the same function as
/// an array copy and a copy of a struct that holds the array; the copies keep
/// their values and the program prints 13.
#[test]
fn should_copy_arrays_and_structs_when_locals_are_named_after_memory_routines() {
    assert_legs(
        "memory-names",
        &[fixture("memory_routine_names.clo")],
        "13\n",
        RUN_LEGS,
    );
}

/// Locals named after Amiga structure fields, host macros, the libnix runtime,
/// and the `Close` and `FreeString` deleters sit in a function that creates an
/// owned `String` and drops it; the program prints 28.
#[test]
fn should_create_and_drop_a_string_when_locals_are_named_after_runtime_symbols() {
    assert_legs(
        "runtime-names",
        &[fixture("runtime_symbol_names.clo")],
        "28\n",
        RUN_LEGS,
    );
}

/// Parameters named `EOF`, `restrict`, and `errno`, and a capture-less lambda
/// parameter named `TRUE`, carry their arguments; the program prints `6 5`.
#[test]
fn should_pass_arguments_when_parameters_are_named_after_c_macros_and_qualifiers() {
    assert_legs(
        "parameter-names",
        &[fixture("parameter_and_lambda_names.clo")],
        "6 5\n",
        RUN_LEGS,
    );
}

// ---------------------------------------------------------------------------
// Struct fields, closure captures, and enum constants
// ---------------------------------------------------------------------------

/// Struct fields named `long`, `int`, `EOF`, `errno`, `restrict`,
/// `detailPen`, and `int_0` are built in literals, copied, held in
/// module-level values, and read back field by field, and `long` is read once
/// more through a `raw` pointer; the program prints `3 21 2`.
#[test]
fn should_read_back_every_field_on_every_leg_when_struct_fields_are_named_after_c_keywords_and_header_names() {
    assert_legs(
        "field-names",
        &[fixture("field_names.clo")],
        "3 21 2\n",
        RUN_LEGS,
    );
}

/// A lambda captures locals `int` and `EOF` by value and is invoked in place,
/// after a lambda that captures `restrict` by `borrow` writes through it; the
/// program prints 12.
#[test]
fn should_run_the_closure_on_every_leg_when_captured_bindings_are_named_after_c_keywords_and_macros() {
    assert_legs(
        "capture-names",
        &[fixture("capture_names.clo")],
        "12\n",
        RUN_LEGS,
    );
}

/// Enums `INT` and `MEMF` give the constant spellings `INT_MIN`, `INT_MAX`,
/// `MEMF_PUBLIC`, and `MEMF_CHIP`, which are C and NDK header macros, and the
/// same function has locals `INT_MAX` and `MEMF_CHIP`. The program prints
/// `1 1 7 8`, and no emission writes an enum member as a C macro.
#[test]
fn should_print_member_values_without_c_macros_when_enum_constants_are_spelled_like_header_macros() {
    let tag = "enum-macros";
    let sources = [fixture("enum_macro_names.clo")];
    let mut failures = leg_failures(tag, &sources, "1 1 7 8\n", RUN_LEGS);
    failures.extend(enum_macro_failures(
        tag,
        &sources,
        &["INT_MAX", "MEMF_CHIP"],
        &["INT_MIN", "INT_MAX", "MEMF_PUBLIC", "MEMF_CHIP"],
    ));
    assert!(
        failures.is_empty(),
        "{tag}: {} checks failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

/// The constant spelling of `Color.Red` equals the local `Color_Red`, and
/// `A_B.C` and `A.B_C` share the spelling `A_B_C`; the debug build prints
/// `7 0 0 1`.
#[test]
fn should_print_member_values_on_every_leg_when_enum_constant_spellings_match_a_local_or_each_other() {
    assert_legs(
        "enum-spellings",
        &[fixture("enum_constant_spellings.clo")],
        "7 0 0 1\n",
        RUN_LEGS,
    );
}

/// The same program built with the release line, which does not turn a
/// redefined macro into an error, still prints `7 0 0 1`.
#[test]
fn should_print_member_values_in_the_release_build_when_enum_constant_spellings_match_a_local_or_each_other() {
    assert_legs(
        "enum-spellings-release",
        &[fixture("enum_constant_spellings.clo")],
        "7 0 0 1\n",
        RELEASE_RUN_LEGS,
    );
}

// ---------------------------------------------------------------------------
// Function symbols, generic instances, and generated helpers
// ---------------------------------------------------------------------------

/// The instance `get<Point>` of the entry module and the exported function
/// `_Point` of module `get` both spell `cl_get__Point`; the program prints the
/// instance's result field and the function's result, `1 102`.
#[test]
fn should_build_and_run_on_every_leg_when_a_generic_instance_spells_an_imported_underscored_function() {
    assert_legs(
        "instance-meets-underscored-function",
        &fixture_program("generic_key_meets_underscored_function", &["main.clo", "get.clo"]),
        "1 102\n",
        RUN_LEGS,
    );
}

/// The instance `get<Point>` and the function `Point` of module `get_`,
/// imported as `viaGet`, both spell `cl_get__Point`; the program prints
/// `1 102`.
#[test]
fn should_build_and_run_on_every_leg_when_a_generic_instance_spells_a_function_of_a_trailing_underscore_module() {
    assert_legs(
        "instance-meets-trailing-underscore-module",
        &fixture_program("generic_key_meets_trailing_underscore_module", &["main.clo", "get_.clo"]),
        "1 102\n",
        RUN_LEGS,
    );
}

/// The function `alloc__i32` of module `box` spells `cl_box_alloc__i32`, the
/// allocation helper of the program's `Box<i32>`; the box's value read back
/// through `boxWith` and the function's result print `41 2`.
#[test]
fn should_build_and_run_on_every_leg_when_a_module_function_spells_the_box_allocation_helper() {
    assert_legs(
        "function-meets-box-helper",
        &fixture_program("module_function_meets_box_helper", &["main.clo", "box.clo"]),
        "41 2\n",
        RUN_LEGS,
    );
}

/// The function `ClRec` of module `zero` spells `cl_zero_ClRec`, the zero
/// helper of the struct `Rec`; a `Rec` holding 1 is moved to a second binding
/// and then taken by a function, and the program prints the call's result and
/// the moved value's field, `5 1`.
#[test]
fn should_build_and_run_on_every_leg_when_a_module_function_spells_a_struct_zero_helper() {
    assert_legs(
        "function-meets-zero-helper",
        &fixture_program("module_function_meets_zero_helper", &["main.clo", "zero.clo"]),
        "5 1\n",
        RUN_LEGS,
    );
}

/// The instance `box_alloc<i32>` spells `cl_box_alloc__i32`, the allocation
/// helper of the program's `Box<i32>`; the instance's result and the box's
/// value print `7 8`.
#[test]
fn should_build_and_run_on_every_leg_when_a_generic_instance_spells_the_box_allocation_helper() {
    assert_legs(
        "instance-meets-box-helper",
        &[fixture("generic_function_meets_box_helper.clo")],
        "7 8\n",
        RUN_LEGS,
    );
}

/// The program's only lambda sits in the generic `wrap<T>`, so its
/// specialization for `wrap<i32>` is spelled like the instance `lambda_0<i32>`
/// of a user generic, `cl_lambda_0__i32`; the program prints `lambda_0(9)`,
/// which is 9.
#[test]
fn should_build_and_run_on_every_leg_when_a_generic_instance_spells_a_lifted_lambda_specialization() {
    assert_legs(
        "instance-meets-lambda",
        &[fixture("generic_function_meets_lambda_specialization.clo")],
        "9\n",
        RUN_LEGS,
    );
}

/// The instance `get<Holder<i32>>` and the instance `get__Holder<i32>` of a
/// second generic both spell `cl_get__Holder__i32`; the two calls return 1 and
/// 2, and the program prints `1 2`.
#[test]
fn should_build_and_run_on_every_leg_when_two_generic_instances_spell_the_same_symbol() {
    assert_legs(
        "instances-share-a-spelling",
        &[fixture("generic_instances_share_a_spelling.clo")],
        "1 2\n",
        RUN_LEGS,
    );
}

/// The function `view` of module `string` spells `cl_string_view`, one of
/// the emitter's fixed string helpers; the program prints `string.view(1)`,
/// which is 2.
#[test]
fn should_build_and_run_on_every_leg_when_a_module_function_spells_a_fixed_string_helper() {
    assert_legs(
        "function-meets-string-helper",
        &fixture_program("module_function_meets_string_helper", &["main.clo", "string.clo"]),
        "2\n",
        RUN_LEGS,
    );
}

// ---------------------------------------------------------------------------
// Behaviour that must not change
// ---------------------------------------------------------------------------

/// Locals `count` and `bufferSize`, a parameter `width`, and a struct field
/// `height` are in no escape class, so each keeps its exact source spelling in
/// the emitted C and gains no suffix. Emitting the same file twice with the
/// same profile and flags gives byte-identical C.
#[test]
fn should_keep_source_spelling_and_identical_bytes_when_no_name_needs_escaping() {
    let sources = [fixture("plain_names.clo")];
    for profile in [Profile::Host, Profile::HostedAmiga] {
        let tag = format!("plain-{}", profile.name());
        let scratch = ScratchDir::new(&tag);
        let c_path = scratch.path().join("out.c");
        let first = emit_bytes(&tag, profile, &sources, &c_path);
        let second = emit_bytes(&tag, profile, &sources, &c_path);
        assert!(
            first == second,
            "{tag}: two emissions of the same file with the same profile and flags differ"
        );
        let c = String::from_utf8_lossy(&first);
        let tokens = identifier_tokens(&c);
        for name in ["count", "bufferSize", "width", "height"] {
            assert!(
                tokens.contains(name),
                "{tag}: the emitted C does not keep the source name `{name}` as an identifier"
            );
            let suffixed = format!("{name}_0");
            assert!(
                !c.contains(&suffixed),
                "{tag}: the emitted C renames the plain name `{name}` to `{suffixed}`"
            );
        }
    }
}

/// An `ffi` function bound to a function value keeps its literal C symbol, so
/// calling the value calls the C library's `abs` and prints 5.
#[test]
fn should_call_the_c_symbol_when_an_ffi_function_is_used_as_a_function_value() {
    assert_legs(
        "ffi-value",
        &[fixture("ffi_function_value.clo")],
        "5\n",
        &[Leg::Host],
    );
}

/// The non-generic `helper` of module `Main` collides with nothing, so every
/// profile names it `cl_Main_helper` as a whole identifier and gives it no
/// other spelling that starts with that symbol.
#[test]
fn should_keep_the_module_function_symbol_when_a_function_collides_with_nothing() {
    let sources = [fixture("plain_function_symbol.clo")];
    for profile in [Profile::Host, Profile::HostedAmiga, Profile::HostedAmiga13] {
        let tag = format!("plain-function-{}", profile.name());
        let scratch = ScratchDir::new(&tag);
        let c_path = scratch.path().join("out.c");
        let bytes = emit_bytes(&tag, profile, &sources, &c_path);
        let c = String::from_utf8_lossy(&bytes);
        let tokens = identifier_tokens(&c);
        assert!(
            tokens.contains("cl_Main_helper"),
            "{tag}: the emitted C does not name the function `helper` `cl_Main_helper`"
        );
        let mut renamed: Vec<&str> = tokens
            .iter()
            .copied()
            .filter(|token| *token != "cl_Main_helper" && token.starts_with("cl_Main_helper"))
            .collect();
        renamed.sort_unstable();
        assert!(
            renamed.is_empty(),
            "{tag}: the emitted C gives the function `helper` another spelling: {renamed:?}"
        );
    }
}
