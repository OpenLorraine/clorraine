//! Fixtures for the verified FS-UAE runner specification tests.
//!
//! The tests drive the real `clorraine` binary, so the emulator and the Amiga
//! compiler are small shell helpers. The emulator helper honours `--version`,
//! discovers the mounted `CNEXT` drive from `--hard_drive_0=`, and then runs a
//! test-supplied body that writes the guest markers. The compiler helper records
//! its command line, copies the wrapper source for inspection, and creates the
//! requested output file.
//!
//! Every helper and every run lives under the repository's ignored `build/tmp`
//! tree, so a failed assertion leaves its evidence nearby without touching the
//! user's files.

// The support module is compiled into each FS-UAE spec binary, so a fixture
// used by one suite can be unused in another.
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The exact version line a pinned rc24 compiler reports.
pub const RC24_VERSION: &str = "m68k-amigaos-gcc (AmigaDev 16.2-rc24) 16.2.1b";

/// One isolated home, config root, work directory, and helper directory.
pub struct Scratch {
    /// Root of the private test tree.
    pub root: PathBuf,
    /// Isolated user home for the driver process.
    pub home: PathBuf,
    /// Isolated XDG config root for the driver process.
    pub config_home: PathBuf,
    /// Working directory holding the `.clo` source and build output.
    pub work: PathBuf,
    /// Directory that stands in for `PATH`.
    pub tools: PathBuf,
    /// Directory where helpers write observations and emulator noise.
    pub logs: PathBuf,
    /// Private parent for the driver's `TMPDIR`.
    pub run_tmp: PathBuf,
}

