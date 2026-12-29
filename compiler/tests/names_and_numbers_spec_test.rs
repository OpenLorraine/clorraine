//! Specification tests for types of one name, division, the names of runtime
//! functions, bytes in texts, and the order of initializers.
//!
//! Two types of one name in two modules are `E11101` (chapter 10), whatever
//! kinds they are. A division traps when the divisor is zero or the quotient
//! does not fit the type of the operation, and only then (chapter 4). No
//! function of a program takes a call that the compiler makes itself. A `\xHH`
//! in a string is that single byte and a `\0` ends nothing (chapter 1). A lambda
//! that an initializer calls where it writes it reads what its body reads
//! (chapter 10).
//!
//! Each program is built for the host with the strict flags, AddressSanitizer
//! and UndefinedBehaviorSanitizer, and run with leak detection.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir(PathBuf);

impl ScratchDir {
    /// Creates a unique directory for one program.
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-names-numbers-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Compiles the files, given with their names, in `scratch`.
fn compile(scratch: &ScratchDir, profile: &str, files: &[(&str, &str)]) -> Output {
    for (name, text) in files {
        std::fs::write(scratch.0.join(name), text).expect("write the program");
    }
    Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile, "-o", "out.c"])
        .args(files.iter().map(|(name, _)| *name))
        .current_dir(&scratch.0)
        .output()
        .expect("run the compiler")
}

/// Builds one file and runs it.
fn run(text: &str) -> Output {
    let scratch = ScratchDir::new();
    let compiled = compile(&scratch, "host", &[("main.clo", text)]);
    assert_eq!(compiled.status.code(), Some(0), "{text}\n{}", String::from_utf8_lossy(&compiled.stderr));
    let built = Command::new("cc")
        .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-fsanitize=address,undefined"])
        .args(["-fno-sanitize-recover=all", "-no-pie", "-o", "program", "out.c"])
        .current_dir(&scratch.0)
        .output()
        .expect("run the C compiler");
    assert_eq!(built.status.code(), Some(0), "{text}\n{}", String::from_utf8_lossy(&built.stderr));
    Command::new("timeout")
        .arg("20")
        .arg(scratch.0.join("program"))
        .env("ASAN_OPTIONS", "detect_leaks=1:symbolize=0")
        .output()
        .expect("run the program")
}

/// Runs a program that ends normally and checks its output byte for byte.
fn writes(text: &str, expected: &[u8]) {
    let output = run(text);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.stdout, expected, "standard output of\n{text}\n{stderr}");
    assert_eq!(output.status.code(), Some(0), "exit status of\n{text}\n{stderr}");
}

/// Runs a program that stops with a runtime fault, and checks what it reports.
fn faults(text: &str, report: &str) {
    let output = run(text);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let all = format!("{}{stderr}", String::from_utf8_lossy(&output.stdout));
    assert!(all.contains(report), "{report:?} is reported by\n{text}\n{all}");
    assert_ne!(output.status.code(), Some(0), "the program stops:\n{text}");
}

const NUMBERS: &str = "module m;\nimport { println } from std.io;\nfunc num(v: i32): i32 { return v; }\n";

// ---------------------------------------------------------------------------
// Types of one name
// ---------------------------------------------------------------------------

/// Declares `one` in module `A.One` and `two` in module `B.Two`.
fn two_modules(one: &str, two: &str) -> Output {
    compile(
        &ScratchDir::new(),
        "host",
        &[
            ("a.clo", &format!("module A.One;\n{one}\nexport func a(): i32 {{ return 1; }}\n")),
            ("b.clo", &format!("module B.Two;\n{two}\nexport func b(): i32 {{ return 1; }}\n")),
            ("main.clo", "module Main;\nimport { a } from A.One;\nimport { b } from B.Two;\nfunc main(): i32 { return a() + b(); }\n"),
        ],
    )
}

const TYPES: [&str; 3] = ["struct T { x: i32; }", "enum T : u8 { One = 1, Two = 2 }", "export handle T freedBy dropT;\nffi l { func FreeT(take t: T): void; }\nexport func dropT(take t: T): void { FreeT(t); }"];

/// The error lines of a run.
fn errors(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stderr).lines().filter(|line| line.starts_with("error ")).map(str::to_owned).collect()
}

