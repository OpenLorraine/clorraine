//! Emitting the C and compiling it for the `clorraine` developer driver.
//!
//! A build has two steps. First the compiler runs in process (no second
//! process, no `clc` binary on `PATH`) and writes the translation unit into the
//! program's artifact directory. Then the profile's C compiler turns that C
//! into a program. A Clorraine diagnostic stops before the C compiler runs; a C
//! compiler rejection is an internal compiler error, because the driver owns
//! the emitted C.
//!
//! The C compiler is spawned with an argument vector, never a shell, so a file
//! name is a single literal argument.

use std::fmt;
use std::path::{Path, PathBuf};

use super::artifacts;
use super::display;
use super::platform;
use super::toolchain::{self, BuildMode, Tool};
use crate::diag::DiagnosticFormat;
use crate::profile::Profile;

/// A failure whose cause is a defect in the compiler, not in the program.
///
/// The emitted C is kept on disk so the failure can be inspected; the message
/// names that path and the target C compiler's first error line.
pub struct IceError {
    /// The emitted translation unit that the C compiler rejected.
    pub c_path: PathBuf,
    /// The first non-empty line the target C compiler wrote to stderr.
    pub first_error: String,
}

impl fmt::Display for IceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "error: internal compiler error: the emitted C failed to compile\n  note: emitted C kept at {}\n  first error: {}\n",
            display::sanitize(&self.c_path.display().to_string()),
            display::sanitize(&self.first_error),
        )
    }
}

/// The result of a successful build.
pub struct BuildOutput {
    /// The emitted C translation unit.
    pub c: PathBuf,
    /// The built program.
    pub bin: PathBuf,
}

/// Why a build could not finish.
pub enum BuildFailure {
    /// The compiler reported diagnostics, already written to stderr.
    Diagnostics(i32),
    /// The driver could not finish the build; the message is ready to print.
    Error(String),
}

/// Emits the program's C to `c_path` by calling the compiler in process.
///
/// Returns the compiler's exit code: zero on success, or the diagnostic exit
/// code, in which case no C is written. Diagnostics already went to stderr.
pub fn emit_c(
    profile: Profile,
    files: &[String],
    c_path: &Path,
    format: DiagnosticFormat,
) -> i32 {
    let mut args = vec![
        "--profile".to_owned(),
        profile.name().to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
    ];
    if format == DiagnosticFormat::Json {
        args.push("--diagnostics=json".to_owned());
    }
    args.extend(files.iter().cloned());
    crate::driver::run(args)
}

/// Compiles `c_path` into `bin_path` with `tool`.
///
/// A non-zero compiler exit becomes an [`IceError`] carrying the emitted-C path
/// and the compiler's first error line. `compiler` overrides only the executable:
/// the profile's existing flag and library arrays remain unchanged.
pub fn compile(
    tool: &Tool,
    mode: BuildMode,
    c_path: &Path,
    bin_path: &Path,
    compiler: Option<&Path>,
) -> Result<(), IceError> {
    let program = compiler.unwrap_or_else(|| Path::new(tool.program));
    let fallback;
    let tool = if toolchain::host_line_needs_gnu_linker(tool, mode)
        && !links_with_section_gc(program, bin_path)
    {
        fallback = toolchain::without_gnu_link_flags(tool);
        &fallback
    } else {
        tool
    };
    let argv = toolchain::command(tool, mode, c_path, bin_path);
    let output = platform::tool_command(program).args(&argv[1..]).output();
    match output {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(IceError {
            c_path: c_path.to_path_buf(),
            first_error: first_error_line(&output.stderr),
        }),
        Err(error) => Err(IceError {
            c_path: c_path.to_path_buf(),
            first_error: format!("could not run '{}': {error}", program.display()),
        }),
    }
}

/// True when `program` links a minimal C program with `--gc-sections`.
///
/// The probe compiles from standard input next to the artifact and removes
/// its output. Any failure, including a compiler that cannot be started,
/// counts as a linker that rejects the flag; the real build then reports a
/// missing compiler by name.
fn links_with_section_gc(program: &Path, bin_path: &Path) -> bool {
    use std::io::Write;
    use std::process::Stdio;
    let mut probe_name = bin_path.file_name().unwrap_or_default().to_os_string();
    probe_name.push(".probe");
    let probe = bin_path.with_file_name(probe_name);
    let child = platform::tool_command(program)
        .args(["-x", "c", "-", toolchain::GNU_SECTION_GC, "-o"])
        .arg(&probe)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let accepted = match child {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(b"int main(void) { return 0; }\n");
            }
            child.wait().is_ok_and(|status| status.success())
        }
        Err(_) => false,
    };
    let _ = std::fs::remove_file(&probe);
    accepted
}