impl Scratch {
    /// Creates a uniquely named tree under the repository's ignored build area.
    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::var_os("CODEOPS_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../build/tmp"));
        fs::create_dir_all(&base).expect("create scratch parent");
        let root = loop {
            let candidate = base.join(format!(
                "fs-uae-{}-{tag}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create scratch root {}: {error}", candidate.display()),
            }
        };
        let root = root.canonicalize().expect("canonical scratch root");
        let home = root.join("home");
        let config_home = root.join("config");
        let work = root.join("work");
        let tools = root.join("path tools");
        let logs = root.join("logs");
        let run_tmp = root.join("run-tmp");
        for path in [&home, &config_home, &work, &tools, &logs, &run_tmp] {
            fs::create_dir_all(path).expect("create scratch directory");
        }
        fs::write(
            work.join("hello.clo"),
            "module hello;\nfunc main(): i32 { return 0; }\n",
        )
        .expect("write hello program");
        Self { root, home, config_home, work, tools, logs, run_tmp }
    }

    /// Runs the driver in this scratch tree with a bounded child process.
    ///
    /// `PATH` contains the helper directory plus the standard system
    /// directories the fake helpers need for `mkdir`, `cp`, and `sleep`. A test
    /// that must hide the host's real FS-UAE passes `PATH=<tools>` in `env`.
    pub fn run(&self, args: &[&str], env: &[(&str, OsString)]) -> Output {
        self.command(Some("60s"), args, env).output().expect("run clorraine")
    }

    /// Starts the driver without waiting, as the leader of its own process
    /// group, so a test can deliver the interrupt a terminal's Ctrl+C sends.
    pub fn spawn_in_own_group(&self, args: &[&str], env: &[(&str, OsString)]) -> std::process::Child {
        use std::os::unix::process::CommandExt;
        let mut command = self.command(None, args, env);
        command.process_group(0);
        command.spawn().expect("start clorraine")
    }

    /// The driver command with the isolated environment, optionally under
    /// `timeout`.
    fn command(&self, limit: Option<&str>, args: &[&str], env: &[(&str, OsString)]) -> Command {
        let path = std::env::join_paths([
            self.tools.clone(),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/bin"),
        ])
        .expect("join test PATH");
        let mut command = match limit {
            Some(limit) => {
                let mut command = Command::new("/usr/bin/timeout");
                command.arg(limit).arg(env!("CARGO_BIN_EXE_clorraine"));
                command
            }
            None => Command::new(env!("CARGO_BIN_EXE_clorraine")),
        };
        command
            .args(args)
            .current_dir(&self.work)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("PATH", path)
            .env("TMPDIR", &self.run_tmp)
            .env("TEST_FS_UAE_LOG", self.logs.join("fs-uae.log"))
            .env("TEST_PRIVATE_DIR", self.logs.join("private-dir.txt"))
            .env("TEST_LOG", &self.logs)
            .env_remove("CLORRAINE_TOOLCHAIN")
            .env_remove("CLORRAINE_FS_UAE")
            .env_remove("CLORRAINE_KICKSTART")
            .env_remove("CLORRAINE_EMULATOR_TIMEOUT_SECONDS");
        for (name, value) in env {
            command.env(name, value);
        }
        command
    }

    /// Creates a fake upstream toolchain and returns its root.
    ///
    /// The compiler accepts `--version`, any probe, and any compile. It creates
    /// the `-o` output and, when `FAKE_BLOCK_CAPTURE` is set, a directory at
    /// `out.txt` so a capture-write failure can be exercised without changing
    /// the product.
    pub fn toolchain(&self, name: &str) -> PathBuf {
        let root = self.root.join(name);
        let bin = root.join("bin");
        fs::create_dir_all(&bin).expect("create toolchain bin");
        fs::create_dir_all(root.join("m68k-amigaos/libnix")).expect("create libnix");
        fs::create_dir_all(root.join("m68k-amigaos/ndk-include")).expect("create ndk");
        let compiler = bin.join("m68k-amigaos-gcc");
        let script = format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$0 $*\" >> \"{log}\"\n\
             if [ \"$1\" = \"--version\" ]; then\n\
             \tprintf '%s\\n' '{version}'\n\
             \texit 0\n\
             fi\n\
             out=\n\
             prev=\n\
             for arg in \"$@\"; do\n\
             \tif [ \"$prev\" = \"-o\" ]; then out=$arg; fi\n\
             \tcase \"$arg\" in *emulator_runner.c) cp \"$arg\" \"$TEST_LOG/wrapper.c\" ;; esac\n\
             \tprev=$arg\n\
             done\n\
             case \"$out\" in\n\
             \t*/drive/runner)\n\
             \t\tif [ \"${{FAKE_COMPILER_FAIL:-0}}\" = 1 ]; then\n\
             \t\t\techo 'fake wrapper compile failure' >&2\n\
             \t\t\texit 1\n\
             \t\tfi\n\
             \t\t;;\n\
             esac\n\
             if [ -n \"$out\" ]; then\n\
             \t: > \"$out\"\n\
             \tif [ \"${{FAKE_BLOCK_CAPTURE:-0}}\" = 1 ]; then mkdir -p \"$(dirname \"$out\")/out.txt\"; fi\n\
             fi\n\
             exit 0\n",
            log = root.join("compiler.log").display(),
            version = RC24_VERSION,
        );
        fs::write(&compiler, script).expect("write fake compiler");
        make_executable(&compiler);
        root
    }

    /// Creates a fake FS-UAE and returns its executable path.
    ///
    /// `body` runs after the helper has logged its arguments and located the
    /// drive in `$drive`. It can write `clorraine-rc.txt`, the result, and the
    /// status marker.
    pub fn fs_uae(&self, name: &str, version: &str, body: &str) -> PathBuf {
        let path = self.root.join(name);
        let script = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"--version\" ]; then\n\
             \tprintf '%s\\n' '@@VERSION@@'\n\
             \texit 0\n\
             fi\n\
             printf '%s\\n' \"$*\" >> \"${{TEST_FS_UAE_LOG:?}}\"\n\
             printf '%s\\n' \"$PWD\" > \"${{TEST_PRIVATE_DIR:?}}\"\n\
             drive=\n\
             for arg in \"$@\"; do\n\
             \tcase \"$arg\" in --hard_drive_0=*) drive=${{arg#--hard_drive_0=}} ;; esac\n\
             done\n\
             @@BODY@@\n"
        )
        .replace("@@VERSION@@", version)
        .replace("@@BODY@@", body);
        fs::write(&path, script).expect("write fake fs-uae");
        make_executable(&path);
        path
    }

    /// Writes a 256 KB ROM-shaped file whose header names Kickstart
    /// `version`.5, as a plain Kickstart 1.3 image (34.5) does at offset 12.
    pub fn rom13(&self, name: &str, version: u16) -> PathBuf {
        let path = self.root.join(name);
        let mut bytes = vec![0u8; 262_144];
        bytes[12..14].copy_from_slice(&version.to_be_bytes());
        bytes[14..16].copy_from_slice(&5u16.to_be_bytes());
        fs::write(&path, bytes).expect("write ROM fixture");
        path
    }

    /// Writes a ROM-shaped file of `size` zero bytes.
    pub fn rom(&self, name: &str, size: usize) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, vec![0u8; size]).expect("write ROM fixture");
        path
    }

    /// Reads a helper log, returning an empty string when it does not exist.
    pub fn log(&self, name: &str) -> String {
        fs::read_to_string(self.logs.join(name)).unwrap_or_default()
    }

    /// The path of a helper log, for waiting until a helper writes it.
    pub fn logs_path(&self, name: &str) -> PathBuf {
        self.logs.join(name)
    }

    /// Reads the driver-visible helper log at `path`.
    pub fn read(&self, path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    /// The private run directory named by a retained-run diagnostic.
    ///
    /// The caller asserts the directory exists; this helper only extracts the
    /// path between `retained at '` and the closing quote.
    pub fn retained(&self, stderr: &str) -> PathBuf {
        let marker = "retained at '";
        let start = stderr
            .find(marker)
            .unwrap_or_else(|| panic!("no retained run in stderr:\n{stderr}"))
            + marker.len();
        let rest = &stderr[start..];
        let end = rest
            .find('\'')
            .unwrap_or_else(|| panic!("unterminated retained path:\n{stderr}"));
        PathBuf::from(&rest[..end])
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Marks a helper executable.
pub fn make_executable(path: &Path) {
    let mut permissions = fs::metadata(path).expect("helper exists").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).expect("set execute bit");
}

/// Asserts a status and returns stderr text for a readable failure.
pub fn exit(output: &Output, expected: i32) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(
        output.status.code(),
        Some(expected),
        "unexpected status; stdout:\n{}\nstderr:\n{stderr}",
        String::from_utf8_lossy(&output.stdout)
    );
    stderr
}

