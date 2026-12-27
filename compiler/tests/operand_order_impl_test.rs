//! Implementation tests for the C of operands that run in source order.
//!
//! Order and ownership cost a temporary or a branch only where the program
//! needs one. These tests read the emitted C; `operand_order_spec_test.rs`
//! runs the programs.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const PRELUDE: &str = r#"module m;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct Q { a: String[2]; n: i32; }
struct N { n: i32; v: i32[2]; }
volatile let ticks: i32[2][3] = [[1, 2, 3], [4, 5, 6]];
func own(k: i32): String { return stringOf($"t{k}"); }
func lend(s: String): i32 { return i32(len(s)); }
func mkQ(k: i32): Q { return Q { a: [own(k), own(k + 1)], n: k }; }
func next(k: i32): i32 { return k + 1; }
"#;

/// The C of the function `name`, without line directives and with the
/// declarations of its temporaries.
fn emitted(body: &str, name: &str) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("clc-order-impl-{}-{sequence}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the directory");
    std::fs::write(dir.join("main.clo"), format!("{PRELUDE}{body}func main(): i32 {{ return 0; }}\n")).expect("write");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "out.c", "main.clo"])
        .current_dir(&dir)
        .output()
        .expect("run the compiler");
    let c = std::fs::read_to_string(dir.join("out.c")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    let start = c.rfind(&format!(" cl_m_{name}(")).expect("the function is emitted");
    let end = start + c[start..].find("\n}").expect("the function ends");
    c[start..end].lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>().join("\n")
}

/// Asserts that the parts stand in the text in this order.
fn in_order(text: &str, parts: &[&str]) {
    let mut from = 0;
    for part in parts {
        let at = text[from..].find(part).unwrap_or_else(|| panic!("{part:?} follows in\n{text}"));
        from += at + part.len();
    }
}

/// A read of a chosen variable's field and of a chosen array's element stays
/// one expression: nothing is copied, no branch stands over nothing, and the
/// index is checked once.
#[test]
fn should_read_a_part_of_a_chosen_variable_in_its_place() {
    let field = emitted("func f(c: bool, p: P, q: P): i32 { let n: i32 = lend((c ? p : q).s); return n; }\n", "f");
    assert!(field.contains("n = cl_m_lend((c ? p : q).s);"), "{field}");
    let element = emitted("func f(c: bool, a: String[2], b: String[2], i: i32): i32 { let n: i32 = lend((c ? a : b)[i]); return n; }\n", "f");
    in_order(&element, &["__cl_tmp0 = c;", "cl_trap(\"E11211\"", "n = cl_m_lend((__cl_tmp0 ? a : b)[i]);"]);
    assert!(!element.contains("if (__cl_tmp0)"), "no branch without a statement:\n{element}");
    assert!(!element.contains("memcpy("), "nothing is copied:\n{element}");
    assert_eq!(element.matches("cl_trap(").count(), 1, "one check:\n{element}");
}

/// Only the arm that makes a value has a statement, and only its value is
/// released.
#[test]
fn should_store_only_the_arm_that_makes_a_value() {
    let c = emitted("func f(c: bool, q: Q): i32 { let n: i32 = lend((c ? q : mkQ(5)).a[0]); return n; }\n", "f");
    in_order(&c, &["__cl_tmp0 = c;", "if (__cl_tmp0) {\n    } else {", "__cl_tmp1 = cl_m_mkQ(5);", "n = cl_m_lend((__cl_tmp0 ? q.a : __cl_tmp1.a)[0]);", "FreeString(__cl_tmp1.a[0])"]);
    assert!(!c.contains("= q;"), "the variable is not copied:\n{c}");
}

/// A chosen array that is the last operand with code is stored where the
/// literal goes; one before another operand with code waits in a temporary.
#[test]
fn should_store_the_last_chosen_array_in_place() {
    let last = emitted("func f(c: bool, k: i32): i32 { let n: N = N { n: k, v: c ? [next(k), 1] : [2, 3] }; return n.v[0]; }\n", "f");
    assert!(last.contains("n.v[0] = ") && !last.contains("memcpy("), "{last}");
    let first = emitted("func f(c: bool, k: i32): i32 { let n: N = N { v: c ? [next(k), 1] : [2, 3], n: next(k) }; return n.v[0]; }\n", "f");
    in_order(&first, &["cl_m_next(k);", "cl_m_next(k);", "memcpy(&(n.v), "]);
}

/// The element a computed index names moves out of its array, and that same
/// element is emptied.
#[test]
fn should_empty_the_element_that_moved() {
    let c = emitted("func f(i: i32): String { let s: String = own(9); s = Q { a: [own(1), own(2)], n: next(i) }.a[i]; return s; }\n", "f");
    in_order(&c, &["__cl_tmp4 = i;", "s = __cl_tmp3.a[__cl_tmp4];", "__cl_tmp3.a[__cl_tmp4] = NULL;"]);
}

/// A copy out of a `volatile` array reads each element through the qualified
/// storage: `memcpy` would drop the qualifier.
#[test]
fn should_copy_a_volatile_array_element_by_element() {
    let c = emitted("func f(): i32 { let row: i32[3] = ticks[1]; return row[2]; }\n", "f");
    in_order(&c, &["row[0] = cl_m_ticks[1][0];", "row[1] = cl_m_ticks[1][1];", "row[2] = cl_m_ticks[1][2];"]);
    assert!(!c.contains("memcpy("), "{c}");
}

/// A variable that only the operand of a constant length reads is marked used,
/// because the C does not name it otherwise.
#[test]
fn should_mark_what_only_a_constant_length_reads() {
    let c = emitted("func f(): i32 { let x: i32 = 1; let z: i32[2] = [4, 5]; return i32(len(x > 0 ? [7, 8] : z)); }\n", "f");
    assert!(c.contains("if (sizeof(x)) { }") && c.contains("if (sizeof(z)) { }"), "{c}");
}

/// A discarded literal that is built by stores is marked used, because
/// nothing reads it.
#[test]
fn should_mark_a_discarded_literal_that_stores_build() {
    let c = emitted("func f(c: bool, z: i32[2]): i32 { N { v: c ? [1, 2] : z, n: z[1] }; return z[0]; }\n", "f");
    in_order(&c, &["ClN __cl_discard_1 = {0};", "__cl_discard_1.n = z[1];", "if (sizeof(__cl_discard_1)) { }"]);
}
