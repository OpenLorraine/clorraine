//! Specification tests for the debug cleanup comparison in real compilations.
//!
//! A debug `clc` run with `CLORRAINE_SHADOW_CLEANUP=1` compares the cleanup
//! the front end planned for every emitted body with the releases, emptyings
//! and deferred runs the C printer actually committed, after emission and
//! before any output is written. A clean comparison is silent and leaves the
//! compiler's output unchanged; a difference is printed to standard error, the
//! compiler exits 101 and writes no translation unit. With the comparison on,
//! `CLORRAINE_SHADOW_OMIT=N` drops the N-th recorded event, which proves the
//! comparison is live: a program with at least one release then fails.
//! Release builds ignore both switches.
//!
//! The replay group compiles every registered input (the spec trees, the
//! examples, the benchmarks and the fuzzer seeds) and the generated fuzzer
//! programs, with and without forced drop helpers: the generated programs
//! on all four profiles, the registered inputs on `host` by default and on
//! all four profiles in an ignored test the phase gate runs explicitly. Every
//! accepted program must compile with the comparison on, byte for byte as it
//! does without it. A rejected source must be rejected the same way, and is
//! counted as a rejection, never as a comparison failure. The number of live
//! comparisons is counted separately from the exit status, by dropping one
//! event and seeing the comparison fail, and must be substantial.
//!
//! The activation group drops one event through each route (a registered
//! file, a generated program, an embedded program), in the ordinary and the
//! forced-helper mode, and requires the failure contract.
//!
//! The embedded group replays small programs for the cleanup shapes the
//! comparison must agree on: reached and unreached `defer` registrations,
//! switch clause cleanup, loop initializers, aggregate replacement and
//! stores through raw aliases, a flat loop's taken `break` directly followed
//! by the function's `return`, and a deferred body run from a cleanup rung
//! that two exits enter. They compare clean only once the printer commits
//! exactly the planned cleanup, and a dropped event fails each of the last
//! two.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long one compiler run may take before it counts as a hang.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(120);

/// The four profiles every input is replayed on.
const PROFILES: [&str; 4] = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"];

/// The registered input trees, as the emission diff enumerates them.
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

/// The exit status of a failed comparison (and of a panic).
const FAILURE_STATUS: i32 = 101;

/// True when the `clc` under test is a debug build: integration tests are
/// built with the same profile as the binaries they run.
const DEBUG_COMPILER: bool = cfg!(debug_assertions);

// ---------------------------------------------------------------------------
// Scratch space and compiler runs.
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
        let path = root().join("build").join("tmp").join(format!("clc-shadow-{}-{tag}-{sequence}", std::process::id()));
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

/// Whether the comparison runs, and which recorded event it drops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shadow {
    /// Neither switch is set.
    Off,
    /// The comparison runs.
    On,
    /// The comparison runs and drops the event with this index.
    Omit(u32),
    /// Only the omission switch is set, without the comparison.
    OmitOnly(u32),
}

/// One compilation: an input on a profile, in one helper mode, with the
/// arguments its `// cli:` lines add.
#[derive(Clone, Debug)]
struct Job {
    /// The input path, relative to `cwd`.
    input: String,
    /// The directory the compiler runs in.
    cwd: PathBuf,
    profile: &'static str,
    forced: bool,
    /// Adds `--diagnostics=json`.
    json: bool,
    extra: Vec<String>,
}

impl Job {
    /// A short label for failure messages.
    fn label(&self) -> String {
        format!(
            "{} [{}{}{}]",
            self.input,
            self.profile,
            if self.forced { ", forced helpers" } else { "" },
            if self.json { ", json" } else { "" }
        )
    }
}

/// What one compiler run produced.
#[derive(Clone, Debug)]
struct Outcome {
    /// The exit status, or `None` when the process died by a signal or ran
    /// out of time.
    status: Option<i32>,
    stderr: String,
    stdout: String,
    /// The bytes of the `-o` file after the run, if it exists.
    c: Option<Vec<u8>>,
    timed_out: bool,
}