/// Emits and compiles one program, returning the built artifact paths.
///
/// The program directory is recreated first, so a failed build never leaves a
/// stale binary behind. An already-resolved native compiler path is used as
/// supplied, without looking it up again through PATH or an activation alias.
pub fn build(
    profile: Profile,
    mode: BuildMode,
    files: &[String],
    format: DiagnosticFormat,
    compiler: Option<&Path>,
) -> Result<BuildOutput, BuildFailure> {
    let stem = artifacts::program_stem(files).ok_or_else(|| {
        BuildFailure::Error("clorraine: an input file name has no file stem\n".to_owned())
    })?;
    artifacts::reset_program_dir(profile, &stem).map_err(|error| {
        BuildFailure::Error(format!(
            "clorraine: cannot prepare the artifact directory: {error}\n"
        ))
    })?;
    let c_path = artifacts::c_path(profile, &stem);
    let code = emit_c(profile, files, &c_path, format);
    if code != 0 {
        return Err(BuildFailure::Diagnostics(code));
    }
    let bin_path = artifacts::bin_path(profile, &stem);
    let tool = toolchain::tool(profile);
    compile(&tool, mode, &c_path, &bin_path, compiler)
        .map_err(|ice| BuildFailure::Error(ice.to_string()))?;
    Ok(BuildOutput {
        c: c_path,
        bin: bin_path,
    })
}