#[test]
fn should_reject_two_types_of_one_name_in_two_modules() {
    for one in TYPES {
        for two in TYPES {
            let output = two_modules(one, two);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(errors(&output), ["error E11101: duplicate declaration of 'T' in module 'B.Two'"], "{one}\n{two}\n{stderr}");
            assert!(stderr.contains("b.clo:2:"), "the later module is named:\n{stderr}");
            assert!(stderr.contains("module 'A.One' declares a type of this name; rename one of them"), "{stderr}");
        }
    }
}

#[test]
fn should_accept_types_of_other_names_and_a_function_of_the_same() {
    for two in ["struct U { x: i32; }", "enum U : u8 { One = 1 }", "func T(): i32 { return 1; }"] {
        for one in TYPES {
            let output = two_modules(one, two);
            assert_eq!(output.status.code(), Some(0), "{one}\n{two}\n{}", String::from_utf8_lossy(&output.stderr));
        }
    }
}

/// A type of the library and one of the program: the program's is reported,
/// also when its module comes first.
#[test]
fn should_report_the_programs_type_when_the_library_has_one() {
    for (module, declared) in [("m", "struct File { n: i32; }"), ("m", "enum File : u8 { One = 1 }"), ("z", "struct File { n: i32; }")] {
        let output = compile(
            &ScratchDir::new(),
            "host",
            &[("main.clo", &format!("module {module};\nimport {{ println }} from std.io;\n{declared}\nfunc main(): i32 {{ println(\"x\"); return 0; }}\n"))],
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(errors(&output), [format!("error E11101: duplicate declaration of 'File' in module '{module}'")], "{stderr}");
        assert!(stderr.contains("main.clo:3:"), "{stderr}");
        assert!(stderr.contains("module 'std.io' declares a type of this name; rename one of them"), "{stderr}");
    }
}

/// Every declaration that has to be renamed is reported, and so is an error that
/// has another cause. What only follows from the name is not.
#[test]
fn should_report_independent_errors_beside_a_shared_name() {
    let main = "module m;\nimport { println } from std.io;\nstruct File { n: i32; }\nfunc f(): i32 { let q: File = File { n: 1 }; let n: i32 = \"x\"; return n + q.size; }\nfunc main(): i32 { return f(); }\n";
    let output = compile(&ScratchDir::new(), "host", &[("main.clo", main), ("z.clo", "module z;\nenum File : u8 { One = 1 }\n")]);
    let mut found = errors(&output);
    found.sort();
    assert_eq!(
        found,
        [
            "error E10200: cannot convert 'static str' to 'i32' implicitly",
            "error E11101: duplicate declaration of 'File' in module 'm'",
            "error E11101: duplicate declaration of 'File' in module 'z'",
        ],
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The language declares the handle `String`: a program may have a struct of that
/// name, but not a second handle, and no enum, which the handle would hide.
#[test]
fn should_accept_a_struct_named_string_and_no_second_handle() {
    let output = compile(&ScratchDir::new(), "host", &[("main.clo", "module m;\nenum String : u8 { A = 1 }\nfunc main(): i32 { let s: String = String.A; return i32(s); }\n")]);
    assert_eq!(errors(&output), ["error E11101: duplicate declaration of 'String' in module 'm'"], "{}", String::from_utf8_lossy(&output.stderr));
    let output = compile(&ScratchDir::new(), "host", &[("main.clo", "module m;\nstruct String { x: i32; }\nfunc main(): i32 { let s: String = String { x: 1 }; return s.x - 1; }\n")]);
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    let output = compile(&ScratchDir::new(), "host", &[("main.clo", "module m;\nhandle String freedBy freeIt;\nffi l { func FreeIt(take s: String): void; }\nfunc freeIt(take s: String): void { FreeIt(s); }\nfunc main(): i32 { return 0; }\n")]);
    assert_eq!(errors(&output), ["error E11101: duplicate declaration of 'String' in module 'm'"], "{}", String::from_utf8_lossy(&output.stderr));
}

// ---------------------------------------------------------------------------
// Division
// ---------------------------------------------------------------------------

/// The quotient fits the type of the operation, so nothing traps.
#[test]
fn should_divide_a_widened_minimum() {
    writes(
        &format!(
            "{NUMBERS}func a(x: i8, y: i32): i32 {{ return i32(x) / y; }}\nfunc b(x: i16, y: i32): i32 {{ return i32(x) / y; }}\nfunc c(x: i8, y: i32): i32 {{ return i32(x) % y; }}\nfunc d(x: i16, y: i32): i32 {{ let q: i32 = i32(x); q /= y; return q; }}\nlet g: i32 = i32(i8(-128)) / num(-1);\nlet h: i32 = i32(i16(-32768)) % num(-1);\nfunc main(): i32 {{ println($\"{{a(-128, -1)}} {{b(-32768, -1)}} {{c(-128, -1)}} {{d(-32768, -1)}} {{g}} {{h}}\"); return 0; }}\n"
        ),
        b"128 32768 0 32768 128 0\n",
    );
}

/// A narrow divisor and a wide dividend: the operation is as wide as the wider
/// operand.
#[test]
fn should_trap_when_the_quotient_does_not_fit() {
    let least = "num(-2147483647) - 1";
    for divide in ["x / y", "x % y", "(true ? x : 1) / y", "(x | 0) / y"] {
        faults(&format!("{NUMBERS}func f(x: i32, y: i32): i32 {{ return {divide}; }}\nfunc main(): i32 {{ return f({least}, num(-1)); }}\n"), "E11210");
    }
    faults(&format!("{NUMBERS}func f(x: i32, y: i8): i32 {{ return x / i32(y); }}\nfunc main(): i32 {{ return f({least}, i8(num(-1))); }}\n"), "E11210");
    faults(&format!("{NUMBERS}func main(): i32 {{ let x: i32 = {least}; x /= num(-1); return x; }}\n"), "E11210");
    faults(&format!("{NUMBERS}let g: i32 = ({least}) / num(-1);\nfunc main(): i32 {{ return g; }}\n"), "E11210");
}

/// A zero divisor traps for every dividend, however narrow it was.
#[test]
fn should_trap_on_a_zero_divisor() {
    for (declared, divide) in [
        ("x: u8, y: i32", "i32(x) / y"),
        ("x: i8, y: i32", "i32(x) % y"),
        ("x: u16, y: i32", "i32(x) / y"),
        ("x: u8, y: i32", "(i32(x) & 7) / y"),
        ("x: u8, y: i32", "5 / y"),
    ] {
        let ty = &declared[3..declared.find(',').expect("two parameters")];
        faults(&format!("{NUMBERS}func f({declared}): i32 {{ return {divide}; }}\nfunc main(): i32 {{ return f({ty}(num(9)), num(0)); }}\n"), "E11210");
    }
}

/// A dividend that cannot be the minimum builds under the strict flags, also on
/// the Amiga profiles.
#[test]
fn should_build_a_division_of_a_widened_unsigned_value() {
    // A divisor that the C compiler could fold to zero, and an enum.
    writes(
        &format!("{NUMBERS}enum Level : u8 {{ Low = 1, High = 9 }}\nfunc f(v: Level, n: i32): i32 {{ return i32(v) / n + 100 / i32(v) + n % i32(v); }}\nfunc z(a: i32, b: i32): i32 {{ return b == 0 ? a / (b - b) + a % (b * 0) : a; }}\nfunc main(): i32 {{ println($\"{{f(Level.High, num(4))}} {{z(3, num(1))}}\"); return 0; }}\n"),
        b"17 3\n",
    );
    let source = format!(
        "{NUMBERS}func a(small: u8, zz: i32): i32 {{ return i32(small) / zz; }}\nfunc b(small: u16, zz: i32): i32 {{ return i32(small) % zz; }}\nfunc c(small: u8, zz: i32): i32 {{ let v: i32 = i32(small) / zz; v += i32(small) % zz; return v; }}\nfunc d(x: i32, zz: i32): i32 {{ return (x & 255) / zz; }}\nfunc e(f: bool, small: u8, zz: i32): i32 {{ return (f ? i32(small) : 3) / zz; }}\nlet g: i32 = i32(u8(200)) / num(7);\nfunc main(): i32 {{ println($\"{{a(200, 7)}} {{b(60000, 7)}} {{c(200, 7)}} {{d(300, -4)}} {{e(true, 9, -3)}} {{g}}\"); return 0; }}\n"
    );
    writes(&source, b"28 3 32 -11 -3 28\n");
    let gcc = Command::new("m68k-amigaos-gcc").arg("--version").output().is_ok();
    if !gcc {
        return;
    }
    let scratch = ScratchDir::new();
    let compiled = compile(&scratch, "hosted-amiga", &[("main.clo", &source)]);
    assert_eq!(compiled.status.code(), Some(0), "{}", String::from_utf8_lossy(&compiled.stderr));
    let built = Command::new("m68k-amigaos-gcc")
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-m68000", "-noixemul", "-c", "-o", "out.o", "out.c"])
        .current_dir(&scratch.0)
        .output()
        .expect("run the C compiler");
    assert_eq!(built.status.code(), Some(0), "{}", String::from_utf8_lossy(&built.stderr));
}

/// A `usize` has 32 bits on every target, and so has the arithmetic of `sizeof`
/// and `offsetof`, whatever C counts in.
#[test]
fn should_count_sizes_in_a_usize() {
    writes(
        "module m;\nimport { println } from std.io;\nstruct S { a: u32; b: u32; }\nlet wrapped: usize = sizeof(S) - 9;\nconst PART: usize = (sizeof(S) - 9) / 5;\nlet table: u8[sizeof(S)] = [; 0];\nfunc f(a: usize): usize { return (sizeof(i32) - a) / a; }\nfunc g(a: usize): usize { return a / (sizeof(i32) - 77); }\nfunc h(a: usize): usize { return (offsetof(S, b) - a) / 3 + ((sizeof(S) - a) >> 1) + (a + sizeof(S)) / 2; }\nfunc k<T>(a: usize): usize { return (sizeof(T) * a) / 8; }\nfunc less(a: usize): bool { return sizeof(i32) - a > 5; }\nfunc main(): i32 { println($\"{f(7)} {g(4294967295)} {h(9)} {k<i32>(1073741825)} {less(7)} {wrapped} {PART} {len(table)} {sizeof(S) / sizeof(u32)}\"); switch (usize(4)) { case sizeof(S) - 4: { println(\"four\"); break; } default: { println(\"none\"); } } return 0; }\n",
        b"613566756 1 3579139418 0 true 4294967295 858993459 8 2\nfour\n",
    );
}

/// A label may be the result of a division: the compiler does it.
#[test]
fn should_accept_a_division_in_a_case_label() {
    writes(
        "module m;\nimport { println } from std.io;\nfunc f(n: i32): i32 { switch (n) { case 18 / 2: { return 1; } case 19 % 10 + 1: { return 2; } default: { return 0; } } }\nfunc main(): i32 { println($\"{f(9)} {f(10)} {f(1)}\"); return 0; }\n",
        b"1 2 0\n",
    );
}

// ---------------------------------------------------------------------------
// The compiler's own calls
// ---------------------------------------------------------------------------

#[test]
fn should_reach_the_runtime_whatever_the_program_declares() {
    faults(
        "module m;\nimport { println } from std.io;\nfunc cl_assert_fail(): void { println(\"mine\"); }\nfunc main(): i32 { let a: i32 = 1; cl_assert_fail(); assert(a == 2); return 0; }\n",
        "E11213",
    );
    faults(
        "module m;\nimport { String, stringOf } from std.text;\nfunc cl_string_len(s: String): usize { return 1; }\nfunc cl_string_ptr(s: String): i32 { return 1; }\nfunc f(s: String): void { panic(s); }\nfunc main(): i32 { let s: String = stringOf(\"full message\"); let n: i32 = i32(cl_string_len(s)) + cl_string_ptr(s); f(s); return n; }\n",
        "full message",
    );
    faults(
        "module m;\nimport { toCString } from std.text;\nfunc cl_cstring_len(c: cstring): usize { return 1; }\nfunc main(): i32 { let c: cstring = toCString(\"whole text\"); let n: i32 = i32(cl_cstring_len(c)); panic(c); return n; }\n",
        "whole text",
    );
}

// ---------------------------------------------------------------------------
// Bytes in texts
// ---------------------------------------------------------------------------

#[test]
fn should_write_each_byte_of_a_text() {
    let program = |body: &str| format!("module m;\nimport {{ println, print }} from std.io;\nimport {{ String, stringOf }} from std.text;\nconst K: static str = \"k\\0\\xFFk\";\nlet v: str = \"g\\0\\x80\";\nfunc main(): i32 {{ {body} return 0; }}\n");
    for (body, expected) in [
        (r#"println("\xE9"); println("a\0b");"#, &b"\xE9\na\0b\n"[..]),
        (r#"println($"[\xE9] [a\0b] {1}\xFF");"#, b"[\xE9] [a\0b] 1\xFF\n"),
        (r#"println($"{len("\xE9")} {len("a\0b")} {len("\0")} {len("é")}");"#, b"1 3 1 2\n"),
        (r#"let s: String = stringOf("\0x\xC3"); let t: str = s; println(t); println($"{len(t)} {t[0]} {t[2]}");"#, b"\0x\xC3\n3 0 195\n"),
        (r#"let w: str = v; println(K); println(w); println($"{len(K)} {len(w)}");"#, b"k\0\xFFk\ng\0\x80\n4 3\n"),
        (r#"let t: str = "\xE9\0é"; println($"{t[0]} {t[1]} {t[2]} {t[3]}");"#, b"233 0 195 169\n"),
        (r#"let a: str[2] = ["\0", "\x7F\x80"]; print(a[0]); println(a[1]);"#, b"\0\x7F\x80\n"),
        (r#"print("\0"); print("??/\0\"1"); println("");"#, b"\0??/\0\"1\n"),
    ] {
        writes(&program(body), expected);
    }
}

// ---------------------------------------------------------------------------
// Initializers
// ---------------------------------------------------------------------------

/// The bindings that a lambda reads are set before the initializer that calls it
/// where it writes it.
#[test]
fn should_initialize_what_a_called_lambda_reads_first() {
    for value in ["(() => k)() + 1", "((n: i32) => n + k)(1)", "(one() > 0 ? (() => k) : (() => 0))() + 1", "((() => { let z: i32 = k; return z; })()) + 1"] {
        writes(
            &format!("module m;\nimport {{ println }} from std.io;\nlet x: i32 = {value};\nlet k: i32 = one() + 3;\nfunc one(): i32 {{ return 1; }}\nfunc main(): i32 {{ println($\"{{x}} {{k}}\"); return 0; }}\n"),
            b"5 4\n",
        );
    }
}

/// A binding that reads itself through such a call has no order.
#[test]
fn should_reject_a_binding_that_a_called_lambda_of_its_own_reads() {
    for text in ["let x: i32 = (() => x)() + 1;\n", "let x: i32 = (() => k)() + 1;\nlet k: i32 = (() => x)() + 3;\n"] {
        let output = compile(&ScratchDir::new(), "host", &[("main.clo", &format!("module m;\n{text}func main(): i32 {{ return x; }}\n"))]);
        let errors = errors(&output);
        assert!(!errors.is_empty() && errors.iter().all(|error| error.starts_with("error E11100")), "{text}\n{}", String::from_utf8_lossy(&output.stderr));
    }
}

/// A called lambda that only writes a binding reads nothing.
#[test]
fn should_accept_a_called_lambda_that_writes_its_binding() {
    writes(
        "module m;\nimport { println } from std.io;\nstruct P { n: i32; }\nlet x: i32 = (() => { x = 3; p.n = 4; return 1; })();\nlet p: P = P { n: 2 };\nfunc main(): i32 { println($\"{x} {p.n}\"); return 0; }\n",
        b"1 2\n",
    );
    let output = compile(&ScratchDir::new(), "host", &[("main.clo", "module m;\nlet x: i32 = (() => { x += 3; return 1; })();\nfunc main(): i32 { return x; }\n")]);
    assert_eq!(errors(&output).len(), 1, "a compound assignment reads:\n{}", String::from_utf8_lossy(&output.stderr));
}

/// A lambda that is only stored, or passed on, orders nothing.
#[test]
fn should_accept_a_stored_lambda_that_names_its_binding() {
    writes(
        "module m;\nimport { println } from std.io;\nlet f: func(i32): i32 = (n: i32) => n == 0 ? 7 : f(n - 1);\nfunc main(): i32 { println($\"{f(3)}\"); return 0; }\n",
        b"7\n",
    );
    let output = compile(
        &ScratchDir::new(),
        "host",
        &[("main.clo", "module m;\nfunc apply(g: func(i32): i32): i32 { return g(1); }\nlet h: i32 = apply((n: i32) => n + h);\nfunc main(): i32 { return h; }\n")],
    );
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
}
