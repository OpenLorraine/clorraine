//! Runtime controls for the cleanup shapes and every registered program.
//!
//! These programs once fed the debug comparison between the cleanup the
//! front end planned and the releases the C printer wrote. That comparison
//! and its replay have been retired. The programs stay as permanent runtime
//! controls, which hold whoever decides the cleanup:
//!
//! - each program is compiled in both helper modes
//!   (`CLORRAINE_FORCE_DROP_HELPERS` absent and set to `1`) and is accepted
//!   or rejected as it documents;
//! - an accepted program's C builds under the strict flags with
//!   AddressSanitizer (and UndefinedBehaviorSanitizer when `RDC_UBSAN` is
//!   set) and runs with leak detection and no sanitizer report;
//! - its output and exit status match a fixed expectation: one written next
//!   to the embedded program, the program's own documented expectation
//!   (`expected-output.txt`, a seed's `.expected.txt` or
//!   `.expected-fault.txt`, an `// expect-fault`, `// expect-error` or
//!   `// expect-warning` line, the fuzzer generator's expected output), or,
//!   where none is documented (most examples, some generated families), the
//!   same output and exit status in both helper modes. Two embedded programs
//!   whose spec-derived output an open defect changes today keep their
//!   spec-derived exit status and use the both-modes output check until the
//!   defect is fixed; their spec-derived output stays written next to them.
//!
//! The host group runs the registered inputs (the spec trees, the examples,
//! the benchmarks and the fuzzer seeds), the generated fuzzer programs, the
//! embedded cleanup shapes and two handle probes. An ignored test, run at a
//! phase gate, builds every accepted program on the other three profiles
//! with their compile-matrix lines (an object only on `freestanding`, which
//! has no target runtime) and runs on `hosted-amiga` under `vamos`
//! the programs a gate runs there today (the portable corpus, the
//! benchmarks, the seeds, the generated programs and the runtime faults),
//! and on `hosted-amiga-13` the runtime faults.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long one compiler run may take.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(120);

/// How long one C build may take.
const BUILD_TIMEOUT: Duration = Duration::from_secs(180);

/// How long one program run may take.
const RUN_TIMEOUT: Duration = Duration::from_secs(60);

/// How long one `vamos` run may take.
const AMIGA_RUN_TIMEOUT: Duration = Duration::from_secs(120);

/// How many programs are checked at once.
const WORKERS: usize = 2;

/// The four profiles.
const PROFILES: [&str; 4] = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"];

/// The registered input trees.
const INPUT_DIRS: [&str; 7] = [
    "spec/tests/corpus",
    "spec/tests/run",
    "spec/tests/staged",
    "spec/tests/compile-fail",
    "examples",
    "benchmarks",
    "tools/fuzz/seeds",
];

/// The generated range the fuzzer smoke run covers, before the first seed of
/// every generator family is added.
const GENERATED_COUNT: u64 = 16;

/// The strict host build flags, before the sanitizers.
const STRICT: [&str; 6] = ["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror"];

/// The sanitizer build flags every host run uses.
const SANITIZE: [&str; 3] = ["-fsanitize=address", "-fno-omit-frame-pointer", "-no-pie"];

/// The exit status of a compiler panic.
const PANIC_STATUS: i32 = 101;

/// The C fixture behind the handle probe: every non-null release frees.
const HANDLE_FIXTURE: &str = r#"#include <stdint.h>
#include <stdlib.h>
void *probe_tok_new(int32_t id) {
    int32_t *cell = malloc(sizeof *cell);
    if (cell == NULL) { abort(); }
    *cell = id;
    return cell;
}
void probe_tok_free(void *t) {
    free(t);
}
"#;

// ---------------------------------------------------------------------------
// Scratch space and bounded commands.
// ---------------------------------------------------------------------------

/// The repository root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the compiler crate sits under the repository root").to_path_buf()
}

/// A scratch directory under the repository's build tree that removes
/// itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = root().join("build").join("tmp").join(format!("clc-runtime-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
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

/// What one bounded command produced.
struct Ran {
    /// The exit status, or `None` for a signal or a timeout.
    status: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

/// Runs `command` with no standard input, killing it after `limit`.
fn bounded(mut command: Command, limit: Duration) -> Ran {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap_or_else(|err| panic!("cannot start {command:?}: {err}"));
    let deadline = Instant::now() + limit;
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                timed_out = true;
                break;
            }
            Err(err) => panic!("cannot wait for {command:?}: {err}"),
        }
    }
    let output = child.wait_with_output().unwrap_or_else(|err| panic!("cannot collect {command:?}: {err}"));
    Ran {
        status: if timed_out { None } else { output.status.code() },
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        timed_out,
    }
}

/// The sanitizer flags beyond the address sanitizer.
fn extra_sanitizers() -> Vec<&'static str> {
    if std::env::var_os("RDC_UBSAN").is_some() {
        vec!["-fsanitize=undefined", "-fno-sanitize-recover=all"]
    } else {
        Vec::new()
    }
}

/// Whether a run's standard error carries a sanitizer report.
fn sanitizer_report(stderr: &str) -> bool {
    stderr.contains("Sanitizer") || stderr.contains("runtime error:")
}

/// Normalizes line endings and trailing newlines, as the fuzzer's goldens
/// are compared.
fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").trim_end_matches('\n').to_owned()
}

// ---------------------------------------------------------------------------
// Programs and their expectations.
// ---------------------------------------------------------------------------

/// How a program must compile.
#[derive(Clone, Debug)]
enum Compiles {
    /// Accepted, with these codes among its warnings.
    Accepted(Vec<String>),
    /// Rejected, naming these codes.
    Rejected(Vec<String>),
    /// Accepted or rejected, the same way in both helper modes.
    Either,
}

/// What an accepted program's run must show.
#[derive(Clone, Debug)]
enum Runs {
    /// Exactly this standard output (normalized when `normalized`) and exit
    /// status.
    Output { stdout: String, exit: i32, normalized: bool },
    /// The output contains this fault line and the program does not exit 0.
    Fault(String),
    /// The same output and exit status in both helper modes.
    Consistent,
    /// The same output in both helper modes and this exit status.
    Exits(i32),
}

/// One program and what it documents.
#[derive(Clone, Debug)]
struct Program {
    /// A short name for reports.
    label: String,
    /// The input path, relative to `cwd`.
    input: String,
    /// The directory the compiler runs in.
    cwd: PathBuf,
    /// The arguments its `// cli:` lines add.
    extra: Vec<String>,
    compiles: Compiles,
    runs: Runs,
    /// The profile its `// expect-error` or `// expect-warning` lines are
    /// written for: the one a `// profile:` line names, else `host`, as the
    /// compile-fail suite reads them. `None` when its compile expectation
    /// comes from elsewhere and holds on every hosted profile.
    profile: Option<String>,
    /// Whether it imports a `std.amiga` module, which the host profile does
    /// not provide, so the host rejects it with `E11200`.
    host_rejects: bool,
    /// Whether it has a `main` to run.
    has_main: bool,
    /// Extra C sources to link into a host build.
    fixture: Option<&'static str>,
}

impl Program {
    /// The compile expectation on `profile`: the documented one where it
    /// applies, else the same verdict in both helper modes. A program that
    /// imports a `std.amiga` module is rejected on the host, accepted as
    /// documented on `hosted-amiga`, and either elsewhere.
    fn compiles_on(&self, profile: &str) -> Compiles {
        if self.host_rejects {
            return match profile {
                "host" => Compiles::Rejected(vec!["E11200".to_owned()]),
                "hosted-amiga" => self.compiles.clone(),
                _ => Compiles::Either,
            };
        }
        match &self.profile {
            Some(named) if named != profile => Compiles::Either,
            _ => self.compiles.clone(),
        }
    }
}

/// The arguments of every whole-line `// cli:` comment.
fn cli_flags(text: &str) -> Vec<String> {
    text.lines().filter_map(|line| line.strip_prefix("// cli:")).flat_map(|rest| rest.split_whitespace().map(str::to_owned)).collect()
}

/// The codes of every whole-line `// <key>` comment.
fn annotated(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix(&format!("// {key} ")))
        .flat_map(|rest| rest.split_whitespace().map(str::to_owned))
        .collect()
}

/// Whether the program text declares `main`.
fn declares_main(text: &str) -> bool {
    text.contains("func main(")
}

/// Every `.clo` file under `dir`, recursively.
fn collect_clo(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_clo(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "clo") {
            found.push(path);
        }
    }
}

/// A registered input with the expectation it documents.
fn registered_program(relative: &str) -> Program {
    let root = root();
    let path = root.join(relative);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {relative}: {err}"));
    let extra = cli_flags(&text);
    let errors = annotated(&text, "expect-error");
    let warnings = annotated(&text, "expect-warning");
    let profile = (!errors.is_empty() || !warnings.is_empty())
        .then(|| annotated(&text, "profile:").into_iter().next().unwrap_or_else(|| "host".to_owned()));
    let faults = annotated(&text, "expect-fault");
    let staged = relative.starts_with("spec/tests/staged/");
    let compiles = if staged {
        Compiles::Either
    } else if !errors.is_empty() {
        Compiles::Rejected(errors)
    } else if !warnings.is_empty() && extra.iter().any(|flag| flag == "--deny-warnings") {
        Compiles::Rejected(warnings)
    } else if relative.starts_with("spec/tests/compile-fail/") || !warnings.is_empty() || !faults.is_empty() {
        Compiles::Accepted(warnings)
    } else if relative.starts_with("spec/tests/corpus/") || relative.starts_with("benchmarks/") || relative.starts_with("tools/fuzz/seeds/") {
        Compiles::Accepted(Vec::new())
    } else {
        Compiles::Either
    };
    let sibling = path.with_file_name("expected-output.txt");
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let seed_stdout = path.with_file_name(format!("{stem}.expected.txt"));
    let seed_fault = path.with_file_name(format!("{stem}.expected-fault.txt"));
    let runs = if let Some(code) = faults.first() {
        Runs::Fault(format!("error {code}:"))
    } else if relative.starts_with("tools/fuzz/seeds/") && seed_stdout.exists() {
        Runs::Output { stdout: std::fs::read_to_string(&seed_stdout).expect("the seed golden"), exit: 0, normalized: true }
    } else if relative.starts_with("tools/fuzz/seeds/") && seed_fault.exists() {
        Runs::Fault(normalize(&std::fs::read_to_string(&seed_fault).expect("the seed fault")).trim().to_owned())
    } else if path.file_name().is_some_and(|name| name == "program.clo") && sibling.exists() {
        Runs::Output { stdout: std::fs::read_to_string(&sibling).expect("the recorded output"), exit: 0, normalized: false }
    } else {
        Runs::Consistent
    };
    let host_rejects = matches!(compiles, Compiles::Accepted(_)) && text.contains("from std.amiga.");
    Program {
        label: relative.to_owned(),
        input: relative.to_owned(),
        cwd: root,
        extra,
        compiles,
        runs,
        profile,
        host_rejects,
        has_main: declares_main(&text),
        fixture: None,
    }
}

/// Every registered input, in path order.
fn registered_programs() -> Vec<Program> {
    let root = root();
    let mut found = Vec::new();
    for dir in INPUT_DIRS {
        collect_clo(&root.join(dir), &mut found);
    }
    let mut relative: Vec<String> =
        found.iter().map(|path| path.strip_prefix(&root).expect("under the root").to_string_lossy().replace('\\', "/")).collect();
    relative.sort();
    relative.dedup();
    relative.iter().map(|path| registered_program(path)).collect()
}

/// Writes the generated fuzzer programs for `seeds` into `dir` with the
/// generator's expected output where it has one, and returns them.
fn generated_programs(dir: &Path, seeds: &[u64]) -> Vec<Program> {
    let script = r#"import sys
sys.path.insert(0, sys.argv[1])
from fuzz import fuzz
out = sys.argv[2]
for seed in [int(s) for s in sys.argv[3:]]:
    source, expected = fuzz.generate_case(seed)
    with open(f"{out}/generated-{seed}.clo", "w", encoding="utf-8") as handle:
        handle.write(source)
    if expected is not None:
        with open(f"{out}/generated-{seed}.expected.txt", "w", encoding="utf-8") as handle:
            handle.write(expected)
"#;
    let output = Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .arg(root().join("tools"))
        .arg(dir)
        .args(seeds.iter().map(u64::to_string))
        .output()
        .expect("python3 runs the fuzzer's generator");
    assert!(output.status.success(), "the generator failed: {}", String::from_utf8_lossy(&output.stderr));
    seeds
        .iter()
        .map(|seed| {
            let golden = dir.join(format!("generated-{seed}.expected.txt"));
            let runs = match std::fs::read_to_string(&golden) {
                Ok(stdout) => Runs::Output { stdout, exit: 0, normalized: true },
                Err(_) => Runs::Consistent,
            };
            Program {
                label: format!("generated-{seed}"),
                input: format!("generated-{seed}.clo"),
                cwd: dir.to_path_buf(),
                extra: Vec::new(),
                compiles: Compiles::Accepted(Vec::new()),
                runs,
                profile: None,
                host_rejects: false,
                has_main: true,
                fixture: None,
            }
        })
        .collect()
}

/// The first seed of every generator family at or after zero.
fn family_representatives() -> Vec<u64> {
    let output = Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg("import sys\nsys.path.insert(0, sys.argv[1])\nfrom fuzz import fuzz\nprint(' '.join(str(s) for s in fuzz.family_representatives(0)))\n")
        .arg(root().join("tools"))
        .output()
        .expect("python3 runs the fuzzer's generator");
    assert!(output.status.success(), "the generator failed: {}", String::from_utf8_lossy(&output.stderr));
    let seeds: Vec<u64> = String::from_utf8_lossy(&output.stdout).split_whitespace().map(|seed| seed.parse().expect("a seed")).collect();
    assert!(seeds.len() >= 6, "every generator family has a representative: {seeds:?}");
    seeds
}

/// The generated smoke seeds: the bounded range plus each family's first
/// seed.
fn generated_seeds() -> Vec<u64> {
    let mut seeds: Vec<u64> = (0..GENERATED_COUNT).collect();
    seeds.extend(family_representatives());
    seeds.sort_unstable();
    seeds.dedup();
    seeds
}

// ---------------------------------------------------------------------------
// Compiling, building and running.
// ---------------------------------------------------------------------------

/// How one compiler run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Accepted,
    Rejected,
    /// A panic, a signal, a timeout, or an exit that fits neither.
    Broken,
}

/// Compiles `program` for `profile` in one helper mode into `out`.
fn compile(program: &Program, profile: &str, forced: bool, out: &Path) -> (Verdict, String) {
    let _ = std::fs::remove_file(out);
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command
        .current_dir(&program.cwd)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()))
        .env("LC_ALL", "C")
        .arg("--profile")
        .arg(profile)
        .args(&program.extra)
        .arg("-o")
        .arg(out)
        .arg(&program.input);
    if forced {
        command.env("CLORRAINE_FORCE_DROP_HELPERS", "1");
    }
    let ran = bounded(command, COMPILE_TIMEOUT);
    let diagnostics = format!("{}{}", ran.stdout, ran.stderr);
    let verdict = match ran.status {
        Some(0) if out.exists() => Verdict::Accepted,
        Some(status) if status > 0 && status != PANIC_STATUS && !out.exists() && !diagnostics.trim().is_empty() => Verdict::Rejected,
        _ => Verdict::Broken,
    };
    (verdict, diagnostics)
}