/// The first non-empty line of a compiler's stderr, as lossy UTF-8.
fn first_error_line(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(the C compiler produced no error output)")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failing_c_compiler_is_an_internal_compiler_error() {
        // `false` always exits non-zero, so it stands in for a rejected build.
        let tool = Tool {
            program: "false",
            base: &[],
            release: &["-O2"],
            size: &["-Os"],
            libs: &[],
        };
        let error = compile(
            &tool,
            BuildMode::Debug,
            Path::new("emitted.c"),
            Path::new("prog"),
            None,
        )
        .expect_err("a failing compiler must not succeed");

        assert_eq!(error.c_path, Path::new("emitted.c"));
        let message = error.to_string();
        assert!(
            message.contains("internal compiler error"),
            "the report names the failure, got:\n{message}"
        );
        assert!(
            message.contains("emitted.c"),
            "the report names the emitted C, got:\n{message}"
        );
    }

    /// Writes an executable stand-in compiler that records its arguments next
    /// to its `-o` output and then, when `gnu` is false, rejects
    /// `--gc-sections` as a non-GNU linker does. It returns once the script
    /// can be run.
    #[cfg(unix)]
    fn stand_in_compiler(dir: &Path, gnu: bool) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(if gnu { "gnu-cc" } else { "non-gnu-cc" });
        let reject = if gnu {
            ""
        } else {
            "case \" $* \" in *' -Wl,--gc-sections '*) echo 'ld: unknown option: --gc-sections' >&2; exit 1;; esac\n"
        };
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\n\
                 out=\nprev=\n\
                 for a in \"$@\"; do\n\
                 if [ \"$prev\" = -o ]; then out=\"$a\"; fi; prev=\"$a\"\n\
                 done\n\
                 echo \"$@\" > \"$out.args\"\n\
                 {reject}\
                 : > \"$out\"\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        wait_until_runnable(&path, dir);
        path
    }

    /// Runs a freshly written script once, retrying while it is busy, so the
    /// driver never meets a busy script. Another test thread that forks while
    /// the script is open for writing holds a copy of that descriptor until
    /// its own exec, and running the script then fails with "Text file busy";
    /// the driver's linker probe would read that as a non-GNU linker. A
    /// successful run proves every copy of the write descriptor, including the
    /// copies in forked children, is closed, and nothing reopens the script
    /// for writing.
    #[cfg(unix)]
    fn wait_until_runnable(script: &Path, dir: &Path) {
        let ready = dir.join("ready");
        for _ in 0..50 {
            match std::process::Command::new(script).arg("-o").arg(&ready).output() {
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                result => {
                    result.unwrap_or_else(|error| panic!("run {}: {error}", script.display()));
                    let _ = std::fs::remove_file(&ready);
                    let _ = std::fs::remove_file(dir.join("ready.args"));
                    return;
                }
            }
        }
        panic!("{} is still busy after 50 tries", script.display());
    }

    /// The release and size lines of the Linux host tool.
    #[cfg(unix)]
    fn gnu_host_tool() -> Tool {
        Tool {
            program: "cc",
            base: &["-std=c99"],
            release: &["-O2", "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections", "-s"],
            size: &["-Os", "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections", "-s"],
            libs: &[],
        }
    }

    #[cfg(unix)]
    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("clorraine-build-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn a_host_linker_that_rejects_gc_sections_gets_the_plain_optimized_line() {
        let dir = scratch("nongnu");
        let cc = stand_in_compiler(&dir, false);
        let bin = dir.join("prog");
        let tool = gnu_host_tool();
        for (mode, expected) in [(BuildMode::Release, "-O2"), (BuildMode::Size, "-Os")] {
            compile(&tool, mode, Path::new("emitted.c"), &bin, Some(&cc))
                .unwrap_or_else(|error| panic!("{mode:?}: the fallback line must build: {error}"));
            let args = std::fs::read_to_string(dir.join("prog.args")).unwrap();
            assert_eq!(args.trim(), format!("-std=c99 {expected} -o {} emitted.c", bin.display()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in written while other threads keep starting processes is
    /// still probed as the GNU linker it is: a forked child that briefly holds
    /// the fresh script open must not make the driver pick the fallback line.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_written_while_other_threads_fork_keeps_the_gnu_line() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        /// Stops the forking threads when the test leaves, also by a panic.
        struct Stop(Arc<AtomicBool>);
        impl Drop for Stop {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let forkers: Vec<_> = (0..4)
            .map(|_| {
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let _ = std::process::Command::new("true").status();
                    }
                })
            })
            .collect();
        let stopper = Stop(Arc::clone(&stop));
        let dir = scratch("gnu-forking");
        let tool = gnu_host_tool();
        let mut results = Vec::new();
        for round in 0..40 {
            let round_dir = dir.join(round.to_string());
            std::fs::create_dir_all(&round_dir).unwrap();
            let cc = stand_in_compiler(&round_dir, true);
            let bin = round_dir.join("prog");
            let built = compile(&tool, BuildMode::Release, Path::new("emitted.c"), &bin, Some(&cc));
            let args = std::fs::read_to_string(round_dir.join("prog.args")).unwrap_or_default();
            results.push((round, bin, built, args));
        }
        drop(stopper);
        for forker in forkers {
            forker.join().unwrap();
        }
        for (round, bin, built, args) in results {
            if let Err(error) = built {
                panic!("round {round}: the GNU line must build: {error}");
            }
            assert_eq!(
                args.trim(),
                format!(
                    "-std=c99 -O2 -ffunction-sections -fdata-sections -Wl,--gc-sections -s -o {} emitted.c",
                    bin.display()
                ),
                "round {round}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_host_linker_that_accepts_gc_sections_keeps_the_gnu_line() {
        let dir = scratch("gnu");
        let cc = stand_in_compiler(&dir, true);
        let bin = dir.join("prog");
        let tool = gnu_host_tool();
        compile(&tool, BuildMode::Release, Path::new("emitted.c"), &bin, Some(&cc))
            .unwrap_or_else(|error| panic!("the GNU line must build: {error}"));
        let args = std::fs::read_to_string(dir.join("prog.args")).unwrap();
        assert_eq!(
            args.trim(),
            format!(
                "-std=c99 -O2 -ffunction-sections -fdata-sections -Wl,--gc-sections -s -o {} emitted.c",
                bin.display()
            )
        );
        assert!(dir.join("prog.probe.args").exists(), "the probe ran once");
        assert!(!dir.join("prog.probe").exists(), "the probe output is removed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_debug_build_never_probes_the_linker() {
        let dir = scratch("debug");
        let cc = stand_in_compiler(&dir, false);
        let bin = dir.join("prog");
        let tool = gnu_host_tool();
        compile(&tool, BuildMode::Debug, Path::new("emitted.c"), &bin, Some(&cc))
            .unwrap_or_else(|error| panic!("the debug line must build: {error}"));
        assert!(!dir.join("prog.probe.args").exists(), "a debug build runs no probe");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_compiler_is_reported_by_name() {
        let tool = Tool {
            program: "clorraine-no-such-compiler",
            base: &[],
            release: &["-O2"],
            size: &["-Os"],
            libs: &[],
        };
        let error = compile(
            &tool,
            BuildMode::Debug,
            Path::new("emitted.c"),
            Path::new("prog"),
            None,
        )
        .expect_err("a missing compiler must not succeed");
        assert!(
            error.first_error.contains("clorraine-no-such-compiler"),
            "the report names the tool, got:\n{}",
            error.first_error
        );
    }
}
