//! Specification tests for the hosted-amiga runtime's size and integer
//! formatting on the 68000.
//!
//! Every Amiga program carries the runtime shim, and section collection keeps
//! only what the program reaches. What one helper references still decides
//! what the linker pulls in from libnix and amiga.lib, so these cases pin the
//! references themselves:
//!
//! - the runtime fault line is written without the formatted-output engine,
//!   so a program that only indexes or divides does not carry it, and the
//!   line it writes is unchanged;
//! - the DOS calls and the message-port constructor the shim makes do not
//!   pull amiga.lib members into a program that never uses them;
//! - integer formatting prints every boundary value exactly on both hosted
//!   profiles.
//!
//! The cases need the m68k cross toolchain and `vamos`; they skip themselves
//! with a note when those tools are absent, like the other hosted-amiga suites.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The two hosted profiles and the libnix runtime each links.
const PROFILES: [(&str, &str); 2] = [("hosted-amiga", "nix20"), ("hosted-amiga-13", "nix13")];

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clorraine-runtime-size-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\r', "")
}

fn tool_available(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

/// True when the m68k compiler and `vamos` are both on PATH.
fn sdk_present() -> bool {
    if tool_available("m68k-amigaos-gcc") && tool_available("vamos") {
        return true;
    }
    eprintln!("skip: the hosted-amiga toolchain or vamos is absent");
    false
}

/// How a probe is compiled: the debug line of the compile matrix with warnings
/// as errors, or the release line without the final strip so the symbol table
/// can be inspected.
#[derive(Clone, Copy)]
enum Build {
    Debug,
    ReleaseUnstripped,
}

/// Emits `source` for `profile` with zero diagnostics and cross-builds it with
/// the named libnix runtime. Returns the program path inside `scratch`.
fn build(scratch: &ScratchDir, tag: &str, profile: &str, crt: &str, source: &Path, how: Build) -> PathBuf {
    let c_path = scratch.path().join(format!("{tag}.c"));
    let emit = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile, "-o"])
        .arg(&c_path)
        .arg(source)
        .output()
        .expect("run clc");
    assert!(
        emit.status.success(),
        "{tag}: clc failed; stderr:\n{}",
        text(&emit.stderr)
    );
    assert!(
        emit.stderr.is_empty(),
        "{tag}: the probe must compile with zero diagnostics; stderr:\n{}",
        text(&emit.stderr)
    );
    let binary = scratch.path().join(tag);
    let flags: &[&str] = match how {
        Build::Debug => &["-O0", "-g", "-Wall", "-Wextra", "-Werror"],
        Build::ReleaseUnstripped => &["-O2", "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections"],
    };
    let gcc = Command::new("m68k-amigaos-gcc")
        .args(["-std=c99", &format!("-mcrt={crt}"), "-m68000", "-fwrapv"])
        .args(flags)
        .arg("-o")
        .arg(&binary)
        .arg(&c_path)
        .args(["-lamiga", "-lm"])
        .output()
        .expect("run m68k-amigaos-gcc");
    assert!(
        gcc.status.success(),
        "{tag}: m68k-amigaos-gcc failed; stderr:\n{}",
        text(&gcc.stderr)
    );
    binary
}

