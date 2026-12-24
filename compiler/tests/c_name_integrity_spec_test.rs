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
//! The emitted C also carries `#line` directives, so the C compiler's
//! diagnostics and debug information name real lines. After the first `#line`
//! of a unit, every top-level function, struct, and file-scope object of the
//! program is preceded by a directive that names its own declaration, and on
//! `hosted-amiga` each runtime file appended after the program starts with
//! `#line 1` naming that file, so an error in the appended runtime names the
//! runtime file instead of the last Clorraine line.
//!
//! The `clorraine` driver keeps a user's absolute paths out of the C it
//! builds. It names each source that lies inside its working folder by its
//! path relative to that folder, with `/` separators, so a `#line` names
//! `main.clo` or `sub/lib.clo` and the same project gives the same bytes
//! whether the command line spells the path absolute or relative; a source
//! outside the folder keeps the spelling it was given. `clc` itself keeps each
//! path exactly as its command line spells it. These cases write their
//! projects into an absolute scratch folder, and the driver cases skip with a
//! `skip:` note when the host C compiler `cc` is absent.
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

/// How many unmapped top-level items a line-mapping failure lists by name.
const LISTED_ITEMS: usize = 20;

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

/// The SDK image's configuration for `+aos68k`, the compile matrix's vbcc
/// line, given by its path: named this way it is always read, while `vc`'s own
/// lookup for the bare name misses it at random with `No config file!`.
const VBCC_CONFIG: &str = "/opt/amiga/bin/aos68k";

