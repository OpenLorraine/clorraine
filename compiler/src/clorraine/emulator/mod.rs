//! Verified native FS-UAE runs for the `clorraine` developer driver.
//!
//! The runner stages a private 0700 directory that contains a compiled guest
//! wrapper, the copied program, and a `CNEXT:` startup script. FS-UAE owns that
//! directory as a hard drive and runs the wrapper, which records the program's
//! return code and writes a status marker only for zero. The host polls both
//! markers, reads the guest output, terminates the emulator with a bounded
//! grace period, and removes the private run only after the result is safe.
//!
//! Selection errors (missing or old FS-UAE, a wrong ROM, an invalid timeout) are
//! reported before anything is compiled and exit 2. Post-spawn failures exit 1
//! and retain the private directory so the guest files remain inspectable.

mod diagnostics;
mod guard;
mod observe;
mod select;
mod storage;

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::cli::Options;
use super::display;
use super::environment::EnvironmentError;
use super::platform::{self, HostOs};
use super::run::RunResult;
use crate::diag::DiagnosticFormat;

use observe::Outcome;
pub use guard::{guard_main, GUARD_COMMAND};
pub use select::{fs_uae_version_for, kickstart_key_missing_for};
use select::Machine;
use storage::Storage;

/// Guest wrapper source compiled into every private run.
///
/// The release archive contains only the CLI binaries, so the source cannot be
/// read from a checkout at run time. Embedding it keeps the runner independent
/// of the install layout.
const WRAPPER_SOURCE: &str = include_str!("../../../runtime/emulator_runner.c");

/// The emulator paths `setup` remembers: FS-UAE, the Kickstart 3.1 ROM, and
/// the Kickstart 1.3 ROM.
pub(super) type Media = (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>);

/// Validates the emulator paths `setup` is asked to remember.
///
/// Each named path gets the same checks as an emulator run: FS-UAE must be an
/// executable 3.2.0 or newer, the Kickstart a readable 512 KB A1200 image,
/// and the Kickstart 1.3 a readable 256 KB image. Returns the absolute paths
/// to store.
pub(super) fn validate_media(
    fs_uae: Option<&str>,
    kickstart: Option<&str>,
    kickstart13: Option<&str>,
) -> Result<Media, EnvironmentError> {
    let executable = match fs_uae {
        Some(path) => {
            let executable = select::resolve_executable(Some(path), OsStr::new(""))?;
            select::check_version(&executable)?;
            Some(executable)
        }
        None => None,
    };
    let rom = match kickstart {
        Some(path) => Some(select::resolve_rom(Machine::A1200, Some(path))?.path),
        None => None,
    };
    let rom13 = match kickstart13 {
        Some(path) => Some(select::resolve_rom(Machine::A500, Some(path))?.path),
        None => None,
    };
    Ok((executable, rom, rom13))
}

/// The selected emulator inputs, validated before a build starts.
pub(super) struct Emulator {
    /// The machine the profile boots.
    machine: Machine,
    /// Absolute FS-UAE executable.
    executable: PathBuf,
    /// Validated Kickstart image.
    rom: Rom,
    /// Maximum time from spawn to a complete guest result.
    timeout: Duration,
}

/// A validated Kickstart image and its open handle.
struct Rom {
    /// Absolute path used by the emulator configuration.
    path: PathBuf,
    /// Open media used for the exceptional space-suffixed copy.
    media: File,
    /// True when the path ends in a space and needs a private copy.
    copy_into_run: bool,
    /// The `rom.key` beside the image, copied along with a private copy.
    key: Option<PathBuf>,
}

/// The staged files and path options of one private run.
struct Setup {
    /// The FS-UAE configuration file.
    config: PathBuf,
    /// Literal `--name=path` options for the configuration.
    paths: Vec<(&'static str, PathBuf)>,
}

impl Emulator {
    /// Resolves and validates the executable, ROM, and timeout.
    ///
    /// The `PATH` value is a parameter so the caller's search path can be
    /// exercised without changing the process environment. An explicit
    /// `--fs-uae` value never falls back to the environment or `PATH`.
    pub(super) fn prepare(options: &Options, path: &OsStr) -> Result<Self, EnvironmentError> {
        let fs_uae = options.fs_uae.as_deref();
        // The machine follows the profile: hosted-amiga-13 is the A500.
        let machine = if options.profile == crate::profile::Profile::HostedAmiga13 {
            Machine::A500
        } else {
            Machine::A1200
        };
        let kickstart = match machine {
            Machine::A1200 => options.kickstart.as_deref(),
            Machine::A500 => options.kickstart13.as_deref(),
        };
        let hint = |remembered: bool, key: &'static str| {
            move |error: EnvironmentError| {
                if remembered { select::remembered_hint(error, key) } else { error }
            }
        };
        let remembered = select::uses_remembered(fs_uae, "CLORRAINE_FS_UAE", "fs-uae");
        let executable = select::resolve_executable(fs_uae, path)
            .map_err(hint(remembered, "fs-uae"))?;
        select::check_version(&executable).map_err(hint(remembered, "fs-uae"))?;
        let remembered = select::uses_remembered(kickstart, machine.variable(), machine.key());
        let rom = select::resolve_rom(machine, kickstart).map_err(hint(remembered, machine.key()))?;
        let timeout = select::resolve_timeout()?;
        Ok(Self { machine, executable, rom, timeout })
    }