/// A guest body that records a successful run and one result line.
pub const SUCCESS: &str = "\
printf 'Hello, Amiga, from Clorraine!\\r\\n' > \"$drive/clorraine-result.txt\"\n\
printf '0\\n' > \"$drive/clorraine-rc.txt\"\n\
printf 'ok\\n' > \"$drive/clorraine-status.txt\"\n";

/// Builds a full native emulator invocation for `hello.clo`.
pub fn run_args(
    toolchain: &Path,
    fs_uae: Option<&Path>,
    kickstart: Option<&Path>,
    profile: &str,
    extra: &[&str],
) -> Vec<String> {
    let mut args = vec![
        "run".to_owned(),
        "--profile".to_owned(),
        profile.to_owned(),
        "--toolchain".to_owned(),
        toolchain.display().to_string(),
        "--emulator".to_owned(),
    ];
    if let Some(fs_uae) = fs_uae {
        args.push("--fs-uae".to_owned());
        args.push(fs_uae.display().to_string());
    }
    if let Some(kickstart) = kickstart {
        // The machine follows the profile, and so does the ROM flag.
        let flag = if profile == "hosted-amiga-13" { "--kickstart13" } else { "--kickstart" };
        args.push(flag.to_owned());
        args.push(kickstart.display().to_string());
    }
    args.extend(extra.iter().map(|item| (*item).to_owned()));
    args.push("hello.clo".to_owned());
    args
}

/// Borrows an owned argument vector for the test harness.
pub fn argv(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

/// Creates a fake emulator that reports a successful guest.
pub fn successful(s: &Scratch, name: &str) -> PathBuf {
    s.fs_uae(name, "3.2.35", SUCCESS)
}

/// Returns the private directory the fake emulator recorded.
pub fn recorded_private(s: &Scratch) -> PathBuf {
    let text = s.log("private-dir.txt");
    let path = text.trim();
    assert!(!path.is_empty(), "the fake emulator did not record its directory");
    PathBuf::from(path)
}
