//! Cleanup of an interrupted emulator run.
//!
//! Ctrl+C ends the driver without unwinding, so neither the emulator's
//! termination nor the private run's removal runs. A guard process covers
//! that case without a signal or console handler: the driver starts itself
//! as the guard in a separate process group (so the same Ctrl+C does not stop
//! it), keeping the write end of the guard's standard input. A run that ends
//! in the driver writes `done` before the pipe closes, and the guard exits
//! without touching anything. When the pipe closes without `done`, the driver
//! was interrupted: the guard kills the emulator and removes the private run.
//!
//! The guard only ever removes a `clorraine-emulator-*` directory directly
//! inside the temporary folder, so its hidden command cannot be pointed at
//! anything else.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Duration;

/// The hidden driver command that runs the guard.
pub const GUARD_COMMAND: &str = "__emulator-guard";

/// The line a run that ended in the driver sends before closing the pipe.
const DONE: &[u8] = b"done\n";

/// How many times the guard retries removing the run while the killed
/// emulator still holds files open (Windows refuses to delete them).
const REMOVE_ATTEMPTS: u32 = 40;

/// The pause between removal attempts.
const REMOVE_PAUSE: Duration = Duration::from_millis(250);

/// The prefix of every private run directory.
const RUN_PREFIX: &str = "clorraine-emulator-";

/// A started guard for one emulator run.
///
/// Dropping it, on every return path of the run, tells the guard the run
/// ended in the driver; an interrupt never drops it.
pub(super) struct Guard {
    stdin: Option<ChildStdin>,
    child: Child,
}

impl Guard {
    /// Starts the guard for the emulator `pid` and its private run `root`.
    ///
    /// Returns `None` when the guard cannot start; the run then proceeds
    /// unguarded, as it did before guards existed.
    pub(super) fn start(pid: u32, root: &Path) -> Option<Guard> {
        let exe = std::env::current_exe().ok()?;
        let mut command = Command::new(exe);
        command
            .arg(GUARD_COMMAND)
            .arg(pid.to_string())
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        separate_from_console_interrupts(&mut command);
        let mut child = command.spawn().ok()?;
        let stdin = child.stdin.take();
        Some(Guard { stdin, child })
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(DONE);
        }
        let _ = self.child.wait();
    }
}

/// Puts the guard outside the interrupt that ends the driver.
#[cfg(unix)]
fn separate_from_console_interrupts(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

/// Puts the guard outside the interrupt that ends the driver: a new process
/// group ignores Ctrl+C, and no window means no console of its own to show.
#[cfg(windows)]
fn separate_from_console_interrupts(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

#[cfg(not(any(unix, windows)))]
fn separate_from_console_interrupts(_command: &mut Command) {}

/// Runs the hidden guard command: `<pid> <run directory>`.
///
/// Returns the process exit code: 0 when the run ended in the driver or the
/// cleanup finished, 2 for invalid arguments, 1 when the run could not be
/// removed.
pub fn guard_main(args: &[String]) -> i32 {
    let [pid, root] = args else {
        return 2;
    };
    let Ok(pid) = pid.parse::<u32>() else {
        return 2;
    };
    let root = PathBuf::from(root);
    if !is_private_run(&root, &std::env::temp_dir()) {
        return 2;
    }
    let mut received = Vec::new();
    let _ = std::io::stdin().lock().read_to_end(&mut received);
    if received.ends_with(DONE) {
        return 0;
    }
    kill(pid);
    for _ in 0..REMOVE_ATTEMPTS {
        match std::fs::remove_dir_all(&root) {
            Ok(()) => return 0,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return 0,
            Err(_) => std::thread::sleep(REMOVE_PAUSE),
        }
    }
    1
}

/// True when `root` is a private run directly inside the temporary folder.
fn is_private_run(root: &Path, temp: &Path) -> bool {
    let (Ok(root), Ok(temp)) = (root.canonicalize(), temp.canonicalize()) else {
        return false;
    };
    root.parent() == Some(temp.as_path())
        && root
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(RUN_PREFIX) && name.len() > RUN_PREFIX.len())
        && root.is_dir()
}

/// Ends the emulator process tree.
fn kill(pid: u32) {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new("taskkill");
        command.args(["/PID", &pid.to_string(), "/T", "/F"]);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("kill");
        command.args(["-KILL", &pid.to_string()]);
        command
    };
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_private_run_inside_the_temporary_folder_is_accepted() {
        let temp = std::env::temp_dir();
        let run = temp.join(format!("{RUN_PREFIX}guard-test-{}", std::process::id()));
        let other = temp.join(format!("clorraine-other-{}", std::process::id()));
        std::fs::create_dir_all(&run).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        assert!(is_private_run(&run, &temp));
        assert!(!is_private_run(&other, &temp), "another name is refused");
        assert!(!is_private_run(&temp, &temp), "the temporary folder itself is refused");
        assert!(!is_private_run(&run.join("drive"), &temp), "a missing or nested path is refused");
        assert!(!is_private_run(&temp.join(RUN_PREFIX), &temp), "the bare prefix is refused");
        let _ = std::fs::remove_dir_all(&run);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn invalid_guard_arguments_are_refused() {
        assert_eq!(guard_main(&[]), 2);
        assert_eq!(guard_main(&["x".to_owned(), "/".to_owned()]), 2);
        assert_eq!(guard_main(&["1".to_owned(), "/".to_owned()]), 2);
    }
}