    /// Stages, runs, and cleans up one verified guest run.
    pub(super) fn run(
        self,
        compiler: &Path,
        program: &Path,
        capture: Option<&Path>,
        format: DiagnosticFormat,
    ) -> RunResult {
        let mut storage = match Storage::create(program) {
            Ok(storage) => storage,
            Err(error) => {
                diagnostics::report(format, &format!("clorraine: {error}"));
                return diagnostics::failed();
            }
        };
        let setup = match self.stage(&storage.root, program, compiler) {
            Ok(setup) => setup,
            Err(error) => {
                // Nothing has run yet, so the private directory is disposable.
                diagnostics::report(format, &format!("clorraine: {error}"));
                return diagnostics::failed();
            }
        };
        storage.cleanup_safe = false;
        let mut child = match self.spawn(&storage.root, &setup) {
            Ok(child) => child,
            Err(error) => {
                // A failed spawn means no emulator owns the directory.
                storage.cleanup_safe = true;
                diagnostics::report(format, &format!("clorraine: {error}"));
                return diagnostics::failed();
            }
        };
        // Armed until the emulator's termination is settled: dropping it tells
        // the guard the run ended here. An interrupt before that never drops
        // it, so the guard then stops the emulator and removes the private
        // run. Once the emulator is reaped its id can be reused, and a
        // retained run must stay, so the guard is released right away.
        let guard = guard::Guard::start(child.id(), &storage.root, &self.executable);
        let outcome = observe::poll(&mut child, &storage.root.join("drive"), self.timeout);
        let terminated = observe::terminate(&mut child);
        drop(guard);
        if !terminated {
            let result = observe::outcome_result(&outcome);
            return diagnostics::fail_retained(
                &storage,
                format,
                "emulator termination is unconfirmed",
                result,
            );
        }
        match outcome {
            Outcome::Success(result) => {
                if let Some(path) = capture {
                    if let Err(error) = fs::write(path, &result) {
                        let reason = format!(
                            "cannot write '{}': {error}",
                            display::sanitize(&path.display().to_string())
                        );
                        return diagnostics::fail_retained(&storage, format, &reason, Some(&result));
                    }
                } else {
                    diagnostics::print_result(&result);
                }
                if let Err(error) = storage.cleanup() {
                    diagnostics::report(format, &diagnostics::retained_message(&storage.root, &error));
                    return diagnostics::failed();
                }
                RunResult { code: 0, captured: capture.is_some() }
            }
            Outcome::GuestFailure(code, result) => diagnostics::fail_retained(
                &storage,
                format,
                &format!("guest program exited with code {code}"),
                Some(&result),
            ),
            Outcome::Incomplete(result) => diagnostics::fail_retained(
                &storage,
                format,
                "guest program did not report success",
                Some(&result),
            ),
            Outcome::TimedOut(result) => diagnostics::fail_retained(
                &storage,
                format,
                &format!(
                    "guest run timed out after {} seconds",
                    self.timeout.as_secs()
                ),
                Some(&result),
            ),
            Outcome::ReadError(error) => diagnostics::fail_retained(&storage, format, &error, None),
        }
    }

    /// Writes the guest drive, wrapper source, and emulator configuration.
    ///
    /// The wrapper is compiled before the configuration is used, so a compile
    /// failure never starts FS-UAE.
    fn stage(&self, root: &Path, program: &Path, compiler: &Path) -> Result<Setup, String> {
        self.stage_files(root, program)?;
        // The wrapper runs on the booted Kickstart, so it links that
        // Kickstart's runtime; on 1.3 it is built for the script-driven
        // recipe, because SystemTagList is a 2.0 call.
        let flags: &[&str] = match self.machine {
            Machine::A1200 => &["-mcrt=nix20"],
            Machine::A500 => &["-mcrt=nix13", "-DCLORRAINE_RUNNER_13"],
        };
        storage::compile_wrapper(
            compiler,
            flags,
            &root.join("emulator_runner.c"),
            &root.join("drive/runner"),
        )?;
        self.setup(root)
    }

