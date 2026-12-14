//! Command-line entry point for the `clc` compiler.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // An internal error reports the same text on every run.
    clc::stack::report_panics_without_thread_ids();
    let status = clc::stack::run_on_compiler_stack(move || clc::driver::run(args));
    std::process::exit(status);
}
