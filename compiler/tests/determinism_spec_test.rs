//! Determinism specification test for the emitted translation unit.
//!
//! Compiling the same source with the same profile and flags twice must
//! produce byte-identical C. The case copies the string-parser corpus program
//! into one scratch directory and compiles it through the same relative path
//! both times, so the `#line` paths and the symbol, temporary, and drop
//! numbering are the only content under comparison. The output is checked for
//! non-empty text first, because two empty files would otherwise compare equal
//! while the emitter is absent.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clc-determinism-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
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

/// Root of the frozen specification, resolved from the crate location.
fn spec_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec")
}

/// Compiles `relative_path` for `profile` with the scratch directory as the
/// working directory and returns the emitted C text.
///
/// Using the working directory keeps the command-line path relative, so both
/// runs name the same logical source and the emitted `#line` directives stay
/// comparable.
fn compile_profile(scratch: &ScratchDir, relative_path: &str, profile: &str, output_name: &str) -> String {
    let output_path = scratch.path().join(output_name);
    let run: Output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .current_dir(scratch.path())
        .args([
            "--profile".to_owned(),
            profile.to_owned(),
            "-o".to_owned(),
            output_path.display().to_string(),
            relative_path.to_owned(),
        ])
        .output()
        .expect("failed to spawn the compiler binary");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(
        run.status.code(),
        Some(0),
        "the {profile} program must compile; stderr:\n{stderr}"
    );
    std::fs::read_to_string(&output_path).unwrap_or_default()
}

/// Compiles `relative_path` on the host profile.
fn compile_relative(scratch: &ScratchDir, relative_path: &str, output_name: &str) -> String {
    compile_profile(scratch, relative_path, "host", output_name)
}

/// Returns the definition of the function whose header contains `name` and
/// opens a body, skipping the prototype.
fn function_definition<'a>(tag: &str, c: &'a str, name: &str) -> &'a str {
    let mut offset = 0;
    while let Some(found) = c[offset..].find(name) {
        let start = offset + found;
        let rest = &c[start..];
        let line_end = rest.find('\n').unwrap_or(rest.len());
        let line = &rest[..line_end];
        if !line.trim_end().ends_with(';') {
            let end = rest.find("\n}\n").map(|at| start + at + 2).unwrap_or(c.len());
            return &c[start..end];
        }
        offset = start + name.len();
    }
    panic!("{tag}: no definition of {name}");
}

