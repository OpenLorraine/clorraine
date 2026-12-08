//! Command-line parsing for the `clorraine` developer driver.
//!
//! The grammar is `clorraine <command> [options] FILE...`. Parsing has one
//! job: turn a raw argument vector into either a validated [`Options`] value, a
//! request for help or the version, or a message naming the malformed input.
//! Every malformed input is a usage error that the caller prints to stderr and
//! answers with exit code 2; parse itself stays silent.
//!
//! Validation is deliberately separate from parsing. A flag can be spelled
//! correctly and still be inapplicable to the chosen command (for example `-o`
//! with `run`), so the rules are applied only once the whole line is read.

use super::toolchain::BuildMode;
use crate::diag::DiagnosticFormat;
use crate::profile::Profile;

/// The command the developer asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Build and run the program.
    Run,
    /// Build the program without running it.
    Build,
    /// Produce the C translation unit only.
    Emit,
    /// Validate and persist an Amiga toolchain and optional emulator paths.
    Setup,
    /// Create a starter Amiga project.
    New,
}

/// The documentation-generator options.
#[derive(Debug, PartialEq, Eq)]
pub struct DocOptions {
    /// Output directory; `build/doc` when absent.
    pub output: Option<String>,
    /// Source files in command-line order.
    pub files: Vec<String>,
}

/// A parsed and validated invocation.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    /// Which command to perform.
    pub command: Command,
    /// Target profile; `host` unless `--profile` overrides it.
    pub profile: Profile,
    /// True when `--profile` was written; `setup` rejects an explicit profile.
    pub profile_explicit: bool,
    /// How the C compiler optimizes the build.
    ///
    /// `Debug` is the default. `Release` uses `-O2`; `Size` uses `-Os` and
    /// keeps the same release processing. The mode never changes the emitted
    /// C, only the C compiler flags.
    pub mode: BuildMode,
    /// Print the generated C after a build or before a run.
    pub emit_c: bool,
    /// Run the Amiga program in FS-UAE, or print the legacy container handoff.
    pub emulator: bool,
    /// Explicit upstream toolchain root; environment and config are considered
    /// only when this option is absent.
    pub toolchain: Option<String>,
    /// Explicit FS-UAE executable for a native Amiga emulator run.
    pub fs_uae: Option<String>,
    /// Explicit user-provided Kickstart 3.1 A1200 ROM for a `hosted-amiga`
    /// emulator run.
    pub kickstart: Option<String>,
    /// Explicit user-provided Kickstart 1.3 ROM for a `hosted-amiga-13`
    /// (A500) emulator run.
    pub kickstart13: Option<String>,
    /// Write the program stdout to `out.txt` and print that path.
    pub capture: bool,
    /// Diagnostic output format.
    pub diagnostics: DiagnosticFormat,
    /// Output file for `emit -o`; without it the C goes to stdout.
    pub output: Option<String>,
    /// Input source files, in command-line order.
    pub files: Vec<String>,
}

/// What a parsed command line asks the driver to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Print the help text and exit zero.
    Help,
    /// Print the version line and exit zero.
    Version,
    /// Print the registry entry for a diagnostic code and exit zero.
    Explain(String),
    /// Generate Markdown from documentation comments.
    Doc(DocOptions),
    /// Perform a command.
    Invoke(Options),
}

/// The help text shown for no command, `-h`, or `--help`.
const HELP: &str = "\
clorraine: build and run Clorraine programs

Usage:
  clorraine <command> [options] FILE...

Commands:
  run     Build and run a program
  build   Build a program without running it
  emit    Print the generated C (or write it with -o)
  setup   Validate and store an Amiga toolchain (and the FS-UAE and Kickstart paths)
  new     Create a starter Amiga project with VS Code tasks (default folder: amiga-starter)

