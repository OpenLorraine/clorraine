//! Implementation tests for the C emitter's inputs and conversion.
//!
//! The fixture programs in `tests/fixtures/typed_c_emission/` hold source
//! shapes the shared corpus does not, and the tests here prove every entry
//! compiles on the profiles it is for and really emits its C shape: a program
//! the compiler rejects would compare equal between two compilers without
//! proving anything.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Directory of the fixture programs, relative to the repository root.
const FIXTURE_DIR: &str = "compiler/tests/fixtures/typed_c_emission";

/// Side modules live here; entries name them in a `// cli:` line and they are
/// never compiled on their own.
const MODULE_DIR: &str = "compiler/tests/fixtures/typed_c_emission/modules";

/// The compiler's profiles. An entry compiles for all of them unless its
/// `// profiles:` line names fewer.
const PROFILES: [&str; 4] = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"];

/// The profile whose emitted C the shape checks read.
const HOST_PROFILE: &str = "host";

/// Environment variable that forces every droppable type through a generated
/// drop helper.
const FORCE_DROP_HELPERS: &str = "CLORRAINE_FORCE_DROP_HELPERS";

/// The exit status of a program the compiler rejects with a diagnostic. A
/// panic or a signal death has another one.
const REJECTED: i32 = 1;

/// How many lines of a compiler's standard error a failure quotes.
const EXCERPT_LINES: usize = 40;

/// Prefix of the whole-line comment that carries an entry's extra arguments.
const CLI_COMMENT_PREFIX: &str = "// cli:";

/// Prefix of the whole-line comment that names the profiles an entry compiles
/// for, when a shape needs something another profile rejects.
const PROFILES_COMMENT_PREFIX: &str = "// profiles:";

/// Fixture entries whose point is a piece of emitted C, and the markers that
/// prove the C holds it.
const SHAPE_MARKERS: &[(&str, &[&str])] = &[
    ("hooks.clo", &["cl_hookwrap_", "cl_hooktramp_"]),
    ("library_handles.clo", &["struct Library *"]),
    ("generic_closures.clo", &["ClClosure_"]),
    ("box_chains.clo", &["cl_box_alloc__", "cl_box_drop__"]),
    ("formatted_templates.clo", &["cl_string_concat((ClStrPart[])"]),
];

/// Temporary directory that removes itself when the test ends.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clc-typedc-impl-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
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

/// One fixture entry: a top-level program with the extra arguments read from
/// its `// cli:` lines.
struct Entry {
    /// File name inside the fixture directory.
    file_name: String,
    /// Repository-relative path passed to the compiler.
    relative_path: String,
    /// Module paths and other arguments, in source order.
    cli_args: Vec<String>,
    /// The profiles the entry compiles for.
    profiles: Vec<String>,
}

/// Repository root, which is the working directory every compiler run uses.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the compiler crate lives under the repository root")
        .to_path_buf()
}

/// The words of every whole-line comment that starts with `prefix`, in order.
/// `// cli:` lines are split the same way the emission diff tool splits them.
fn comment_words(source: &str, prefix: &str) -> Vec<String> {
    let mut args = Vec::new();
    for line in source.lines() {
        if let Some(rest) = line.strip_prefix(prefix) {
            args.extend(rest.split_whitespace().map(str::to_owned));
        }
    }
    args
}