/// Runs the built `clc` on `job` with the given comparison switches, writing
/// `-o` to `out`. When `sentinel` is set, `out` is created with that content
/// before the run.
fn run_clc(job: &Job, shadow: Shadow, out: &Path, sentinel: Option<&[u8]>) -> Outcome {
    let _ = std::fs::remove_file(out);
    if let Some(bytes) = sentinel {
        std::fs::write(out, bytes).expect("write the sentinel output");
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command
        .current_dir(&job.cwd)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()))
        .env("LC_ALL", "C")
        .arg("--profile")
        .arg(job.profile)
        .args(&job.extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if job.json {
        command.arg("--diagnostics=json");
    }
    command.arg("-o").arg(out).arg(&job.input);
    if job.forced {
        command.env("CLORRAINE_FORCE_DROP_HELPERS", "1");
    }
    match shadow {
        Shadow::Off => {}
        Shadow::On => {
            command.env("CLORRAINE_SHADOW_CLEANUP", "1");
        }
        Shadow::Omit(index) => {
            command.env("CLORRAINE_SHADOW_CLEANUP", "1").env("CLORRAINE_SHADOW_OMIT", index.to_string());
        }
        Shadow::OmitOnly(index) => {
            command.env("CLORRAINE_SHADOW_OMIT", index.to_string());
        }
    }
    let mut child = command.spawn().unwrap_or_else(|err| panic!("{}: cannot run clc: {err}", job.label()));
    let deadline = Instant::now() + COMPILE_TIMEOUT;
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
            Err(err) => panic!("{}: cannot wait for clc: {err}", job.label()),
        }
    }
    let output: Output = child.wait_with_output().unwrap_or_else(|err| panic!("{}: cannot collect clc output: {err}", job.label()));
    Outcome {
        status: if timed_out { None } else { output.status.code() },
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        c: std::fs::read(out).ok(),
        timed_out,
    }
}

/// How a compiler run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// Exit 0 with a translation unit.
    Accepted,
    /// A source diagnostic: a non-zero exit other than a failure, with a
    /// report (an error, or a warning the source denies) and no output.
    Rejected,
    /// The comparison found a difference: exit 101, no panic, a report.
    ShadowDifference,
    /// A compiler panic.
    Panic,
    /// A signal, a timeout, or an exit that fits none of the above.
    Broken,
}

/// Classifies one run.
fn verdict(outcome: &Outcome) -> Verdict {
    if outcome.timed_out {
        return Verdict::Broken;
    }
    match outcome.status {
        Some(0) if outcome.c.is_some() => Verdict::Accepted,
        Some(FAILURE_STATUS) if outcome.stderr.contains("panicked at") => Verdict::Panic,
        Some(FAILURE_STATUS) if shadow_lines(&outcome.stderr).next().is_some() => Verdict::ShadowDifference,
        Some(FAILURE_STATUS) => Verdict::Panic,
        Some(status)
            if status > 0
                && outcome.c.is_none()
                && (!outcome.stderr.trim().is_empty() || !outcome.stdout.trim().is_empty()) =>
        {
            Verdict::Rejected
        }
        _ => Verdict::Broken,
    }
}

/// The standard-error lines that report a comparison difference.
fn shadow_lines(stderr: &str) -> impl Iterator<Item = &str> {
    stderr.lines().filter(|line| line.contains("shadow"))
}

// ---------------------------------------------------------------------------
// Inputs.
// ---------------------------------------------------------------------------

/// The arguments of every whole-line `// cli:` comment, in order.
fn cli_flags(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("// cli:"))
        .flat_map(|rest| rest.split_whitespace().map(str::to_owned))
        .collect()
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

/// Every registered input, as sorted paths relative to the repository root.
fn registered_inputs() -> Vec<String> {
    let root = root();
    let mut found = Vec::new();
    for dir in INPUT_DIRS {
        collect_clo(&root.join(dir), &mut found);
    }
    let mut relative: Vec<String> = found
        .iter()
        .map(|path| path.strip_prefix(&root).expect("under the root").to_string_lossy().replace('\\', "/"))
        .collect();
    relative.sort();
    relative.dedup();
    relative
}

