//! The compiler thread: the pipeline runs on a thread with a large stack.
//!
//! Every stage after the parser walks the syntax tree recursively, so the
//! stack a compilation needs grows with the source's nesting. The parser
//! bounds that nesting (see [`crate::parse::MAX_NESTING`]), and this module
//! gives the binaries a stack that holds the bounded depth with a margin.
//!
//! The three binaries (`clc`, `clorraine`, and `clorraine-lsp`) call
//! [`run_on_compiler_stack`] once, in `main`. The library entry points do not:
//! `clorraine build` calls the compiler driver in process, and so do tests,
//! and each keeps the thread it already runs on.

use std::io;
use std::panic;
use std::thread;

/// The stack reserved for the compiler thread, in bytes: 512 MiB.
///
/// The deepest input the parser accepts (1,024 levels of nesting) needs at
/// most about 86 MiB on the slowest build measured (a debug build on Linux,
/// nested calls), and about 12 MiB on a Windows release build. The
/// reservation is four times the worst case, rounded up to a power of two.
/// It is address space, not memory: pages are committed only as the stack
/// grows.
pub const COMPILER_STACK_BYTES: usize = 512 * 1024 * 1024;

/// Runs `f` on a new thread named `main` with `bytes` of stack, waits for it,
/// and returns its result.
///
/// A panic in `f` is raised again on the calling thread with the same
/// payload, so it ends the process exactly as a panic on the main thread
/// would; the thread's name keeps the panic message's `thread 'main'`
/// prefix. The error is the reason the thread could not be started.
///
/// # Example
///
/// ```
/// let sum = clc_front::stack::spawn_with_stack(4 * 1024 * 1024, || 2 + 2).unwrap();
/// assert_eq!(sum, 4);
/// ```
pub fn spawn_with_stack<T: Send + 'static>(
    bytes: usize,
    f: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    let handle = thread::Builder::new()
        .name("main".to_owned())
        .stack_size(bytes)
        .spawn(f)?;
    match handle.join() {
        Ok(value) => Ok(value),
        Err(payload) => panic::resume_unwind(payload),
    }
}

/// Runs `f` on the compiler thread with [`COMPILER_STACK_BYTES`] of stack and
/// returns its result.
///
/// When the thread cannot be started (for example, an address-space limit
/// below the reservation), this prints
/// `error: cannot start the compiler thread: <reason>` and exits with
/// status 1.
pub fn run_on_compiler_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    match spawn_with_stack(COMPILER_STACK_BYTES, f) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("error: cannot start the compiler thread: {error}");
            std::process::exit(1);
        }
    }
}

/// Reports every later panic of the process without the thread's run-time
/// id, so the same internal error prints the same text on every run.
///
/// The report keeps the standard shape: a `thread '<name>' panicked at
/// <location>:` header, the message, and either the backtrace that
/// `RUST_BACKTRACE` asks for or the note that tells how to get one. The
/// payload itself is untouched, so a panic raised again on another thread
/// still ends the process with the same message and status.
pub fn report_panics_without_thread_ids() {
    panic::set_hook(Box::new(|info| {
        let thread = thread::current();
        let name = thread.name().unwrap_or("<unnamed>");
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "Box<dyn Any>".to_owned());
        let location = info
            .location()
            .map(|location| format!(" at {}:{}:{}", location.file(), location.line(), location.column()))
            .unwrap_or_default();
        let backtrace = std::backtrace::Backtrace::capture();
        let tail = match backtrace.status() {
            std::backtrace::BacktraceStatus::Captured => format!("stack backtrace:\n{backtrace}\n"),
            _ => "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n".to_owned(),
        };
        eprint!("\nthread '{name}' panicked{location}:\n{message}\n{tail}");
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_return_the_result_on_a_thread_named_main() {
        let name = spawn_with_stack(1024 * 1024, || {
            thread::current().name().map(str::to_owned)
        })
        .expect("spawn a small thread");
        assert_eq!(name.as_deref(), Some("main"));
    }

    #[test]
    fn should_return_an_error_when_the_stack_cannot_be_reserved() {
        let result = spawn_with_stack(1usize << 60, || 0);
        assert!(result.is_err(), "a 1 EiB stack cannot be reserved");
    }

    #[test]
    fn should_raise_a_panic_again_with_its_payload() {
        let caught = panic::catch_unwind(|| spawn_with_stack(1024 * 1024, || -> i32 { panic!("compiler bug") }));
        let payload = caught.expect_err("the panic reaches the caller");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"compiler bug"));
    }
}