/// Every `.clo` file directly in the fixture directory, sorted by name, with
/// its `// cli:` arguments read from the source.
fn list_entries(root: &Path) -> Vec<Entry> {
    let dir = root.join(FIXTURE_DIR);
    let listing = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()));
    let mut names: Vec<String> = Vec::new();
    for item in listing {
        let path = item
            .unwrap_or_else(|error| panic!("cannot read an entry in {}: {error}", dir.display()))
            .path();
        if path.is_file() && path.extension().and_then(|extension| extension.to_str()) == Some("clo")
        {
            names.push(
                path.file_name()
                    .expect("a directory entry has a file name")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    names.sort();
    names
        .into_iter()
        .map(|file_name| {
            let relative_path = format!("{FIXTURE_DIR}/{file_name}");
            let source = std::fs::read_to_string(root.join(&relative_path))
                .unwrap_or_else(|error| panic!("cannot read {relative_path}: {error}"));
            let cli_args = comment_words(&source, CLI_COMMENT_PREFIX);
            let named = comment_words(&source, PROFILES_COMMENT_PREFIX);
            assert!(
                named.iter().all(|profile| PROFILES.contains(&profile.as_str())),
                "{file_name}: unknown profile in {named:?}"
            );
            let profiles = if named.is_empty() { PROFILES.map(str::to_owned).to_vec() } else { named };
            Entry {
                file_name,
                relative_path,
                cli_args,
                profiles,
            }
        })
        .collect()
}

/// Collects every regular file under `dir`, recursively.
fn collect_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let listing = match std::fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(_) => return,
    };
    for item in listing {
        let path = item
            .unwrap_or_else(|error| panic!("cannot read a file in {}: {error}", dir.display()))
            .path();
        if path.is_dir() {
            collect_files(&path, found);
        } else if path.is_file() {
            found.push(path);
        }
    }
}