Options:
  -p, --profile <host|hosted-amiga|hosted-amiga-13|freestanding>   Target profile (default: host)
      --release                       Optimize (-O2); strip + section-GC on Linux/Amiga; freestanding/non-Linux and debug keep symbols
      --size                          Optimize for size (-Os); same release processing; cannot combine with --release
      --emit-c                        Print the generated C after building
      --emulator                      Amiga run: verified FS-UAE guest run (marked SDK container: host handoff)
      --toolchain PATH                Toolchain root (setup/build/run; or CLORRAINE_TOOLCHAIN)
      --fs-uae PATH                   FS-UAE executable for an emulator run or setup (or CLORRAINE_FS_UAE, setup, then PATH)
      --kickstart PATH                Kickstart 3.1 A1200 ROM for a hosted-amiga emulator run or setup (or CLORRAINE_KICKSTART, then setup)
      --kickstart13 PATH              Kickstart 1.3 ROM for a hosted-amiga-13 (A500) emulator run or setup (or CLORRAINE_KICKSTART13, then setup)
      --capture                       Write program stdout to out.txt; print its path (verified guest: success only)
  -o FILE                             emit only: write C to FILE (default: stdout)
      --doc [-o DIR] FILE...          Generate Markdown from /// comments (default: build/doc)
      --explain CODE                  Print the registry entry for a diagnostic code
      --diagnostics=json              Print diagnostics as JSON objects on stderr
  -h, --help                          Print this help
  -V, --version                       Print the version

Exit codes:
  0  success (including help, version, and the FS-UAE handoff)
  1  Clorraine diagnostic, missing tool/media, C compiler or guest failure
  2  usage error, invalid/missing toolchain, or invalid emulator, ROM, or timeout selection

A native emulator run uses FS-UAE 3.2.0 or newer: hosted-amiga boots an A1200
with a 512 KB Kickstart 3.1 ROM, hosted-amiga-13 an A500 with a 256 KB
Kickstart 1.3 ROM. A verified guest writes out.txt only on success; a failed guest
prints its output and retains the run. The marked SDK container prints the
FS-UAE host handoff instead.

Host, vamos, and freestanding runs exit with the program's own code. A verified
guest failure exits 1 for every nonzero guest code.
";

/// Returns the help text printed for `-h` and `--help`.
pub fn help_text() -> &'static str {
    HELP
}

/// Returns the version line printed for `-V` and `--version`.
pub fn version_text() -> String {
    format!("clorraine {}", env!("CARGO_PKG_VERSION"))
}

/// Parses and validates the command line.
///
/// `args` excludes the program name. A malformed line returns a message that
/// describes the problem without a prefix; the caller adds the `usage error:`
/// prefix and exits 2.
pub fn parse(args: &[String]) -> Result<Action, String> {
    // `-h`/`-V` are honoured wherever they appear, so `clorraine run --help`
    // behaves like `clorraine --help` instead of being rejected as a flag.
    if args
        .iter()
        .any(|arg| arg == "-h" || arg == "--help")
    {
        return Ok(Action::Help);
    }
    if args
        .iter()
        .any(|arg| arg == "-V" || arg == "--version")
    {
        return Ok(Action::Version);
    }
    if let Some(explain) = explain_argument(args) {
        return explain.map(Action::Explain);
    }
    if let Some(doc) = doc_argument(args) {
        return doc.map(Action::Doc);
    }
    let Some(first) = args.first() else {
        // No command at all is the same as asking for help.
        return Ok(Action::Help);
    };
    let command = match first.as_str() {
        "run" => Command::Run,
        "build" => Command::Build,
        "emit" => Command::Emit,
        "setup" => Command::Setup,
        "new" => Command::New,
        other if other.starts_with('-') => return Err(format!("unknown option '{other}'")),
        other => return Err(format!("unknown command '{other}'")),
    };
    let options = parse_options(command, &args[1..])?;
    validate(&options)?;
    Ok(Action::Invoke(options))
}

/// Reads `--explain` wherever it appears, like `-h` and `-V`.
///
/// The flag is an early-exit mode: a valid argument vector returns the code and
/// the caller ignores the rest, while an incomplete flag is still a usage
/// error. Help and version keep their precedence because their scans run first.
fn explain_argument(args: &[String]) -> Option<Result<String, String>> {
    for (index, arg) in args.iter().enumerate() {
        if arg == "--explain" {
            return Some(
                args.get(index + 1)
                    .cloned()
                    .ok_or_else(|| "--explain needs a value".to_owned()),
            );
        }
        if let Some(code) = arg.strip_prefix("--explain=") {
            return Some(if code.is_empty() {
                Err("--explain needs a value".to_owned())
            } else {
                Ok(code.to_owned())
            });
        }
    }
    None
}

