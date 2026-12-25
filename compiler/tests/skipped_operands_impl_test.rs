//! Implementation tests for the C of operands that may be skipped.
//!
//! What such an operand needs stands in a block of its own, and a loop whose
//! condition branches still tests at the right place. These tests read the
//! emitted C; `skipped_operands_spec_test.rs` runs the programs.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const PRELUDE: &str = r#"module m;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
func own(k: i32): String { return stringOf($"t{k}"); }
func same(take s: String): String { return s; }
func mkP(k: i32): P { return P { s: own(k), n: k }; }
func eatP(take p: P): i32 { return p.n; }
"#;

/// The C of the function `name`, without line directives and with the
/// declarations of its temporaries.
fn emitted(body: &str, name: &str) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("clc-skipped-impl-{}-{sequence}", std::process::id()));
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

/// A condition without an effect stays in the header of the C loop.
#[test]
fn should_keep_a_plain_condition_in_the_loop_header() {
    let c = emitted("func f(n: i32): i32 { let k: i32 = 0; for (let i: i32 = n; i > 0 && k < 9; i--) { k++; } return k; }\n", "f");
    assert!(c.contains("for (; ((i > 0) && (k < 9)); "), "{c}");
}

/// The right side of `&&` in a loop condition stands under the left side, and
/// the loop tests the result after both paths have joined.
#[test]
fn should_test_a_branching_condition_where_its_paths_join() {
    let c = emitted(
        "func f(n: i32): i32 { let k: i32 = 0; for (let i: i32 = n; i > 0 && len(same(own(i))) > 1; i--) { k++; } return k; }\n",
        "f",
    );
    in_order(&c, &["for (; ; ", "= (i > 0);", "if (", "cl_m_own(i)", "cl_m_same(", "} else {", "= 0;", "}", "if (!(", ")) break;", "k = "]);
    assert_eq!(c.matches("cl_m_own(").count(), 1, "{c}");
}

/// A loop around one that has no C form takes the label form too, and its body
/// leads back to its own test.
#[test]
fn should_print_a_loop_around_a_flat_loop_flat() {
    let c = emitted(
        "func f(n: i32): i32 { let k: i32 = 0; while (k < n) { let j: i32 = 0; do { j++; k++; } while (j < 2 && len(own(j)) > 0); } return k; }\n",
        "f",
    );
    assert!(!c.contains("while (") && !c.contains("for ("), "no C loop is left:\n{c}");
    let test = c.find("if ((k < n)) goto ").expect("the outer test");
    let label = c[..test].rsplit("\n__cl_b").next().and_then(|rest| rest.split(':').next()).expect("its label");
    assert!(c[test..].contains(&format!("goto __cl_b{label};")), "the inner loop's exit leads to the outer test:\n{c}");
}

/// The value one arm of a conditional makes is made in that arm's block, also
/// beside an element at a constant index.
#[test]
fn should_fill_an_arm_in_its_own_block() {
    let c = emitted("func f(c: bool, z: i32[2]): i32 { return 1 + (c ? eatP(mkP(4)) : z[1]); }\n", "f");
    in_order(&c, &["if (", "{", "cl_m_mkP(4)", "cl_m_eatP(", "} else {", "z[1]"]);
    let discarded = emitted(
        "func f(c: bool): void { !c ? P { s: c ? own(1) : own(2), n: 1 } : P { s: own(3), n: 2 }; }\n",
        "f",
    );
    in_order(&discarded, &["if (!(c)) {", "cl_m_own(1)", "cl_m_own(2)", "cl_m_own(3)"]);
}

/// The length of a part of a call's result in a skipped operand has no owner
/// for the whole function: its root is filled on the operand's path.
#[test]
fn should_fill_the_root_of_a_length_on_its_path() {
    let c = emitted("func f(c: bool): i32 { return c ? 1 : i32(len(mkP(1).s)); }\n", "f");
    in_order(&c, &["if (", "} else {", "cl_m_mkP(1)"]);
}