/// Every file under `modules/`, as repository-relative paths with `/`.
fn module_files(root: &Path) -> Vec<String> {
    let dir = root.join(MODULE_DIR);
    let mut paths = Vec::new();
    collect_files(&dir, &mut paths);
    let mut relative: Vec<String> = paths
        .into_iter()
        .map(|path| {
            path.strip_prefix(root)
                .expect("a fixture path is under the repository root")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    relative.sort();
    relative
}

/// The first `EXCERPT_LINES` lines of tool output, with a count of the rest.
fn excerpt(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= EXCERPT_LINES {
        return text.to_owned();
    }
    format!(
        "{}\n... ({} more lines)",
        lines[..EXCERPT_LINES].join("\n"),
        lines.len() - EXCERPT_LINES
    )
}

/// Runs the compiler on one entry for one profile, writing to `output_path`.
fn run_compiler(
    root: &Path,
    entry: &Entry,
    profile: &str,
    force_drop_helpers: bool,
    output_path: &Path,
) -> Result<Output, String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command
        .current_dir(root)
        .arg("--profile")
        .arg(profile)
        .args(&entry.cli_args)
        .arg("-o")
        .arg(output_path)
        .arg(&entry.relative_path);
    if force_drop_helpers {
        command.env(FORCE_DROP_HELPERS, "1");
    }
    command
        .output()
        .map_err(|error| format!("{} [{profile}]: cannot run the compiler: {error}", entry.file_name))
}

/// Runs the compiler on one entry for one profile into `scratch` and returns
/// the emitted C, or a failure message carrying the compiler's stderr excerpt.
fn compile_entry(
    scratch: &ScratchDir,
    root: &Path,
    entry: &Entry,
    profile: &str,
    force_drop_helpers: bool,
) -> Result<String, String> {
    let stem = Path::new(&entry.file_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("entry");
    let mode = if force_drop_helpers { "forced" } else { "default" };
    let output_path = scratch
        .path()
        .join(format!("{stem}-{profile}-{mode}.c"));
    let output = run_compiler(root, entry, profile, force_drop_helpers, &output_path)?;
    if output.status.code() != Some(0) {
        return Err(format!(
            "{} [{profile}{}]: exit status {:?}; stderr:\n{}",
            entry.file_name,
            if force_drop_helpers {
                ", forced drop helpers"
            } else {
                ""
            },
            output.status.code(),
            excerpt(&String::from_utf8_lossy(&output.stderr))
        ));
    }
    match std::fs::read_to_string(&output_path) {
        Ok(emitted) if !emitted.trim().is_empty() => Ok(emitted),
        Ok(_) => Err(format!(
            "{} [{profile}]: the emitted C is empty",
            entry.file_name
        )),
        Err(error) => Err(format!(
            "{} [{profile}]: cannot read emitted C {}: {error}",
            entry.file_name,
            output_path.display()
        )),
    }
}

/// Every fixture entry compiles with exit status 0 and non-empty C on its
/// profiles, with ordinary and forced drop helpers, and is rejected on the
/// profiles it leaves out, so a restriction cannot outlive its reason. Every
/// side module is named by some entry so no file sits unused.
#[test]
fn should_compile_every_emission_fixture_on_its_profiles() {
    let root = repo_root();
    let entries = list_entries(&root);
    assert!(
        !entries.is_empty(),
        "no fixture entries found under {}",
        root.join(FIXTURE_DIR).display()
    );

    let named: BTreeSet<&str> = entries
        .iter()
        .flat_map(|entry| entry.cli_args.iter().map(String::as_str))
        .collect();
    let orphans: Vec<String> = module_files(&root)
        .into_iter()
        .filter(|path| !named.contains(path.as_str()))
        .collect();
    assert!(
        orphans.is_empty(),
        "side modules not named by any entry's `// cli:` line: {orphans:?}"
    );

    let scratch = ScratchDir::new("compile");
    let mut failures = Vec::new();
    for entry in &entries {
        for profile in PROFILES {
            if entry.profiles.iter().any(|named| named == profile) {
                if let Err(failure) = compile_entry(&scratch, &root, entry, profile, false) {
                    failures.push(failure);
                }
                continue;
            }
            let status = run_compiler(&root, entry, profile, false, &scratch.path().join("rejected.c"))
                .unwrap_or_else(|failure| panic!("{failure}"))
                .status
                .code();
            if status != Some(REJECTED) {
                failures.push(format!(
                    "{} [{profile}]: its `{PROFILES_COMMENT_PREFIX}` line leaves the profile out, but the exit status is {status:?}",
                    entry.file_name
                ));
            }
        }
        if let Err(failure) = compile_entry(&scratch, &root, entry, HOST_PROFILE, true) {
            failures.push(failure);
        }
    }
    assert!(
        failures.is_empty(),
        "fixture compilation failed:\n{}",
        failures.join("\n\n")
    );
}

/// Each fixture whose point is emitted C holds its markers when compiled for
/// the host profile.
#[test]
fn should_emit_the_expected_c_shape_when_a_fixture_is_compiled_on_host() {
    let root = repo_root();
    let entries = list_entries(&root);
    let scratch = ScratchDir::new("markers");
    let mut failures = Vec::new();
    for (file_name, markers) in SHAPE_MARKERS {
        let entry = entries
            .iter()
            .find(|entry| entry.file_name == *file_name)
            .unwrap_or_else(|| panic!("missing fixture entry {file_name}"));
        match compile_entry(&scratch, &root, entry, HOST_PROFILE, false) {
            Ok(emitted) => {
                for marker in *markers {
                    if !emitted.contains(marker) {
                        failures.push(format!("{file_name}: emitted C lacks `{marker}`"));
                    }
                }
            }
            Err(failure) => failures.push(failure),
        }
    }
    assert!(
        failures.is_empty(),
        "fixture C shape checks failed:\n{}",
        failures.join("\n")
    );
}

/// Pieces of the C of `flow_layout.clo`, by the function they belong to.
///
/// The columns are part of the C: a label stands at column 0 wherever its
/// block is, and the statements of a loop or a branch keep the columns of
/// their own emitter code, not those of the nesting.
const FLOW_LAYOUT: &[(&str, &[&str])] = &[
    (
        "ladder",
        &[
            // An early return enters the ladder at the innermost scope, and
            // each rung goes on at the one around it.
            "    if ((n > 2)) {\n    __cl_ret = 7;\n    goto __cl_c1;\n    } else {\n    }\n",
            "    goto __cl_c2;\n__cl_c1:\n    if (inner) { FreeString(inner); }\n    inner = NULL;\n    goto __cl_c2;\n\
             __cl_c2:\n    if (outer) { FreeString(outer); }\n    outer = NULL;\n    return __cl_ret;\n    return __cl_ret;\n",
        ],
    ),
    (
        "copies",
        &[
            // The loop around the deferred block has one set of labels.
            "    goto __cl_b1;\n__cl_b1:\n    if ((i < n)) goto __cl_b2; else goto __cl_b4;\n__cl_b2:\n",
            // Each copy of the block has its own, and leaves it for the same
            // label of the loop.
            "    if ((i == 3)) {\n    k = 0;\n    goto __cl_b6__1;\n__cl_b6__1:\n",
            "    if (__cl_tmp0) goto __cl_b7__1; else goto __cl_b8__1;\n__cl_b7__1:\n    k = (i32)((u32)k + (u32)50);\n    \
             goto __cl_b6__1;\n__cl_b8__1:\n    total = (i32)((u32)total + (u32)k);\n    goto __cl_b3;\n    } else {\n    }\n",
            "    k = 0;\n    goto __cl_b6__2;\n__cl_b6__2:\n",
            "    if (__cl_tmp0) goto __cl_b7__2; else goto __cl_b8__2;\n__cl_b7__2:\n    k = (i32)((u32)k + (u32)50);\n    \
             goto __cl_b6__2;\n__cl_b8__2:\n    total = (i32)((u32)total + (u32)k);\n    goto __cl_b3;\n__cl_b3:\n",
        ],
    ),
    (
        "tested",
        &[
            // A `do` loop whose test needs statements runs it at the top of
            // every iteration but the first.
            "    {\n        i32 __cl_first_1 = 0;\n        for (;;) {\n            if (__cl_first_1) {\n",
            "                if (!(__cl_tmp0)) break;\n            }\n            __cl_first_1 = 1;\n",
            "    if ((sum == 5)) {\n    continue;\n    } else {\n    }\n    sum = (i32)((u32)sum + (u32)1);\n    continue;\n        }\n    }\n",
            "    while (1) {\n",
            "    if (!(__cl_tmp2)) break;\n    i = (i - 1);\n    continue;\n    }\n",
            "    for (; ; j = (j + 1u)) {\n",
            "    if (!(__cl_tmp3)) break;\n    sum = (i32)((u32)sum + (u32)1);\n    continue;\n    }\n    return sum;\n",
        ],
    ),
    (
        "chosen",
        &[
            "    switch (n)\n    {\n    case 1: {\n    }\n    /* fallthrough */\n    case 2: {\n    r = 2;\n    }\n    /* fallthrough */\n    \
             case 3: {\n    r = (i32)((u32)r + (u32)3);\n    break;\n    }\n    /* fallthrough */\n    default: {\n    r = 9;\n    break;\n    }\n    }\n    \
             return r;\n",
        ],
    ),
];

/// The lines between the braces of the function `name` of `module`, without
/// the `#line` directives.
fn function_body(emitted: &str, module: &str, name: &str) -> String {
    let header = format!("cl_{}_{name}(", module.replace('.', "_"));
    let mut lines = emitted.lines().skip_while(|line| !line.contains(&header) || line.ends_with(';'));
    assert!(lines.next().is_some(), "no definition of {header}");
    assert_eq!(lines.next(), Some("{"), "the body of {header} opens on the next line");
    lines
        .take_while(|line| *line != "}")
        .filter(|line| !line.starts_with("#line"))
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
fn should_lay_out_labels_ladders_and_deferred_copies() {
    let root = repo_root();
    let entries = list_entries(&root);
    let entry = entries.iter().find(|entry| entry.file_name == "flow_layout.clo").expect("the fixture flow_layout.clo");
    let scratch = ScratchDir::new("layout");
    let emitted = compile_entry(&scratch, &root, entry, HOST_PROFILE, false).unwrap_or_else(|failure| panic!("{failure}"));
    for (name, pieces) in FLOW_LAYOUT {
        let body = function_body(&emitted, "Fixtures.TypedC.FlowLayout", name);
        let mut rest = body.as_str();
        for piece in *pieces {
            let at = rest.find(piece).unwrap_or_else(|| panic!("the C of `{name}` lacks, or has too early,\n{piece}\nin\n{body}"));
            rest = &rest[at + piece.len()..];
        }
    }
}

/// How many nested `if`s stand around the `return` of each deferred block.
const DEFER_LEVELS: usize = 250;

/// How many deferred blocks can return. Each one doubles the C of the older
/// ones, because a block that can return is left in two ways.
const RETURNING_DEFERS: usize = 3;

/// A function whose deferred blocks each return under [`DEFER_LEVELS`] nested
/// `if`s; the block that is written first runs last, and its value counts.
fn deep_returning_defers() -> String {
    let block = |value: usize| {
        format!("    defer {{ {}return {value};{} }}\n", "if (n > 0) { ".repeat(DEFER_LEVELS), " }".repeat(DEFER_LEVELS))
    };
    let blocks: String = (1..=RETURNING_DEFERS).map(block).collect();
    format!("module m;\nfunc f(n: i32): i32 {{\n{blocks}    return 0;\n}}\nfunc main(): i32 {{ return f(1) - 1; }}\n")
}

/// The deepest nesting of braces in `text`.
fn brace_depth(text: &str) -> usize {
    let mut depth = 0usize;
    let mut deepest = 0;
    for ch in text.chars() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        deepest = deepest.max(depth);
    }
    deepest
}

/// Deferred blocks that return put the older blocks inside the branch of the
/// `return`, so their nesting adds up. The emitter walks and prints such a
/// body without running out of stack, and the C builds and runs.
#[test]
fn should_build_deferred_returns_whose_nesting_adds_up() {
    let scratch = ScratchDir::new("defers");
    let run = |tool: &str, args: &[&str]| {
        let output = Command::new(tool).current_dir(scratch.path()).args(args).output();
        let output = output.unwrap_or_else(|error| panic!("cannot run {tool}: {error}"));
        assert_eq!(output.status.code(), Some(0), "{tool} {args:?}:\n{}", excerpt(&String::from_utf8_lossy(&output.stderr)));
    };
    std::fs::write(scratch.path().join("main.clo"), deep_returning_defers()).expect("write the program");
    run(env!("CARGO_BIN_EXE_clc"), &["--profile", HOST_PROFILE, "-o", "main.c", "main.clo"]);
    let emitted = std::fs::read_to_string(scratch.path().join("main.c")).expect("read the emitted C");
    let expected = DEFER_LEVELS * RETURNING_DEFERS;
    assert!(brace_depth(&emitted) > expected, "the C nests {} levels, not more than {expected}", brace_depth(&emitted));
    run("cc", &["-std=c99", "-O0", "-Wall", "-Wextra", "-Werror", "-o", "program", "main.c"]);
    run("./program", &[]);
}

/// A change of the emitted C that is made on purpose: its name, the profile, the
/// modules of a program that shows it, and pieces of its C in the order they
/// have to stand there.
type Pin = (&'static str, &'static str, &'static [&'static str], &'static [&'static str]);