/// True when the unstripped program at `binary` defines the C symbol `name`
/// (m68k symbols carry one leading underscore).
fn defines_symbol(binary: &Path, name: &str) -> bool {
    let nm = Command::new("m68k-amigaos-nm")
        .arg(binary)
        .output()
        .expect("run m68k-amigaos-nm");
    assert!(
        nm.status.success(),
        "m68k-amigaos-nm failed on {}; stderr:\n{}",
        binary.display(),
        text(&nm.stderr)
    );
    let wanted = format!("_{name}");
    text(&nm.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .any(|symbol| symbol == wanted)
}

/// Writes `source` as `<tag>.clo` in `scratch` and returns its path.
fn write_source(scratch: &ScratchDir, tag: &str, source: &str) -> PathBuf {
    let path = scratch.path().join(format!("{tag}.clo"));
    std::fs::write(&path, source).expect("write the probe source");
    path
}

/// Runs `binary` under `vamos` in its own directory, bounded.
fn run_vamos(binary: &Path) -> Output {
    Command::new("timeout")
        .arg("120")
        .arg("vamos")
        .arg(binary)
        .current_dir(binary.parent().expect("the program has a directory"))
        .output()
        .expect("run vamos")
}

const TRAP: &str = r#"module trap;
import { println } from std.io;
func pick(xs: i32[3], i: usize): i32 { return xs[i]; }
func main(): i32 {
    let xs: i32[3] = [1, 2, 3];
    println("before");
    let v: i32 = pick(xs, usize(len(xs)) + 2);
    println("after");
    return v;
}
"#;

const FLOAT: &str = r#"module flt;
import { println } from std.io;
func main(): i32 { let f: f64 = 1.5; println($"{f}"); return 0; }
"#;

const FORMAT: &str = r#"module fmt;
import { println } from std.io;
func main(): i32 {
    let us: u32[8] = [u32(0), u32(9), u32(10), u32(65535), u32(65536), u32(655359), u32(100000), u32(4294967295)];
    for (let i: usize = 0; i < len(us); i += 1) { println($"{us[i]}"); }
    let ns: i32[4] = [i32(-1), i32(-65536), i32(-2147483647) - 1, i32(2147483647)];
    for (let i: usize = 0; i < len(ns); i += 1) { println($"{ns[i]}"); }
    return 0;
}
"#;

// A program whose only use of formatted output is the runtime fault line
// does not link libnix's formatted-output engine; a program that formats a
// float still does, which shows the symbol check sees it.
#[test]
fn the_fault_line_does_not_link_formatted_output() {
    if !sdk_present() || !tool_available("m68k-amigaos-nm") {
        return;
    }
    for (profile, crt) in PROFILES {
        let scratch = ScratchDir::new(&format!("fault-{profile}"));
        let trap = write_source(&scratch, "trap", TRAP);
        let binary = build(&scratch, "trap", profile, crt, &trap, Build::ReleaseUnstripped);
        assert!(
            !defines_symbol(&binary, "__vfprintf_total_size"),
            "{profile}: a program with only a runtime check links the formatted-output engine"
        );
        assert!(
            !defines_symbol(&binary, "longjmp"),
            "{profile}: a program without an interrupt handler links the handler's fault escape"
        );
        let float = write_source(&scratch, "flt", FLOAT);
        let binary = build(&scratch, "flt", profile, crt, &float, Build::ReleaseUnstripped);
        assert!(
            defines_symbol(&binary, "__vfprintf_total_size"),
            "{profile}: float formatting must still link the formatted-output engine"
        );
    }
}

// The fault line keeps its exact bytes and the fault exit code.
#[test]
fn the_fault_line_is_unchanged() {
    if !sdk_present() {
        return;
    }
    for (profile, crt) in PROFILES {
        let scratch = ScratchDir::new(&format!("fault-line-{profile}"));
        let trap = write_source(&scratch, "trap", TRAP);
        let binary = build(&scratch, "trap", profile, crt, &trap, Build::ReleaseUnstripped);
        let run = run_vamos(&binary);
        assert_eq!(
            text(&run.stdout),
            "before\nerror E11211: index out of range\n",
            "{profile}: the fault line; stderr:\n{}",
            text(&run.stderr)
        );
        assert_eq!(run.status.code(), Some(20), "{profile}: the fault exit code");
    }
}

// A program that never opens a message port or touches the file system does
// not pull amiga.lib's port constructor or its DOS call stubs into the link.
#[test]
fn hello_links_no_amiga_lib_port_or_dos_stubs() {
    if !sdk_present() || !tool_available("m68k-amigaos-nm") {
        return;
    }
    let hello = repo_root().join("examples/hello/hello.clo");
    for (profile, crt) in PROFILES {
        let scratch = ScratchDir::new(&format!("stubs-{profile}"));
        let binary = build(&scratch, "hello", profile, crt, &hello, Build::ReleaseUnstripped);
        for symbol in [
            "CreatePort", "DeletePort", "Lock", "UnLock", "Examine", "Info", "CreateDir",
            "DeleteFile", "Rename", "CurrentDir", "ParentDir", "DateStamp", "Delay", "BeginIO",
        ] {
            assert!(
                !defines_symbol(&binary, symbol),
                "{profile}: hello links the amiga.lib member for {symbol}"
            );
        }
    }
}

// Integer formatting prints every boundary of the 16-bit fast path and the
// 32-bit extremes exactly.
#[test]
fn integer_formatting_prints_every_boundary_value() {
    if !sdk_present() {
        return;
    }
    let expected = "0\n9\n10\n65535\n65536\n655359\n100000\n4294967295\n\
                    -1\n-65536\n-2147483648\n2147483647\n";
    for (profile, crt) in PROFILES {
        let scratch = ScratchDir::new(&format!("format-{profile}"));
        let source = write_source(&scratch, "fmt", FORMAT);
        for how in [Build::Debug, Build::ReleaseUnstripped] {
            let binary = build(&scratch, "fmt", profile, crt, &source, how);
            let run = run_vamos(&binary);
            assert_eq!(text(&run.stdout), expected, "{profile}: the formatted values");
            assert_eq!(run.status.code(), Some(0), "{profile}: the exit code");
        }
    }
}