/// Checks a verdict and its diagnostics against an expectation.
fn check_compile(expect: &Compiles, verdict: Verdict, diagnostics: &str) -> Result<(), String> {
    match (expect, verdict) {
        (_, Verdict::Broken) => Err(format!("the compiler failed:\n{diagnostics}")),
        (Compiles::Accepted(codes), Verdict::Accepted) | (Compiles::Rejected(codes), Verdict::Rejected) => {
            match codes.iter().find(|code| !diagnostics.contains(code.as_str())) {
                Some(code) => Err(format!("the diagnostics do not name {code}:\n{diagnostics}")),
                None => Ok(()),
            }
        }
        (Compiles::Either, _) => Ok(()),
        (Compiles::Accepted(_), Verdict::Rejected) => Err(format!("rejected, but documented as accepted:\n{diagnostics}")),
        (Compiles::Rejected(_), Verdict::Accepted) => Err("accepted, but documented as rejected".to_owned()),
    }
}

/// Builds `c` into `program_path` with the strict host flags and the
/// sanitizers, plus a fixture and extra link arguments; an object only when
/// there is no `main`.
fn host_build(dir: &Path, c: &Path, program_path: &Path, has_main: bool, fixture: Option<&str>, link: &[&str]) -> Result<(), String> {
    let mut cc = Command::new("cc");
    cc.args(STRICT).args(SANITIZE).args(extra_sanitizers());
    if !has_main {
        cc.arg("-c");
    }
    cc.arg("-o").arg(program_path).arg(c);
    if let Some(fixture) = fixture {
        let path = dir.join("fixture.c");
        std::fs::write(&path, fixture).expect("write the fixture");
        cc.arg(path);
    }
    cc.args(link);
    let built = bounded(cc, BUILD_TIMEOUT);
    if built.status == Some(0) {
        Ok(())
    } else {
        Err(format!("the strict C build failed:\n{}", built.stderr))
    }
}

/// Runs a built host program in a private directory with leak detection.
fn host_run(dir: &Path, program_path: &Path) -> Ran {
    let rundir = dir.join("run");
    let _ = std::fs::remove_dir_all(&rundir);
    std::fs::create_dir_all(&rundir).expect("the run directory");
    let mut run = Command::new(program_path);
    run.current_dir(&rundir)
        .env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=0")
        .env("UBSAN_OPTIONS", "print_stacktrace=1");
    bounded(run, RUN_TIMEOUT)
}

/// Checks one run against an expectation, where it fixes the output.
fn check_run(runs: &Runs, ran: &Ran) -> Result<(), String> {
    if ran.timed_out {
        return Err("the program did not finish".to_owned());
    }
    match runs {
        Runs::Output { stdout, exit, normalized } => {
            let (got, want) = if *normalized { (normalize(&ran.stdout), normalize(stdout)) } else { (ran.stdout.clone(), stdout.clone()) };
            if got != want {
                Err(format!("standard output:\n--- expected\n{want}\n--- got\n{got}\n--- stderr\n{}", ran.stderr))
            } else if ran.status != Some(*exit) {
                Err(format!("exit status {:?}, expected {exit}:\n{}", ran.status, ran.stderr))
            } else {
                Ok(())
            }
        }
        Runs::Fault(line) => {
            let output = normalize(&format!("{}\n{}", ran.stdout, ran.stderr));
            if !output.lines().any(|candidate| candidate.trim() == line.as_str() || candidate.starts_with(line.as_str())) {
                Err(format!("no fault line `{line}`:\n{output}"))
            } else if ran.status == Some(0) {
                Err("exit status 0 after a fault".to_owned())
            } else {
                Ok(())
            }
        }
        Runs::Exits(exit) if ran.status != Some(*exit) => Err(format!("exit status {:?}, expected {exit}:\n{}", ran.status, ran.stderr)),
        Runs::Exits(_) | Runs::Consistent => Ok(()),
    }
}

/// What one helper mode produced on the host: the verdict, and the run's
/// status and output when it ran.
type HostResult = (Verdict, Option<(Option<i32>, String)>);

/// Checks `program` on the host in both helper modes, optionally adding
/// link arguments to every build; returns the failures and the ordinary
/// mode's result.
fn check_host(program: &Program, link: &[&str]) -> (Vec<String>, HostResult) {
    let scratch = ScratchDir::new("host");
    let mut failures = Vec::new();
    let mut results: Vec<HostResult> = Vec::new();
    let expect = program.compiles_on("host");
    for forced in [false, true] {
        let mode = if forced { "forced helpers" } else { "ordinary" };
        let tag = format!("{} [{mode}]", program.label);
        let c = scratch.path().join("out.c");
        let (verdict, diagnostics) = compile(program, "host", forced, &c);
        if let Err(message) = check_compile(&expect, verdict, &diagnostics) {
            failures.push(format!("{tag}: {message}"));
            results.push((verdict, None));
            continue;
        }
        if verdict != Verdict::Accepted {
            results.push((verdict, None));
            continue;
        }
        let built = scratch.path().join(if program.has_main { "prog" } else { "prog.o" });
        if let Err(message) = host_build(scratch.path(), &c, &built, program.has_main, program.fixture, link) {
            failures.push(format!("{tag}: {message}"));
            results.push((verdict, None));
            continue;
        }
        if !program.has_main {
            results.push((verdict, None));
            continue;
        }
        let ran = host_run(scratch.path(), &built);
        if sanitizer_report(&ran.stderr) {
            failures.push(format!("{tag}: a sanitizer reported an error:\n{}", ran.stderr));
        }
        if let Err(message) = check_run(&program.runs, &ran) {
            failures.push(format!("{tag}: {message}"));
        }
        results.push((verdict, Some((ran.status, ran.stdout))));
    }
    if failures.is_empty() && results[0] != results[1] {
        failures.push(format!("{}: the two helper modes differ: {:?} and {:?}", program.label, results[0], results[1]));
    }
    (failures, results.swap_remove(0))
}

/// Runs `check` over `programs` on a few workers and collects every failure
/// in program order.
fn check_all<F>(programs: &[Program], check: F) -> Vec<String>
where
    F: Fn(&Program) -> Vec<String> + Sync,
{
    let next = AtomicUsize::new(0);
    let found: Mutex<BTreeMap<usize, Vec<String>>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(program) = programs.get(at) else { break };
                let failures = check(program);
                found.lock().expect("the failure list").insert(at, failures);
            });
        }
    });
    found.into_inner().expect("the failure list").into_values().flatten().collect()
}

/// Requires no failures, showing at most forty.
fn assert_clean(tag: &str, checked: usize, failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{tag}: {} failures over {checked} programs:\n{}",
        failures.len(),
        failures.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
    eprintln!("{tag}: {checked} programs checked");
}

// ---------------------------------------------------------------------------
// The programs.
// ---------------------------------------------------------------------------

/// A program whose only owned value is the handle `hold` creates, built
/// without the standard library so it compiles on every profile; on the
/// host its handle functions come from the C fixture, and `main` returns
/// 3 + 1 - 4.
const OMIT_PROGRAM: &str = r#"module probe.omit;

handle Tok freedBy freeTok;

ffi probeomit {
    func probe_tok_new(id: i32): Tok;
    func probe_tok_free(take t: Tok): void;
}

func hold(n: i32): i32 {
    let t: Tok = probe_tok_new(n);
    return n;
}

func freeTok(take t: Tok): void {
    probe_tok_free(take t);
}

func sum(a: i32, b: i32): i32 {
    return a + b;
}

func main(): i32 {
    return sum(1, 2) + hold(1) - 4;
}
"#;