/// The vbcc leg: emit for `hosted-amiga` and build it with the vbcc line of
/// the compile matrix, naming the image's configuration when it exists. Only
/// the exit status counts, because the NDK headers carry vbcc warnings of
/// their own.
fn vbcc_leg(scratch: &ScratchDir, tag: &str, sources: &[PathBuf]) -> Result<(), String> {
    let c_path = scratch.path().join("vbcc.c");
    emit(tag, Profile::HostedAmiga, sources, &c_path);
    let binary = scratch.path().join("vbcc-program");
    let config = if Path::new(VBCC_CONFIG).is_file() {
        format!("+{VBCC_CONFIG}")
    } else {
        "+aos68k".to_owned()
    };
    let attempt = || {
        Command::new("vc")
            .arg(&config)
            .args([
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
    let built = attempt();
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

/// The runtime files `hosted-amiga` appends after the program, in order; each
/// lives under `compiler/runtime/` and is named so by its `#line 1`.
const HOSTED_AMIGA_SUFFIX: &[&str] = &[
    "shim_hosted_amiga_20.c",
    "shim_hosted_amiga_optional.c",
    "shim_hosted_amiga_optional_ui.c",
    "shim_hosted_amiga_optional_services.c",
    "shim_hosted_amiga_optional_net.c",
    "picasso96.h",
    "shim_hosted_amiga_optional_rtg.c",
];

/// The prefix of the `#line` directive that starts an appended runtime file.
const RUNTIME_DIRECTIVE_PREFIX: &str = "#line 1 \"compiler/runtime/";

/// The first line of the runtime file `file` under `compiler/runtime/`.
fn runtime_first_line(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join(file);
    let content = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    content.lines().next().unwrap_or_default().to_owned()
}

/// `text` written as a C string literal, quotes included: `\` and `"` are
/// escaped with a backslash, and any other byte outside printable ASCII is a
/// three-digit octal escape.
fn c_string_literal(text: &str) -> String {
    let mut literal = String::from("\"");
    for byte in text.bytes() {
        match byte {
            b'\\' => literal.push_str("\\\\"),
            b'"' => literal.push_str("\\\""),
            0x20..=0x7e => literal.push(byte as char),
            _ => literal.push_str(&format!("\\{byte:03o}")),
        }
    }
    literal.push('"');
    literal
}

/// True when `line` is a `#line` directive, whatever the spacing around `#`.
fn is_line_directive(line: &str) -> bool {
    line.trim_start()
        .strip_prefix('#')
        .map(str::trim_start)
        .and_then(|rest| rest.strip_prefix("line"))
        .is_some_and(|rest| rest.starts_with([' ', '\t']))
}

/// The kinds of top-level item the line-mapping rule covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemKind {
    /// A function definition: a declarator ending in `)` followed by a body.
    Function,
    /// A struct definition `struct Name { ... }` that is not part of a typedef.
    Struct,
    /// A file-scope object definition, with or without an initializer.
    Object,
}

/// One top-level item of an emitted C unit.
#[derive(Debug)]
struct Item {
    /// What the item defines.
    kind: ItemKind,
    /// Zero-based index of the line the item starts on.
    line: usize,
    /// The item's text before its body or its terminating `;`, without
    /// comments and with whitespace collapsed to single spaces.
    header: String,
}

impl Item {
    /// The declared name of a function definition: the identifier just before
    /// the first `(` of its header.
    fn declarator_name(&self) -> &str {
        let before = self.header.split('(').next().unwrap_or_default().trim_end();
        let start = before
            .rfind(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .map_or(0, |index| index + 1);
        &before[start..]
    }
}

/// What the scanner learns about one line of an emitted C unit.
#[derive(Debug, Default)]
struct LineFacts {
    /// True when the line is a preprocessor directive or the continuation of
    /// one.
    directive: bool,
    /// The line's C text with comments removed and the contents of string and
    /// character literals blanked, so braces inside them are not counted.
    code: String,
}

/// An emitted C unit split into per-line facts and its top-level items.
struct ScannedUnit {
    lines: Vec<LineFacts>,
    items: Vec<Item>,
}

/// Removes comments from one line and blanks literal contents, carrying an
/// open `/* ... */` comment across lines in `in_comment`.
fn strip_line(line: &str, in_comment: &mut bool) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut code = String::new();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();
        if *in_comment {
            if ch == '*' && next == Some('/') {
                *in_comment = false;
                code.push(' ');
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        match ch {
            '/' if next == Some('*') => {
                *in_comment = true;
                index += 2;
            }
            '/' if next == Some('/') => break,
            '"' | '\'' => {
                code.push(ch);
                index += 1;
                while index < chars.len() && chars[index] != ch {
                    index += if chars[index] == '\\' { 2 } else { 1 };
                }
                code.push(ch);
                index += 1;
            }
            _ => {
                code.push(ch);
                index += 1;
            }
        }
    }
    code
}

/// Classifies the header of a top-level construct that opens a `{` at file
/// scope; `None` for a typedef, an enum, a union, or anything else the rule
/// does not cover.
fn classify_braced(header: &str) -> Option<ItemKind> {
    let tokens: Vec<&str> = header.split_whitespace().collect();
    if tokens.first() == Some(&"typedef") {
        None
    } else if header.contains('=') {
        Some(ItemKind::Object)
    } else if header.ends_with(')') {
        Some(ItemKind::Function)
    } else if tokens.len() == 2 && tokens[0] == "struct" {
        Some(ItemKind::Struct)
    } else {
        None
    }
}

/// Classifies a file-scope declaration that ends in `;` without a body;
/// `None` for a typedef, an `extern` declaration, a prototype (or any other
/// declarator ending in `)`), and a forward `struct`, `union`, or `enum`
/// declaration.
fn classify_declaration(header: &str) -> Option<ItemKind> {
    let tokens: Vec<&str> = header.split_whitespace().collect();
    match tokens.first() {
        None | Some(&"typedef") | Some(&"extern") => None,
        Some(_) if header.contains('=') => Some(ItemKind::Object),
        Some(_) if header.ends_with(')') => None,
        Some(first) if tokens.len() == 2 && ["struct", "union", "enum"].contains(first) => None,
        Some(_) => Some(ItemKind::Object),
    }
}

/// Scans an emitted C unit for its top-level items.
///
/// The scanner is deliberately small and conservative. Preprocessor lines
/// (and their `\` continuations) are skipped, comments are removed, and
/// literal contents are blanked. Outside every brace, it gathers each
/// construct up to its body's `{` or its terminating `;`. A construct with a
/// body is a function definition when its header ends in `)`, a struct
/// definition when it is exactly `struct Name`, and an object definition when
/// its header holds `=`; a construct without a body is an object definition
/// unless it is a typedef, an `extern` declaration, a prototype, or a forward
/// declaration. A function body ends at its closing `}`; any other braced
/// construct ends at the `;` after its closing brace.
fn scan_c(c: &str) -> ScannedUnit {
    let mut lines = Vec::new();
    let mut in_comment = false;
    let mut continues_directive = false;
    for line in c.lines() {
        if continues_directive || (!in_comment && line.trim_start().starts_with('#')) {
            continues_directive = line.ends_with('\\');
            // A comment opened on a directive line still hides the lines after.
            strip_line(line, &mut in_comment);
            lines.push(LineFacts { directive: true, code: String::new() });
            continue;
        }
        let code = strip_line(line, &mut in_comment);
        lines.push(LineFacts { directive: false, code });
    }

    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut chunk = String::new();
    let mut chunk_line = 0usize;
    // Set when the construct being gathered has opened its body: `Some(true)`
    // for a function, which ends at its closing brace, and `Some(false)` for
    // anything else, which ends at the following `;`.
    let mut opened: Option<bool> = None;
    for (index, facts) in lines.iter().enumerate() {
        for ch in facts.code.chars() {
            match ch {
                '{' => {
                    if depth == 0 && opened.is_none() {
                        let header = chunk.split_whitespace().collect::<Vec<_>>().join(" ");
                        let kind = classify_braced(&header);
                        if let Some(kind) = kind {
                            items.push(Item { kind, line: chunk_line, header });
                        }
                        opened = Some(kind == Some(ItemKind::Function));
                    }
                    depth += 1;
                }
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && opened == Some(true) {
                        opened = None;
                        chunk.clear();
                    }
                }
                ';' if depth == 0 => {
                    if opened.is_none() {
                        let header = chunk.split_whitespace().collect::<Vec<_>>().join(" ");
                        if let Some(kind) = classify_declaration(&header) {
                            items.push(Item { kind, line: chunk_line, header });
                        }
                    }
                    opened = None;
                    chunk.clear();
                }
                _ if depth == 0 && opened.is_none() => {
                    if chunk.trim().is_empty() && !ch.is_whitespace() {
                        chunk.clear();
                        chunk_line = index;
                    }
                    chunk.push(ch);
                }
                _ => {}
            }
        }
        if depth == 0 && opened.is_none() {
            chunk.push(' ');
        }
    }
    ScannedUnit { lines, items }
}

impl ScannedUnit {
    /// Index of the nearest line before `line` that holds a directive or C
    /// text; blank lines and comment-only lines are passed over.
    fn preceding_significant(&self, line: usize) -> Option<usize> {
        (0..line)
            .rev()
            .find(|&index| self.lines[index].directive || !self.lines[index].code.trim().is_empty())
    }

    /// The zero-based line range the line-mapping rule covers: after the first
    /// `#line` directive and before the first `#line 1` that names a runtime
    /// file, or the end of the unit when there is none.
    fn mapped_region(&self, text: &[&str]) -> (usize, usize) {
        let directive = |index: &usize| self.lines[*index].directive;
        let start = (0..text.len())
            .filter(directive)
            .find(|&index| is_line_directive(text[index]))
            .unwrap_or(text.len());
        let end = (0..text.len())
            .filter(directive)
            .find(|&index| text[index].trim_start().starts_with(RUNTIME_DIRECTIVE_PREFIX))
            .unwrap_or(text.len());
        (start, end)
    }

    /// The items whose first line lies inside the mapped region.
    fn mapped_items(&self, text: &[&str]) -> Vec<&Item> {
        let (start, end) = self.mapped_region(text);
        self.items.iter().filter(|item| item.line > start && item.line < end).collect()
    }
}

/// The function definitions among `items` that `matches` selects; a failure
/// when there is not exactly one.
fn single_function<'a>(
    items: &[&'a Item],
    what: &str,
    matches: impl Fn(&Item) -> bool,
) -> Result<&'a Item, String> {
    let found: Vec<&Item> = items
        .iter()
        .copied()
        .filter(|item| item.kind == ItemKind::Function && matches(*item))
        .collect();
    match found.as_slice() {
        [item] => Ok(*item),
        _ => Err(format!(
            "expected one definition of {what} in the mapped region, found {}: {:?}",
            found.len(),
            found.iter().map(|item| &item.header).collect::<Vec<_>>()
        )),
    }
}

/// Checks that `item` is immediately preceded, ignoring blank lines and
/// comments, by exactly the directive `expected`.
fn check_directive(unit: &ScannedUnit, text: &[&str], what: &str, item: &Item, expected: &str) -> Result<(), String> {
    let found = unit.preceding_significant(item.line).map(|index| text[index].trim());
    if found == Some(expected) {
        return Ok(());
    }
    Err(format!(
        "{what} (`{}`, emitted line {}) must follow `{expected}`, but follows {found:?}",
        item.header,
        item.line + 1
    ))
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

/// The modules `way.point.end`, `way_point.end` and `way.point_end` spell one
/// path in C, and the function `end_first` of `way.point` spells `first` of the
/// first of them. Each keeps its own functions, private function, counter,
/// text and initializer: the program prints what every module answers.
#[test]
fn should_build_and_run_on_every_leg_when_the_paths_of_modules_spell_one_name() {
    assert_legs(
        "modules-spell-one-path",
        &fixture_program("modules_spell_one_path", &["main.clo", "dotted.clo", "joined.clo", "last.clo", "meets.clo"]),
        "1 2 3 4\n11 12 21 31 22\nmodule 1 module 2 module 3\n1 2 3\n",
        RUN_LEGS,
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

// ---------------------------------------------------------------------------
// Line mapping of top-level items and the appended runtime
// ---------------------------------------------------------------------------

/// On `hosted-amiga`, every top-level function, struct, and file-scope object
/// after the unit's first `#line` and before its first runtime `#line 1` is
/// immediately preceded, ignoring blank lines and comments, by a `#line`.
/// In `line_mapping.clo`, `twice` is declared on line 5, `thrice` on line 9,
/// `main` on line 13, and the lambda taking `liftedArg` sits on line 15; so
/// `cl_Lines_twice`, `cl_Lines_thrice`, `cl_Lines_main`, the entry stub
/// `int main(void)`, and the lambda's lifted function follow exactly
/// `#line 5`, `#line 9`, `#line 13`, `#line 13`, and `#line 15` naming that
/// file as it was given to the compiler.
#[test]
fn should_precede_every_top_level_item_with_a_line_directive_naming_its_declaration_when_emitting_hosted_amiga() {
    let tag = "line-items";
    let source = fixture("line_mapping.clo");
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("out.c");
    let bytes = emit_bytes(tag, Profile::HostedAmiga, &[source.clone()], &c_path);
    let c = String::from_utf8_lossy(&bytes);
    let text: Vec<&str> = c.lines().collect();
    let unit = scan_c(&c);
    let items = unit.mapped_items(&text);
    let mut failures = Vec::new();
    let root = c_string_literal(source.to_str().expect("a UTF-8 fixture path"));
    let expectations: [(&str, &dyn Fn(&Item) -> bool, u32); 5] = [
        ("the entry stub `int main(void)`", &|item: &Item| item.declarator_name() == "main", 13),
        ("the function `twice`", &|item: &Item| item.declarator_name() == "cl_Lines_twice", 5),
        ("the function `thrice`", &|item: &Item| item.declarator_name() == "cl_Lines_thrice", 9),
        ("the function `main`", &|item: &Item| item.declarator_name() == "cl_Lines_main", 13),
        (
            "the lifted lambda taking `liftedArg`",
            &|item: &Item| identifier_tokens(&item.header).contains("liftedArg"),
            15,
        ),
    ];
    for (what, matches, line) in expectations {
        let expected = format!("#line {line} {root}");
        let outcome = single_function(&items, what, matches)
            .and_then(|item| check_directive(&unit, &text, what, item, &expected));
        if let Err(message) = outcome {
            failures.push(message);
        }
    }
    let unmapped: Vec<String> = items
        .iter()
        .filter_map(|item| {
            let found = unit.preceding_significant(item.line).map(|index| text[index]);
            (!found.is_some_and(is_line_directive)).then(|| {
                format!(
                    "the {:?} `{}` (emitted line {}) follows {found:?}, not a `#line` directive",
                    item.kind,
                    item.header,
                    item.line + 1
                )
            })
        })
        .collect();
    let total = failures.len() + unmapped.len();
    failures.extend(unmapped.iter().take(LISTED_ITEMS).cloned());
    if unmapped.len() > LISTED_ITEMS {
        failures.push(format!("... and {} more unmapped items", unmapped.len() - LISTED_ITEMS));
    }
    assert!(
        failures.is_empty(),
        "{tag}: {total} line-mapping checks failed:\n\n{}",
        failures.join("\n\n")
    );
}

/// On `hosted-amiga`, the runtime appended after the program starts with
/// `#line 1 "compiler/runtime/shim_hosted_amiga_20.c"`, the first runtime
/// directive of the unit, which comes after the entry stub. Each file of the
/// suffix then has its own `#line 1 "compiler/runtime/<file>"`, in the order
/// the files are appended, and the line after each directive is that file's
/// first line.
#[test]
fn should_start_each_appended_runtime_file_with_its_own_line_directive_when_emitting_hosted_amiga() {
    let tag = "line-suffix";
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("out.c");
    let bytes = emit_bytes(tag, Profile::HostedAmiga, &[fixture("line_mapping.clo")], &c_path);
    let c = String::from_utf8_lossy(&bytes);
    let text: Vec<&str> = c.lines().collect();
    let unit = scan_c(&c);
    let mut failures = Vec::new();
    let stub: Vec<usize> = unit
        .items
        .iter()
        .filter(|item| item.kind == ItemKind::Function && item.declarator_name() == "main")
        .map(|item| item.line)
        .collect();
    let program_end = match stub.as_slice() {
        [line] => *line,
        _ => {
            failures.push(format!("expected one entry stub `int main(void)`, found {}", stub.len()));
            0
        }
    };
    let first_suffix = format!("{RUNTIME_DIRECTIVE_PREFIX}{}\"", HOSTED_AMIGA_SUFFIX[0]);
    match text.iter().position(|line| line.starts_with(RUNTIME_DIRECTIVE_PREFIX)) {
        None => failures.push(format!("the unit has no runtime directive; expected `{first_suffix}`")),
        Some(index) => {
            if text[index].trim_end() != first_suffix {
                failures.push(format!(
                    "the first runtime directive is `{}` (emitted line {}), not `{first_suffix}`",
                    text[index],
                    index + 1
                ));
            }
            if index < program_end {
                failures.push(format!(
                    "the first runtime directive (emitted line {}) comes before the entry stub (emitted line {})",
                    index + 1,
                    program_end + 1
                ));
            }
        }
    }
    let mut from = program_end;
    for file in HOSTED_AMIGA_SUFFIX {
        let directive = format!("{RUNTIME_DIRECTIVE_PREFIX}{file}\"");
        let Some(offset) = text[from..].iter().position(|line| line.trim_end() == directive) else {
            failures.push(format!(
                "no `{directive}` after emitted line {}, where the previous suffix file starts",
                from + 1
            ));
            continue;
        };
        let at = from + offset;
        let first = runtime_first_line(file);
        let next = text.get(at + 1).copied();
        if next != Some(first.as_str()) {
            failures.push(format!(
                "`{directive}` (emitted line {}) is followed by {next:?}, not the first line of {file}, {first:?}",
                at + 1
            ));
        }
        from = at + 1;
    }
    assert!(
        failures.is_empty(),
        "{tag}: {} suffix checks failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

/// An invalid C line, `int cl_bad = ;`, appended at the end of a
/// `hosted-amiga` unit sits inside the last appended runtime file, so when
/// m68k GCC compiles the unit, its error names
/// `compiler/runtime/shim_hosted_amiga_optional_rtg.c`, never a `.clo` file.
/// The unit itself builds cleanly on every leg of this suite, so every error
/// comes from the appended line. Skips with a `skip:` note when
/// `m68k-amigaos-gcc` is absent.
#[test]
fn should_name_the_last_runtime_file_in_the_error_when_m68k_gcc_rejects_a_line_appended_to_a_hosted_amiga_unit() {
    let tag = "line-runtime-error";
    if !tool_available("m68k-amigaos-gcc") {
        eprintln!("skip: {tag}: m68k-amigaos-gcc is absent; the case did not run");
        return;
    }
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("out.c");
    let bytes = emit_bytes(tag, Profile::HostedAmiga, &[fixture("line_mapping.clo")], &c_path);
    let mut c = String::from_utf8_lossy(&bytes).into_owned();
    if !c.ends_with('\n') {
        c.push('\n');
    }
    c.push_str("int cl_bad = ;\n");
    let bad_path = scratch.path().join("bad.c");
    std::fs::write(&bad_path, &c).unwrap_or_else(|err| panic!("{tag}: cannot write {}: {err}", bad_path.display()));
    let built = Command::new("m68k-amigaos-gcc")
        .args(["-std=c99", "-mcrt=nix20", "-m68000", "-fwrapv", "-c", "-o"])
        .arg(scratch.path().join("bad.o"))
        .arg(&bad_path)
        .current_dir(scratch.path())
        .output()
        .expect("failed to spawn m68k-amigaos-gcc");
    let stderr = text(&built.stderr);
    assert!(
        !built.status.success(),
        "{tag}: m68k-amigaos-gcc accepted the unit with `int cl_bad = ;` appended; stderr:\n{}",
        excerpt(&stderr)
    );
    let errors: Vec<&str> = stderr.lines().filter(|line| line.contains(": error: ")).collect();
    assert!(
        !errors.is_empty(),
        "{tag}: m68k-amigaos-gcc failed without an error diagnostic; stderr:\n{}",
        excerpt(&stderr)
    );
    let expected = format!("compiler/runtime/{}:", HOSTED_AMIGA_SUFFIX[HOSTED_AMIGA_SUFFIX.len() - 1]);
    let misplaced: Vec<&str> = errors
        .iter()
        .copied()
        .filter(|line| {
            let location = &line[..line.find(": error: ").unwrap_or(0)];
            !location.starts_with(&expected) || location.contains(".clo")
        })
        .collect();
    assert!(
        misplaced.is_empty(),
        "{tag}: the error for the appended line must name `{expected}`, but these errors name another file:\n{}",
        misplaced.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Source paths the `clorraine` driver passes to the compiler
// ---------------------------------------------------------------------------

/// The entry file of a one-file driver project; it prints one line.
const DRIVER_MAIN_SOURCE: &str = r#"module paths.app;

import { println } from std.io;

func main(): i32 {
    println("paths");
    return 0;
}
"#;

/// The entry file of a driver project split across the working folder and a
/// folder beside it: it calls `inside` from `sub/lib.clo` and `outside` from
/// `other/x.clo`, and prints `1 2`.
const DRIVER_SPLIT_MAIN_SOURCE: &str = r#"module paths.app;

import { println } from std.io;
import { inside } from paths.lib;
import { outside } from other.x;

func main(): i32 {
    let a: i32 = inside();
    let b: i32 = outside();
    println($"{a} {b}");
    return 0;
}
"#;

/// The module of the split project that lies inside the working folder.
const DRIVER_INSIDE_SOURCE: &str = r#"module paths.lib;

export func inside(): i32 {
    return 1;
}
"#;

/// The module of the split project that lies outside the working folder.
const DRIVER_OUTSIDE_SOURCE: &str = r#"module other.x;

export func outside(): i32 {
    return 2;
}
"#;

/// True when the host C compiler that `clorraine build -p host` runs is on
/// PATH; otherwise prints a `skip:` note so the case does not run.
fn host_cc_available(tag: &str) -> bool {
    if tool_available("cc") {
        return true;
    }
    eprintln!("skip: {tag}: the host C compiler `cc` is absent; the case did not run");
    false
}

/// The canonical absolute path of a scratch directory, so every path built on
/// it spells the driver's working folder exactly as the system reports it.
fn absolute_root(scratch: &ScratchDir) -> PathBuf {
    std::fs::canonicalize(scratch.path())
        .unwrap_or_else(|err| panic!("cannot resolve {}: {err}", scratch.path().display()))
}

/// Writes `source` to `relative` under `root`, creating its folders, and
/// returns the file's path.
fn write_source(root: &Path, relative: &str, source: &str) -> PathBuf {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", parent.display()));
    }
    std::fs::write(&path, source).unwrap_or_else(|err| panic!("cannot write {}: {err}", path.display()));
    path
}

/// A scratch path as the text a command line carries.
fn path_text(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 scratch path")
}

/// Runs `clorraine build -p host` on `sources` with `project` as the driver's
/// working folder and returns the bytes of the C it wrote.
///
/// The build must exit 0. The C is read from
/// `build/clorraine/<stem>/host/<stem>.c` under `project`, where `<stem>` is
/// the first source's file stem.
fn driver_build_host(tag: &str, project: &Path, sources: &[&str]) -> Vec<u8> {
    assert!(!sources.is_empty(), "{tag}: no source file");
    let output = Command::new(env!("CARGO_BIN_EXE_clorraine"))
        .args(["build", "-p", "host"])
        .args(sources)
        .current_dir(project)
        .stdin(Stdio::null())
        .output()
        .expect("failed to spawn the clorraine driver");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{tag}: `clorraine build -p host {}` failed; stdout:\n{}\nstderr:\n{}",
        sources.join(" "),
        excerpt(&text(&output.stdout)),
        excerpt(&text(&output.stderr))
    );
    let stem = Path::new(sources[0])
        .file_stem()
        .and_then(|stem| stem.to_str())
        .expect("a first source with a UTF-8 file stem");
    let c_path = project
        .join("build")
        .join("clorraine")
        .join(stem)
        .join("host")
        .join(format!("{stem}.c"));
    std::fs::read(&c_path)
        .unwrap_or_else(|err| panic!("{tag}: cannot read the driver's C at {}: {err}", c_path.display()))
}

/// The file operand of every `#line` directive in `c`, as written: a C string
/// literal with its quotes and escapes. A directive without a file operand
/// contributes nothing.
fn line_directive_files(c: &str) -> Vec<&str> {
    c.lines()
        .filter(|line| is_line_directive(line))
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("line")?;
            let file = rest.trim_start().trim_start_matches(|ch: char| ch.is_ascii_digit()).trim();
            file.starts_with('"').then_some(file)
        })
        .collect()
}

/// The distinct `#line` file operands of `c`, sorted, for a failure message.
fn distinct_line_files(c: &str) -> Vec<&str> {
    let mut files = line_directive_files(c);
    files.sort_unstable();
    files.dedup();
    files
}

/// One message per spelling of `path` that `c` holds: the raw text, and the
/// escaped text a C string literal carries when that differs. Each message
/// names the first emitted line that holds the spelling.
fn path_leaks(c: &str, path: &str) -> Vec<String> {
    let literal = c_string_literal(path);
    let escaped = &literal[1..literal.len() - 1];
    let mut spellings = vec![path];
    if escaped != path {
        spellings.push(escaped);
    }
    spellings
        .into_iter()
        .filter_map(|spelling| {
            let (index, line) = c.lines().enumerate().find(|(_, line)| line.contains(spelling))?;
            Some(format!(
                "the emitted C holds the absolute path `{spelling}` on emitted line {}: {line:?}",
                index + 1
            ))
        })
        .collect()
}

/// Built as `clorraine build -p host <abs>/proj/main.clo` from the working
/// folder `<abs>/proj`, the entry file lies inside that folder, so the C the
/// driver writes names it `main.clo` in a `#line` directive and holds the
/// absolute scratch root `<abs>` nowhere.
#[test]
fn should_name_the_entry_file_relative_to_the_working_folder_when_the_driver_is_given_its_absolute_path() {
    let tag = "driver-absolute-entry";
    if !host_cc_available(tag) {
        return;
    }
    let scratch = ScratchDir::new(tag);
    let root = absolute_root(&scratch);
    let project = root.join("proj");
    let main = write_source(&project, "main.clo", DRIVER_MAIN_SOURCE);
    let bytes = driver_build_host(tag, &project, &[path_text(&main)]);
    let c = String::from_utf8_lossy(&bytes);
    let mut failures = Vec::new();
    let expected = c_string_literal("main.clo");
    if !line_directive_files(&c).contains(&expected.as_str()) {
        failures.push(format!(
            "no `#line` directive names {expected}; the directives name {:?}",
            distinct_line_files(&c)
        ));
    }
    failures.extend(path_leaks(&c, path_text(&root)));
    assert!(
        failures.is_empty(),
        "{tag}: {} path checks failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

/// The same one-file project built from `<abs>/proj` once as
/// `clorraine build -p host <abs>/proj/main.clo` and once as
/// `clorraine build -p host main.clo` gives byte-identical C, so the spelling
/// of an inside path on the command line never reaches the unit.
#[test]
fn should_write_identical_c_when_the_driver_is_given_the_absolute_or_the_relative_entry_path() {
    let tag = "driver-identical-c";
    if !host_cc_available(tag) {
        return;
    }
    let scratch = ScratchDir::new(tag);
    let root = absolute_root(&scratch);
    let project = root.join("proj");
    let main = write_source(&project, "main.clo", DRIVER_MAIN_SOURCE);
    let absolute = driver_build_host(tag, &project, &[path_text(&main)]);
    let artifacts = project.join("build");
    std::fs::remove_dir_all(&artifacts)
        .unwrap_or_else(|err| panic!("{tag}: cannot remove {}: {err}", artifacts.display()));
    let relative = driver_build_host(tag, &project, &["main.clo"]);
    if absolute == relative {
        return;
    }
    let absolute_text = String::from_utf8_lossy(&absolute);
    let relative_text = String::from_utf8_lossy(&relative);
    let mut absolute_lines = absolute_text.lines();
    let mut relative_lines = relative_text.lines();
    let mut line = 1;
    let difference = loop {
        match (absolute_lines.next(), relative_lines.next()) {
            (Some(left), Some(right)) if left == right => line += 1,
            (left, right) => break (left, right),
        }
    };
    panic!(
        "{tag}: the C for the absolute and the relative entry path differs; first at emitted line {line}: \
         absolute {:?}, relative {:?}",
        difference.0, difference.1
    );
}

/// From the working folder `<abs>/proj`, `main.clo` imports from `sub/lib.clo`,
/// inside the folder, and from `<abs>/other/x.clo`, outside it. Built as
/// `clorraine build -p host` with all three absolute paths, the C names the
/// inside files `main.clo` and `sub/lib.clo` in its `#line` directives, with a
/// `/` separator, and names the outside file `<abs>/other/x.clo`, the spelling
/// it was given; the working folder `<abs>/proj` appears nowhere.
#[test]
fn should_name_inside_sources_relative_and_keep_outside_sources_as_given_when_the_driver_builds_a_split_project() {
    let tag = "driver-split-project";
    if !host_cc_available(tag) {
        return;
    }
    let scratch = ScratchDir::new(tag);
    let root = absolute_root(&scratch);
    let project = root.join("proj");
    let main = write_source(&project, "main.clo", DRIVER_SPLIT_MAIN_SOURCE);
    let lib = write_source(&project, "sub/lib.clo", DRIVER_INSIDE_SOURCE);
    let outside = write_source(&root, "other/x.clo", DRIVER_OUTSIDE_SOURCE);
    let bytes = driver_build_host(tag, &project, &[path_text(&main), path_text(&lib), path_text(&outside)]);
    let c = String::from_utf8_lossy(&bytes);
    let files = line_directive_files(&c);
    let mut failures = Vec::new();
    for expected in ["main.clo", "sub/lib.clo", path_text(&outside)] {
        let literal = c_string_literal(expected);
        if !files.contains(&literal.as_str()) {
            failures.push(format!(
                "no `#line` directive names {literal}; the directives name {:?}",
                distinct_line_files(&c)
            ));
        }
    }
    failures.extend(path_leaks(&c, path_text(&project)));
    assert!(
        failures.is_empty(),
        "{tag}: {} path checks failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

/// `clc` itself keeps each path exactly as its command line spells it: run
/// from `<abs>` as `clc --profile host -o <abs>/out.c <abs>/main.clo`, the C
/// names the entry file `<abs>/main.clo` in its `#line` directives and never
/// `main.clo`.
#[test]
fn should_keep_the_absolute_spelling_in_line_directives_when_clc_is_given_an_absolute_path() {
    let tag = "clc-absolute-entry";
    let scratch = ScratchDir::new(tag);
    let root = absolute_root(&scratch);
    let main = write_source(&root, "main.clo", DRIVER_MAIN_SOURCE);
    let c_path = root.join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o"])
        .arg(&c_path)
        .arg(&main)
        .current_dir(&root)
        .stdin(Stdio::null())
        .output()
        .expect("failed to spawn the compiler binary");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{tag}: the front end rejected the program; stderr:\n{}",
        text(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{tag}: the program must compile with zero diagnostics; stderr:\n{}",
        text(&output.stderr)
    );
    let bytes = std::fs::read(&c_path)
        .unwrap_or_else(|err| panic!("{tag}: cannot read {}: {err}", c_path.display()));
    let c = String::from_utf8_lossy(&bytes);
    let files = line_directive_files(&c);
    let absolute = c_string_literal(path_text(&main));
    let relative = c_string_literal("main.clo");
    assert!(
        files.contains(&absolute.as_str()),
        "{tag}: no `#line` directive names {absolute}; the directives name {:?}",
        distinct_line_files(&c)
    );
    assert!(
        !files.contains(&relative.as_str()),
        "{tag}: a `#line` directive names {relative}, not the command-line spelling {absolute}"
    );
}