/// Reads the `--doc` mode wherever it appears.
///
/// The documentation generator is a parse-only tool: it accepts files and one
/// output directory, never a profile or a command word. A malformed line still
/// returns its usage message.
fn doc_argument(args: &[String]) -> Option<Result<DocOptions, String>> {
    if !args.iter().any(|argument| argument == "--doc") {
        return None;
    }
    let mut output = None;
    let mut files = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let argument = args[index].as_str();
        match argument {
            "--doc" => {}
            "-o" | "--output" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Some(Err(format!("{argument} needs a value")));
                };
                output = Some(value.clone());
            }
            _ if argument.starts_with("--output=") => {
                output = Some(argument["--output=".len()..].to_owned());
            }
            _ if argument.starts_with("-o=") => {
                output = Some(argument["-o=".len()..].to_owned());
            }
            _ if argument.starts_with('-') => {
                return Some(Err(format!("unknown option '{argument}' in --doc mode")));
            }
            _ => files.push(argument.to_owned()),
        }
        index += 1;
    }
    if files.is_empty() {
        return Some(Err("--doc needs at least one input file".to_owned()));
    }
    Some(Ok(DocOptions { output, files }))
}

/// Reads the options and files after the command word.
fn parse_options(command: Command, rest: &[String]) -> Result<Options, String> {
    let mut options = Options {
        command,
        profile: Profile::Host,
        profile_explicit: false,
        mode: BuildMode::Debug,
        emit_c: false,
        emulator: false,
        toolchain: None,
        fs_uae: None,
        kickstart: None,
        kickstart13: None,
        capture: false,
        diagnostics: DiagnosticFormat::Human,
        output: None,
        files: Vec::new(),
    };
    let mut profile: Option<String> = None;
    let mut profile_explicit = false;
    let mut index = 0;
    while index < rest.len() {
        let arg = rest[index].as_str();
        match arg {
            "-p" | "--profile" => {
                index += 1;
                profile = Some(value(rest, index, arg)?);
                profile_explicit = true;
            }
            "-o" => {
                index += 1;
                options.output = Some(value(rest, index, arg)?);
            }
            "--diagnostics" => {
                index += 1;
                let raw = value(rest, index, arg)?;
                options.diagnostics = DiagnosticFormat::parse(&raw)?;
            }
            "--toolchain" => {
                index += 1;
                options.toolchain = Some(path_value(rest, index, arg)?);
            }
            "--fs-uae" => {
                index += 1;
                options.fs_uae = Some(path_value(rest, index, arg)?);
            }
            "--kickstart" => {
                index += 1;
                options.kickstart = Some(path_value(rest, index, arg)?);
            }
            "--kickstart13" => {
                index += 1;
                options.kickstart13 = Some(path_value(rest, index, arg)?);
            }
            "--release" => select_mode(&mut options.mode, BuildMode::Release)?,
            "--size" => select_mode(&mut options.mode, BuildMode::Size)?,
            "--emit-c" => options.emit_c = true,
            "--emulator" => options.emulator = true,
            "--capture" => options.capture = true,
            _ if arg.starts_with("--profile=") => {
                profile = Some(arg["--profile=".len()..].to_owned());
                profile_explicit = true;
            }
            _ if arg.starts_with("--diagnostics=") => {
                options.diagnostics = DiagnosticFormat::parse(&arg["--diagnostics=".len()..])?;
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option '{arg}'")),
            _ => options.files.push(arg.to_owned()),
        }
        index += 1;
    }
    options.profile_explicit = profile_explicit;
    if let Some(name) = profile {
        options.profile = Profile::parse(&name).ok_or_else(|| {
            format!(
                "unknown profile '{name}' (expected host, hosted-amiga, hosted-amiga-13, or freestanding)"
            )
        })?;
    }
    Ok(options)
}

/// Reads the value that follows a flag, or reports the flag as incomplete.
fn value(rest: &[String], index: usize, flag: &str) -> Result<String, String> {
    rest.get(index)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

/// Reads a literal tool/media path without trimming spaces or interpreting it
/// as shell text. An empty argument is malformed, not an implicit tool default.
fn path_value(rest: &[String], index: usize, flag: &str) -> Result<String, String> {
    let path = value(rest, index, flag)?;
    if path.is_empty() {
        Err(format!("{flag} needs a nonempty path"))
    } else {
        Ok(path)
    }
}

/// Applies one optimization mode to a line that may already name another.
///
/// Repeating the same flag is harmless and accepted. Two different optimized
/// modes are ambiguous: one build cannot be both `-O2` and `-Os`.
fn select_mode(current: &mut BuildMode, requested: BuildMode) -> Result<(), String> {
    if *current == requested {
        return Ok(());
    }
    if *current == BuildMode::Debug {
        *current = requested;
        return Ok(());
    }
    Err("--release and --size are mutually exclusive".to_owned())
}

/// Applies the rules that only hold once the command is known.
fn validate(options: &Options) -> Result<(), String> {
    if options.command == Command::New {
        if options.files.len() > 1 {
            return Err("'new' accepts at most one folder name".to_owned());
        }
        if options.profile_explicit
            || options.mode != BuildMode::Debug
            || options.emit_c
            || options.emulator
            || options.capture
            || options.toolchain.is_some()
            || options.fs_uae.is_some()
            || options.kickstart.is_some()
            || options.kickstart13.is_some()
            || options.output.is_some()
            || options.diagnostics == crate::diag::DiagnosticFormat::Json
        {
            return Err("'new' accepts only a folder name".to_owned());
        }
        return Ok(());
    }
    if options.command == Command::Setup {
        if options.toolchain.is_none() {
            return Err("--toolchain is required with 'setup'".to_owned());
        }
        if !options.files.is_empty() {
            return Err("'setup' does not accept input files".to_owned());
        }
        if options.profile_explicit || options.profile != Profile::Host {
            return Err("--profile is not valid with 'setup'".to_owned());
        }
        if options.diagnostics == crate::diag::DiagnosticFormat::Json {
            return Err("--diagnostics=json is not valid with 'setup'".to_owned());
        }
        if options.mode != BuildMode::Debug {
            return Err("--release and --size are not valid with 'setup'".to_owned());
        }
        if options.output.is_some() {
            return Err("-o is only valid with 'emit'".to_owned());
        }
        if options.emulator || options.capture || options.emit_c {
            return Err("build/run flags are not valid with 'setup'".to_owned());
        }
        return Ok(());
    }
    if options.files.is_empty() {
        return Err("at least one input file is required".to_owned());
    }
    if options.toolchain.is_some()
        && (options.profile == Profile::Host || options.command == Command::Emit)
    {
        return Err("--toolchain is only valid with non-host 'build' or 'run', or 'setup'".to_owned());
    }
    let amiga_emulator = options.command == Command::Run
        && options.emulator
        && matches!(options.profile, Profile::HostedAmiga | Profile::HostedAmiga13);
    if options.fs_uae.is_some() && !amiga_emulator {
        return Err("--fs-uae is only valid with an Amiga 'run --emulator'".to_owned());
    }
    // The machine follows the profile: hosted-amiga boots the A1200 with
    // Kickstart 3.1, hosted-amiga-13 the A500 with Kickstart 1.3.
    if options.kickstart.is_some() && !(amiga_emulator && options.profile == Profile::HostedAmiga) {
        return Err("--kickstart is only valid with a hosted-amiga 'run --emulator' (the A1200); \
                    hosted-amiga-13 boots the A500 with --kickstart13"
            .to_owned());
    }
    if options.kickstart13.is_some() && !(amiga_emulator && options.profile == Profile::HostedAmiga13) {
        return Err("--kickstart13 is only valid with a hosted-amiga-13 'run --emulator' (the A500)".to_owned());
    }
    if options.command == Command::Emit {
        // `emit` stops after producing C, so build-and-run flags do not apply.
        // The emitted C is identical in every build mode.
        match options.mode {
            BuildMode::Debug => {}
            BuildMode::Release => {
                return Err("--release is not valid with 'emit'".to_owned());
            }
            BuildMode::Size => {
                return Err("--size is not valid with 'emit'".to_owned());
            }
        }
        if options.emit_c {
            return Err("--emit-c is not valid with 'emit'".to_owned());
        }
        if options.emulator {
            return Err("--emulator is not valid with 'emit'".to_owned());
        }
        if options.capture {
            return Err("--capture is not valid with 'emit'".to_owned());
        }
        return Ok(());
    }
    // `-o` names the emit destination, never a built artifact.
    if options.output.is_some() {
        return Err("-o is only valid with 'emit'".to_owned());
    }
    if options.command == Command::Build {
        if options.emulator {
            return Err("--emulator is only valid with 'run'".to_owned());
        }
        if options.capture {
            return Err("--capture is only valid with 'run'".to_owned());
        }
    }
    // `--emulator` selects the FS-UAE runner, which only exists on Amiga runs.
    if options.emulator
        && !matches!(options.profile, Profile::HostedAmiga | Profile::HostedAmiga13)
    {
        return Err("--emulator requires an Amiga profile".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds an argument vector from string literals.
    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| (*item).to_owned()).collect()
    }

    /// The parsed invocation, panicking when the line is rejected.
    fn invoke(list: &[&str]) -> Options {
        match parse(&args(list)) {
            Ok(Action::Invoke(options)) => options,
            other => panic!("expected an invocation, got {other:?}"),
        }
    }

    #[test]
    fn no_command_or_a_help_flag_asks_for_help() {
        assert_eq!(parse(&args(&[])), Ok(Action::Help));
        assert_eq!(parse(&args(&["-h"])), Ok(Action::Help));
        assert_eq!(parse(&args(&["--help"])), Ok(Action::Help));
    }

    #[test]
    fn a_version_flag_asks_for_the_version() {
        assert_eq!(parse(&args(&["-V"])), Ok(Action::Version));
        assert_eq!(parse(&args(&["--version"])), Ok(Action::Version));
    }

    #[test]
    fn defaults_are_the_host_profile_and_no_flags() {
        let options = invoke(&["run", "hello.clo"]);
        assert_eq!(options.command, Command::Run);
        assert_eq!(options.profile, Profile::Host);
        assert!(!options.profile_explicit);
        assert_eq!(options.mode, BuildMode::Debug);
        assert!(!options.emit_c && !options.emulator && !options.capture);
        assert_eq!(options.toolchain, None);
        assert_eq!(options.output, None);
        assert_eq!(options.files, ["hello.clo"]);
    }

    #[test]
    fn a_profile_and_output_are_read_from_their_flags() {
        assert_eq!(invoke(&["emit", "-o", "out.c", "a.clo"]).output, Some("out.c".to_owned()));
        assert_eq!(
            invoke(&["run", "--profile", "hosted-amiga", "a.clo"]).profile,
            Profile::HostedAmiga
        );
        assert_eq!(invoke(&["run", "--profile=hosted-amiga", "a.clo"]).profile, Profile::HostedAmiga);
        assert_eq!(
            invoke(&["run", "--profile", "hosted-amiga-13", "a.clo"]).profile,
            Profile::HostedAmiga13
        );
    }

    #[test]
    fn setup_reads_its_toolchain_and_has_no_input_files() {
        let options = invoke(&["setup", "--toolchain", "/opt/amiga"]);
        assert_eq!(options.command, Command::Setup);
        assert_eq!(options.toolchain.as_deref(), Some("/opt/amiga"));
        assert!(options.files.is_empty());
    }

    #[test]
    fn setup_also_reads_the_emulator_paths() {
        let options = invoke(&[
            "setup", "--toolchain", "/opt/amiga", "--fs-uae", "/bin/fs-uae", "--kickstart", "/roms/k.rom",
        ]);
        assert_eq!(options.fs_uae.as_deref(), Some("/bin/fs-uae"));
        assert_eq!(options.kickstart.as_deref(), Some("/roms/k.rom"));
        assert!(parse(&args(&["setup", "--kickstart", "/roms/k.rom"])).is_err(), "setup still needs a toolchain");
    }

    #[test]
    fn new_takes_an_optional_folder_and_nothing_else() {
        assert_eq!(invoke(&["new"]).command, Command::New);
        assert_eq!(invoke(&["new", "game"]).files, ["game"]);
        for line in [
            vec!["new", "a", "b"],
            vec!["new", "-p", "hosted-amiga", "a"],
            vec!["new", "--release"],
            vec!["new", "--toolchain", "/opt/amiga"],
            vec!["new", "--emulator"],
        ] {
            assert!(parse(&args(&line)).is_err(), "{line:?} must be rejected");
        }
    }

    #[test]
    fn setup_rejects_missing_or_extra_arguments() {
        for line in [
            vec!["setup"],
            vec!["setup", "--toolchain", "/opt/amiga", "a.clo"],
            vec!["setup", "--toolchain", "/opt/amiga", "--release"],
            vec!["setup", "--toolchain", "/opt/amiga", "--emulator"],
            vec!["setup", "--profile", "host", "--toolchain", "/opt/amiga"],
            vec!["setup", "--toolchain", "/opt/amiga", "--diagnostics=json"],
        ] {
            assert!(parse(&args(&line)).is_err(), "{line:?} must be rejected");
        }
    }

    #[test]
    fn toolchain_is_only_for_non_host_build_run_and_setup() {
        assert!(parse(&args(&["build", "--toolchain", "/opt/amiga", "a.clo"])).is_err());
        assert!(parse(&args(&["run", "--toolchain", "/opt/amiga", "a.clo"])).is_err());
        assert!(parse(&args(&["emit", "--toolchain", "/opt/amiga", "a.clo"])).is_err());
        assert!(parse(&args(&["build", "--profile", "hosted-amiga", "--toolchain", "/opt/amiga", "a.clo"])).is_ok());
        assert!(parse(&args(&["run", "--profile", "freestanding", "--toolchain", "/opt/amiga", "a.clo"])).is_ok());
    }

    #[test]
    fn the_old_sdk_root_flag_is_not_accepted() {
        assert!(parse(&args(&["build", "--profile", "hosted-amiga", "--sdk-root", "/opt/amiga", "a.clo"])).is_err());
    }

    #[test]
    fn several_input_files_are_kept_in_order() {
        assert_eq!(invoke(&["build", "a.clo", "b.clo"]).files, ["a.clo", "b.clo"]);
    }

    #[test]
    fn the_freestanding_profile_is_accepted_and_documented() {
        assert_eq!(
            invoke(&["run", "--profile", "freestanding", "a.clo"]).profile,
            Profile::Freestanding
        );
        assert!(
            help_text().contains("host|hosted-amiga|hosted-amiga-13|freestanding"),
            "the help text lists the freestanding and A500 profiles"
        );
    }

    #[test]
    fn the_a500_profile_accepts_the_emulator_flag() {
        let options = invoke(&[
            "run",
            "--profile",
            "hosted-amiga-13",
            "--emulator",
            "a.clo",
        ]);
        assert_eq!(options.profile, Profile::HostedAmiga13);
        assert!(options.emulator);
    }

    #[test]
    fn the_size_flag_selects_the_size_mode() {
        assert_eq!(invoke(&["build", "--size", "a.clo"]).mode, BuildMode::Size);
        assert_eq!(invoke(&["run", "--size", "a.clo"]).mode, BuildMode::Size);
    }

    #[test]
    fn the_build_modes_are_mutually_exclusive() {
        assert!(
            parse(&args(&["build", "--release", "--size", "a.clo"])).is_err(),
            "release and size must not be combined"
        );
        assert!(
            parse(&args(&["build", "--size", "--release", "a.clo"])).is_err(),
            "the conflict is order-independent"
        );
        assert_eq!(
            invoke(&["build", "--size", "--size", "a.clo"]).mode,
            BuildMode::Size,
            "repeating the same mode is idempotent"
        );
    }

    #[test]
    fn an_inapplicable_or_malformed_line_is_a_usage_error() {
        for line in [
            vec!["frobnicate", "a.clo"],
            vec!["run"],
            vec!["run", "--nope", "a.clo"],
            vec!["run", "-o", "out.c", "a.clo"],
            vec!["run", "--emulator", "a.clo"],
            vec!["build", "--capture", "a.clo"],
            vec!["build", "--emulator", "a.clo"],
            vec!["emit", "--release", "a.clo"],
            vec!["emit", "--size", "a.clo"],
            vec!["emit", "--emit-c", "a.clo"],
            vec!["run", "--profile", "nope", "a.clo"],
            vec!["--profile"],
        ] {
            assert!(parse(&args(&line)).is_err(), "{line:?} must be rejected");
        }
    }
}