/// Small host programs for the cleanup shapes: reached and unreached `defer`
/// registrations, switch clause cleanup, loop initializers, aggregate
/// replacement, stores through raw aliases, conditionals whose arms move,
/// lend or rewrite the destination, and module initializers.
const EMBEDDED: &[(&str, &str)] = &[
    (
        "reached",
        r#"module probe.reached;
import { println } from std.io;
func run(early: bool): i32 {
    if (early) { return 1; }
    defer { println("registered"); }
    return 3;
}
func main(): i32 {
    println("early"); run(true);
    println("late"); run(false);
    return 0;
}
"#,
    ),
    (
        "siblings",
        r#"module probe.siblings;
import { println } from std.io;
func run(early: bool): i32 {
    if (early) { defer { println("first"); } return 1; } else { defer { println("second"); } return 2; }
}
func main(): i32 {
    run(true); run(false);
    return 0;
}
"#,
    ),
    (
        "clause",
        r#"module probe.clause;
import { println } from std.io;
func pick(k: i32): i32 {
    switch (k) {
        case 1:
            defer { println("one"); }
        case 2:
            println("two");
            break;
        default:
            defer { println("other"); }
    }
    return 0;
}
func main(): i32 {
    switch (1) { case 1: defer { return 7 - pick(1) - pick(3); } }
    return 0;
}
"#,
    ),
    (
        "loop_init",
        r#"module probe.loopinit;
import { println } from std.io;
func step(): i32 { return 1; }
func main(): i32 {
    for (let s: String = $"text {1}"; false; ) {
        println(s);
        break;
    }
    if (true) { println("after"); }
    let n: i32 = 0;
    for (let t: String = $"flat {2}"; n < 3; n = n + step()) {
        println(t);
        if (n == 1) { break; }
    }
    return 0;
}
"#,
    ),
    (
        "replacement",
        r#"module probe.replace;
import { println } from std.io;
import { String, stringOf } from std.text;
struct H { xs: String[1]; }
func mk(): H { return H { xs: [stringOf("a")] }; }
func main(): i32 { let v: H = mk(); v = mk(); println("end"); return 0; }
"#,
    ),
    (
        "raw_alias",
        r#"module probe.alias;
import { String, stringOf, clone } from std.text;
struct Wrap { xs: String[2]; s: String; }
func mk(): String[2] { return [stringOf("a"), stringOf("bb")]; }
func wrap(): Wrap { return Wrap { xs: mk(), s: stringOf("ccc") }; }
func arrayField(): i32 {
    let w: Wrap = wrap();
    unsafe {
        let p: raw Wrap = &w;
        w.xs = p.xs;
    }
    return i32(len(w.xs[1]));
}
func stringField(): i32 {
    let w: Wrap = wrap();
    unsafe {
        let p: raw Wrap = &w;
        w.s = p.s;
    }
    return i32(len(w.s));
}
func derefField(): i32 {
    let w: Wrap = wrap();
    unsafe {
        let p: raw Wrap = &w;
        w.s = (*p).s;
    }
    return i32(len(w.s));
}
func derefArray(): i32 {
    let w: Wrap = wrap();
    unsafe {
        let p: raw Wrap = &w;
        w.xs = (*p).xs;
    }
    return i32(len(w.xs[0]));
}
func unrelated(): i32 {
    let w: Wrap = wrap();
    let s: String = stringOf("x");
    unsafe {
        let p: raw Wrap = &w;
        s = clone(p.s);
    }
    return i32(len(s)) + i32(len(w.s));
}
func main(): i32 {
    return arrayField() + stringField() + derefField() + derefArray() + unrelated() - 13;
}
"#,
    ),
    (
        "generic",
        r#"module probe.generic;
import { println } from std.io;
import { String, stringOf } from std.text;
func unused<T>(take x: T): T {
    let y: T = x;
    return y;
}
func keep<T>(take x: T, take y: T, pick: bool): T {
    let r: T = pick ? x : y;
    return r;
}
func main(): i32 {
    let s: String = keep<String>(stringOf("a"), stringOf("b"), true);
    println(s);
    return keep<i32>(1, 2, false) - 2;
}
"#,
    ),
    ("flat_break", FLAT_BREAK_PROGRAM),
    ("shared_rung", SHARED_RUNG_PROGRAM),
    (
        "discard_conditional_field",
        r#"module probe.discardcondfield;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func run(ok: bool, c: bool): i32 {
    let t: String = stringOf("t");
    ok ? Pair { a: c ? stringOf("p") : stringOf("q"), b: t } : Pair { a: stringOf("x"), b: t };
    return 0;
}
func main(): i32 {
    println("start");
    return run(true, true) + run(true, false) + run(false, true);
}
"#,
    ),
    (
        "discard_conditional_call",
        r#"module probe.discardcondcall;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func mkS(take s: String): String { return s; }
func run(ok: bool, c: bool): i32 {
    let t: String = stringOf("t");
    ok ? Pair { a: c ? mkS(c ? stringOf("p") : stringOf("q")) : stringOf("r"), b: t } : Pair { a: stringOf("x"), b: t };
    return 0;
}
func main(): i32 {
    println("start");
    return run(true, true) + run(true, false) + run(false, true);
}
"#,
    ),
    (
        "discard_generic_struct_conditional",
        r#"module probe.discardgeneric;
import { println } from std.io;
import { String, stringOf } from std.text;
struct W<T> { v: T; s: String; }
struct Box { name: String; n: i32; }
func dis<T>(ok: bool, c: bool, take x: T, take y: T): T {
    ok ? W<T> { v: x, s: c ? stringOf("p") : stringOf("q") } : W<T> { v: y, s: stringOf("z") };
    return x;
}
func run(ok: bool, c: bool): void {
    let r: String = dis<String>(ok, c, stringOf("xx"), stringOf("y"));
    let n: i32 = dis<i32>(ok, c, 4, 5);
    let b: Box = dis<Box>(ok, c, Box { name: stringOf("bx"), n: 1 }, Box { name: stringOf("by"), n: 2 });
    println($"[{r}] {n} [{b.name}] {b.n}");
}
func main(): i32 {
    run(true, true);
    run(true, false);
    run(false, false);
    return 0;
}
"#,
    ),
    (
        "return_conditional_field",
        r#"module probe.returncondfield;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func pick(ok: bool, c: bool): Pair {
    return ok ? Pair { a: c ? note("p") : note("q"), b: note("r") } : Pair { a: note("s"), b: note("t") };
}
func main(): i32 {
    let x: Pair = pick(true, true);
    let y: Pair = pick(true, false);
    let z: Pair = pick(false, true);
    println($"{x.a}{x.b} {y.a}{y.b} {z.a}{z.b}");
    return 0;
}
"#,
    ),
    (
        "return_fixed_array_field",
        r#"module probe.retfixedfield;
import { println } from std.io;
import { String, stringOf } from std.text;
struct W { v: String[2]; s: String; }
func mkW(take v: String[2]): W { return W { v: v, s: stringOf("s") }; }
func main(): i32 {
    let w: W = mkW([stringOf("a"), stringOf("b")]);
    println($"[{w.v[0]}] [{w.v[1]}] [{w.s}]");
    return 0;
}
"#,
    ),
    (
        "discard_generic_fixed_array",
        r#"module probe.discardgenericfixed;
import { println } from std.io;
import { String, stringOf } from std.text;
func mk<T>(take v: T): T { println("mk"); return v; }
func f<T>(ok: bool, take x: T, take y: T): T {
    ok ? mk<T>(y) : x;
    return x;
}
func main(): i32 {
    let r: String[2] = f<String[2]>(true, [stringOf("xa"), stringOf("xb")], [stringOf("ya"), stringOf("yb")]);
    println($"[{r[0]}] [{r[1]}]");
    return 0;
}
"#,
    ),    (
        "stored_literal_arm_fixed_array_field",
        r#"module probe.storedlitarm;
import { println } from std.io;
import { String, stringOf } from std.text;
struct FA { xs: String[2]; s: String; }
struct Wrap { f: FA; n: i32; }
func note(t: str): String { println($"note {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func eat(take f: FA): i32 { println($"eat {f.xs[0]}{f.s}"); return 1; }
func run(ok: bool, c: bool): i32 {
    let f: FA = ok ? FA { xs: arr("a"), s: c ? note("p") : note("q") } : FA { s: note("t"), xs: c ? arr("b") : arr("c") };
    f = !ok ? FA { xs: arr("d"), s: note("d") } : FA { xs: arr("e"), s: c ? note("p") : note("q") };
    let w: Wrap = Wrap { f: FA { xs: arr("i"), s: note("i") }, n: 0 };
    w.f = ok ? FA { xs: arr("g"), s: note("g") } : FA { xs: arr("h"), s: note("h") };
    let fs: FA[2] = [FA { xs: arr("0"), s: note("0") }, FA { xs: arr("1"), s: note("1") }];
    let i: i32 = 1;
    fs[i] = ok ? FA { xs: arr("j"), s: note("j") } : FA { xs: arr("k"), s: note("k") };
    println($"{f.xs[0]}{f.s} {w.f.xs[1]}{w.f.s} {fs[1].xs[0]}{fs[1].s}");
    return eat(ok ? FA { xs: arr("m"), s: c ? note("p") : note("q") } : FA { xs: arr("n"), s: note("n") }) - 1;
}
func main(): i32 {
    return run(true, true) + run(true, false) + run(false, true);
}
"#,
    ),
    (
        "fixed_array_return_literal_elements",
        r#"module probe.fixedretlit;
import { println } from std.io;
import { String, stringOf } from std.text;
struct H { xs: String[1]; }
struct FA { xs: String[2]; s: String; }
func one(t: str): String[1] { return [stringOf(t)]; }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func mkHs(a: str): H[2] { return [H { xs: one(a) }, H { xs: [stringOf("w")] }]; }
func mkFs(c: bool): FA[2] {
    let k: String = stringOf("k");
    defer { println(k); }
    return [FA { xs: arr("a"), s: stringOf("s") }, FA { s: stringOf("t"), xs: c ? arr("b") : arr("c") }];
}
func main(): i32 {
    let h: H[2] = mkHs("h");
    let f: FA[2] = mkFs(false);
    println($"{h[0].xs[0]}{h[1].xs[0]} {f[0].xs[1]}{f[1].s}{f[1].xs[0]}");
    return 0;
}
"#,
    ),
    (
        "generic_return_literal_pinned_field",
        r#"module probe.genretlit;
import { println } from std.io;
import { String, stringOf } from std.text;
struct W<T> { v: T; xs: String[1]; s: String; }
func one(t: str): String[1] { return [stringOf(t)]; }
func note(t: str): String { println($"note {t}"); return stringOf(t); }
func mk<T>(c: bool, take x: T): W<T> { return W<T> { v: x, xs: one("g"), s: c ? note("p") : note("q") }; }
func mkAll<T>(take x: T): W<T>[1] { return [W<T> { v: x, xs: one("e"), s: note("e") }]; }
func main(): i32 {
    let a: W<String> = mk<String>(true, stringOf("a"));
    let b: W<i32> = mk<i32>(false, 2);
    let e: W<String>[1] = mkAll<String>(stringOf("e"));
    println($"{a.v}{a.s}{a.xs[0]} {b.v}{b.s} {e[0].v}{e[0].s}");
    return 0;
}
"#,
    ),    (
        "built_literal_nested_arrays",
        r#"module probe.builtnested;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Inner { x: String; y: String; }
struct G { grid: String[2][2]; inners: Inner[2]; s: String; }
struct GW<T> { grid: T[2][2]; s: String; }
func mkRow(k: str): String[2] { return [stringOf(k), stringOf(k)]; }
func note(t: str): String { println($"note {t}"); return stringOf(t); }
func mkG(c: bool): G {
    return G { grid: [mkRow("a"), c ? mkRow("b") : [stringOf("c"), note("c")]], inners: [Inner { x: note("i"), y: c ? note("j") : note("k") }, Inner { x: stringOf("m"), y: stringOf("n") }], s: note("s") };
}
func mkG2(c: bool): G {
    let k: String = stringOf("k");
    defer { println(k); }
    return G { s: note("s"), grid: [[stringOf("a"), note("b")], mkRow("d")], inners: [Inner { y: note("i"), x: note("j") }, Inner { x: stringOf("m"), y: c ? note("p") : note("q") }] };
}
func mkGW<T>(take a: T, take b: T, take c: T, take d: T): GW<T> { return GW<T> { grid: [[a, b], [c, d]], s: note("w") }; }
func run(ok: bool, c: bool): void {
    let g: G = ok ? G { grid: [mkRow("x"), [note("y"), stringOf("z")]], inners: [Inner { x: note("1"), y: note("2") }, Inner { x: note("3"), y: c ? note("4") : note("5") }], s: note("t") } : mkG(c);
    g = !ok ? mkG2(c) : G { s: note("u"), grid: [c ? mkRow("v") : mkRow("w"), mkRow("q")], inners: [Inner { x: note("6"), y: note("7") }, Inner { x: note("8"), y: note("9") }] };
    G { grid: [mkRow("d1"), [note("d2"), stringOf("d3")]], inners: [Inner { x: note("d4"), y: c ? note("d5") : note("d6") }, Inner { x: stringOf("m"), y: stringOf("n") }], s: note("ds") };
    println($"{g.grid[1][0]}{g.inners[1].y}{g.s}");
}
func main(): i32 {
    run(true, true); run(true, false); run(false, true); run(false, false);
    let w: GW<String> = mkGW<String>(stringOf("a"), stringOf("b"), stringOf("c"), stringOf("d"));
    let v: GW<i32> = mkGW<i32>(1, 2, 3, 4);
    println($"{w.grid[1][0]}{w.s} {v.grid[1][1]}");
    return 0;
}
"#,
    ),
    (
        "assigned_arm_moves_destination_field",
        r#"module probe.assignedarmmovesdestinationfield;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
struct FA { xs: String[2]; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func main(): i32 {
    let ok: bool = true;
    let p: Pair = Pair { a: note("a0"), b: note("b0") };
    p = ok ? Pair { a: p.b, b: note("y") } : Pair { a: note("s"), b: note("t") };
    println($"{p.a}{p.b}");
    return 0;
}
"#,
    ),
    (
        "assigned_arm_conditional_field_moves_destination",
        r#"module probe.assignedarmconditionalfieldmovesdestination;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
struct FA { xs: String[2]; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func main(): i32 {
    let ok: bool = true;
    let c: bool = true;
    let p: Pair = Pair { a: note("a0"), b: note("b0") };
    p = ok ? Pair { a: c ? p.a : note("x"), b: note("y") } : Pair { a: note("s"), b: note("t") };
    println($"{p.a}{p.b}");
    return 0;
}
"#,
    ),
    (
        "assigned_arm_moves_destination_fixed_array",
        r#"module probe.assignedarmmovesdestinationfixedarray;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
struct FA { xs: String[2]; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func main(): i32 {
    let ok: bool = true;
    let f: FA = FA { xs: arr("i"), s: note("i") };
    f = ok ? FA { xs: f.xs, s: note("y") } : FA { xs: arr("b"), s: note("t") };
    println($"{f.xs[0]}{f.s}");
    return 0;
}
"#,
    ),
    (
        "assigned_arm_conditional_field_reads_destination",
        r#"module probe.assignedarmconditionalfieldreadsdestination;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func main(): i32 {
    let ok: bool = true;
    let c: bool = true;
    let p: Pair = Pair { a: note("a0"), b: note("b0") };
    p = ok ? Pair { a: c ? p.a : note("x"), b: note("y") } : Pair { a: note("s"), b: note("t") };
    println($"{p.a}{p.b}");
    return 0;
}
"#,
    ),
    (
        "assigned_arms_move_or_clone_destination_fields",
        r#"module probe.assignedarmsmoveorclonedestinationfields;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
struct FA { xs: String[2]; s: String; }
struct Out { p: Pair; n: i32; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { println($"arr {t}"); return [stringOf(t), stringOf(t)]; }
func eat(take p: Pair): i32 { println($"eat {p.a}{p.b}"); return 1; }
func eatF(take f: FA): i32 { println($"eatF {f.xs[0]}{f.xs[1]}{f.s}"); return 1; }
func main(): i32 {
    let ok: bool = true;
    let c: bool = true;
    let p: Pair = Pair { a: note("a0"), b: note("b0") };
    p = ok ? Pair { a: c ? p.a : note("x"), b: note("y") } : Pair { a: note("s"), b: note("t") };
    let o: Out = Out { p: Pair { a: note("oa"), b: note("ob") }, n: 0 };
    o.p = ok ? Pair { a: c ? clone(o.p.b) : note("x"), b: note("y") } : Pair { a: note("s"), b: note("t") };
    let q: Pair = Pair { a: note("qa"), b: note("qb") };
    q = !ok ? q : Pair { b: c ? clone(q.a) : note("x"), a: note("y") };
    println($"{p.a}{p.b} {o.p.a}{o.p.b} {q.a}{q.b}");
    return 0;
}
"#,
    ),    (
        "assigned_arm_moves_through_conditional_of_destination",
        r#"module probe.assignedarmmovesthroughconditionalofdestination;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func run(ok: bool, c: bool, d: bool): void {
    let p: Pair = mkP();
    let q: Pair = mkP();
    p = ok ? Pair { a: (c ? p : mkP()).a, b: note("y") } : Pair { a: note("x"), b: note("z") };
    p = ok ? Pair { a: note("y"), b: (c ? p : q).b } : Pair { a: note("x"), b: note("z") };
    p = ok ? Pair { a: (c ? (d ? p : mkP()) : mkP()).a, b: (d ? p : mkP()).b } : mkP();
    for (let i: i32 = 0; i < 2; i = i + 1) {
        p = ok ? Pair { a: (c ? p : mkP()).a, b: note("l") } : Pair { a: note("x"), b: note("z") };
    }
    println($"{p.a}{p.b}");
}
func main(): i32 {
    run(true, true, true);
    run(true, false, true);
    run(true, true, false);
    run(false, true, true);
    return 0;
}
"#,
    ),
    (
        "assigned_arm_moves_fixed_array_through_conditional_of_destination",
        r#"module probe.assignedarmmovesfixedarraythroughconditional;
import { println } from std.io;
import { String, stringOf } from std.text;
struct FX { xs: String[2]; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func mkFX(): FX { return FX { xs: arr("mx"), s: note("ms") }; }
func run(ok: bool, c: bool): void {
    let p: FX = mkFX();
    p = ok ? FX { xs: (c ? p : mkFX()).xs, s: note("y") } : FX { xs: arr("x"), s: note("z") };
    println($"{p.xs[0]}{p.s}");
}
func main(): i32 {
    run(true, true);
    run(true, false);
    run(false, true);
    return 0;
}
"#,
    ),
    (
        "generic_arm_moves_through_conditional_of_destination",
        r#"module probe.genericarmmovesthroughconditional;
import { println } from std.io;
import { String, stringOf } from std.text;
struct G<T> { a: T; b: T; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func g<T>(ok: bool, c: bool, take p: G<T>, take q: G<T>, take z: T, take e: G<T>): G<T> {
    p = ok ? G<T> { a: (c ? p : q).a, b: z } : e;
    return p;
}
func main(): i32 {
    let r: G<String> = g<String>(true, true, G<String> { a: note("pa"), b: note("pb") }, G<String> { a: note("qa"), b: note("qb") }, note("z"), G<String> { a: note("ea"), b: note("eb") });
    let s: G<String> = g<String>(true, false, G<String> { a: note("pa"), b: note("pb") }, G<String> { a: note("qa"), b: note("qb") }, note("z"), G<String> { a: note("ea"), b: note("eb") });
    let i: G<i32> = g<i32>(true, true, G<i32> { a: 1, b: 2 }, G<i32> { a: 3, b: 4 }, 5, G<i32> { a: 6, b: 7 });
    println($"{r.a}{r.b} {s.a}{s.b} {i.a}{i.b}");
    return 0;
}
"#,
    ),
    (
        "assigned_arm_field_work_runs_in_field_order",
        r#"module probe.assignedarmfieldworkrunsinfieldorder;
import { println } from std.io;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
struct PV { v: String[2]; a: String; }
struct W { v: String[2]; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func mk(take a: String[2]): String[2] { return a; }
func mkS(take a: String): String { return a; }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func run(ok: bool, c: bool): void {
    let p: Pair = mkP();
    let q: Pair = mkP();
    q = ok ? Pair { a: (c ? p : mkP()).a, b: note("y") } : Pair { a: note("x"), b: note("z") };
    let y: String[2] = arr("y");
    let w: W = W { v: arr("i"), s: note("i") };
    w = ok ? W { v: c ? mk(y) : arr("q"), s: note("s") } : W { v: arr("b"), s: note("t") };
    let r: Pair = mkP();
    let v: PV = PV { v: arr("i"), a: note("i") };
    v = ok ? PV { v: arr("x"), a: (c ? r : mkP()).a } : PV { v: arr("b"), a: note("t") };
    let s: String = note("s0");
    let u: W = W { v: arr("i"), s: note("i") };
    u = ok ? W { v: arr("x"), s: mkS(s) } : W { v: arr("b"), s: note("t") };
    println($"{q.a} {w.v[0]}{w.s} {v.v[0]}{v.a} {u.v[0]}{u.s}");
}
func main(): i32 {
    run(true, true);
    run(true, false);
    run(false, true);
    return 0;
}
"#,
    ),
    (
        "arm_fixed_array_field_filled_by_a_take_call",
        r#"module probe.armfixedarrayfieldfilledbyatakecall;
import { println } from std.io;
import { String, stringOf } from std.text;
struct W { v: String[2]; s: String; }
struct W2 { s: String; v: String[2]; }
struct WW { w: W; t: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func mk(take a: String[2]): String[2] { return a; }
func pick(ok: bool, take y: String[2]): W {
    return ok ? W { v: mk(y), s: note("s") } : W { v: arr("b"), s: note("t") };
}
func run(ok: bool): void {
    let y: String[2] = arr("y");
    let w: W = W { v: arr("i"), s: note("i") };
    w = ok ? W { v: mk(y), s: note("s") } : W { v: arr("b"), s: note("t") };
    let y2: String[2] = arr("y");
    let w2: W2 = W2 { s: note("i"), v: arr("i") };
    w2 = ok ? W2 { s: note("s"), v: mk(y2) } : W2 { s: note("t"), v: arr("b") };
    let y3: String[2] = arr("y");
    let ww: WW = WW { w: W { v: arr("i"), s: note("i") }, t: note("i") };
    ww = ok ? WW { w: W { v: mk(y3), s: note("s") }, t: note("t") } : WW { w: W { v: arr("b"), s: note("t") }, t: note("u") };
    let y4: String[2] = arr("y");
    let l: W = ok ? W { v: mk(y4), s: note("s") } : W { v: arr("b"), s: note("t") };
    let r: W = pick(ok, arr("r"));
    let y5: String[2] = arr("y");
    for (let i: i32 = 0; i < 2; i = i + 1) {
        let x: W = W { v: arr("i"), s: note("i") };
        x = ok ? W { v: mk(y5), s: note("s") } : W { v: arr("b"), s: note("t") };
        println($"{x.v[0]}{x.s}");
        y5 = arr("z");
    }
    println($"{w.v[0]}{w.s} {w2.v[0]}{w2.s} {ww.w.v[0]}{ww.t} {l.v[0]}{l.s} {r.v[0]}{r.s}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "generic_arm_field_filled_by_a_take_call",
        r#"module probe.genericarmfieldfilledbyatakecall;
import { println } from std.io;
import { String, stringOf } from std.text;
struct G<T> { v: T; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func mkT<T>(take a: T): T { return a; }
func genA<T>(ok: bool, take x: T, take z: T, take u: T): void {
    let g: G<T> = G<T> { v: z, s: note("g") };
    g = ok ? G<T> { v: mkT<T>(x), s: note("s") } : G<T> { v: u, s: note("t") };
    println($"{g.s}");
}
func genR<T>(ok: bool, take x: T, take u: T): G<T> {
    return ok ? G<T> { v: mkT<T>(x), s: note("s") } : G<T> { v: u, s: note("t") };
}
func run(ok: bool): void {
    genA<String[2]>(ok, arr("x"), arr("z"), arr("u"));
    let r: G<String[2]> = genR<String[2]>(ok, arr("x"), arr("u"));
    genA<String>(ok, note("x"), note("z"), note("u"));
    genA<i32>(ok, 1, 2, 3);
    println($"{r.v[0]}{r.s}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "assigned_arm_lends_destination_writably",
        r#"module probe.assignedarmlendsdestinationwritably;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func bump(borrow p: Pair): String { println($"bump {p.a}{p.b}"); p.b = stringOf("new"); return stringOf("r"); }
func rebuild(borrow p: Pair): Pair { println($"rebuild {p.a}{p.b}"); p.b = stringOf("new"); return Pair { a: stringOf("ra"), b: clone(p.b) }; }
func rawBump(r: raw Pair): String { unsafe { (*r).b = stringOf("rawnew"); } return stringOf("rr"); }
func look(const p: Pair): String { return clone(p.b); }
func run(ok: bool): void {
    let p: Pair = mkP();
    p = ok ? Pair { a: bump(p), b: note("n") } : Pair { a: note("s"), b: note("t") };
    p = ok ? rebuild(p) : mkP();
    p = ok ? Pair { a: p.bump(), b: note("m") } : mkP();
    unsafe {
        p = ok ? Pair { a: rawBump(&p), b: note("w") } : mkP();
    }
    let q: Pair = mkP();
    p = ok ? Pair { a: bump(q), b: look(p) } : mkP();
    println($"{p.a}{p.b} {q.b}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "assigned_call_lends_destination_writably",
        r#"module probe.assignedcalllendsdestinationwritably;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
struct Box2 { p: Pair; n: i32; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func rebuild(borrow p: Pair): Pair { println($"rebuild {p.a}{p.b}"); p.b = stringOf("new"); return Pair { a: stringOf("ra"), b: clone(p.b) }; }
func again(const p: Pair): Pair { return Pair { a: clone(p.b), b: clone(p.a) }; }
func main(): i32 {
    let ok: bool = true;
    let p: Pair = mkP();
    p = rebuild(p);
    p = p.rebuild();
    p = again(p);
    let bx: Box2 = Box2 { p: mkP(), n: 1 };
    bx.p = rebuild(bx.p);
    bx.p = ok ? rebuild(bx.p) : mkP();
    println($"{p.a}{p.b} {bx.p.a}{bx.p.b}");
    return 0;
}
"#,
    ),
    (
        "element_store_lends_destination_writably",
        r#"module probe.elementstorelendsdestinationwritably;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func bump(borrow p: Pair): String { println($"bump {p.a}{p.b}"); p.b = stringOf("new"); return stringOf("r"); }
func rebuild(borrow p: Pair): Pair { println($"rebuild {p.a}{p.b}"); p.b = stringOf("new"); return Pair { a: stringOf("ra"), b: clone(p.b) }; }
func run(ok: bool, i: i32): void {
    let xs: Pair[2] = [mkP(), mkP()];
    xs[0] = ok ? rebuild(xs[0]) : mkP();
    xs[0] = rebuild(xs[0]);
    xs[1] = ok ? Pair { a: bump(xs[1]), b: note("n") } : mkP();
    xs[i] = ok ? rebuild(xs[0]) : mkP();
    xs[i] = rebuild(xs[0]);
    xs[i] = ok ? Pair { a: bump(xs[i]), b: note("n") } : mkP();
    xs[1] = ok ? Pair { a: bump(xs[0]), b: note("o") } : mkP();
    println($"{xs[0].a}{xs[0].b} {xs[1].a}{xs[1].b}");
}
func main(): i32 {
    run(true, 0);
    run(false, 0);
    run(true, 1);
    return 0;
}
"#,
    ),
    (
        "assigned_arm_moves_into_a_call_argument_literal",
        r#"module probe.assignedarmmovesintoacallargumentliteral;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func look(const p: Pair): String { return clone(p.a); }
func eatP(take q: Pair): String { return clone(q.a); }
func first(xs: String[2]): String { return clone(xs[0]); }
func firstT(take xs: String[2]): String { return clone(xs[0]); }
func wrap(take q: Pair): Pair { return q; }
func run(ok: bool, c: bool): void {
    let p: Pair = mkP();
    p = ok ? Pair { a: look(Pair { a: p.b, b: note("x") }), b: note("y") } : Pair { a: note("s"), b: note("t") };
    p = ok ? Pair { a: eatP(Pair { a: p.b, b: note("x") }), b: note("y") } : Pair { a: note("s"), b: note("t") };
    p = ok ? Pair { a: first([p.b, note("e")]), b: note("y") } : Pair { a: note("s"), b: note("t") };
    p = ok ? Pair { a: firstT([p.b, note("e")]), b: note("y") } : mkP();
    p = ok ? wrap(Pair { a: p.b, b: note("x") }) : mkP();
    p = ok ? Pair { a: look(c ? Pair { a: p.b, b: note("x") } : mkP()), b: note("y") } : mkP();
    p = ok ? Pair { a: look(Pair { a: clone(p.b), b: note("x") }), b: note("y") } : mkP();
    println($"{p.a}{p.b}");
}
func main(): i32 {
    run(true, true);
    run(true, false);
    run(false, true);
    return 0;
}
"#,
    ),
    (
        "fixed_array_arm_lends_destination_writably",
        r#"module probe.fixedarrayarmlendsdestinationwritably;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
struct H { v: String[2]; n: i32; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func bump(borrow p: Pair): String { p.b = stringOf("new"); return stringOf("r"); }
func bumpAll(borrow xs: Pair[2]): String { xs[1].b = stringOf("all"); return stringOf("ba"); }
func rebuildAll(borrow xs: Pair[2]): Pair[2] { xs[0].b = stringOf("rall"); return [mkP(), mkP()]; }
func redo(borrow v: String[2]): String[2] { v[1] = stringOf("w"); return [stringOf("n0"), stringOf("n1")]; }
func run(ok: bool, c: bool, i: i32): void {
    let xs: Pair[2] = [mkP(), mkP()];
    xs = ok ? [mkP(), Pair { a: bump(xs[0]), b: note("y") }] : [mkP(), mkP()];
    xs = ok ? [Pair { a: bumpAll(xs), b: note("y") }, mkP()] : [mkP(), mkP()];
    xs = ok ? rebuildAll(xs) : [mkP(), mkP()];
    xs = ok ? [mkP(), Pair { a: bump(xs[0]), b: note("y") }] : (c ? rebuildAll(xs) : [mkP(), mkP()]);
    let v: String[2] = [stringOf("a"), stringOf("b")];
    v = ok ? redo(v) : [stringOf("x"), stringOf("y")];
    let h: H = H { v: [stringOf("c"), stringOf("d")], n: 1 };
    h.v = ok ? redo(h.v) : [stringOf("x"), stringOf("y")];
    let m: String[2][2] = [[stringOf("e"), stringOf("f")], [stringOf("g"), stringOf("h")]];
    m[i] = ok ? redo(m[i]) : [stringOf("x"), stringOf("y")];
    m[1] = ok ? redo(m[1]) : [stringOf("x"), stringOf("y")];
    v = redo(v);
    println($"{xs[0].b}{xs[1].b} {v[0]}{v[1]} {h.v[1]} {m[0][1]}{m[1][1]}");
}
func main(): i32 {
    run(true, true, 0);
    run(false, true, 1);
    run(false, false, 1);
    return 0;
}
"#,
    ),
    (
        "call_through_func_value_lends_destination_writably",
        r#"module probe.callthroughfuncvaluelendsdestinationwritably;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
struct Ops { f: func(borrow Pair): Pair; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func rebuild(borrow p: Pair): Pair { p.b = stringOf("new"); return Pair { a: stringOf("ra"), b: clone(p.b) }; }
func bump(borrow p: Pair): String { p.b = stringOf("nb"); return stringOf("r"); }
func viaParam(ok: bool, g: func(borrow Pair): Pair): void {
    let p: Pair = mkP();
    p = ok ? g(p) : mkP();
    p = g(p);
    println($"{p.a}{p.b}");
}
func run(ok: bool): void {
    let p: Pair = mkP();
    let fv: func(borrow Pair): Pair = rebuild;
    p = fv(p);
    p = ok ? fv(p) : mkP();
    let fb: func(borrow Pair): String = bump;
    p = ok ? Pair { a: fb(p), b: note("y") } : mkP();
    let ops: Ops = Ops { f: rebuild };
    p = ops.f(p);
    p = ok ? ops.f(p) : mkP();
    println($"{p.a}{p.b}");
}
func main(): i32 {
    run(true);
    run(false);
    viaParam(true, rebuild);
    viaParam(false, rebuild);
    return 0;
}
"#,
    ),
    (
        "call_through_func_typed_global_lends_destination_writably",
        r#"module probe.callthroughfunctypedgloballendsdestinationwritably;
import { println } from std.io;
import { String, stringOf, clone } from std.text;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func rebuild(borrow p: Pair): Pair { p.b = stringOf("new"); return Pair { a: stringOf("ra"), b: clone(p.b) }; }
func bump(borrow p: Pair): String { p.b = stringOf("nb"); return stringOf("r"); }
let gf: func(borrow Pair): Pair = rebuild;
let gs: func(borrow Pair): String = bump;
func run(ok: bool): void {
    let p: Pair = mkP();
    p = gf(p);
    p = ok ? gf(p) : mkP();
    p = ok ? Pair { a: gs(p), b: note("y") } : mkP();
    println($"{p.a}{p.b}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "arm_field_after_a_take_field_moves_into_a_call_argument_literal",
        r#"module probe.armfieldafteratakefieldmovesintoacallargumentliteral;
import { println } from std.io;
import { String, stringOf } from std.text;
struct W { v: String; s: String; }
struct W3 { a: String; v: String; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mk(take a: String): String { return a; }
func lookW(w: W): String { return stringOf("l"); }
func lookPair(a: String, w: W): String { return stringOf("lp"); }
func wrapW(w: W): W { return W { v: stringOf("wv"), s: stringOf("ws") }; }
func run(ok: bool): void {
    let y: String = note("y0");
    let w: W = W { v: note("v0"), s: note("s0") };
    w = ok ? W { v: mk(y), s: lookW(W { v: w.v, s: note("i") }) } : W { v: note("z"), s: note("e") };
    let y2: String = note("y1");
    w = ok ? W { v: mk(y2), s: lookW(wrapW(W { v: w.v, s: note("i") })) } : W { v: note("z"), s: note("e") };
    let y3: String = note("y2");
    w = ok ? W { v: mk(y3), s: lookPair(note("a"), W { v: w.v, s: note("i") }) } : W { v: note("z"), s: note("e") };
    let y4: String = note("y3");
    let z4: String = note("z3");
    let x: W3 = W3 { a: note("a0"), v: note("v0"), s: note("s0") };
    x = ok ? W3 { a: mk(y4), v: lookW(W { v: x.v, s: note("i") }), s: mk(z4) } : W3 { a: note("p"), v: note("q"), s: note("r") };
    let y5: String = note("y5");
    let r: W = ok ? W { v: mk(y5), s: lookW(W { v: w.v, s: note("i") }) } : W { v: note("z"), s: note("e") };
    println($"{w.s} {x.a}{x.v}{x.s} {r.v}{r.s}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "fixed_array_arm_field_after_a_take_field_moves_into_a_call_argument_literal",
        r#"module probe.fixedarrayarmfieldafteratakefieldmovesintoacallargumentliteral;
import { println } from std.io;
import { String, stringOf } from std.text;
struct WA { v: String[2]; s: String; }
struct G<T> { v: T; s: String; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf(t)]; }
func mkA(take a: String[2]): String[2] { return a; }
func lookWA(w: WA): String { return stringOf("la"); }
func mkT<T>(take a: T): T { return a; }
func lookG<T>(g: G<T>): String { return stringOf("lg"); }
func gen<T>(ok: bool, take y: T, take w: G<T>, take e: G<T>): G<T> {
    w = ok ? G<T> { v: mkT<T>(y), s: lookG<T>(G<T> { v: w.v, s: note("i") }) } : e;
    return w;
}
func run(ok: bool): void {
    let y: String[2] = arr("y0");
    let w: WA = WA { v: arr("v0"), s: note("s0") };
    w = ok ? WA { v: mkA(y), s: lookWA(WA { v: w.v, s: note("i") }) } : WA { v: arr("z"), s: note("e") };
    let a: G<String> = gen<String>(ok, note("y"), G<String> { v: note("v"), s: note("s") }, G<String> { v: note("ev"), s: note("es") });
    let b: G<String[2]> = gen<String[2]>(ok, arr("y"), G<String[2]> { v: arr("v"), s: note("s") }, G<String[2]> { v: arr("ev"), s: note("es") });
    println($"{w.v[0]}{w.s} {a.s} {b.s}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "arm_array_field_of_take_call_elements",
        r#"module probe.armarrayfieldoftakecallelements;
import { println } from std.io;
import { String, stringOf } from std.text;
struct F { s: String; xs: String[2]; }
struct F3 { s: String; xs: String[3]; }
struct FG { s: String; g: String[2][2]; }
struct P { a: String; }
struct FP { s: String; ps: P[2]; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mk(take a: String): String { return a; }
func run(ok: bool): void {
    let y: String = note("y");
    let z: String = note("z");
    let t: F = ok ? F { s: note("s"), xs: [mk(y), mk(z)] } : F { s: note("a"), xs: [note("b"), note("c")] };
    let y2: String = note("y2");
    let z2: String = note("z2");
    t = ok ? F { s: note("s"), xs: [mk(y2), mk(z2)] } : F { s: note("a"), xs: [note("b"), note("c")] };
    let y3: String = note("y3");
    let z3: String = note("z3");
    let w3: String = note("w3");
    let t3: F3 = ok ? F3 { s: note("s"), xs: [mk(y3), note("m"), mk(z3)] } : F3 { s: note("a"), xs: [note("b"), note("c"), mk(w3)] };
    let u: String = note("u");
    let v: String = note("v");
    let g1: String = note("g1");
    let g2: String = note("g2");
    let tg: FG = ok ? FG { s: note("s"), g: [[mk(u), mk(v)], [mk(g1), mk(g2)]] } : FG { s: note("a"), g: [[note("b"), note("c")], [note("d"), note("e")]] };
    let p1: String = note("p1");
    let p2: String = note("p2");
    let tp: FP = ok ? FP { s: note("s"), ps: [P { a: mk(p1) }, P { a: mk(p2) }] } : FP { s: note("a"), ps: [P { a: note("b") }, P { a: note("c") }] };
    println($"{t.s}{t.xs[0]}{t.xs[1]} {t3.xs[2]} {tg.g[1][1]} {tp.ps[1].a}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "generic_and_returned_arm_array_field_of_take_call_elements",
        r#"module probe.genericandreturnedarmarrayfieldoftakecallelements;
import { println } from std.io;
import { String, stringOf } from std.text;
struct F { s: String; xs: String[2]; }
struct G<T> { s: String; xs: T[2]; }
func note(t: str): String { println($"arm {t}"); return stringOf(t); }
func mk(take a: String): String { return a; }
func mkT<T>(take a: T): T { return a; }
func gen<T>(ok: bool, take y: T, take z: T, take e: G<T>): G<T> {
    let t: G<T> = ok ? G<T> { s: note("s"), xs: [mkT<T>(y), mkT<T>(z)] } : e;
    return t;
}
func pick(ok: bool, take y: String, take z: String): F {
    return ok ? F { s: note("s"), xs: [mk(y), mk(z)] } : F { s: note("a"), xs: [note("b"), note("c")] };
}
func run(ok: bool): void {
    let a: G<String> = gen<String>(ok, note("y"), note("z"), G<String> { s: note("e"), xs: [note("e0"), note("e1")] });
    let b: G<i32> = gen<i32>(ok, 1, 2, G<i32> { s: note("e"), xs: [3, 4] });
    let c: F = pick(ok, note("y"), note("z"));
    println($"{a.s}{a.xs[1]} {b.s} {c.s}{c.xs[1]}");
}
func main(): i32 {
    run(true);
    run(false);
    return 0;
}
"#,
    ),
    (
        "nested_arm_take_call_in_literal_arm",
        r#"module probe.nestedarmtakecallinliteralarm;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct Q1 { p: P; }
struct G<T> { v: T; }
struct H<T> { g: G<T>; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkT<T>(take a: T): T { return a; }
func bound(ok: bool, c: bool): void {
    let y: String = note("y");
    let t: Q1 = ok ? Q1 { p: c ? P { a: mk(y) } : P { a: note("r") } } : Q1 { p: P { a: note("e") } };
    println(t.p.a);
}
func assigned(ok: bool, c: bool): void {
    let y: String = note("y");
    let t: Q1 = Q1 { p: P { a: note("i") } };
    t = ok ? Q1 { p: c ? P { a: mk(y) } : P { a: note("r") } } : Q1 { p: P { a: note("e") } };
    println(t.p.a);
}
func returned(ok: bool, c: bool, take y: String): Q1 {
    return ok ? Q1 { p: c ? P { a: mk(y) } : P { a: note("r") } } : Q1 { p: P { a: note("e") } };
}
func gen<T>(ok: bool, c: bool, take y: T, take r: T, take e: T): H<T> {
    let t: H<T> = ok ? H<T> { g: c ? G<T> { v: mkT<T>(y) } : G<T> { v: r } } : H<T> { g: G<T> { v: e } };
    return t;
}
func run(ok: bool, c: bool): void {
    let q: Q1 = returned(ok, c, note("y"));
    let a: H<String> = gen<String>(ok, c, note("y"), note("r"), note("e"));
    let b: H<i32> = gen<i32>(ok, c, 1, 2, 3);
    let d: H<P> = gen<P>(ok, c, P { a: note("y") }, P { a: note("r") }, P { a: note("e") });
    bound(ok, c);
    assigned(ok, c);
    println($"{q.p.a} {a.g.v} {b.g.v} {d.g.v.a}");
}
func main(): i32 {
    run(true, true);
    run(true, false);
    run(false, true);
    return 0;
}
"#,
    ),
    (
        "initializer_conditional_fields",
        r#"module probe.initializerconditionalfields;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct R { a: String; b: String; }
struct Q { p: P; s: String; }
struct W { q: Q; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func countR(r: R): i32 { return i32(len(r.a)) + i32(len(r.b)); }
func cntQ(q: Q): i32 { return i32(len(q.p.a)) + i32(len(q.s)); }
func cntW(w: W): i32 { return cntQ(w.q); }
let okG: bool = true;
let cG: bool = false;
let dG: bool = true;
let gN: i32 = cntP(P { a: cG ? note("d") : note("o") });
let g1: i32 = countR(okG ? R { a: note("x"), b: note("y") } : R { a: note("p"), b: note("q") });
let g2: i32 = countR(R { a: cG ? note("d") : (okG ? note("e") : note("f")), b: note("z") });
let g3: i32 = countR(R { a: note("m"), b: cG ? note("d") : note("o") });
let g4: i32 = cntW(W { q: cG ? Q { p: P { a: note("d") }, s: note("s") } : Q { p: P { a: note("o") }, s: note("t") } });
let g5: i32 = cntQ(Q { p: cG ? mkP("a") : mkP("b"), s: note("s") });
let g6: i32 = cntP(P { a: cG ? mkP("m").a : note("o") });
func main(): i32 {
    println($"{gN} {g1} {g2} {g3} {g4} {g5} {g6}");
    return 0;
}
"#,
    ),
    (
        "initializer_conditional_arrays",
        r#"module probe.initializerconditionalarrays;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct N { a: String; n: i32; }
struct A { xs: String[2]; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkN(): N { return N { a: stringOf("n"), n: 3 }; }
func cntA(a: A): i32 { return i32(len(a.xs[0])) + i32(len(a.xs[1])); }
let okG: bool = true;
let cG: bool = false;
let dG: bool = true;
let g1: i32 = cntA(A { xs: cG ? [note("a"), note("b")] : [note("c"), note("d")] });
let g2: i32 = cntA(okG ? A { xs: cG ? [note("a"), note("b")] : [note("c"), note("d")] } : A { xs: [note("e"), note("f")] });
let g3: i32 = cntA(A { xs: [cG ? note("a") : note("b"), note("c")] });
let g4: i32 = cntA(okG ? A { xs: [cG ? note("a") : note("b"), note("c")] } : A { xs: [note("e"), note("f")] });
let g5: i32 = cntA(okG ? A { xs: dG ? [cG ? note("a") : note("b"), mkP("c").a] : [note("c"), note("d")] } : A { xs: [note("e"), note("f")] });
let g6: i32 = cntA(A { xs: [cG ? note("a") : (dG ? note("b") : mkP("c").a), mkN().a] });
let g7: i32 = cntA(A { xs: cG ? [mkP("a").a, note("b")] : [note("c"), mkN().a] });
let g8: i32 = cntA(okG ? A { xs: [cG ? mkP("a").a : note("b"), note("c")] } : A { xs: [note("e"), note("f")] });
func main(): i32 {
    println($"{g1} {g2} {g3} {g4} {g5} {g6} {g7} {g8}");
    return 0;
}
"#,
    ),
    (
        "initializer_moved_conditional_arms",
        r#"module probe.initializermovedconditionalarms;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct Q { p: P; s: String; }
struct W { q: Q; }
struct K { p: P; n: i32; }
struct N { a: String; n: i32; }
struct G<T> { v: T; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkN(): N { return N { a: stringOf("n"), n: 3 }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func eatP(take p: P): i32 { return i32(len(p.a)); }
func cntQ(q: Q): i32 { return i32(len(q.p.a)) + i32(len(q.s)); }
func cntW(w: W): i32 { return cntQ(w.q); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func cntG(g: G<String>): i32 { return i32(len(g.v)); }
let okG: bool = true;
let cG: bool = false;
let dG: bool = true;
let g1: i32 = cntP(okG ? P { a: cG ? note("d") : note("o") } : P { a: note("h") });
let g2: i32 = cntP(!okG ? P { a: note("h") } : P { a: cG ? note("d") : (dG ? note("e") : mk(note("f"))) });
let g3: i32 = cntQ(okG ? Q { p: cG ? P { a: note("d") } : mkP("o"), s: note("s") } : Q { p: P { a: note("h") }, s: note("t") });
let g4: i32 = cntW(okG ? W { q: cG ? Q { p: P { a: note("d") }, s: note("s") } : Q { p: P { a: note("o") }, s: note("t") } } : W { q: Q { p: P { a: note("h") }, s: note("u") } });
let g5: i32 = cntP(okG ? P { a: cG ? mkP("m").a : note("o") } : P { a: mkP("n").a });
let g6: i32 = cntK(okG ? K { p: cG ? mkP("s") : mkP("t"), n: mkN().n } : K { p: mkP("u"), n: 1 });
let g7: i32 = cntW(okG ? W { q: cG ? Q { p: mkP("d"), s: mkP("s").a } : Q { p: P { a: note("o") }, s: note("t") } } : W { q: Q { p: P { a: note("h") }, s: note("u") } });
let g8: i32 = cntG(okG ? G<String> { v: cG ? note("d") : note("o") } : G<String> { v: note("h") });
let g9: i32 = eatP(okG ? P { a: cG ? note("d") : note("o") } : P { a: note("h") });
func main(): i32 {
    println($"{g1} {g2} {g3} {g4} {g5} {g6} {g7} {g8} {g9}");
    return 0;
}
"#,
    ),
    (
        "initializer_take_conditional_field_reads",
        r#"module probe.initializertakeconditionalfieldreads;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct Q { p: P; s: String; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkK(): K { return K { p: P { a: stringOf("k") }, n: 2 }; }
func eatP(take p: P): i32 { return i32(len(p.a)); }
func eatQ(take q: Q): i32 { return i32(len(q.p.a)) + i32(len(q.s)); }
let okG: bool = true;
let cG: bool = false;
let dG: bool = true;
let g1: i32 = eatP(okG ? P { a: dG ? mkP("b").a : note("w") } : P { a: note("E") });
let g2: i32 = eatP(!okG ? P { a: note("E") } : P { a: !dG ? note("w") : mkP("b").a });
let g3: i32 = eatP(okG ? P { a: dG ? mkK().p.a : note("w") } : P { a: note("E") });
let g4: i32 = eatP(okG ? P { a: dG ? (cG ? mkP("x").a : note("y")) : note("w") } : P { a: note("E") });
let g5: i32 = eatQ(okG ? Q { p: dG ? P { a: mkP("b").a } : P { a: note("w") }, s: note("s") } : Q { p: P { a: note("E") }, s: note("t") });
let g6: i32 = eatQ(okG ? Q { p: dG ? mkK().p : P { a: note("w") }, s: note("s") } : Q { p: P { a: note("E") }, s: note("t") });
func main(): i32 {
    println($"{g1} {g2} {g3} {g4} {g5} {g6}");
    return 0;
}
"#,
    ),
    (
        "initializer_conditional_array_call_arms",
        r#"module probe.initializerconditionalarraycallarms;
import { println } from std.io;
import { String, stringOf } from std.text;
struct A1 { xs: String[2]; }
struct R2 { xs: String[2][2]; }
func note(t: str): String { return stringOf(t); }
func arr(t: str): String[2] { return [stringOf(t), stringOf("v")]; }
func arr2(): String[2][2] { return [[stringOf("p"), stringOf("q")], [stringOf("r"), stringOf("s")]]; }
func cntA1(a: A1): i32 { return i32(len(a.xs[0])) + i32(len(a.xs[1])); }
func cntR(r: R2): i32 { return i32(len(r.xs[1][0])); }
let okG: bool = true;
let cG: bool = false;
let dG: bool = true;
let g1: i32 = cntA1(A1 { xs: cG ? [note("a"), note("b")] : arr("u") });
let g2: i32 = cntA1(A1 { xs: cG ? arr("c") : arr("u") });
let g3: i32 = cntA1(okG ? A1 { xs: cG ? [note("a"), note("b")] : arr("u") } : A1 { xs: [note("e"), note("f")] });
let g4: i32 = cntA1(okG ? A1 { xs: cG ? arr("c") : arr("u") } : A1 { xs: [note("e"), note("f")] });
let g5: i32 = cntA1(A1 { xs: cG ? arr("c") : (dG ? arr("u") : [note("a"), note("b")]) });
let g6: i32 = cntR(R2 { xs: [cG ? arr("a") : arr("b"), [note("c"), note("d")]] });
let g7: i32 = cntR(R2 { xs: cG ? arr2() : [arr("b"), [note("c"), note("d")]] });
let g8: i32 = cntR(okG ? R2 { xs: [arr("x"), cG ? arr("a") : [note("e"), note("f")]] } : R2 { xs: arr2() });
func main(): i32 {
    println($"{g1} {g2} {g3} {g4} {g5} {g6} {g7} {g8}");
    return 0;
}
"#,
    ),
    (
        "nested_literal_arm_conditional_field_saves",
        r#"module probe.nestedliteralarmconditionalfieldsaves;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct KA { xs: String[2]; n: i32; }
struct BW { w: W; }
struct G<T> { v: T; }
struct GK<T> { g: G<T>; n: i32; }
struct GW<T> { k: GK<T>; s: String; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkPP(take a: String): P { return P { a: a }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func cntW(w: W): i32 { return i32(len(w.k.p.a)) + w.k.n + i32(len(w.s)); }
func mkK(): K { return K { p: P { a: stringOf("k") }, n: 9 }; }
func mkT<T>(take a: T): T { return a; }
func cntG<T>(g: G<T>): i32 { return 1; }
func run0(ok: bool, c: bool): void { let t: K = ok ? K { p: c ? P { a: c ? note("a") : note("b") } : P { a: note("r") }, n: 1 } : mkK(); println($"{t.p.a} {t.n}"); }
func run1(ok: bool, c: bool): void { let t: K = mkK(); t = ok ? K { p: c ? P { a: c ? note("a") : note("b") } : P { a: note("r") }, n: 1 } : mkK(); println($"{t.p.a}"); }
func run2(ok: bool, c: bool): void { println($"{cntK(ok ? K { p: c ? P { a: c ? note("a") : note("b") } : P { a: note("r") }, n: 1 } : mkK())}"); }
func f3(ok: bool, c: bool): K { return ok ? K { p: c ? P { a: c ? note("a") : note("b") } : P { a: note("r") }, n: 1 } : mkK(); } func run3(ok: bool, c: bool): void { let t: K = f3(ok, c); println($"{t.p.a}"); }
func run4(ok: bool, c: bool): void { let i: i32 = 0; while (i < 2) { let t: K = ok ? K { p: c ? P { a: c ? note("a") : note("b") } : P { a: note("r") }, n: 1 } : mkK(); println($"{t.p.a}"); i = i + 1; } }
func h5<T>(ok: bool, c: bool, take a: T, take b: T, take r: T, take e: T): GK<T> { return ok ? GK<T> { g: c ? G<T> { v: c ? mkT<T>(a) : mkT<T>(b) } : G<T> { v: r }, n: 1 } : GK<T> { g: G<T> { v: e }, n: 2 }; } func run5(ok: bool, c: bool): void { let a: GK<String> = h5<String>(ok, c, note("a"), note("b"), note("r"), note("e")); let b: GK<i32> = h5<i32>(ok, c, 1, 2, 3, 4); let d: GK<P> = h5<P>(ok, c, mkP("a"), mkP("b"), mkP("r"), mkP("e")); println($"{a.g.v} {b.g.v} {d.g.v.a}"); }
func run6(ok: bool, c: bool): void { let t: K = ok ? K { p: c ? P { a: c ? note("a") : (ok ? note("b") : note("q")) } : (ok ? P { a: c ? note("x") : note("y") } : mkP("z")), n: 1 } : mkK(); println($"{t.p.a}"); }
func run7(ok: bool, c: bool): void { let ks: K[2] = [mkK(), mkK()]; ks[1] = ok ? K { p: c ? P { a: c ? note("a") : note("b") } : P { a: note("r") }, n: 1 } : mkK(); println($"{ks[1].p.a}"); }
func run8(ok: bool, c: bool): void { let t: W = ok ? W { k: c ? K { p: c ? P { a: c ? note("a") : note("b") } : mkP("q"), n: 1 } : mkK(), s: note("s") } : W { k: mkK(), s: note("t") }; println($"{t.k.p.a}"); }
func run9(ok: bool, c: bool): void { let y2: String = note("y"); let i: i32 = 0; let t: K = mkK(); while (i < 2) { t = ok ? K { p: c ? P { a: c ? note("a") : mk(y2) } : P { a: note("r") }, n: 1 } : mkK(); i = i + 1; y2 = note("w"); } println($"{t.p.a}"); }
func main(): i32 {
    run0(true, true);
    run0(true, false);
    run0(false, true);
    run1(true, true);
    run1(true, false);
    run1(false, true);
    run2(true, true);
    run2(true, false);
    run2(false, true);
    run3(true, true);
    run3(true, false);
    run3(false, true);
    run4(true, true);
    run4(true, false);
    run4(false, true);
    run5(true, true);
    run5(true, false);
    run5(false, true);
    run6(true, true);
    run6(true, false);
    run6(false, true);
    run7(true, true);
    run7(true, false);
    run7(false, true);
    run8(true, true);
    run8(true, false);
    run8(false, true);
    run9(true, true);
    run9(true, false);
    run9(false, true);
    return 0;
}
"#,
    ),
    (
        "nested_literal_field_work_in_turn",
        r#"module probe.nestedliteralfieldworkinturn;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct KA { xs: String[2]; n: i32; }
struct BW { w: W; }
struct G<T> { v: T; }
struct GK<T> { g: G<T>; n: i32; }
struct GW<T> { k: GK<T>; s: String; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkPP(take a: String): P { return P { a: a }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func cntW(w: W): i32 { return i32(len(w.k.p.a)) + w.k.n + i32(len(w.s)); }
func mkK(): K { return K { p: P { a: stringOf("k") }, n: 9 }; }
func mkT<T>(take a: T): T { return a; }
func cntG<T>(g: G<T>): i32 { return 1; }
func run0(ok: bool, c: bool): void { let y2: String = note("y"); let t: W = ok ? W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(P { a: mk(y2) }) }, s: note("c") } : W { k: mkK(), s: note("d") }; println($"{t.k.p.a} {t.k.n} {t.s}"); }
func run1(ok: bool, c: bool): void { let t: W = ok ? W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(P { a: note("z") }) }, s: note("c") } : W { k: mkK(), s: note("d") }; println($"{t.k.p.a} {t.k.n} {t.s}"); }
func run2(ok: bool, c: bool): void { let y2: String = note("y"); let t: W = W { k: mkK(), s: note("i") }; t = ok ? W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(P { a: mk(y2) }) }, s: note("c") } : W { k: mkK(), s: note("d") }; println($"{t.k.p.a}"); }
func run3(ok: bool, c: bool): void { let y2: String = note("y"); println($"{cntW(ok ? W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(P { a: mk(y2) }) }, s: note("c") } : W { k: mkK(), s: note("d") })}"); }
func f4(ok: bool, c: bool, take y2: String): W { return ok ? W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(P { a: mk(y2) }) }, s: note("c") } : W { k: mkK(), s: note("d") }; } func run4(ok: bool, c: bool): void { let t: W = f4(ok, c, note("y")); println($"{t.k.p.a}"); }
func run5(ok: bool, c: bool): void { let i: i32 = 0; while (i < 2) { let y2: String = note("y"); let t: W = ok ? W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(P { a: mk(y2) }) }, s: note("c") } : W { k: mkK(), s: note("d") }; println($"{t.k.p.a}"); i = i + 1; } }
func h6<T>(ok: bool, c: bool, take a: T, take b: T, take y: T, take e: T): GW<T> { return ok ? GW<T> { k: GK<T> { g: G<T> { v: c ? mkT<T>(a) : mkT<T>(b) }, n: cntG<T>(G<T> { v: mkT<T>(y) }) }, s: note("c") } : GW<T> { k: GK<T> { g: G<T> { v: e }, n: 0 }, s: note("d") }; } func run6(ok: bool, c: bool): void { let a: GW<String> = h6<String>(ok, c, note("a"), note("b"), note("y"), note("e")); let b: GW<i32> = h6<i32>(ok, c, 1, 2, 3, 4); let d: GW<P> = h6<P>(ok, c, mkP("a"), mkP("b"), mkP("y"), mkP("e")); println($"{a.k.g.v} {b.k.g.v} {d.k.g.v.a}"); }
func run7(ok: bool, c: bool): void { let y2: String = note("y"); let t: W = ok ? W { k: K { p: mkPP(mk(y2)), n: cntP(P { a: c ? note("b") : note("x") }) }, s: c ? note("c") : note("e") } : W { k: mkK(), s: note("d") }; println($"{t.k.p.a}"); }
func run8(ok: bool, c: bool): void { let y2: String = note("y"); let t: BW = ok ? BW { w: W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(P { a: mk(y2) }) }, s: note("c") } } : BW { w: W { k: mkK(), s: note("d") } }; println($"{t.w.k.p.a}"); }
func run9(ok: bool, c: bool): void { let y2: String = note("y"); let t: W = ok ? W { k: K { p: P { a: c ? note("b") : note("x") }, n: cntP(c ? mkP("r") : mkPP(mk(y2))) }, s: note("c") } : W { k: mkK(), s: note("d") }; println($"{t.k.p.a}"); }
func main(): i32 {
    run0(true, true);
    run0(true, false);
    run0(false, true);
    run1(true, true);
    run1(true, false);
    run1(false, true);
    run2(true, true);
    run2(true, false);
    run2(false, true);
    run3(true, true);
    run3(true, false);
    run3(false, true);
    run4(true, true);
    run4(true, false);
    run4(false, true);
    run5(true, true);
    run5(true, false);
    run5(false, true);
    run6(true, true);
    run6(true, false);
    run6(false, true);
    run7(true, true);
    run7(true, false);
    run7(false, true);
    run8(true, true);
    run8(true, false);
    run8(false, true);
    run9(true, true);
    run9(true, false);
    run9(false, true);
    return 0;
}
"#,
    ),
    (
        "statement_literal_field_work_in_turn",
        r#"module probe.statementliteralfieldworkinturn;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct KA { xs: String[2]; n: i32; }
struct BW { w: W; }
struct G<T> { v: T; }
struct GK<T> { g: G<T>; n: i32; }
struct GW<T> { k: GK<T>; s: String; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkPP(take a: String): P { return P { a: a }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func cntW(w: W): i32 { return i32(len(w.k.p.a)) + w.k.n + i32(len(w.s)); }
func mkK(): K { return K { p: P { a: stringOf("k") }, n: 9 }; }
func mkT<T>(take a: T): T { return a; }
func cntG<T>(g: G<T>): i32 { return 1; }
func run0(ok: bool, c: bool): void { let y2: String = note("y"); let t: K = K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }; println($"{t.p.a} {t.n}"); }
func run1(ok: bool, c: bool): void { let y2: String = note("y"); let t: K = mkK(); t = K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }; println($"{t.p.a}"); }
func run2(ok: bool, c: bool): void { let y2: String = note("y"); println($"{cntK(K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) })}"); }
func f3(c: bool, take y2: String): K { return K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }; } func run3(ok: bool, c: bool): void { let t: K = f3(c, note("y")); println($"{t.p.a}"); }
func run4(ok: bool, c: bool): void { let i: i32 = 0; while (i < 2) { let y2: String = note("y"); let t: K = K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }; println($"{t.p.a}"); i = i + 1; } }
func run5(ok: bool, c: bool): void { let y2: String = note("y"); let t: W = W { k: K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }, s: note("s") }; println($"{t.k.p.a}"); }
func run6(ok: bool, c: bool): void { let y2: String = note("y"); let w: W = W { k: mkK(), s: note("s") }; w.k = K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }; println($"{w.k.p.a}"); }
func run7(ok: bool, c: bool): void { let y2: String = note("y"); let ks: K[2] = [mkK(), mkK()]; ks[0] = K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }; println($"{ks[0].p.a}"); }
func run8(ok: bool, c: bool): void { let y2: String = note("y"); let z2: String = note("z"); let t: KA = KA { xs: [mk(y2), note("b")], n: cntP(c ? mkP("r") : mkPP(mk(z2))) }; println($"{t.xs[0]}"); }
func run9(ok: bool, c: bool): void { let y2: String = note("y"); let t: W = W { k: K { p: mkPP(note("b")), n: cntP(c ? mkP("r") : mkPP(mk(y2))) }, s: c ? note("c") : note("e") }; println($"{t.k.p.a}"); }
func main(): i32 {
    run0(true, true);
    run0(true, false);
    run0(false, true);
    run1(true, true);
    run1(true, false);
    run1(false, true);
    run2(true, true);
    run2(true, false);
    run2(false, true);
    run3(true, true);
    run3(true, false);
    run3(false, true);
    run4(true, true);
    run4(true, false);
    run4(false, true);
    run5(true, true);
    run5(true, false);
    run5(false, true);
    run6(true, true);
    run6(true, false);
    run6(false, true);
    run7(true, true);
    run7(true, false);
    run7(false, true);
    run8(true, true);
    run8(true, false);
    run8(false, true);
    run9(true, true);
    run9(true, false);
    run9(false, true);
    return 0;
}
"#,
    ),
    (
        "initializer_projected_conditional_fields",
        r#"module probe.initializerprojectedconditionalfields;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct Q { p: P; s: String; }
struct Q2 { q: Q; t: String; }
struct KK { k: K; m: String; }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkQ(): Q { return Q { p: P { a: stringOf("qa") }, s: stringOf("qs") }; }
func mkQ2(): Q2 { return Q2 { q: mkQ(), t: stringOf("qt") }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func eatK(take k: K): i32 { return i32(len(k.p.a)) + k.n; }
func cntKK(k: KK): i32 { return cntK(k.k) + i32(len(k.m)); }
let okG: bool = true;
let cG: bool = false;
struct R { n: i32; s: String; }
func cntR(r: R): i32 { return r.n + i32(len(r.s)); }
func eatR(take r: R): i32 { return r.n + i32(len(r.s)); }
let dG: bool = true;
let g0: i32 = cntK(K { n: 1 + 1, p: (cG ? mkQ() : mkQ()).p });
let g1: i32 = cntK(K { n: 2, p: (cG ? mkQ() : (dG ? mkQ() : mkQ())).p });
let g2: i32 = cntK(K { n: 2, p: (cG ? mkQ2() : mkQ2()).q.p });
let g3: i32 = cntK(okG ? K { n: 2, p: (cG ? mkQ() : mkQ()).p } : K { p: mkP("e"), n: 1 });
let g4: i32 = cntKK(KK { m: note("m"), k: K { n: 2, p: (cG ? mkQ() : mkQ()).p } });
let g5: i32 = cntR(R { s: (cG ? mkQ() : mkQ()).s, n: 1 });
let g6: i32 = cntKK(KK { k: K { n: 2, p: (cG ? mkQ() : mkQ()).p }, m: note("m") });
let g7: i32 = cntK(K { n: cntP(mkP("x")), p: (okG ? mkQ() : mkQ()).p });
let g8: i32 = cntK(K { n: 2, p: (cG ? mkQ() : mkQ()).p }) + cntK(K { n: 3, p: (dG ? mkQ() : mkQ()).p });
let g9: i32 = cntK(okG ? K { n: 2, p: (cG ? mkQ() : (dG ? mkQ() : mkQ())).p } : K { n: 3, p: (dG ? mkQ() : mkQ()).p });
func main(): i32 {
    println($"{g0} {g1} {g2} {g3} {g4} {g5} {g6} {g7} {g8} {g9}");
    return 0;
}
"#,
    ),
    (
        "adopted_literal_conditional_arm_fills",
        r#"module probe.adoptedliteralconditionalarmfills;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct V { w: W; m: String; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkPP(take a: String): P { return P { a: a }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntW(w: W): i32 { return i32(len(w.k.p.a)) + i32(len(w.s)); }
struct G<T> { v: T; }
struct GK<T> { g: G<T>; n: i32; }
struct GW<T> { k: GK<T>; s: String; }
struct S2 { a: String; }
struct K2 { s: S2; n: i32; }
struct W2 { k: K2; s: String; }
func eatW(take w: W): i32 { return cntW(w); }
func mkT<T>(take a: T): T { return a; }
func mkG<T>(take a: T): G<T> { return G<T> { v: a }; }
func run0(c: bool): void { let t: W = W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") }; println($"{t.k.p.a}"); }
func f1(c: bool): W { return W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") }; } func run1(c: bool): void { let t: W = f1(c); println($"{t.k.p.a}"); }
func run2(c: bool): void { println($"{eatW(W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") })}"); }
func run3(c: bool): void { println($"{cntW(W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") })}"); }
func run4(c: bool): void { let t: W = W { k: K { p: mkP("i"), n: 0 }, s: note("i") }; t = W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") }; println($"{t.k.p.a}"); }
func run5(c: bool): void { W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") }; println("d"); }
func run6(c: bool): void { let i: i32 = 0; while (i < 2) { let t: W = W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") }; println($"{t.k.p.a}"); i = i + 1; } }
func run7(c: bool): void { let t: V = V { w: W { k: K { p: c ? mkP("r") : mkPP(note("q")), n: 1 }, s: note("s") }, m: note("m") }; println($"{t.w.k.p.a}"); }
func run8(c: bool): void { let t: W2 = W2 { k: K2 { s: c ? S2 { a: note("a") } : S2 { a: mk(note("b")) }, n: 1 }, s: note("s") }; println($"{t.k.s.a}"); }
func run9(c: bool): void { let y: String = note("y"); let t: W = W { k: K { p: c ? mkPP(mk(y)) : mkPP(note("q")), n: 1 }, s: note("s") }; println($"{t.k.p.a}"); }
func run10(c: bool): void { let t: W = W { k: K { p: c ? mkPP(note("r")) : (c ? mkP("x") : mkPP(note("q"))), n: 1 }, s: note("s") }; println($"{t.k.p.a}"); }
func main(): i32 {
    run0(true);
    run0(false);
    run1(true);
    run1(false);
    run2(true);
    run2(false);
    run3(true);
    run3(false);
    run4(true);
    run4(false);
    run5(true);
    run5(false);
    run6(true);
    run6(false);
    run7(true);
    run7(false);
    run8(true);
    run8(false);
    run9(true);
    run9(false);
    run10(true);
    run10(false);
    return 0;
}
"#,
    ),
    (
        "discarded_struct_conditional_field_arms",
        r#"module probe.discardedstructconditionalfieldarms;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct V { w: W; m: String; }
func note(t: str): String { return stringOf(t); }
func mk(take a: String): String { return a; }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func mkPP(take a: String): P { return P { a: a }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func cntW(w: W): i32 { return i32(len(w.k.p.a)) + i32(len(w.s)); }
struct G<T> { v: T; }
struct GK<T> { g: G<T>; n: i32; }
struct GW<T> { k: GK<T>; s: String; }
struct S2 { a: String; }
struct K2 { s: S2; n: i32; }
struct W2 { k: K2; s: String; }
func eatW(take w: W): i32 { return cntW(w); }
func mkT<T>(take a: T): T { return a; }
func mkG<T>(take a: T): G<T> { return G<T> { v: a }; }
func say(t: str): String { println($"say {t}"); return stringOf(t); }
func sayP(t: str): P { println($"sayP {t}"); return P { a: stringOf(t) }; }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func eatK(take k: K): i32 { return i32(len(k.p.a)) + k.n; }
func run0(c: bool): void { V { m: say("a"), w: c ? W { k: K { p: c ? P { a: say("c") } : P { a: say("o") }, n: 1 }, s: say("s") } : W { k: K { p: sayP("e"), n: 2 }, s: say("e") } }; println("d"); }
func run1(c: bool): void { W { k: c ? K { p: c ? P { a: say("c") } : P { a: say("o") }, n: 1 } : K { p: sayP("e"), n: 2 }, s: say("s") }; println("d"); }
func run2(c: bool): void { let i: i32 = 0; while (i < 2) { W { k: c ? K { p: c ? P { a: say("c") } : P { a: say("o") }, n: 1 } : K { p: sayP("e"), n: 2 }, s: say("s") }; i = i + 1; } println("d"); }
func run3(c: bool): void { V { m: say("m"), w: W { k: c ? K { p: c ? P { a: say("c") } : P { a: say("o") }, n: 1 } : K { p: sayP("e"), n: 2 }, s: say("s") } }; println("d"); }
func run4(c: bool): void { W { k: c ? K { p: c ? P { a: say("c") } : (c ? P { a: say("x") } : P { a: say("o") }), n: 1 } : K { p: sayP("e"), n: 2 }, s: say("s") }; println("d"); }
func main(): i32 {
    run0(true);
    run0(false);
    run1(true);
    run1(false);
    run2(true);
    run2(false);
    run3(true);
    run3(false);
    run4(true);
    run4(false);
    return 0;
}
"#,
    ),
    (
        "discarded_literal_owning_conditional_field",
        r#"module probe.discardedliteralowningconditionalfield;
import { println } from std.io;
import { String, stringOf } from std.text;
struct P { a: String; }
struct K { p: P; n: i32; }
struct W { k: K; s: String; }
struct V { w: W; m: String; }
struct U { v: V; z: String; }
struct W3 { k: K; s: String; t: String; }
struct V3 { w: W3; m: String; }
func say(t: str): String { println($"say {t}"); return stringOf(t); }
func sayP(t: str): P { println($"sayP {t}"); return P { a: stringOf(t) }; }
func cntP(p: P): i32 { return i32(len(p.a)); }
func note(t: str): String { return stringOf(t); }
func mkP(t: str): P { return P { a: stringOf(t) }; }
func run0(c: bool): void { let y22: String = note("y"); V { m: say("a"), w: c ? W { k: K { p: c ? P { a: say("c") } : P { a: say("o") }, n: cntP(sayP("c")) }, s: y22 } : W { k: K { p: sayP("e"), n: 2 }, s: say("e") } }; println("d"); }
func run1(c: bool): void { let y: String = say("y"); V { m: say("m"), w: c ? W { k: K { p: sayP("p"), n: 1 }, s: y } : W { k: K { p: sayP("e"), n: 2 }, s: say("e") } }; }
func run2(c: bool): void { let y: String = say("y"); V { m: say("m"), w: c ? W { k: K { p: c ? P { a: say("c") } : P { a: say("o") }, n: 1 }, s: y } : W { k: K { p: sayP("e"), n: 2 }, s: say("e") } }; }
func run3(c: bool): void { let y: String = say("y"); V { m: say("m"), w: c ? W { k: K { p: sayP("p"), n: 1 }, s: say("s") } : W { k: K { p: sayP("e"), n: 2 }, s: y } }; }
func run4(c: bool): void { let y: String = say("y"); V { m: say("m"), w: c ? W { k: K { p: c ? P { a: say("c") } : P { a: say("o") }, n: 1 }, s: say("s") } : W { k: K { p: sayP("e"), n: 2 }, s: y } }; }
func main(): i32 {
    run0(true);
    run0(false);
    run1(true);
    run1(false);
    run2(true);
    run2(false);
    run3(true);
    run3(false);
    run4(true);
    run4(false);
    return 0;
}
"#,
    ),
];

/// A loop whose step clause calls a function, with an owned `String`
/// initializer and a taken `break`, directly followed by the function's
/// `return`: the initializer is released once, and `main` returns 2 - 2.
const FLAT_BREAK_PROGRAM: &str = r#"module probe.flatbreak;
import { String, stringOf } from std.text;
let calls: i32 = 0;
func step(): void {
    calls = calls + 1;
}
func flat(n: i32): i32 {
    for (let s: String = stringOf("flat"); calls < n; step()) {
        if (calls == 2) { break; }
    }
    return calls;
}
func main(): i32 {
    return flat(5) - 2;
}
"#;

/// A `defer` body run from a cleanup rung that two returns enter, which
/// itself returns through the function's own rung on one of them: each
/// exit runs its reached cleanup once, and `main` returns
/// 0 + 1 + 0 + 33 - 34.
const SHARED_RUNG_PROGRAM: &str = r#"module probe.rung;
import { println } from std.io;
import { String, stringOf } from std.text;
func rung(k: i32): i32 {
    defer { println("r-fn"); }
    {
        let s: String = stringOf("rs");
        defer { if (k == 3) { return 33; } println(s); }
        defer { println("r-in"); }
        if (k == 1) { return 1; }
        if (k == 3) { return 3; }
    }
    return 0;
}
func main(): i32 {
    return rung(0) + rung(1) + rung(2) + rung(3) - 34;
}
"#;

/// The output and exit status each embedded program's text and the spec
/// give it, by name.
fn embedded_expectations() -> BTreeMap<&'static str, (String, i32)> {
    let s = |text: &str| text.to_owned();
    let mut all: BTreeMap<&'static str, (String, i32)> = BTreeMap::new();
    all.insert("reached", (s("early\nlate\nregistered\n"), 0));
    all.insert("siblings", (s("first\nsecond\n"), 0));
    // The clause defer runs `pick(1)` (its own clause defer before the fall
    // into `case 2`, then `two`) and `pick(3)` (`default`), so 7 - 0 - 0.
    all.insert("clause", (s("one\ntwo\nother\n"), 7));
    all.insert("loop_init", (s("after\nflat 2\nflat 2\n"), 0));
    all.insert("replacement", (s("end\n"), 0));
    // 2 + 3 + 3 + 1 + (3 + 3) - 13.
    all.insert("raw_alias", (s(""), 2));
    all.insert("generic", (s("a\n"), 0));
    all.insert("flat_break", (s(""), 0));
    all.insert("shared_rung", (format!("{}r-in\nr-fn\n", "r-in\nrs\nr-fn\n".repeat(3)), 0));
    all.insert("discard_conditional_field", (s("start\n"), 0));
    all.insert("discard_conditional_call", (s("start\n"), 0));
    all.insert("discard_generic_struct_conditional", ("[xx] 4 [bx] 1\n".repeat(3), 0));
    all.insert("return_conditional_field", (s("arm p\narm r\narm q\narm r\narm s\narm t\npr qr st\n"), 0));
    all.insert("return_fixed_array_field", (s("[a] [b] [s]\n"), 0));
    all.insert("discard_generic_fixed_array", (s("mk\n[xa] [xb]\n"), 0));
    all.insert(
        "stored_literal_arm_fixed_array_field",
        (
            s("note p\nnote p\nnote i\nnote g\nnote 0\nnote 1\nnote j\nep gg jj\nnote p\neat mp\n\
note q\nnote q\nnote i\nnote g\nnote 0\nnote 1\nnote j\neq gg jj\nnote q\neat mq\n\
note t\nnote d\nnote i\nnote h\nnote 0\nnote 1\nnote k\ndd hh kk\nnote n\neat nn\n"),
            0,
        ),
    );
    all.insert("fixed_array_return_literal_elements", (s("k\nhw atc\n"), 0));
    all.insert("generic_return_literal_pinned_field", (s("note p\nnote q\nnote e\napg 2q ee\n"), 0));
    all.insert(
        "built_literal_nested_arrays",
        (
            s("note y\nnote 1\nnote 2\nnote 3\nnote 4\nnote t\nnote u\nnote 6\nnote 7\nnote 8\nnote 9\nnote d2\nnote d4\nnote d5\nnote ds\nq9u\n\
note y\nnote 1\nnote 2\nnote 3\nnote 5\nnote t\nnote u\nnote 6\nnote 7\nnote 8\nnote 9\nnote d2\nnote d4\nnote d6\nnote ds\nq9u\n\
note i\nnote j\nnote s\nnote s\nnote b\nnote i\nnote j\nnote p\nk\nnote d2\nnote d4\nnote d5\nnote ds\ndps\n\
note c\nnote i\nnote k\nnote s\nnote s\nnote b\nnote i\nnote j\nnote q\nk\nnote d2\nnote d4\nnote d6\nnote ds\ndqs\n\
note w\nnote w\ncw 4\n"),
            0,
        ),
    );
    all.insert("assigned_arm_moves_destination_field", (s("arm a0\narm b0\narm y\nb0y\n"), 0));
    all.insert("assigned_arm_conditional_field_moves_destination", (s("arm a0\narm b0\narm y\na0y\n"), 0));
    all.insert("assigned_arm_moves_destination_fixed_array", (s("arm i\narm y\niy\n"), 0));
    all.insert("assigned_arm_conditional_field_reads_destination", (s("arm a0\narm b0\narm y\na0y\n"), 0));
    all.insert(
        "assigned_arms_move_or_clone_destination_fields",
        (s("arm a0\narm b0\narm y\narm oa\narm ob\narm y\narm qa\narm qb\narm y\na0y oby yqa\n"), 0),
    );
    let made = "arm ma\narm mb\n";
    all.insert(
        "assigned_arm_moves_through_conditional_of_destination",
        (
            format!(
                "{i}arm y\narm y\narm l\narm l\nyl\n\
{i}{m}arm y\narm y\n{m}{m}arm l\n{m}arm l\nmal\n\
{i}arm y\narm y\n{m}{m}arm l\narm l\nmal\n\
{i}arm x\narm z\narm x\narm z\n{m}arm x\narm z\narm x\narm z\nxz\n",
                i = made.repeat(2),
                m = made
            ),
            0,
        ),
    );
    all.insert(
        "assigned_arm_moves_fixed_array_through_conditional_of_destination",
        (s("arm ms\narm y\nmxy\narm ms\narm ms\narm y\nmxy\narm ms\narm z\nxz\n"), 0),
    );
    let args = "arm pa\narm pb\narm qa\narm qb\narm z\narm ea\narm eb\n";
    all.insert("generic_arm_moves_through_conditional_of_destination", (format!("{args}{args}paz qaz 15\n"), 0));
    all.insert(
        "assigned_arm_field_work_runs_in_field_order",
        (
            format!(
                "{m}{m}arm y\narm i\narm s\n{m}arm i\narm s0\narm i\nma ys xma xs0\n\
{m}{m}{m}arm y\narm i\narm s\n{m}arm i\n{m}arm s0\narm i\nma qs xma xs0\n\
{m}{m}arm x\narm z\narm i\narm t\n{m}arm i\narm t\narm s0\narm i\narm t\nx bt bt bt\n",
                m = made
            ),
            0,
        ),
    );
    all.insert(
        "arm_fixed_array_field_filled_by_a_take_call",
        (
            s("arm i\narm s\narm i\narm s\narm i\narm i\narm s\narm t\narm s\narm s\narm i\narm s\nys\narm i\narm s\nzs\nys ys yt ys rs\n\
arm i\narm t\narm i\narm t\narm i\narm i\narm t\narm u\narm t\narm t\narm i\narm t\nbt\narm i\narm t\nbt\nbt bt bu bt bt\n"),
            0,
        ),
    );
    all.insert(
        "generic_arm_field_filled_by_a_take_call",
        (
            s("arm g\narm s\ns\narm s\narm x\narm z\narm u\narm g\narm s\ns\narm g\narm s\ns\nxs\n\
arm g\narm t\nt\narm t\narm x\narm z\narm u\narm g\narm t\nt\narm g\narm t\nt\nut\n"),
            0,
        ),
    );
    all.insert(
        "assigned_arm_lends_destination_writably",
        (
            format!(
                "{m}bump mamb\narm n\nrebuild rn\nbump ranew\narm m\narm w\n{m}bump mamb\nrw new\n\
{m}arm s\narm t\n{m}{m}{m}{m}{m}mamb mb\n",
                m = made
            ),
            0,
        ),
    );
    all.insert(
        "assigned_call_lends_destination_writably",
        (format!("{m}rebuild mamb\nrebuild ranew\n{m}rebuild mamb\nrebuild ranew\nnewra ranew\n", m = made), 0),
    );
    all.insert(
        "element_store_lends_destination_writably",
        (
            format!(
                "{i}rebuild mamb\nrebuild ranew\nbump mamb\narm n\nrebuild ranew\nrebuild ranew\nbump ranew\narm n\nbump rn\narm o\nrnew ro\n\
{i}{m}rebuild mamb\n{m}{m}rebuild mamb\n{m}{m}mamb mamb\n\
{i}rebuild mamb\nrebuild ranew\nbump mamb\narm n\nrebuild ranew\nrebuild ranew\nbump ranew\narm n\nbump ranew\narm o\nranew ro\n",
                i = made.repeat(2),
                m = made
            ),
            0,
        ),
    );
    all.insert(
        "assigned_arm_moves_into_a_call_argument_literal",
        (
            format!(
                "{m}arm x\narm y\narm x\narm y\narm e\narm y\narm e\narm y\narm x\narm x\narm y\narm x\narm y\nyy\n\
{m}arm x\narm y\narm x\narm y\narm e\narm y\narm e\narm y\narm x\n{m}arm y\narm x\narm y\nyy\n\
{m}arm s\narm t\narm s\narm t\narm s\narm t\n{four}mamb\n",
                m = made,
                four = made.repeat(4)
            ),
            0,
        ),
    );
    all.insert(
        "fixed_array_arm_lends_destination_writably",
        (
            format!(
                "{i}{m}arm y\narm y\n{m}{m}{m}{m}arm y\nmby n0n1 n1 n1n1\n\
{i}{eight}mbmb n0n1 y fy\n\
{i}{eight}mbmb n0n1 y fy\n",
                i = made.repeat(2),
                m = made,
                eight = made.repeat(8)
            ),
            0,
        ),
    );
    all.insert(
        "call_through_func_value_lends_destination_writably",
        (format!("{m}arm y\nranew\n{m}{m}{m}{m}mamb\n{m}ranew\n{m}{m}ranew\n", m = made), 0),
    );
    all.insert("call_through_func_typed_global_lends_destination_writably", (format!("{m}arm y\nry\n{m}{m}{m}mamb\n", m = made), 0));
    all.insert(
        "arm_field_after_a_take_field_moves_into_a_call_argument_literal",
        (
            s("arm y0\narm v0\narm s0\narm i\narm y1\narm i\narm y2\narm a\narm i\narm y3\narm z3\narm a0\narm v0\narm s0\narm i\narm y5\narm i\nlp y3lz3 y5l\n\
arm y0\narm v0\narm s0\narm z\narm e\narm y1\narm z\narm e\narm y2\narm z\narm e\narm y3\narm z3\narm a0\narm v0\narm s0\narm p\narm q\narm r\narm y5\narm z\narm e\ne pqr ze\n"),
            0,
        ),
    );
    all.insert(
        "fixed_array_arm_field_after_a_take_field_moves_into_a_call_argument_literal",
        (
            s("arm s0\narm i\narm y\narm v\narm s\narm ev\narm es\narm i\narm s\narm es\narm i\ny0la lg lg\n\
arm s0\narm e\narm y\narm v\narm s\narm ev\narm es\narm s\narm es\nze es es\n"),
            0,
        ),
    );
    all.insert(
        "arm_array_field_of_take_call_elements",
        (
            s("arm y\narm z\narm s\narm y2\narm z2\narm s\narm y3\narm z3\narm w3\narm s\narm m\narm u\narm v\narm g1\narm g2\narm s\narm p1\narm p2\narm s\nsy2z2 z3 g2 p2\n\
arm y\narm z\narm a\narm b\narm c\narm y2\narm z2\narm a\narm b\narm c\narm y3\narm z3\narm w3\narm a\narm b\narm c\narm u\narm v\narm g1\narm g2\narm a\narm b\narm c\narm d\narm e\narm p1\narm p2\narm a\narm b\narm c\nabc w3 e c\n"),
            0,
        ),
    );
    all.insert(
        "generic_and_returned_arm_array_field_of_take_call_elements",
        (
            s("arm y\narm z\narm e\narm e0\narm e1\narm s\narm e\narm s\narm y\narm z\narm s\nsz s sz\n\
arm y\narm z\narm e\narm e0\narm e1\narm e\narm y\narm z\narm a\narm b\narm c\nee1 e ac\n"),
            0,
        ),
    );
    all.insert("nested_arm_take_call_in_literal_arm", (s("y\ny\ny y 1 y\nr\nr\nr r 2 r\ne\ne\ne e 3 e\n"), 0));
    all.insert("initializer_conditional_fields", (s("1 2 2 2 2 2 1\n"), 0));
    all.insert("initializer_conditional_arrays", (s("2 2 2 2 2 2 2 2\n"), 0));
    all.insert("initializer_moved_conditional_arms", (s("1 1 2 2 1 4 2 1 1\n"), 0));
    all.insert("initializer_take_conditional_field_reads", (s("1 1 1 1 2 2\n"), 0));
    all.insert("initializer_conditional_array_call_arms", (s("2 2 2 2 2 1 1 1\n"), 0));
    all.insert(
        "nested_literal_arm_conditional_field_saves",
        (
            s("a 1\nr 1\nk 9\na\nr\nk\n2\n2\n10\na\nr\nk\na\na\nr\nr\nk\nk\na 1 a\nr 3 r\ne 4 e\na\ny\nk\na\nr\nk\na\nk\nk\na\nr\nk\n"),
            0,
        ),
    );
    all.insert(
        "nested_literal_field_work_in_turn",
        (
            s("b 1 c\nx 1 c\nk 9 d\nb 1 c\nx 1 c\nk 9 d\nb\nx\nk\n3\n3\n11\nb\nx\nk\nb\nb\nx\nx\nk\nk\na 1 a\nb 2 b\ne 4 e\ny\ny\nk\nb\nx\nk\nb\nx\nk\n"),
            0,
        ),
    );
    all.insert(
        "statement_literal_field_work_in_turn",
        (format!("{}{}{}{}{}{}{}{}{}{}", "b 1\n".repeat(3), "b\n".repeat(3), "2\n".repeat(3), "b\n".repeat(3), "b\n".repeat(6), "b\n".repeat(3), "b\n".repeat(3), "b\n".repeat(3), "y\n".repeat(3), "b\n".repeat(3)), 0),
    );
    all.insert("initializer_projected_conditional_fields", (s("4 4 4 4 5 3 5 3 9 4\n"), 0));
    all.insert(
        "adopted_literal_conditional_arm_fills",
        (s("r\nq\nr\nq\n2\n2\n2\n2\nr\nq\nd\nd\nr\nr\nq\nq\nr\nq\na\nb\ny\nq\nr\nq\n"), 0),
    );
    all.insert(
        "discarded_struct_conditional_field_arms",
        (
            s("say a\nsay c\nsay s\nd\nsay a\nsayP e\nsay e\nd\n\
say c\nsay s\nd\nsayP e\nsay s\nd\n\
say c\nsay s\nsay c\nsay s\nd\nsayP e\nsay s\nsayP e\nsay s\nd\n\
say m\nsay c\nsay s\nd\nsay m\nsayP e\nsay s\nd\n\
say c\nsay s\nd\nsayP e\nsay s\nd\n"),
            0,
        ),
    );
    all.insert(
        "discarded_literal_owning_conditional_field",
        (
            s("say a\nsay c\nsayP c\nd\nsay a\nsayP e\nsay e\nd\n\
say y\nsay m\nsayP p\nsay y\nsay m\nsayP e\nsay e\n\
say y\nsay m\nsay c\nsay y\nsay m\nsayP e\nsay e\n\
say y\nsay m\nsayP p\nsay s\nsay y\nsay m\nsayP e\n\
say y\nsay m\nsay c\nsay s\nsay y\nsay m\nsayP e\n"),
            0,
        ),
    );
    all
}

/// Embedded programs whose spec-derived output a documented open defect
/// changes today, with the defect. Each is checked by its spec-derived exit
/// status, the same output in both helper modes and the sanitizers until the
/// defect is fixed; its spec-derived output stays in `embedded_expectations`.
const KNOWN_DEVIATIONS: [(&str, &str); 2] = [
    (
        "built_literal_nested_arrays",
        "a statement struct literal runs an array field's calls after a later struct field's calls (#331)",
    ),
    (
        "discarded_literal_owning_conditional_field",
        "a conditional field of a discarded struct literal whose arm reads an owning place runs neither arm (#312)",
    ),
];

/// The embedded programs as runtime controls, written into `dir`.
fn embedded_programs(dir: &Path) -> Vec<Program> {
    let expected = embedded_expectations();
    EMBEDDED
        .iter()
        .map(|(name, text)| {
            std::fs::write(dir.join(format!("{name}.clo")), text).expect("write the program");
            let (stdout, exit) = expected.get(name).cloned().unwrap_or_else(|| panic!("{name} has no expectation"));
            Program {
                label: (*name).to_owned(),
                input: format!("{name}.clo"),
                cwd: dir.to_path_buf(),
                extra: Vec::new(),
                compiles: Compiles::Accepted(Vec::new()),
                runs: if KNOWN_DEVIATIONS.iter().any(|(deviating, _)| deviating == name) {
                    Runs::Exits(exit)
                } else {
                    Runs::Output { stdout, exit, normalized: false }
                },
                profile: None,
                host_rejects: false,
                has_main: true,
                fixture: None,
            }
        })
        .collect()
}

/// The handle probe and a program that owns nothing, as runtime controls.
fn probe_programs(dir: &Path) -> Vec<Program> {
    let empty = "module probe.empty;\nfunc main(): i32 {\n    let x: i32 = 2;\n    return x - 2;\n}\n";
    std::fs::write(dir.join("omit.clo"), OMIT_PROGRAM).expect("write the program");
    std::fs::write(dir.join("empty.clo"), empty).expect("write the program");
    [("omit", Some(HANDLE_FIXTURE)), ("empty", None)]
        .into_iter()
        .map(|(name, fixture)| Program {
            label: name.to_owned(),
            input: format!("{name}.clo"),
            cwd: dir.to_path_buf(),
            extra: Vec::new(),
            compiles: Compiles::Accepted(Vec::new()),
            runs: Runs::Output { stdout: String::new(), exit: 0, normalized: false },
            profile: None,
            host_rejects: false,
            has_main: true,
            fixture,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Other profiles.
// ---------------------------------------------------------------------------

/// The compile-matrix flags and libraries of a target profile.
fn matrix_line(profile: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    let warnings = ["-O0", "-g", "-Wall", "-Wextra", "-Werror"];
    let (mut flags, libs) = match profile {
        "hosted-amiga" => (vec!["-std=c99", "-mcrt=nix20", "-m68000", "-fwrapv"], vec!["-lamiga", "-lm"]),
        "hosted-amiga-13" => (vec!["-std=c99", "-mcrt=nix13", "-m68000", "-fwrapv"], vec!["-lamiga", "-lm"]),
        "freestanding" => (vec!["-std=c99", "-ffreestanding", "-fno-builtin", "-nostdlib", "-m68000", "-fwrapv"], vec!["-lg"]),
        other => panic!("no matrix line for {other}"),
    };
    flags.extend(warnings);
    (flags, libs)
}

/// How many programs ran under `vamos`, so the target leg cannot pass
/// without running anything.
static VAMOS_RUNS: AtomicUsize = AtomicUsize::new(0);

/// The corpus programs the corpus gate runs under `vamos`.
const VAMOS_CORPUS: [&str; 4] = [
    "spec/tests/corpus/file-copier/program.clo",
    "spec/tests/corpus/string-parser/program.clo",
    "spec/tests/corpus/buffer-container/program.clo",
    "spec/tests/corpus/volatile-mmio/program.clo",
];

/// Whether a gate runs `program` on `profile` today: on `hosted-amiga` the
/// portable corpus, the benchmarks, the seeds, the generated programs and
/// the runtime faults; on `hosted-amiga-13` the runtime faults.
fn runs_today(program: &Program, profile: &str) -> bool {
    let label = program.label.as_str();
    let faults = label.starts_with("spec/tests/run/");
    match profile {
        "hosted-amiga" => {
            faults
                || label.starts_with("benchmarks/")
                || label.starts_with("tools/fuzz/seeds/")
                || label.starts_with("generated-")
                || VAMOS_CORPUS.contains(&label)
        }
        "hosted-amiga-13" => faults,
        _ => false,
    }
}

/// Checks `program` on a target profile in both helper modes: the verdict,
/// the strict build with the profile's matrix line, and the `vamos` run
/// where a gate runs it today, against its expectation or, without one, the
/// host run.
fn check_profile(program: &Program, profile: &str, host: &HostResult) -> Vec<String> {
    let scratch = ScratchDir::new("target");
    let mut failures = Vec::new();
    let mut verdicts = Vec::new();
    let mut expect = program.compiles_on(profile);
    if profile == "freestanding" {
        // The freestanding profile has no heap or hosted library, so a
        // hosted program may be rejected there.
        if let Compiles::Accepted(_) = expect {
            expect = Compiles::Either;
        }
    }
    for forced in [false, true] {
        let tag = format!("{} [{profile}{}]", program.label, if forced { ", forced helpers" } else { "" });
        let c = scratch.path().join("out.c");
        let (verdict, diagnostics) = compile(program, profile, forced, &c);
        verdicts.push(verdict);
        if let Err(message) = check_compile(&expect, verdict, &diagnostics) {
            failures.push(format!("{tag}: {message}"));
            continue;
        }
        if verdict != Verdict::Accepted {
            continue;
        }
        // The freestanding profile has no target runtime to link against or
        // run on, so its leg builds an object, as the benchmark shape leg does.
        let link = program.has_main && profile != "freestanding";
        let (flags, libs) = matrix_line(profile);
        let built = scratch.path().join("prog");
        let mut cc = Command::new("m68k-amigaos-gcc");
        cc.args(&flags);
        if !link {
            cc.arg("-c");
        }
        cc.arg("-o").arg(&built).arg(&c);
        if link {
            cc.args(&libs);
        }
        let build = bounded(cc, BUILD_TIMEOUT);
        if build.status != Some(0) {
            failures.push(format!("{tag}: the strict build failed:\n{}", build.stderr));
            continue;
        }
        if !link || !runs_today(program, profile) {
            continue;
        }
        let rundir = scratch.path().join("run");
        let _ = std::fs::remove_dir_all(&rundir);
        std::fs::create_dir_all(&rundir).expect("the run directory");
        let mut vamos = Command::new("vamos");
        vamos.current_dir(&rundir).arg(&built);
        let mut ran = bounded(vamos, AMIGA_RUN_TIMEOUT);
        VAMOS_RUNS.fetch_add(1, Ordering::Relaxed);
        ran.stdout = ran.stdout.replace('\r', "");
        let expectation = match (&program.runs, &host.1) {
            (Runs::Consistent, Some((status, stdout))) => {
                Runs::Output { stdout: stdout.clone(), exit: status.unwrap_or(-1), normalized: true }
            }
            (runs, _) => runs.clone(),
        };
        if let Err(message) = check_run(&expectation, &ran) {
            failures.push(format!("{tag}: {message}"));
        }
    }
    if failures.is_empty() && verdicts[0] != verdicts[1] {
        failures.push(format!("{} [{profile}]: the two helper modes give {:?} and {:?}", program.label, verdicts[0], verdicts[1]));
    }
    failures
}

/// Whether the m68k toolchain and `vamos` are on the path.
fn amiga_toolchain() -> bool {
    ["m68k-amigaos-gcc", "vamos"].iter().all(|tool| {
        Command::new("sh").arg("-c").arg(format!("command -v {tool}")).stdout(Stdio::null()).status().is_ok_and(|status| status.success())
    })
}

// ---------------------------------------------------------------------------
// Tests.
// ---------------------------------------------------------------------------

/// Every registered input compiles on the host in both helper modes as it
/// documents; an accepted one builds under the strict flags and runs clean
/// under AddressSanitizer with leak detection, with its documented output,
/// or the same output in both helper modes where none is documented.
#[test]
fn registered_inputs_run_clean_on_the_host() {
    let programs = registered_programs();
    assert!(programs.len() > 100, "the registered inputs are enumerated: {}", programs.len());
    let failures = check_all(&programs, |program| check_host(program, &[]).0);
    assert_clean("registered", programs.len(), &failures);
}

/// The full profile matrix: every registered input and generated program
/// on the host as above and, in both helper modes, on the three target
/// profiles: the documented verdict, the strict build with the profile's
/// matrix line, and the output under `vamos` where a gate runs the program
/// today. It needs the m68k toolchain and takes minutes, so it is ignored by
/// default and run explicitly (`--ignored`) at the phase gate.
#[test]
#[ignore = "full four-profile matrix; run with --ignored at the phase gate"]
fn registered_and_generated_programs_hold_on_every_profile() {
    assert!(amiga_toolchain(), "the m68k toolchain and vamos are on the path");
    let scratch = ScratchDir::new("generated-all");
    let mut programs = registered_programs();
    programs.extend(generated_programs(scratch.path(), &generated_seeds()));
    let failures = check_all(&programs, |program| {
        let (mut failures, host) = check_host(program, &[]);
        for profile in &PROFILES[1..] {
            failures.extend(check_profile(program, profile, &host));
        }
        failures
    });
    assert_clean("every profile", programs.len(), &failures);
    // The portable corpus (4), the benchmarks, the seeds, the generated
    // programs and the runtime faults, in both helper modes.
    let runs = VAMOS_RUNS.load(Ordering::Relaxed);
    assert!(runs >= 100, "the target leg ran {runs} programs under vamos");
    eprintln!("every profile: {runs} runs under vamos");
}

/// The generated fuzzer programs of the smoke range and of every generator
/// family's first seed run clean on the host in both helper modes with the
/// generator's expected output (or the same output in both modes where the
/// generator gives none), and are accepted on the hosted target profiles.
#[test]
fn generated_programs_run_clean_on_the_host() {
    let scratch = ScratchDir::new("generated-src");
    let programs = generated_programs(scratch.path(), &generated_seeds());
    let failures = check_all(&programs, |program| {
        let mut failures = check_host(program, &[]).0;
        for profile in ["hosted-amiga", "hosted-amiga-13"] {
            for forced in [false, true] {
                let out = ScratchDir::new("generated-target");
                let (verdict, diagnostics) = compile(program, profile, forced, &out.path().join("out.c"));
                if verdict != Verdict::Accepted {
                    failures.push(format!("{} [{profile}, forced {forced}]: not accepted:\n{diagnostics}", program.label));
                }
            }
        }
        failures
    });
    assert_clean("generated", programs.len(), &failures);
}

/// Each embedded cleanup shape is accepted, builds under the strict flags,
/// and runs clean under AddressSanitizer with leak detection in both helper
/// modes, printing exactly what its text and the spec give it.
#[test]
fn embedded_cleanup_shapes_run_with_their_expected_output() {
    let scratch = ScratchDir::new("embedded-src");
    let programs = embedded_programs(scratch.path());
    let failures = check_all(&programs, |program| check_host(program, &[]).0);
    assert_clean("embedded", programs.len(), &failures);
}

/// Every embedded program has a written expectation, and every expectation
/// names an embedded program.
#[test]
fn every_embedded_shape_has_an_expectation() {
    let names: Vec<&str> = EMBEDDED.iter().map(|(name, _)| *name).collect();
    let expected: Vec<&str> = embedded_expectations().keys().copied().collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "embedded names are unique");
    assert_eq!(sorted, expected, "embedded programs and expectations match");
    for (name, _) in KNOWN_DEVIATIONS {
        assert!(names.contains(&name), "a known deviation names an embedded program: {name}");
    }
}

/// The handle probe, whose only owner is a handle with an external release,
/// and a program that owns nothing run clean on the host in both helper
/// modes; both are accepted on every profile.
#[test]
fn the_handle_and_no_owner_probes_run_clean() {
    let scratch = ScratchDir::new("probes");
    let programs = probe_programs(scratch.path());
    let failures = check_all(&programs, |program| {
        let mut failures = check_host(program, &[]).0;
        for profile in &PROFILES[1..] {
            for forced in [false, true] {
                let out = ScratchDir::new("probe-target");
                let (verdict, diagnostics) = compile(program, profile, forced, &out.path().join("out.c"));
                if verdict != Verdict::Accepted {
                    failures.push(format!("{} [{profile}, forced {forced}]: not accepted:\n{diagnostics}", program.label));
                }
            }
        }
        failures
    });
    assert_clean("probes", programs.len(), &failures);
}

/// A release that frees twice, linked in place of the C library's `free`,
/// turns a clean control red under AddressSanitizer in both helper modes,
/// so a clean run means correct releases, not an inactive check.
#[test]
fn a_broken_release_turns_a_control_red() {
    let scratch = ScratchDir::new("broken");
    let programs = embedded_programs(scratch.path());
    let control = programs.iter().find(|program| program.label == "replacement").expect("the replacement shape").clone();
    let (clean, _) = check_host(&control, &[]);
    assert!(clean.is_empty(), "the control is clean: {clean:?}");
    let broken = Program {
        fixture: Some("void __real_free(void *p);\nvoid __wrap_free(void *p) {\n    __real_free(p);\n    __real_free(p);\n}\n"),
        ..control
    };
    let (failures, _) = check_host(&broken, &["-Wl,--wrap=free"]);
    for mode in ["[ordinary]", "[forced helpers]"] {
        assert!(
            failures.iter().any(|failure| failure.contains(mode) && failure.contains("double-free")),
            "a double release is reported in {mode}: {failures:?}"
        );
    }
}