/// Every function's declared compiler temporaries are numbered from zero in
/// declaration order without gaps.
fn assert_contiguous_temps(tag: &str, c: &str) {
    fn check(tag: &str, names: &[u32], function: &str) {
        let expected: Vec<u32> = (0..names.len() as u32).collect();
        assert_eq!(
            names, expected.as_slice(),
            "{tag}: {function} temp declarations must start at 0 and be contiguous"
        );
    }
    let mut current: Option<(String, Vec<u32>)> = None;
    for line in c.lines() {
        let trimmed = line.trim();
        let header = !line.starts_with([' ', '\t', '}', '/', '#'])
            && line.contains('(')
            && !line.trim_end().ends_with(';')
            && !trimmed.starts_with("typedef")
            && !trimmed.starts_with("struct");
        if header && current.is_none() {
            current = Some((trimmed.to_owned(), Vec::new()));
        }
        if let Some((_, names)) = current.as_mut() {
            if let Some(at) = trimmed.find("__cl_tmp") {
                // A declaration has a type before the name; an assignment
                // starts with the name itself.
                let declared = at > 0 && !trimmed[..at].trim().is_empty();
                let digits: String = trimmed[at + "__cl_tmp".len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if declared && !digits.is_empty() && trimmed.ends_with("= 0;") {
                    names.push(digits.parse().expect("a decimal temporary number"));
                }
            }
        }
        if line == "}" {
            if let Some((function, names)) = current.take() {
                check(tag, &names, &function);
            }
        }
    }
    if let Some((function, names)) = current {
        check(tag, &names, &function);
    }
}

/// The string-parser corpus program compiles to the same C bytes every time.
#[test]
fn compiling_the_same_source_twice_is_byte_identical() {
    let scratch = ScratchDir::new("string-parser");
    let program =
        std::fs::read_to_string(spec_root().join("tests/corpus/string-parser/program.clo"))
            .expect("read the corpus program");
    std::fs::write(scratch.path().join("program.clo"), program)
        .expect("write the corpus copy");

    let first = compile_relative(&scratch, "program.clo", "first.c");
    let second = compile_relative(&scratch, "program.clo", "second.c");

    assert!(
        !first.trim().is_empty(),
        "the emitted C is empty, so the emitter is not implemented yet"
    );
    assert!(
        first.contains("int main(void)"),
        "the generated entry stub is present:\n{first}"
    );
    assert!(
        first.contains("#line"),
        "the source mapping is present:\n{first}"
    );
    assert_eq!(
        first, second,
        "the same source, profile, and flags must emit byte-identical C"
    );
}

/// A sample that exercises generics, lambdas, and volatile together compiles
/// to the same C bytes every time.
#[test]
fn a_mixed_language_sample_rebuilds_byte_identical() {
    let scratch = ScratchDir::new("mixed");
    let source = r#"module tests.determinism.mixed;

struct Pair<T> {
    first: T;
    second: T;
}

func apply<T, F: func(T): T>(x: T, f: F): T {
    return f(x);
}

func demo(): i32 {
    let p = Pair<i32> { first: 1, second: 2 };
    let base: i32 = 10;
    let r = apply(p.first, [base] (x: i32) => x + base);
    let value: u8 = 0;
    unsafe {
        let q: raw u8 = &value;
        writeVolatile8(q, 7);
        return r + i32(readVolatile8(q));
    }
}

func main(): i32 {
    return demo();
}
"#;
    std::fs::write(scratch.path().join("mixed.clo"), source)
        .expect("write the mixed sample");

    let first = compile_relative(&scratch, "mixed.clo", "first.c");
    let second = compile_relative(&scratch, "mixed.clo", "second.c");

    assert!(
        first.contains("ClPair__i32"),
        "the sample must exercise a generic struct:\n{first}"
    );
    assert!(
        first.contains("cl_lambda_0"),
        "the sample must exercise a lambda:\n{first}"
    );
    assert!(
        first.contains("*(volatile u8 *)"),
        "the sample must exercise a volatile access:\n{first}"
    );
    assert_eq!(
        first, second,
        "the same source, profile, and flags must emit byte-identical C"
    );
}

/// An A-normal-form-heavy generic program instantiated at integer, float,
/// boolean and fixed-array types compiles to byte-identical C on every
/// profile, with stable temporaries and concrete check decisions.
const ANF_GENERIC: &str = r#"module tests.determinism.anf;

struct Pair<T> {
    first: T;
    second: T;
}

func choose<T>(cond: bool, a: T, b: T): T {
    return cond ? a : b;
}

func divi<T>(a: T, b: T): T {
    return a / b;
}

func compute<T>(n: T, flag: bool): T {
    let p: Pair<T> = Pair<T> { first: choose<T>(flag, n, n), second: n };
    return divi<T>(p.first, p.second);
}

func main(): i32 {
    let xs: i32[3] = [4, 6, 8];
    let i: i32 = 1;
    let a: i32 = xs[i] / 2;
    let b: u32 = divi<u32>(u32(8), u32(2));
    let c: i8 = divi<i8>(i8(8), i8(2));
    let d: f64 = divi<f64>(8.0, 2.0);
    let e: bool = choose<bool>(true, true, false);
    let f: Pair<i32> = Pair<i32> { first: compute<i32>(a, true), second: i32(b) + i32(c) };
    let g: i32 = choose<i32>(e, f.first, f.second) + i32(d);
    return g - 10;
}
"#;

#[test]
fn an_anf_heavy_generic_program_is_byte_identical_on_every_profile() {
    let scratch = ScratchDir::new("anf-generic");
    std::fs::write(scratch.path().join("anf.clo"), ANF_GENERIC).expect("write the generic program");
    for profile in ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"] {
        let first = compile_profile(&scratch, "anf.clo", profile, &format!("{profile}-first.c"));
        let second = compile_profile(&scratch, "anf.clo", profile, &format!("{profile}-second.c"));
        assert!(!first.trim().is_empty(), "{profile}: the emitted C is empty");
        assert_eq!(first, second, "{profile}: the same source and flags emit byte-identical C");
        assert_contiguous_temps(profile, &first);
        for symbol in [
            "cl_divi__i32",
            "cl_divi__u32",
            "cl_divi__i8",
            "cl_divi__f64",
            "cl_choose__bool",
            "cl_choose__i32",
            "cl_compute__i32",
        ] {
            assert!(first.contains(symbol), "{profile}: the emitted C contains {symbol}");
        }
        let unsigned = function_definition(profile, &first, "cl_divi__u32(");
        assert!(unsigned.contains("b == 0"), "{profile}: unsigned division still checks zero:\\n{unsigned}");
        assert!(!unsigned.contains("b == -1"), "{profile}: unsigned division has no MIN/-1 check:\\n{unsigned}");
        let narrow = function_definition(profile, &first, "cl_divi__i8(");
        assert!(narrow.contains("-128") && narrow.contains("b == -1"), "{profile}: i8 division checks its width:\\n{narrow}");
        let signed = function_definition(profile, &first, "cl_divi__i32(");
        assert!(signed.contains("-2147483648") && signed.contains("b == -1"), "{profile}: i32 division checks its width:\\n{signed}");
        let float = function_definition(profile, &first, "cl_divi__f64(");
        assert!(!float.contains("E11210"), "{profile}: float division has no integer check:\\n{float}");
    }
}

