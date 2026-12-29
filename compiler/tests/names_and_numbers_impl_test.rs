//! Implementation tests for division checks, bytes in texts and the compiler's
//! own calls. They read the emitted C; `names_and_numbers_spec_test.rs` runs the
//! programs.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The host C of a program, without line directives.
fn emitted(body: &str) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("clc-names-numbers-impl-{}-{sequence}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the directory");
    std::fs::write(dir.join("main.clo"), format!("module m;\nimport {{ println }} from std.io;\n{body}")).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .current_dir(&dir)
        .output()
        .expect("run the compiler");
    let c = std::fs::read_to_string(dir.join("out.c")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(output.status.code(), Some(0), "{body}\n{}", String::from_utf8_lossy(&output.stderr));
    c.lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>().join("\n")
}

/// The checks of the function `f` with these parameters and this body.
fn checks(signature: &str, body: &str) -> Vec<String> {
    let c = emitted(&format!("func f({signature} {{ {body} }}\nfunc main(): i32 {{ return 0; }}\n"));
    let start = c.match_indices(" cl_f(").map(|(at, _)| at).find(|at| !c[*at..].lines().next().unwrap_or_default().ends_with(';')).unwrap_or_else(|| {
        c.match_indices(" cl_m_f(").map(|(at, _)| at).find(|at| !c[*at..].lines().next().unwrap_or_default().ends_with(';')).expect("the function is emitted")
    });
    let text = &c[start..start + c[start..].find("\n}").expect("the function ends")];
    text.lines().filter_map(|line| line.trim().strip_prefix("if (")?.strip_suffix(") cl_trap(\"E11210\", \"integer division by zero\");").map(str::to_owned)).collect()
}

/// The check asks for a zero divisor, and for the least dividend only where the
/// operation is as wide as the dividend was before a cast.
#[test]
fn should_check_only_what_a_division_can_meet() {
    for (signature, body, expected) in [
        ("n: i32, d: i32): i32", "return n / d;", &["d == 0 || (n == -2147483648 && d == -1)"][..]),
        ("n: i32, d: i8): i32", "return n % d;", &["d == 0 || (n == -2147483648 && d == -1)"]),
        ("n: i16, d: i16): i16", "return n / d;", &["d == 0 || (n == -32768 && d == -1)"]),
        ("n: i8, d: i32): i32", "return n / d;", &["d == 0"]),
        ("n: u8, d: i32): i32", "return i32(n) / d;", &["d == 0"]),
        ("n: u32, d: u32): u32", "return n / d;", &["d == 0u"]),
        ("n: i32): i32", "return n / 3;", &[]),
        ("n: i32): i32", "return n / -1;", &["n == -2147483648"]),
        ("n: i8): i32", "return n / i32(-1);", &[]),
        ("n: i32, d: i32): i32", "let v: i32 = n; v /= d; return v;", &["d == 0 || (v == -2147483648 && d == -1)"]),
    ] {
        assert_eq!(checks(signature, body), expected, "{signature} {{ {body} }}");
    }
}

/// An operand whose form tells a C compiler which values it has is stored first:
/// a comparison that can never be true is a warning.
#[test]
fn should_compare_a_stored_operand_when_its_form_says_too_much() {
    for (signature, body, expected) in [
        ("n: i32, d: i32): i32", "return n / (d | 1);", "__cl_tmp0 == 0 || (n == -2147483648 && __cl_tmp0 == -1)"),
        ("n: i32, d: i32, c: bool): i32", "return n / (c ? d : 2);", "__cl_tmp0 == 0 || (n == -2147483648 && __cl_tmp0 == -1)"),
        ("n: i32, d: i32): i32", "return (n >> 4) / d;", "d == 0 || (__cl_tmp0 == -2147483648 && d == -1)"),
        ("n: u16, d: u16): u16", "return n / (d ^ u16(65535));", "__cl_tmp0 == 0u"),
        ("n: i8, d: i16): i16", "return i16(u16(n)) / d;", "d == 0 || (__cl_tmp0 == -32768 && d == -1)"),
    ] {
        assert_eq!(checks(signature, body), [expected], "{signature} {{ {body} }}");
    }
}

/// Every byte of a text is written as it is. Only a text with a zero byte in it
/// carries its length; `cl_str` measures every other one.
#[test]
fn should_write_the_bytes_of_a_text() {
    let c = emitted("func main(): i32 { println(\"\\xE9 \\x41g\"); println(\"a\\0b\"); let n: i32 = 4; println($\"q\\0{n}\"); return 0; }\n");
    assert!(c.contains("cl_str(\"\\351 Ag\")"), "{c}");
    assert!(c.contains("((ClStr){ (const u8 *)\"a\\000b\", (usize)(3u) })"), "{c}");
    assert!(c.contains("cl_str_part_bytes((const u8 *)\"q\\000\", 2u)"), "{c}");
    assert!(!c.contains("cl_str(\"a"), "{c}");
}

/// The compiler's call goes to the runtime, and the program's function keeps a
/// name of its own.
#[test]
fn should_keep_the_programs_function_apart_from_the_runtime() {
    let c = emitted("func cl_assert_fail(): void { println(\"mine\"); }\nfunc main(): i32 { let n: i32 = 1; assert(n == 2, \"no\"); cl_assert_fail(); return 0; }\n");
    let main = &c[c.find(" cl_m_main(void)\n").expect("main is emitted")..];
    let main = &main[..main.find("\n}").expect("main ends")];
    assert!(main.contains("    cl_assert_fail(") && main.contains("    cl_m_cl_assert_fail();"), "{main}");
}