    /// Creates the private directory layout and copies the guest program.
    fn stage_files(&self, root: &Path, program: &Path) -> Result<(), String> {
        let prepare = || -> io::Result<()> {
            for directory in [
                "drive/s",
                "base",
                "cache",
                "state",
                "logs",
                "tmp",
                "home/.config",
                "home/.local/share",
                "kickstarts",
            ] {
                fs::create_dir_all(root.join(directory))?;
            }
            fs::copy(program, root.join("drive/program"))?;
            // On 1.3 the script runs the program between the wrapper's two
            // steps: raise the fail level, then record the return code.
            let script: &[u8] = match self.machine {
                Machine::A1200 => b"CNEXT:runner\n",
                Machine::A500 => {
                    b"CNEXT:runner failat\nCNEXT:program >CNEXT:clorraine-result.txt\nCNEXT:runner record\n"
                }
            };
            fs::write(root.join("drive/s/startup-sequence"), script)?;
            fs::write(root.join("emulator_runner.c"), WRAPPER_SOURCE.as_bytes())?;
            Ok(())
        };
        prepare().map_err(|error| format!("cannot stage the private FS-UAE run: {error}"))
    }

    /// Builds the configuration and its literal path options.
    fn setup(&self, root: &Path) -> Result<Setup, String> {
        let rom = if self.rom.copy_into_run {
            let media = root.join("media");
            fs::create_dir(&media)
                .map_err(|error| format!("cannot create the ROM copy directory: {error}"))?;
            let copy = media.join("kickstart.rom");
            let mut source = self
                .rom
                .media
                .try_clone()
                .map_err(|error| format!("cannot reopen the Kickstart image: {error}"))?;
            // A clone shares the file offset, so the copy starts from the
            // beginning whatever an earlier check read.
            io::Seek::seek(&mut source, io::SeekFrom::Start(0))
                .map_err(|error| format!("cannot copy the Kickstart image: {error}"))?;
            let mut destination = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&copy)
                .map_err(|error| format!("cannot copy the Kickstart image: {error}"))?;
            io::copy(&mut source, &mut destination)
                .map_err(|error| format!("cannot copy the Kickstart image: {error}"))?;
            if let Some(key) = &self.rom.key {
                fs::copy(key, media.join("rom.key"))
                    .map_err(|error| format!("cannot copy the Kickstart key: {error}"))?;
            }
            copy
        } else {
            self.rom.path.clone()
        };
        let config = root.join("run.fs-uae");
        // The A500 is FS-UAE's PAL A500 model: 68000, OCS, Kickstart 1.3.
        let model = match self.machine {
            Machine::A1200 => "A1200",
            Machine::A500 => "A500",
        };
        fs::write(
            &config,
            format!(
                "[fs-uae]\nend_config=1\namiga_model={model}\n\
                 hard_drive_0_label=CNEXT\nhard_drive_0_priority=0\n\
                 floppy_drive_0=\nfloppy_drive_1=\ncdrom_drive_0=\n"
            ),
        )
        .map_err(|error| format!("cannot write the FS-UAE configuration: {error}"))?;
        let paths = vec![
            ("base_dir", root.join("base")),
            ("cache_dir", root.join("cache")),
            ("save_states_dir", root.join("state")),
            ("logs_dir", root.join("logs")),
            ("kickstarts_dir", root.join("kickstarts")),
            ("hard_drive_0", root.join("drive")),
            ("kickstart_file", rom),
        ];
        Ok(Setup { config, paths })
    }

    /// Spawns FS-UAE as a direct child with isolated directories and streams.
    fn spawn(&self, root: &Path, setup: &Setup) -> Result<Child, String> {
        let out = File::create(root.join("logs/fs-uae.out"))
            .map_err(|error| format!("cannot create the emulator log: {error}"))?;
        let err = File::create(root.join("logs/fs-uae.err"))
            .map_err(|error| format!("cannot create the emulator log: {error}"))?;
        let mut command = Command::new(&self.executable);
        command.arg(&setup.config).current_dir(root);
        for (name, path) in &setup.paths {
            command.arg(storage::path_option(name, path));
        }
        // Isolating the emulator's home keeps its settings and logs out of the
        // user's real configuration.
        for (name, relative) in [
            ("HOME", "home"),
            ("XDG_CONFIG_HOME", "home/.config"),
            ("XDG_DATA_HOME", "home/.local/share"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_STATE_HOME", "state"),
            ("FS_UAE_BASE_DIR", "base"),
        ] {
            command.env(name, root.join(relative));
        }
        // Changing HOME must not change which X server credentials are used.
        // Windows has no X server, so only Unix passes the credentials on.
        if HostOs::current() == HostOs::Unix {
            if let Some(authority) = storage::caller_authority() {
                command.env("XAUTHORITY", authority);
            }
        }
        command.env("TMPDIR", root.join("tmp"));
        // Windows programs find their temporary folder through TEMP and TMP.
        // They get the plain `C:\...` spelling: a verbatim `\\?\` path stops
        // working as soon as a library appends a forward-slash component.
        if HostOs::current() == HostOs::Windows {
            let tmp = PathBuf::from(platform::display_path(HostOs::Windows, &root.join("tmp").display().to_string()));
            command.env("TEMP", &tmp);
            command.env("TMP", &tmp);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        command
            .spawn()
            .map_err(|error| format!("cannot start FS-UAE '{}': {error}", self.executable.display()))
    }
}

/// Makes a relative caller path independent of the child's working directory.
fn absolute(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_owned())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}
