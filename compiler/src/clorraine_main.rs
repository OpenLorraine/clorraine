//! Command-line entry point for the `clorraine` developer driver.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let status = clc::stack::run_on_compiler_stack(move || clc::clorraine::run(args));
    std::process::exit(status);
}