/// The C of each change that was made after the emitter wrote its C from a tree.
const PINS: &[Pin] = &[
    (
        "a struct stands before the parameter list that takes an array of it",
        "host",
        &["module m;\nstruct B { f: func(Q[2]): i32; }\nstruct Q { n: i32; }\nfunc main(): i32 { return 0; }\n"],
        &["struct ClQ {\n    i32 n;\n};\n", "struct ClB {\n    i32 (*f)(ClQ [2]);\n};\n"],
    ),
    (
        "a generic struct that only a constant names is declared",
        "host",
        &["module m;\nstruct Wrap<T> { a: T; b: i32; }\nconst size: usize = sizeof(Wrap<u8>);\nfunc main(): i32 { return i32(size) - 8; }\n"],
        &["typedef struct ClWrap__u8 ClWrap__u8;\n", "struct ClWrap__u8 {\n    u8 a;\n    i32 b;\n};\n", "sizeof(ClWrap__u8)"],
    ),
    (
        "a zero that starts with a float has all its members",
        "host",
        &["module m;\nstruct In { a: f32; b: i32; }\nstruct Out { n: i32; xs: i32[2]; p: In; }\nfunc zero<T>(): T { return T {}; }\nfunc main(): i32 { let o: Out = Out {}; let i: In = zero<In>(); return o.n + i.b; }\n"],
        &["    o = (ClOut){ 0, {0}, {0, 0} };\n", "    return (ClIn){ 0, 0 };\n"],
    ),
    (
        "a conditional of nulls has null pointers for arms where null is an integer",
        "hosted-amiga",
        &["module m;\nimport { String } from std.text;\nfunc pick(c: bool): String? { return c ? null : null; }\nfunc main(): i32 { return pick(true) == null ? 0 : 1; }\n"],
        &["    return (c ? (void *)0 : (void *)0);\n"],
    ),
    (
        "a program's string cannot form a trigraph",
        "host",
        &["module m;\nimport { println } from std.io;\nfunc main(): i32 { println(\"a??=b???\"); return 0; }\n"],
        &["cl_str(\"a?\\?=b?\\?\\?\")"],
    ),
    (
        "a library's call reaches its own `ffi` function",
        "host",
        &["module m;\nimport { println } from std.io;\nfunc Write(n: i32): i32 { return n; }\nfunc main(): i32 { println(\"x\"); return Write(0); }\n"],
        &["    __cl_tmp0 = cl_m_Write(0);\n", "    __cl_tmp0 = Write(f, "],
    ),
    (
        "the allocation of a box is no name the program can take",
        "host",
        &["module m;\nimport { boxNew } from std.mem;\nfunc cl_box_alloc__i32(): raw u8 { return null; }\nfunc main(): i32 { let b: Box<i32> = boxNew<i32>(1); return 0; }\n"],
        &["    b = cl_box_alloc__i32();\n"],
    ),
    (
        "a statement that goes back to the line before a closing one names it again",
        "host",
        &["module m;\nlet n: i32 = 0;\nfunc f(): void { n += 2;\n}\nfunc main(): i32 { f(); return 0; }\n"],
        &["#line 3 \"0.clo\"\n    cl_m_n = ", "#line 4 \"0.clo\"\n#line 3 \"0.clo\"\n    return;\n"],
    ),
    (
        "a module whose path spells another's has names of its own",
        "host",
        &[
            "module m;\nimport { f } from a.b;\nimport { f as g } from a_b;\nfunc main(): i32 { return f() + g() - 3; }\n",
            "module a.b;\nexport func f(): i32 { return 1; }\n",
            "module a_b;\nexport func f(): i32 { return 2; }\n",
        ],
        &["static void cl_init_a_b(void)", "static void cl_init_a_b__user(void)", "i32 cl_a_b_f(void)\n", "i32 cl_a_b_f__user(void)\n", "    cl_init_a_b();\n    cl_init_a_b__user();\n"],
    ),
];

#[test]
fn should_write_the_pinned_c_of_each_switch_change() {
    for (at, (change, profile, modules, pieces)) in PINS.iter().enumerate() {
        let scratch = ScratchDir::new(&format!("pin-{at}"));
        let files: Vec<String> = (0..modules.len()).map(|index| format!("{index}.clo")).collect();
        for (file, module) in files.iter().zip(*modules) {
            std::fs::write(scratch.path.join(file), module).expect("write a module");
        }
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .current_dir(&scratch.path)
            .args(["--profile", profile, "-o", "out.c"])
            .args(&files)
            .output()
            .expect("run the compiler");
        assert!(output.status.success(), "{change}: {}", String::from_utf8_lossy(&output.stderr));
        let emitted = std::fs::read_to_string(scratch.path.join("out.c")).expect("the emitted C");
        let mut rest = emitted.as_str();
        for piece in *pieces {
            let at = rest.find(piece).unwrap_or_else(|| panic!("{change}: the C lacks, or has too early,\n{piece}"));
            rest = &rest[at + piece.len()..];
        }
    }
}