/// The jobs of one input: both helper modes on each profile, and on `host`
/// also the JSON diagnostics mode when `json` is set.
fn jobs_for(input: &str, cwd: &Path, profiles: &[&'static str], json: bool) -> Vec<Job> {
    let text = std::fs::read_to_string(cwd.join(input)).unwrap_or_default();
    let extra = cli_flags(&text);
    let mut jobs = Vec::new();
    for profile in profiles {
        for forced in [false, true] {
            jobs.push(Job { input: input.to_owned(), cwd: cwd.to_path_buf(), profile, forced, json: false, extra: extra.clone() });
        }
        if json && *profile == "host" {
            jobs.push(Job { input: input.to_owned(), cwd: cwd.to_path_buf(), profile, forced: false, json: true, extra: extra.clone() });
        }
    }
    jobs
}

/// Writes the generated fuzzer programs for `seeds` into `dir` as
/// `generated-<seed>.clo` and returns their file names.
fn write_generated(dir: &Path, seeds: &[u64]) -> Vec<String> {
    let script = r#"import sys
sys.path.insert(0, sys.argv[1])
from fuzz import fuzz
out = sys.argv[2]
for seed in [int(s) for s in sys.argv[3:]]:
    with open(f"{out}/generated-{seed}.clo", "w", encoding="utf-8") as handle:
        handle.write(fuzz.generate_program(seed))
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
    seeds.iter().map(|seed| format!("generated-{seed}.clo")).collect()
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

/// The generated seed of the family that drops owned strings and runs
/// `defer` blocks.
fn drops_seed() -> u64 {
    let output = Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg("import sys\nsys.path.insert(0, sys.argv[1])\nfrom fuzz import fuzz\nprint(next(s for s in fuzz.family_representatives(0) if fuzz.GENERATORS[fuzz.family_of(s)].__name__ == '_drops'))\n")
        .arg(root().join("tools"))
        .output()
        .expect("python3 runs the fuzzer's generator");
    assert!(output.status.success(), "the generator failed: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().parse().expect("a seed")
}

// ---------------------------------------------------------------------------
// The replay.
// ---------------------------------------------------------------------------

/// The tally of a replay.
#[derive(Debug, Default)]
struct Tally {
    attempts: usize,
    accepted: usize,
    rejected: usize,
    /// The labels of the rejected jobs.
    rejected_jobs: Vec<String>,
    /// Accepted jobs whose comparison was shown to be live: dropping the
    /// first recorded event made the comparison fail.
    live: usize,
    /// Accepted jobs with nothing recorded to drop.
    eventless: usize,
    failures: Vec<String>,
    per_verdict: BTreeMap<String, usize>,
}

impl Tally {
    /// A one-line summary.
    fn summary(&self) -> String {
        format!(
            "{} attempts, {} accepted, {} rejected, {} live comparisons, {} with no recorded event, {} failures",
            self.attempts,
            self.accepted,
            self.rejected,
            self.live,
            self.eventless,
            self.failures.len()
        )
    }
}

/// Replays `job` without the comparison, with it, and with one event
/// dropped, and records the result.
fn replay(job: &Job, scratch: &Path, tally: &mut Tally) {
    let out = scratch.join("out.c");
    tally.attempts += 1;
    let plain = run_clc(job, Shadow::Off, &out, None);
    let checked = run_clc(job, Shadow::On, &out, None);
    let plain_verdict = verdict(&plain);
    *tally.per_verdict.entry(format!("{plain_verdict:?}")).or_default() += 1;
    let label = job.label();
    match plain_verdict {
        Verdict::Accepted => tally.accepted += 1,
        Verdict::Rejected => {
            tally.rejected += 1;
            tally.rejected_jobs.push(label.clone());
            // A rejected source is not compared; the comparison must not
            // turn it into a comparison failure or change its report.
            if (checked.status, &checked.stderr, &checked.c) != (plain.status, &plain.stderr, &plain.c) {
                tally.failures.push(format!(
                    "{label}: a rejected source changed with the comparison on: status {:?} -> {:?}\n{}",
                    plain.status, checked.status, checked.stderr
                ));
            }
            return;
        }
        other => {
            tally.failures.push(format!("{label}: the compiler itself failed ({other:?}) without the comparison:\n{}", plain.stderr));
            return;
        }
    }
    let checked_verdict = verdict(&checked);
    if checked_verdict != Verdict::Accepted {
        tally.failures.push(format!("{label}: {checked_verdict:?} with the comparison on:\n{}", checked.stderr));
        return;
    }
    if checked.c != plain.c || checked.stderr != plain.stderr || checked.stdout != plain.stdout {
        tally.failures.push(format!("{label}: a clean comparison changed the compiler's output or was not silent:\n{}", checked.stderr));
        return;
    }
    let omitted = run_clc(job, Shadow::Omit(0), &out, None);
    match verdict(&omitted) {
        Verdict::ShadowDifference if omitted.c.is_none() => tally.live += 1,
        Verdict::Accepted if !DEBUG_COMPILER || omitted.c == plain.c => tally.eventless += 1,
        other => tally.failures.push(format!(
            "{label}: dropping the first recorded event gave {other:?} (output written: {}):\n{}",
            omitted.c.is_some(),
            omitted.stderr
        )),
    }
}

/// Replays every job and returns the tally.
fn replay_all(tag: &str, jobs: &[Job]) -> Tally {
    let scratch = ScratchDir::new(tag);
    let mut tally = Tally::default();
    for job in jobs {
        replay(job, scratch.path(), &mut tally);
    }
    tally
}

/// Requires a clean replay: no failure, some accepted programs, and in a
/// debug build at least `min_live` live comparisons.
fn assert_clean_replay(tag: &str, tally: &Tally, min_live: usize) {
    assert!(
        tally.failures.is_empty(),
        "{tag}: {}\n{}",
        tally.summary(),
        tally.failures.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(tally.accepted > 0, "{tag}: no program was accepted: {}", tally.summary());
    if DEBUG_COMPILER {
        assert!(
            tally.live >= min_live,
            "{tag}: the comparison was shown live on only {} jobs (at least {min_live} required): {}",
            tally.live,
            tally.summary()
        );
    } else {
        assert_eq!(tally.live, 0, "{tag}: a release build ignores the comparison switches: {}", tally.summary());
    }
    eprintln!("{tag}: {}", tally.summary());
}

/// Replays every registered input on `profiles` and requires a clean
/// replay with rejections present and a live comparison on at least a
/// quarter of the accepted jobs (and never fewer than `floor`).
fn replay_registered(tag: &str, profiles: &[&'static str], json: bool, floor: usize) {
    let root = root();
    let inputs = registered_inputs();
    assert!(inputs.len() > 100, "{tag}: the registered inputs are enumerated: {}", inputs.len());
    let jobs: Vec<Job> = inputs.iter().flat_map(|input| jobs_for(input, &root, profiles, json)).collect();
    let tally = replay_all(tag, &jobs);
    assert!(tally.rejected > 0, "{tag}: the compile-fail tree is replayed as rejections: {}", tally.summary());
    assert_clean_replay(tag, &tally, (tally.accepted / 4).max(floor));
}

/// Every registered input compiles on `host` in both helper modes with the
/// comparison on exactly as it does without it: an accepted program has no
/// difference and the same output, a rejected source is rejected the same
/// way and counted as a rejection. Dropping one recorded event makes the
/// comparison fail on at least a quarter of the accepted jobs, counted apart
/// from the exit status of the clean run.
#[test]
fn registered_inputs_replay_on_host_with_no_difference() {
    replay_registered("registered-host", &["host"], false, 20);
}

/// The full registered matrix: every input on all four profiles, in both
/// helper modes and with JSON diagnostics on `host`, under the same
/// requirements. It takes minutes with a debug compiler, so it is ignored
/// by default and run explicitly (`--ignored`) as part of the phase gate.
#[test]
#[ignore = "full four-profile matrix; run with --ignored at the phase gate"]
fn registered_inputs_replay_on_every_profile_with_no_difference() {
    replay_registered("registered-all", &PROFILES, true, 40);
}

/// The generated fuzzer programs of the smoke range and of every generator
/// family's first seed compile on every profile and in both helper modes with
/// the comparison on, with no difference, and the comparison is live on the
/// families that own values. The generator targets the hosted profiles, so a
/// program may be rejected only on `freestanding` (which has no heap), and
/// there only as an ordinary rejection.
#[test]
fn generated_programs_replay_with_no_difference() {
    let scratch = ScratchDir::new("generated-src");
    let seeds = generated_seeds();
    let files = write_generated(scratch.path(), &seeds);
    let jobs: Vec<Job> = files.iter().flat_map(|file| jobs_for(file, scratch.path(), &PROFILES, false)).collect();
    let tally = replay_all("generated", &jobs);
    let hosted: Vec<&String> = tally.rejected_jobs.iter().filter(|label| !label.contains("[freestanding")).collect();
    assert!(hosted.is_empty(), "generated: every generated program is accepted on the hosted profiles: {hosted:?}");
    assert_clean_replay("generated", &tally, 8);
}

// ---------------------------------------------------------------------------
// Activation.
// ---------------------------------------------------------------------------

/// The sentinel an existing `-o` file holds before a failing run.
const SENTINEL: &[u8] = b"/* sentinel: a failed comparison must not overwrite this */\n";

/// Requires the failure contract of a dropped event: exit 101 without a
/// panic, a difference line naming `body` (when given), and no translation
/// unit written or overwritten. A release build instead ignores the switch
/// and compiles exactly as without it.
fn assert_activation(tag: &str, job: &Job, body: Option<&str>) {
    let scratch = ScratchDir::new(tag);
    let out = scratch.path().join("out.c");
    let plain = run_clc(job, Shadow::Off, &out, None);
    assert_eq!(verdict(&plain), Verdict::Accepted, "{tag}: {} must compile:\n{}", job.label(), plain.stderr);
    let omitted = run_clc(job, Shadow::Omit(0), &out, None);
    let overwritten = run_clc(job, Shadow::Omit(0), &out, Some(SENTINEL));
    // The omission switch alone does nothing: the comparison is off.
    let alone = run_clc(job, Shadow::OmitOnly(0), &out, None);
    assert_eq!(
        (alone.status, &alone.c, &alone.stderr),
        (plain.status, &plain.c, &plain.stderr),
        "{tag}: the omission switch without the comparison changes nothing"
    );
    if !DEBUG_COMPILER {
        for run in [&omitted] {
            assert_eq!(
                (run.status, &run.c, &run.stderr),
                (plain.status, &plain.c, &plain.stderr),
                "{tag}: a release build ignores the comparison switches"
            );
        }
        assert_eq!(overwritten.c, plain.c, "{tag}: a release build writes its output as usual");
        return;
    }
    assert_eq!(omitted.status, Some(FAILURE_STATUS), "{tag}: {} must fail with a dropped event:\n{}", job.label(), omitted.stderr);
    assert_eq!(verdict(&omitted), Verdict::ShadowDifference, "{tag}: the failure is a reported difference, not a panic:\n{}", omitted.stderr);
    assert!(omitted.c.is_none(), "{tag}: a failed comparison writes no translation unit");
    assert_eq!(overwritten.status, Some(FAILURE_STATUS), "{tag}: the failure repeats:\n{}", overwritten.stderr);
    assert_eq!(overwritten.c.as_deref(), Some(SENTINEL), "{tag}: a failed comparison leaves an existing output alone");
    if let Some(body) = body {
        assert!(
            shadow_lines(&omitted.stderr).any(|line| line.contains(body)),
            "{tag}: a difference line names {body}:\n{}",
            omitted.stderr
        );
    }
    assert!(omitted.stdout.is_empty(), "{tag}: differences go to standard error only: {}", omitted.stdout);
}

/// A registered corpus program that owns strings fails the comparison when
/// one recorded event is dropped, in both helper modes, on host.
#[test]
fn dropping_an_event_fails_a_registered_program() {
    for forced in [false, true] {
        let job = Job {
            input: "spec/tests/corpus/string-parser/program.clo".to_owned(),
            cwd: root(),
            profile: "host",
            forced,
            json: false,
            extra: Vec::new(),
        };
        assert_activation(if forced { "registered-forced" } else { "registered" }, &job, None);
    }
}

/// A generated program of the family that drops owned strings fails the
/// comparison when one recorded event is dropped, in both helper modes.
#[test]
fn dropping_an_event_fails_a_generated_program() {
    let scratch = ScratchDir::new("activation-generated");
    let files = write_generated(scratch.path(), &[drops_seed()]);
    for forced in [false, true] {
        let job = Job { input: files[0].clone(), cwd: scratch.path().to_path_buf(), profile: "host", forced, json: false, extra: Vec::new() };
        assert_activation(if forced { "generated-forced" } else { "generated" }, &job, None);
    }
}

/// An embedded program whose only owning function is `hold`: dropping the
/// first recorded event fails the comparison with a difference that names
/// `probe.omit::hold`, in both helper modes and on every profile.
#[test]
fn dropping_an_event_fails_an_embedded_program() {
    let scratch = ScratchDir::new("activation-embedded");
    std::fs::write(scratch.path().join("omit.clo"), OMIT_PROGRAM).expect("write the program");
    for profile in PROFILES {
        for forced in [false, true] {
            let job = Job {
                input: "omit.clo".to_owned(),
                cwd: scratch.path().to_path_buf(),
                profile,
                forced,
                json: false,
                extra: Vec::new(),
            };
            assert_activation(&format!("embedded-{profile}-{forced}"), &job, Some("probe.omit::hold"));
        }
    }
}

/// A program whose only owned value is the handle `hold` creates, built
/// without the standard library so it compiles on every profile. `hold` is
/// the first body emitted with a recorded event.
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

/// A program with no owned value: with an event dropped it still compiles,
/// because there is nothing recorded to drop.
#[test]
fn a_program_with_no_events_is_unaffected_by_a_dropped_event() {
    let scratch = ScratchDir::new("activation-empty");
    std::fs::write(scratch.path().join("empty.clo"), "module probe.empty;\nfunc main(): i32 {\n    let x: i32 = 2;\n    return x - 2;\n}\n")
        .expect("write the program");
    let job = Job { input: "empty.clo".to_owned(), cwd: scratch.path().to_path_buf(), profile: "host", forced: false, json: false, extra: Vec::new() };
    let out = scratch.path().join("out.c");
    let plain = run_clc(&job, Shadow::Off, &out, None);
    let omitted = run_clc(&job, Shadow::Omit(0), &out, None);
    assert_eq!(verdict(&plain), Verdict::Accepted, "{}", plain.stderr);
    assert_eq!((omitted.status, &omitted.c, &omitted.stderr), (plain.status, &plain.c, &plain.stderr));
}

// ---------------------------------------------------------------------------
// Embedded cleanup shapes.
// ---------------------------------------------------------------------------

/// Small host programs for the cleanup shapes the comparison must agree on.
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
/// `return`: the initializer's release on the `break` edge is planned and
/// written once.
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
/// itself returns through the function's own rung on one of them: the
/// body's runs and its exit's releases are planned and written per exit.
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

/// Each embedded cleanup shape compiles clean with the comparison on in both
/// helper modes: no difference, the same output as without the comparison,
/// and a live comparison where the program owns a value.
#[test]
fn embedded_cleanup_shapes_replay_with_no_difference() {
    let scratch = ScratchDir::new("embedded-src");
    let mut jobs = Vec::new();
    for (name, text) in EMBEDDED {
        let file = format!("{name}.clo");
        std::fs::write(scratch.path().join(&file), text).expect("write the program");
        jobs.extend(jobs_for(&file, scratch.path(), &["host"], false));
    }
    let tally = replay_all("embedded", &jobs);
    assert_eq!(tally.rejected, 0, "embedded: every embedded program is accepted: {}", tally.summary());
    assert_clean_replay("embedded", &tally, jobs.len() - 2);
}

/// The flat-loop `break` and the shared-rung programs each fail the
/// comparison when one recorded event is dropped, with a difference that
/// names their only owning function, in both helper modes.
#[test]
fn dropping_an_event_fails_the_flat_break_and_shared_rung_programs() {
    let scratch = ScratchDir::new("activation-shapes");
    for (file, text, body) in
        [("flat_break.clo", FLAT_BREAK_PROGRAM, "probe.flatbreak::flat"), ("shared_rung.clo", SHARED_RUNG_PROGRAM, "probe.rung::rung")]
    {
        std::fs::write(scratch.path().join(file), text).expect("write the program");
        for forced in [false, true] {
            let job = Job { input: file.to_owned(), cwd: scratch.path().to_path_buf(), profile: "host", forced, json: false, extra: Vec::new() };
            assert_activation(&format!("{file}-{forced}"), &job, Some(body));
        }
    }
}
