//! Seeded defects in the copies of array parameters: a copy that the plan
//! leaves out although the body changes the parameter or reads it after memory
//! outside the body was written, and a copy whose view the body returns.

use std::collections::BTreeSet;

use super::seeds::{caught, clean};
use super::tests::seeded;
use super::Invariant;

/// A program with `f`, whose first parameter is an array of two numbers.
fn program(declarations: &str, parameters: &str, body: &str) -> String {
    format!(
        "module t;\nimport {{ slice }} from std.mem;\nlet gp: raw i32 = null;\nlet total: i32 = 0;\n\
         func poke(): void {{ unsafe {{ gp[0] = 9; }} }}\nfunc count(): void {{ total = total + 1; }}\n\
         func zero(borrow v: i32[]): void {{ v[0] = 0; }}\nfunc read(v: i32[]): i32 {{ return v[0]; }}\n\
         {declarations}\nfunc f({parameters}): i32 {{ {body} }}\nfunc main(): i32 {{ return 0; }}\n"
    )
}

/// Verifies `source` with `f` copying the parameters at `copied`.
fn planned(source: &str, copied: &[usize]) -> Result<(), super::Violation> {
    let copied: BTreeSet<usize> = copied.iter().copied().collect();
    seeded(source, |_| {}, move |fixture, plan| plan.bodies_mut()[fixture.index("t::f")].set_copied_parameters(copied))
}

#[test]
fn a_changed_parameter_without_a_copy_is_reported() {
    for body in [
        "x[0] = 1; return x[1];",
        "x[0]++; return 1;",
        "x = [1, 2]; return x[1];",
        "for (borrow e in x) { e = 1; } return 1;",
        "let v: i32[] = slice(x, 0, 2); v[0] = 1; return 1;",
        "zero(borrow slice(x, 0, 2)); return 1;",
        "let v: i32[] = slice(x, 0, 2); zero(borrow v); return 1;",
        "unsafe { let p: raw i32 = &x[0]; *p = 1; return 1; }",
        "unsafe { let p: raw i32 = &x[0]; p[1] = 1; return 1; }",
        "return ([borrow x](i: i32) => { x[0] = i; return i; })(1);",
    ] {
        let source = program("", "borrow x: i32[2]", body);
        clean(&source);
        assert_eq!(caught(planned(&source, &[]), "t::f"), Invariant::UncopiedArray, "{body}");
    }
}

#[test]
fn a_parameter_read_after_a_write_elsewhere_is_reported() {
    for (parameters, body) in [
        ("x: i32[2]", "poke(); return x[0];"),
        ("x: i32[2], p: raw i32", "unsafe { p[0] = 1; } return x[0];"),
        ("x: i32[2], borrow v: i32[]", "v[0] = 1; return x[0];"),
        ("x: i32[2], g: func(): void", "g(); return x[0];"),
        ("x: i32[2]", "let n: i32 = 0; while (n < 2) { n = n + x[0]; poke(); } return n;"),
        ("x: i32[2], c: bool", "if (c) { poke(); } return x[0];"),
        ("x: i32[2], borrow v: i32[]", "for (borrow e in v) { e = 1; } return x[0];"),
        ("x: i32[2], p: raw i32", "unsafe { *p = 1; } return x[0];"),
    ] {
        let source = program("", parameters, body);
        clean(&source);
        assert_eq!(caught(planned(&source, &[]), "t::f"), Invariant::UncopiedArray, "{body}");
    }
}

#[test]
fn a_parameter_that_needs_no_copy_has_none() {
    for (parameters, body) in [
        ("x: i32[2]", "return x[0] + x[1];"),
        ("x: i32[2]", "count(); return x[0];"),
        ("x: i32[2]", "return read(slice(x, 0, 2));"),
        ("borrow x: i32[2]", "let n: i32 = 0; for (borrow e in x) { n = n + e; } return n;"),
        ("x: i32[2]", "unsafe { let p: raw i32 = &x[0]; return *p; }"),
        ("x: i32[2]", "let own: i32[2] = x; own[0] = 5; return own[0] + x[0];"),
    ] {
        let source = program("", parameters, body);
        clean(&source);
        assert_eq!(planned(&source, &[]), Ok(()), "{body}");
    }
}

#[test]
fn a_view_of_a_copy_that_is_returned_is_reported() {
    let source = "module t;\nimport { slice } from std.mem;\nfunc f(x: i32[2]): i32[] { let v: i32[] = slice(x, 0, 1); return v; }\nfunc main(): i32 { return 0; }\n";
    clean(source);
    assert_eq!(caught(planned(source, &[0]), "t::f"), Invariant::UncopiedArray);
}
