//! Implementation tests for the C of stores through pointers.
//!
//! A store pays for a save, a second save or a temporary only where the value
//! can reach the storage. These tests read the emitted C;
//! `pointer_stores_spec_test.rs` runs the programs.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const PRELUDE: &str = r#"module m;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct W { v: str[2]; n: i32; }
func plus(s: String): String { return stringOf($"{s}+"); }
func text(): String { return stringOf("t"); }
func views(): str[2] { return ["a", "b"]; }
func renew(borrow p: P): P { p.s = text(); return P { s: text(), n: 3 }; }
"#;

/// The C of the function `name`, without line directives.
fn emitted(body: &str, name: &str) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("clc-pointers-impl-{}-{sequence}", std::process::id()));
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

/// A call that may change the destination runs between two saves, and only
/// what the second holds is released.
#[test]
fn should_save_again_after_a_call_that_reaches_the_destination() {
    let c = emitted("func f(p: raw P): void { unsafe { *p = renew(borrow *p); } }\n", "f");
    in_order(&c, &["__cl_save_1 = *(", "__cl_new_1 = cl_m_renew(", "__cl_save_1 = *(", "= __cl_new_1;", "FreeString(__cl_save_1.s);"]);
    assert_eq!(c.matches("FreeString(").count(), 1, "one release:\n{c}");
}

/// A value that may read the destination is computed before the release.
#[test]
fn should_compute_a_value_that_may_read_the_destination_first() {
    let aliased = emitted("func f(borrow v: P, p: raw P): void { unsafe { p.s = plus(v.s); } }\n", "f");
    in_order(&aliased, &["__cl_new_1 = cl_m_plus((*v).s);", "FreeString(p->s);", "p->s = __cl_new_1;"]);
    let module = emitted(
        "let gp: raw P = null;\nfunc hold(p: raw P): void { gp = p; }\nfunc f(): i32 { let v: P = P { s: text(), n: 1 }; unsafe { hold(&v); } v.s = text(); return v.n; }\n",
        "f",
    );
    in_order(&module, &["cl_m_hold(&(v));", " = cl_m_text();", "FreeString(v.s);", "v.s = "]);
    let held = module.find("cl_m_hold(&(v));").expect("the pointer is held");
    let called = held + module[held..].find(" = cl_m_text();").expect("the value is computed");
    assert!(!module[held..called].contains("FreeString(v.s)"), "nothing is released before the call:\n{module}");
    // A lent variable may be what a pointer of the module names.
    let lent = emitted("let gp: raw P = null;\nfunc f(borrow v: P): void { v.s = text(); }\n", "f");
    in_order(&lent, &["__cl_new_1 = cl_m_text();", "FreeString((*v).s);", "(*v).s = __cl_new_1;"]);
    // A hardware address names no storage of the program.
    let fixed = emitted("const REGS: raw u16 = raw u16(0x00DFF096);\nfunc f(borrow v: P): void { v.s = text(); }\n", "f");
    assert!(!fixed.contains("__cl_new_"), "no staged value:\n{fixed}");
}

/// Nothing is saved where the value cannot reach the destination: its address
/// was not taken, or no pointer is around that a function could use.
#[test]
fn should_release_first_when_the_value_cannot_read_the_destination() {
    for body in [
        "func f(borrow v: P): void { v.s = text(); }\n",
        "func f(): i32 { let v: P = P { s: text(), n: 1 }; unsafe { let p: raw P = &v; p.n = 2; } v.s = text(); return v.n; }\n",
        "let gp: raw P = null;\nfunc hold(p: raw P): void { gp = p; }\nfunc f(): i32 { let v: P[2] = [P { s: text(), n: 1 }, P { s: text(), n: 2 }]; let i: i32 = 1; v[i].s = text(); return v[0].n; }\n",
    ] {
        let c = emitted(body, "f");
        let last = c.rfind(" = cl_m_text();").unwrap_or_else(|| panic!("the call is stored in place:\n{c}"));
        let before = &c[..last];
        assert!(before.lines().rev().nth(1).is_some_and(|line| line.trim_end().ends_with(".s = NULL;")), "released right before:\n{c}");
        assert!(!c.contains("__cl_save_"), "no save:\n{c}");
        assert!(!c.contains("__cl_new_"), "no staged value:\n{c}");
    }
}

/// A store of a place into itself writes no C, so the pointer it went through
/// is marked used; so is one that only a discarded literal reads.
#[test]
fn should_mark_a_pointer_that_the_c_does_not_read() {
    let itself = emitted("func f(borrow v: P): void { unsafe { let p: raw P = &v; p.s = p.s; } }\n", "f");
    assert!(itself.contains("if (sizeof(p)) { }") && !itself.contains("p->s"), "{itself}");
    let discarded = emitted("func f(borrow v: P): void { unsafe { let p: raw P = &v; W { v: views(), n: i32(len(p.s)) }; } }\n", "f");
    assert!(discarded.contains("if (sizeof(p") && !discarded.contains("cl_string_len(p->s)"), "{discarded}");
}

/// The address of an array parameter is the pointer that C passes, or the address
/// of the copy in a function that changes the parameter. A returned array is
/// copied from what the pointer names.
#[test]
fn should_name_the_array_behind_a_pointer() {
    let parameter = emitted("func f(x: i32[4]): i32 { unsafe { let p = &x; return (*p)[2]; } }\n", "f");
    assert!(parameter.contains("p = (i32 (*)[4])x;"), "{parameter}");
    let changed = emitted("func f(borrow x: i32[4]): i32 { x[0] = 1; unsafe { let p = &x; return (*p)[2]; } }\n", "f");
    assert!(changed.contains("p = &(__cl_own_x);"), "{changed}");
    // An array that owns its elements is lent, so its name is already the address.
    let lent = emitted("func f(borrow x: String[2]): i32 { unsafe { let p = &x; return i32(len((*p)[1])); } }\n", "f");
    assert!(lent.contains("p = (ClString (*)[2])x;"), "{lent}");
    let returned = emitted("func f(): i32[2] { let a: i32[2] = [7, 8]; unsafe { let p = &a; return *p; } }\n", "f");
    assert!(returned.contains("memcpy(__cl_ret, &(*(p)), "), "{returned}");
}