/// Generic template and string-view instances compile to byte-identical C on
/// the profiles that provide the text library, with concrete conversion calls
/// and stable temporaries.
const TEXT_GENERIC: &str = r#"module tests.determinism.text;

import { String, stringOf } from std.text;

struct Wrap<T> {
    value: T;
}

func id<T>(x: T): T {
    return x;
}

func main(): i32 {
    let s: String = $"a{id<i32>(1)}b{id<u32>(u32(2))}c{id<bool>(true)}d{id<f64>(3.5)}";
    let t: str = "plain";
    let u: String = stringOf(t);
    let w: Wrap<String> = Wrap<String> { value: s };
    let n: i32 = i32(len(w.value));
    let m: i32 = i32(len(u));
    return n - m;
}
"#;

#[test]
fn generic_template_instances_are_byte_identical_on_supported_profiles() {
    let scratch = ScratchDir::new("anf-text");
    std::fs::write(scratch.path().join("text.clo"), TEXT_GENERIC).expect("write the text program");
    for profile in ["host", "hosted-amiga", "hosted-amiga-13"] {
        let first = compile_profile(&scratch, "text.clo", profile, &format!("{profile}-first.c"));
        let second = compile_profile(&scratch, "text.clo", profile, &format!("{profile}-second.c"));
        assert!(!first.trim().is_empty(), "{profile}: the emitted C is empty");
        assert_eq!(first, second, "{profile}: the same source and flags emit byte-identical C");
        assert_contiguous_temps(profile, &first);
        for symbol in [
            "cl_id__i32",
            "cl_id__u32",
            "cl_id__bool",
            "cl_id__f64",
            "cl_str_part_i32",
            "cl_str_part_u32",
            "cl_str_part_bool",
            "cl_str_part_f64",
        ] {
            assert!(first.contains(symbol), "{profile}: the emitted C contains {symbol}");
        }
    }
}
