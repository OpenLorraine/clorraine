//! Implementation tests for the planned-check lowering.
//!
//! The specification suites pin the observable behavior and faults. These
//! tests pin the IR contract behind the eager checks: each planned condition
//! is present, the operands were settled so the condition carries no effects,
//! and the emitted C keeps one trap per checked operation.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ir::actions::{self, PlannedCheck};
use clc::ir::concrete;
use clc::ir::{Value, ValueKind};
use clc::profile::Profile;

/// A program with a runtime index, an integer division, and a float cast.
const CHECKED_PROGRAM: &str = r#"module impl.anfchecks;
func say(n: i32): i32 {
    return n;
}
func main(): i32 {
    let xs: i32[4] = [1, 2, 3, 4];
    let a: i32 = xs[say(1)];
    let b: i32 = 8 / say(2);
    let f: f64 = 3.0;
    let c: i32 = i32(f);
    return a + b + c;
}
"#;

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
            "clc-anfimpl-{}-{tag}-{sequence}",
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

/// A detail that would make a planned check condition impure.
fn has_effect(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. } => true,
        ValueKind::Binary { left, right, .. } => has_effect(left) || has_effect(right),
        ValueKind::Index { base, index } => has_effect(base) || has_effect(index),
        ValueKind::Cast { value, .. }
        | ValueKind::Unary { operand: value, .. }
        | ValueKind::Member { base: value, .. }
        | ValueKind::IsNaN(value) => has_effect(value),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => has_effect(condition) || has_effect(then_value) || has_effect(else_value),
        ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| has_effect(field)),
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().any(has_effect) || fill.as_deref().is_some_and(has_effect)
        }
        ValueKind::Len { value, .. } => has_effect(value),
        ValueKind::RawView { pointer, length, .. } => {
            has_effect(pointer) || has_effect(length)
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            has_effect(source) || has_effect(lo) || has_effect(hi)
        }
        ValueKind::SizeOf(_)
        | ValueKind::OffsetOf { .. }
        | ValueKind::Place(_)
        | ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate
        | ValueKind::Temp(_) => false,
    }
}

/// Every eager checked operation gets a planned condition with pure operands.
#[test]
fn should_plan_pure_conditions_for_eager_checks() {
    clc::stack::run_on_compiler_stack(|| {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: CHECKED_PROGRAM.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let mut plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut planned: Vec<PlannedCheck> = Vec::new();
        for body in plan.bodies_mut() {
            for check in body.checks_mut().values() {
                planned.push(check.clone());
            }
        }
        assert_eq!(planned.len(), 3, "the index, division and cast checks are planned");
        for check in &planned {
            let condition = check.condition.as_ref().expect("the eager check keeps a condition");
            assert!(!has_effect(condition), "check condition must be pure: {condition:?}");
        }
    });
}


/// Checks inside short-circuit, conditional and loop operands lower to
/// planned check statements with pure concrete conditions.
#[test]
fn should_plan_deferred_value_checks_for_conditional_and_loop_guards() {
    let source = r#"module impl.anfdeferred;
func get(n: i32): i32 { return n; }
func main(): i32 {
    let xs: i32[3] = [1, 2, 3];
    let ok: bool = get(1) > 0;
    let a: i32 = ok ? xs[get(1)] : 0;
    let b: i32 = (ok && (8 / get(2)) > 0) ? 1 : 0;
    let i: i32 = 0;
    while (i < 1 && xs[get(i)] > 0) {
        i = i + 1;
    }
    return a + b;
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let mut plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut planned: Vec<PlannedCheck> = Vec::new();
        for body in plan.bodies_mut() {
            for check in body.checks_mut().values() {
                planned.push(check.clone());
            }
        }
        assert!(
            planned.len() >= 3,
            "the branch index and division checks are planned, got {}",
            planned.len()
        );
        for check in &planned {
            let condition = check
                .condition
                .as_ref()
                .expect("the branch check keeps a concrete condition");
            assert!(!has_effect(condition), "check condition must be pure: {condition:?}");
        }
    });
}


/// Check-bearing conditional and short-circuit arms lower to explicit branch
/// blocks with standalone trap statements, not inline comma guards.
#[test]
fn should_lower_deferred_checks_into_explicit_branch_blocks() {
    let source = r#"module impl.anfbranch;
func get(n: i32): i32 { return n; }
func main(): i32 {
    let xs: i32[3] = [1, 2, 3];
    let ok: bool = get(1) > 0;
    let a: i32 = ok ? xs[get(1)] : 0;
    let b: i32 = (ok && (8 / get(2)) > 0) ? 1 : 0;
    return a + b;
}
"#;
    let scratch = ScratchDir::new("branch");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfbranch_main(void)");
    assert!(!main.contains("? (cl_trap"), "no inline arm trap expression:\n{main}");
    let else_at = main.find("} else {").expect("the conditional emits an else branch");
    let bounds = main.find("cl_trap(\"E11211\"").expect("the bounds trap is emitted");
    let division = main.find("cl_trap(\"E11210\"").expect("the division trap is emitted");
    assert!(bounds > 0 && bounds < else_at, "the bounds trap sits in its branch:\n{main}");
    assert!(division > 0 && main[..division].contains("if ("), "the division trap sits in its branch:\n{main}");
}


/// A check-bearing loop condition emits branch-local checks inside a
/// structured loop body before the condition test, without a flat goto loop.
#[test]
fn should_lower_loop_condition_checks_into_structured_test_statements() {
    let source = r#"module impl.anfloop;
func count(n: i32, d: i32): i32 {
    let i: i32 = 0;
    while (i < n / d) {
        i = i + 1;
    }
    return i;
}
func main(): i32 { return count(10, 2); }
"#;
    let scratch = ScratchDir::new("loop");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let count = function_body(&c, "static i32 cl_impl_anfloop_count(i32 n, i32 d)");
    assert!(count.contains("while (1) {"), "structured loop body expected:\n{count}");
    let trap = count.find("cl_trap(\"E11210\"").expect("the loop check is emitted");
    let test = count.find("if (!(").expect("the condition test");
    assert!(trap < test, "the check runs before the loop test:\n{count}");
    assert!(!count.contains("goto "), "the loop keeps its structured form:\n{count}");
}


/// A short-circuit loop condition's deferred check lowers to an explicit
/// branch block inside the loop test rather than an inline arm expression.
#[test]
fn should_lower_short_circuit_loop_checks_into_branch_blocks() {
    let source = r#"module impl.anfloopbranch;
func get(n: i32): i32 { return n; }
func main(): i32 {
    let xs: i32[3] = [1, 2, 3];
    let i: i32 = 0;
    while (i < 1 && xs[get(i)] > 0) {
        i = i + 1;
    }
    return i;
}
"#;
    let scratch = ScratchDir::new("loopbranch");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfloopbranch_main(void)");
    assert!(!main.contains("? (cl_trap"), "no inline arm trap expression:\n{main}");
    let else_at = main.find("} else {").expect("the right operand emits an else branch");
    let trap = main.find("cl_trap(\"E11211\"").expect("the bounds trap is emitted");
    assert!(trap > 0 && trap < else_at, "the bounds trap sits in its test branch:\n{main}");
    assert!(main.contains("while (1) {"), "structured loop body expected:\n{main}");
    assert!(!main.contains("goto "), "the loop keeps its structured form:\n{main}");
}

/// Do-while and for conditions with branch-lowered checks stay structured
/// and put their checks in the per-iteration test block.
#[test]
fn should_lower_do_and_for_condition_checks_into_structured_loops() {
    let source = r#"module impl.anfloopforms;
func get(n: i32): i32 { return n; }
func main(): i32 {
    let xs: i32[3] = [1, 2, 3];
    let i: i32 = 0;
    do {
        i = i + 1;
    } while (i < 2 && xs[get(i)] > 0);
    for (let j: i32 = 0; j < 2 && xs[get(j)] > 0; j = j + 1) {
        i = i + 1;
    }
    return i;
}
"#;
    let scratch = ScratchDir::new("loopforms");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfloopforms_main(void)");
    assert_eq!(main.matches("for (;;)").count(), 1, "structured do-while body:\n{main}");
    assert_eq!(main.matches("for (; ;").count(), 1, "structured for loop:\n{main}");
    assert_eq!(main.matches("cl_trap(\"E11211\"").count(), 2, "both loop checks are emitted:\n{main}");
    assert!(!main.contains("goto "), "both loops keep their structured forms:\n{main}");
}

/// `sizeof` and `offsetof` lower to explicit IR values, not generic intrinsic
/// nodes that the backend has to classify by name.
#[test]
fn should_lower_sizeof_and_offsetof_to_explicit_ir_values() {
    let source = r#"module impl.anfsize;
struct S { a: u8; b: u32; }
func main(): i32 {
    let n: usize = sizeof(S);
    let o: usize = offsetof(S, b);
    return i32(n + o);
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let mut sizes = 0usize;
        let mut offsets = 0usize;
        for body in program.bodies() {
            let graph = &ownership.functions[body.function()];
            clc::ir::concrete::for_each_operand(graph, |_, value| match &value.kind {
                ValueKind::SizeOf(_) => sizes += 1,
                ValueKind::OffsetOf { .. } => offsets += 1,
                _ => {}
            });
        }
        assert_eq!(sizes, 1, "the sizeof value lowers explicitly");
        assert_eq!(offsets, 1, "the offsetof value lowers explicitly");
    });
}

/// `len` lowers to an explicit `Len` IR value, and a generic operand gets its
/// concrete form recorded per instance in the body plan.
#[test]
fn should_lower_len_and_resolve_its_generic_forms() {
    let source = r#"module impl.anflen;
import { String, stringOf } from std.text;
func measure<T>(x: T): usize { return len(x); }
func main(): i32 {
    return i32(measure<str>("ab") + measure<String>(stringOf("abc")));
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut forms = Vec::new();
        for (body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
            let graph = &ownership.functions[body.function()];
            clc::ir::concrete::for_each_operand(graph, |site, value| match &value.kind {
                clc::ir::ValueKind::Len { form, .. } => {
                    if graph.name == "measure" {
                        assert_eq!(*form, clc::ir::LenForm::Unresolved);
                        let resolved = body_plan
                            .len_form(site)
                            .expect("the generic len form is planned per instance");
                        assert_ne!(resolved, clc::ir::LenForm::Unresolved);
                        forms.push(resolved);
                    }
                }
                _ => {}
            });
        }
        assert!(forms.contains(&clc::ir::LenForm::ViewLen), "the str instance uses ViewLen: {forms:?}");
        assert!(forms.contains(&clc::ir::LenForm::StringLen), "the String instance uses StringLen: {forms:?}");
    });
}

/// `slice` lowers to an explicit `SliceView` IR value and its generic source
/// form is planned per concrete instance.
#[test]
fn should_lower_slice_and_resolve_its_generic_source_form() {
    let source = r#"module impl.anfslice;
func cut<T>(a: T[], lo: usize, hi: usize): T[] {
    return std.mem.slice<T>(a, lo, hi);
}
func main(): i32 {
    let arr: i32[3] = [1, 2, 3];
    let s: i32[] = cut<i32>(std.mem.slice<i32>(arr, 0, 3), 0, 2);
    return i32(len(s));
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut fixed = 0usize;
        let mut views = 0usize;
        for (body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
            let graph = &ownership.functions[body.function()];
            if graph.module != "impl.anfslice" {
                continue;
            }
            clc::ir::concrete::for_each_operand(graph, |site, value| match &value.kind {
                clc::ir::ValueKind::SliceView { form, .. } => match form {
                    clc::ir::SliceForm::FixedArray => fixed += 1,
                    clc::ir::SliceForm::Unresolved => {
                        assert_eq!(
                            body_plan.slice_form(site),
                            Some(clc::ir::SliceForm::View),
                            "an unresolved source form is planned per instance",
                        );
                    }
                    clc::ir::SliceForm::View => views += 1,
                },
                _ => {}
            });
        }
        assert!(fixed >= 1, "the fixed-array slice uses FixedArray");
        assert!(views >= 1, "the view-sourced slice uses View");
    });
}

/// A module whose globals are simple literals gets an IR initializer body
/// with one global store per binding and a void return.
#[test]
fn should_lower_simple_literal_module_initializers_to_an_ir_function() {
    let source = r#"module impl.anfinit;
let a: i32 = 7;
const b: bool = true;
let s: str = "hi";
func main(): i32 { return 0; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinit")
            .expect("the simple initializer lowers to an IR function");
        assert_eq!(function.params.len(), 0);
        assert!(function.ret.is_void());
        let entry = &function.blocks[function.entry];
        let names: Vec<&str> = entry
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                clc::ir::Statement::Assign {
                    target:
                        clc::ir::Place {
                            base: clc::ir::PlaceBase::Global(id),
                            ..
                        },
                    ..
                } => Some(id.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["a", "b", "s"]);
        assert!(matches!(
            entry.terminator,
            clc::ir::Terminator::Return { value: None, .. }
        ));
    });
}

/// Explicit `text` calls lower to a normal call whose conversion form is
/// planned per concrete instance, with no `$text` sentinel left in the IR.
#[test]
fn should_plan_the_text_conversion_form_per_instance() {
    let source = r#"module impl.anftext;
import { text } from std.fmt;
func describe<T>(x: T): String { return text(x); }
func main(): i32 {
    let a: String = text(7);
    let b: String = describe<i32>(9);
    return i32(len(a)) - i32(len(b));
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut planned = 0usize;
        let mut sentinels = 0usize;
        for (body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
            let graph = &ownership.functions[body.function()];
            clc::ir::concrete::for_each_operand(graph, |site, value| {
                match &value.kind {
                    clc::ir::ValueKind::Call { callee, .. } if callee == "$text" => {
                        sentinels += 1;
                    }
                    clc::ir::ValueKind::Call { callee, .. } if callee == "$cl_text__" => {
                        if graph.module == "impl.anftext" {
                            assert_eq!(
                                body_plan.text_form(site),
                                Some(&clc::ir::TextForm::I32),
                                "the concrete text form is planned",
                            );
                            planned += 1;
                        }
                    }
                    _ => {}
                }
            });
        }
        assert_eq!(sentinels, 0, "the $text sentinel is removed from IR");
        assert!(planned >= 2, "the direct and generic text calls are planned");
    });
}

/// A planned text conversion keeps the original operand node available to
/// nested plan lookups such as a structural `len`.
#[test]
fn should_keep_planned_operand_identity_in_text_conversion() {
    let source = r#"module impl.anftextoperand;
import { text } from std.fmt;
func show<T>(x: T): String { return text(len(x)); }
func main(): i32 { return i32(len(show<str>("abc"))) - 3; }
"#;
    let scratch = ScratchDir::new("textoperand");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    assert!(c.contains("cl_text_u32((u32)((x).len))"), "{c}");
    assert!(!c.contains("cl_text_u32((u32)(0))"), "{c}");
}

/// User functions whose names match old synthetic spellings are ordinary
/// resolved calls; internal synthetic callees use `$` and cannot collide with
/// source identifiers.
#[test]
fn should_keep_user_functions_named_like_internal_synthetic_callees() {
    let source = r#"module impl.anfcollide;
import { String, stringOf } from std.text;
func cl_template__(): String { return stringOf("ok"); }
func cl_box_alloc__(): String { return stringOf("ok"); }
func main(): i32 {
    return i32(len(cl_template__())) + i32(len(cl_box_alloc__())) - 4;
}
"#;
    let scratch = ScratchDir::new("collide");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    assert!(c.contains("cl_impl_anfcollide_cl_template__()"), "{c}");
    assert!(c.contains("cl_impl_anfcollide_cl_box_alloc__()"), "{c}");
    assert!(!c.contains("cl_string_concat((ClStrPart[])"), "{c}");
    assert!(!c.contains("cl_box_alloc__unknown"), "{c}");
}

/// Templates lower to ordinary planned calls whose placeholder conversion
/// forms are recorded per concrete instance.
#[test]
fn should_lower_templates_to_planned_template_calls() {
    let source = r#"module impl.anftemplatebuild;
import { String } from std.text;
func describe<T>(x: T): String { return $"{x}"; }
func plain(n: i32): String { return $"n={n}"; }
func main(): i32 {
    let a: String = describe<i32>(1);
    let b: String = plain(2);
    return i32(len(a)) + i32(len(b));
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let describe = ownership
            .functions
            .iter()
            .find(|function| function.name == "describe")
            .expect("the generic body is lowered");
        let mut describe_placeholder = None;
        clc::ir::concrete::for_each_operand(describe, |site, value| {
            if let ValueKind::Call { callee, args, .. } = &value.kind {
                if callee == "$cl_template__" {
                    for (index, arg) in args.iter().enumerate() {
                        if let ValueKind::Cast { to, value: inner } = &arg.kind {
                            if to.starts_with("__cl_template_") {
                                let mut placeholder_site = site.clone();
                                placeholder_site.path.push(index as u32);
                                describe_placeholder = Some((placeholder_site, inner.ty.clone()));
                            }
                        }
                    }
                }
            }
        });
        let (describe_placeholder, _) = describe_placeholder.expect("the generic template call carries a placeholder");
        let plain = ownership
            .functions
            .iter()
            .find(|function| function.name == "plain")
            .expect("the plain body is lowered");
        let mut plain_placeholder = None;
        clc::ir::concrete::for_each_operand(plain, |site, value| {
            if let ValueKind::Call { callee, args, .. } = &value.kind {
                if callee == "$cl_template__" {
                    assert_eq!(args.len(), 2, "literal and placeholder arguments");
                    assert!(matches!(&args[0].kind, ValueKind::Str(text) if text == b"n="));
                    assert!(matches!(&args[1].kind, ValueKind::Cast { to, .. } if to.starts_with("__cl_template_")));
                    let mut placeholder_site = site.clone();
                    placeholder_site.path.push(1);
                    plain_placeholder = Some(placeholder_site);
                }
            }
        });
        let plain_placeholder = plain_placeholder.expect("one template in plain");
        let body = program
            .bodies()
            .iter()
            .position(|body| matches!(body.origin(), clc::ir::concrete::Origin::Declared { name, .. } if name == "plain"))
            .expect("the plain body is emitted");
        assert_eq!(
            plan.bodies()[body].template_form(&plain_placeholder),
            Some(&clc::ir::TextForm::I32),
            "the body plan records the concrete placeholder form"
        );
        assert!(!plan.bodies()[body].template_owned(&plain_placeholder));
        let instance = program
            .bodies()
            .iter()
            .position(|body| matches!(body.origin(), clc::ir::concrete::Origin::Instance { name, .. } if name == "describe"))
            .expect("the generic instance is emitted");
        assert_eq!(
            plan.bodies()[instance].template_form(&describe_placeholder),
            Some(&clc::ir::TextForm::StringCopy),
            "the generic placeholder copies its text conversion"
        );
        assert!(plan.bodies()[instance].template_owned(&describe_placeholder));
    });
}

/// `rawSlice` and `rawStr` lower to explicit view-construction IR values, not
/// generic intrinsic nodes classified by the backend.
#[test]
fn should_lower_raw_slice_and_raw_str_to_explicit_view_values() {
    let source = r#"module impl.anfrawview;
func main(): i32 {
    let a: u8[2] = [1, 2];
    unsafe {
        let v: u8[] = std.mem.rawSlice<u8>(raw u8(&a[0]), 2);
        let s: str = std.mem.rawStr(raw u8(&a[0]), 2);
        return i32(len(v)) + i32(len(s));
    }
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let mut slices = 0usize;
        let mut strings = 0usize;
        for body in program.bodies() {
            let graph = &ownership.functions[body.function()];
            if graph.name != "main" || graph.module != "impl.anfrawview" {
                continue;
            }
            clc::ir::concrete::for_each_operand(graph, |_, value| match &value.kind {
                clc::ir::ValueKind::RawView { kind, .. } => match kind {
                    clc::ir::RawViewKind::Slice => slices += 1,
                    clc::ir::RawViewKind::Str => strings += 1,
                },
                _ => {}
            });
        }
        assert_eq!(slices, 1, "one rawSlice view value");
        assert_eq!(strings, 1, "one rawStr view value");
    });
}

/// `assert` lowers to an explicit branch whose failure block calls the shim
/// helper, without a backend `assert` special case.
#[test]
fn should_lower_assert_to_a_branch_calling_the_shim_helper() {
    let source = r#"module impl.anfassert;
func main(): i32 {
    assert(1 > 0);
    return 0;
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .functions
            .iter()
            .find(|function| function.name == "main")
            .expect("main is lowered");
        let branches = function
            .blocks
            .iter()
            .filter(|block| matches!(block.terminator, clc::ir::Terminator::Branch { .. }))
            .count();
        assert_eq!(branches, 1, "the assertion lowers to one branch");
        let mut helpers = 0usize;
        let mut legacy = 0usize;
        for block in &function.blocks {
            for instr in &block.statements {
                if let clc::ir::Statement::Call { callee, .. } = &instr.statement {
                    if callee == "$cl_runtime__cl_assert_fail" {
                        helpers += 1;
                    }
                    if callee == "assert" {
                        legacy += 1;
                    }
                }
            }
        }
        assert_eq!(helpers, 1, "the failure block calls cl_assert_fail");
        assert_eq!(legacy, 0, "no legacy assert intrinsic call remains");
    });
}

/// A volatile intrinsic in a module initializer lowers to the shim helper,
/// not to an unresolved backend intrinsic value.
#[test]
fn should_lower_a_volatile_read_in_a_module_initializer_to_the_shim_helper() {
    let source = r#"module impl.anfvolinit;
const R8: raw u8 = raw u8(0x00DFF006);
let g: u8 = unsafe readVolatile8(R8);
func main(): i32 {
    if (false) { return i32(g); }
    return 0;
}
"#;
    let scratch = ScratchDir::new("volinit");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfvolinit(void)");
    assert!(
        init.contains("cl_volatile_read8("),
        "the initializer calls the volatile shim helper:\n{init}"
    );
}

/// Extracts one C function body from the emitted translation unit.
fn function_body(c: &str, signature: &str) -> String {
    let mut search = 0usize;
    let (start, open) = loop {
        let Some(found) = c[search..].find(signature) else {
            panic!("missing definition of {signature}");
        };
        let start = search + found;
        let rest = &c[start + signature.len()..];
        let next = rest.find(|ch: char| !ch.is_whitespace()).expect("the signature is followed by a body");
        if rest[next..].starts_with('{') {
            break (start, start + signature.len() + next);
        }
        search = start + signature.len();
    };
    let rest = &c[start..];
    let mut depth = 0usize;
    let open = open - start;
    for (offset, ch) in rest[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return rest[open..=open + offset].to_owned();
                }
            }
            _ => {}
        }
    }
    panic!("the function body is unclosed");
}

/// The emitted C keeps one trap per eager check and evaluates each operand once.
#[test]
fn should_emit_one_trap_per_eager_check() {
    let scratch = ScratchDir::new("emit");
    let source = scratch.path().join("main.clo");
    std::fs::write(&source, CHECKED_PROGRAM).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfchecks_main(void)");
    assert_eq!(main.matches("E11211").count(), 1, "one bounds check in main:\n{main}");
    assert_eq!(main.matches("E11210").count(), 1, "one division check in main:\n{main}");
    assert_eq!(main.matches("E11212").count(), 1, "one float cast check in main:\n{main}");
    assert_eq!(
        main.matches("cl_impl_anfchecks_say(").count(),
        2,
        "each guard operand is evaluated once:\n{main}"
    );
}

/// Pure operator expressions and module-level reads lower into the same IR
/// initializer body as literals, without side-effecting statements.
#[test]
fn should_lower_pure_operator_module_initializers_to_ir() {
    let source = r#"module impl.anfinitops;
let seed: i32 = 6;
let doubled: i32 = seed * 2 + 1;
let negated: i32 = -doubled;
let flagged: bool = !(negated >= 0);
func main(): i32 { return 0; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitops")
            .expect("the pure initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        let names: Vec<&str> = entry
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                clc::ir::Statement::Assign {
                    target:
                        clc::ir::Place {
                            base: clc::ir::PlaceBase::Global(id),
                            ..
                        },
                    ..
                } => Some(id.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["seed", "doubled", "negated", "flagged"]);
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, clc::ir::ValueKind::Binary { .. })
        )));
        assert!(matches!(
            entry.terminator,
            clc::ir::Terminator::Return { value: None, .. }
        ));
    });
}

/// Pure conditionals, target expressions, unsafe wrappers, and literal-only
/// templates lower into the IR initializer body alongside pure operators.
#[test]
fn should_lower_pure_conditional_and_target_module_initializers_to_ir() {
    let source = r#"module impl.anfinitmore;
struct S { a: i32; b: i32; }
let pick: i32 = 2 > 1 ? 10 : 20;
let size: usize = sizeof(S);
let offset: usize = offsetof(S, b);
let wrapped: i32 = unsafe pick + 1;
let text: str = $"plain";
func main(): i32 { return 0; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitmore")
            .expect("the extended pure initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        let assigns: Vec<&Value> = entry
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                clc::ir::Statement::Assign { value, .. } => Some(value),
                _ => None,
            })
            .collect();
        assert_eq!(assigns.len(), 5);
        assert!(matches!(assigns[0].kind, ValueKind::Conditional { .. }));
        assert!(matches!(assigns[1].kind, ValueKind::SizeOf(_)));
        assert!(matches!(assigns[2].kind, ValueKind::OffsetOf { .. }));
        assert!(matches!(assigns[3].kind, ValueKind::Binary { .. }));
        assert!(matches!(assigns[4].kind, ValueKind::Str(_)));
    });
}

/// Pure struct and array literals lower into the IR initializer body and are
/// rendered by the shared statement emitter.
#[test]
fn should_lower_aggregate_literal_module_initializers_to_ir() {
    let source = r#"module impl.anfinitagg;
struct P { x: i32; y: i32; }
let p: P = P { x: 1, y: 2 };
let xs: i32[3] = [3, 4, 5];
func main(): i32 { return 0; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitagg")
            .expect("the aggregate initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        let assigns: Vec<&Value> = entry
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                clc::ir::Statement::Assign { value, .. } => Some(value),
                _ => None,
            })
            .collect();
        assert_eq!(assigns.len(), 2);
        assert!(matches!(assigns[0].kind, ValueKind::StructLit { .. }));
        assert!(matches!(assigns[1].kind, ValueKind::ArrayLit { .. }));
    });
}

/// Checked scalar casts in a module initializer keep their explicit check
/// statement and planned float-range condition in the IR initializer body.
#[test]
fn should_lower_checked_cast_module_initializer_to_ir() {
    let source = r#"module impl.anfinitcast;
let f: f64 = 3.9;
let n: i32 = i32(f);
func main(): i32 { return n; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitcast")
            .expect("the cast initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        let check_index = entry
            .statements
            .iter()
            .position(|instr| {
                matches!(
                    &instr.statement,
                    clc::ir::Statement::Check {
                        code: clc::ir::CheckCode::FloatRange,
                        ..
                    }
                )
            })
            .expect("the float-to-integer cast keeps its check statement");
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Cast { .. })
        )));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let body_plan = plan
            .initializer_body("impl.anfinitcast")
            .expect("the IR initializer has a body plan");
        let site = clc::ir::concrete::OperandSite {
            block: function.entry,
            position: clc::ir::concrete::Position::Statement(check_index),
            path: Vec::new(),
        };
        let check = body_plan.check(&site).expect("the cast check is planned");
        assert!(matches!(check.code, clc::ir::CheckCode::FloatRange));
        let condition = check.condition.as_ref().expect("the float-range condition is kept");
        assert!(!has_effect(condition), "the check condition must be pure");
    });
}

/// Member and index reads of module storage lower into the IR initializer
/// body, with the bounds check planned from its indexed base and index.
#[test]
fn should_lower_member_and_index_module_initializers_to_ir() {
    let source = r#"module impl.anfinitaccess;
struct P { x: i32; y: i32; }
let table: i32[3] = [10, 20, 30];
let idx: i32 = 1;
let picked: i32 = table[idx];
let origin: P = P { x: 4, y: 5 };
let fx: i32 = origin.x;
func main(): i32 { return picked + fx; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitaccess")
            .expect("the access initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        let check_index = entry
            .statements
            .iter()
            .position(|instr| {
                matches!(
                    &instr.statement,
                    clc::ir::Statement::Check {
                        code: clc::ir::CheckCode::Bounds,
                        ..
                    }
                )
            })
            .expect("the indexed read keeps its bounds check");
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Index { .. })
        )));
        assert!(entry.statements.iter().any(|instr| match &instr.statement {
            clc::ir::Statement::Assign { value, .. } => {
                matches!(value.kind, ValueKind::Member { .. })
                    || matches!(
                        &value.kind,
                        ValueKind::Place(place) if !place.projections.is_empty()
                    )
            }
            _ => false,
        }));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let body_plan = plan
            .initializer_body("impl.anfinitaccess")
            .expect("the IR initializer has a body plan");
        let site = clc::ir::concrete::OperandSite {
            block: function.entry,
            position: clc::ir::concrete::Position::Statement(check_index),
            path: Vec::new(),
        };
        let check = body_plan.check(&site).expect("the bounds check is planned");
        assert!(matches!(check.code, clc::ir::CheckCode::Bounds));
        let condition = check.condition.as_ref().expect("the bounds condition is kept");
        assert!(!has_effect(condition), "the check condition must be pure");
    });
}

/// Type-name casts in a module initializer lower through the IR initializer
/// path as explicit cast values.
#[test]
fn should_lower_type_name_cast_module_initializer_to_ir() {
    let source = r#"module impl.anfinitcastcall;
enum Direction: u8 { UP, DOWN, LEFT = 10, RIGHT }
let d: Direction = Direction(2);
func main(): i32 { return i32(d); }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitcastcall")
            .expect("the type-name cast initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Cast { .. })
        )));
    });
}

/// A direct call to a simple user function in a module initializer lowers
/// into the IR initializer body as an ordinary call value.
#[test]
fn should_lower_simple_direct_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitdirectcall;
func twice(n: i32): i32 { return n * 2; }
let v: i32 = twice(3);
func main(): i32 { return v; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitdirectcall")
            .expect("the direct-call initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Call { .. })
        )));
    });
}

/// A nested call in an indexed module initializer keeps its pinning
/// temporary in the IR function, and the emitter declares and initializes it.
#[test]
fn should_declare_pinning_temporaries_in_ir_module_initializers() {
    let source = r#"module impl.anfinitneedtemp;
let calls: i32 = 0;
func idx(): i32 {
    calls = calls + 1;
    return 0;
}
let s: u8[2] = [1, 2];
let v: u8 = s[idx()];
func main(): i32 { return calls; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitneedtemp")
            .expect("the nested-call initializer lowers to an IR function");
        assert!(
            !function.temps.is_empty(),
            "the impure index pins into an IR temporary"
        );
        assert!(function.blocks[function.entry].statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign {
                target: clc::ir::Place {
                    base: clc::ir::PlaceBase::Temp(_),
                    ..
                },
                ..
            }
        )));
    });
    let scratch = ScratchDir::new("needtemp");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitneedtemp(void)");
    assert!(init.contains("i32 __cl_tmp0 = 0;"), "the temporary is declared:\n{init}");
    assert!(
        init.contains("__cl_tmp0 = cl_impl_anfinitneedtemp_idx();"),
        "the impure index fills the declared temporary:\n{init}"
    );
}

/// A conditional module initializer with calls lowers to a multi-block IR
/// function and is emitted through the structured body renderer.
#[test]
fn should_emit_multi_block_ir_module_initializers() {
    let source = r#"module impl.anfinitbranch;
let calls: i32 = 0;
func t(): bool { return false; }
func idx(): i32 {
    calls = calls + 1;
    return 0;
}
let s: i32[2] = [1, 2];
let x: i32 = t() ? s[idx()] : 7;
func main(): i32 { return x; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitbranch")
            .expect("the conditional initializer lowers to an IR function");
        assert!(
            function.blocks.len() > 1,
            "the conditional initializer keeps its branch blocks"
        );
        assert!(function.blocks.iter().any(|block| matches!(
            block.terminator,
            clc::ir::Terminator::Branch { .. }
        )));
    });
    let scratch = ScratchDir::new("initbranch");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitbranch(void)");
    assert!(init.contains("if ("), "the initializer emits its branch:\n{init}");
    assert!(
        init.contains("__cl_tmp2 = 7;") && init.contains("cl_impl_anfinitbranch_x = __cl_tmp2;"),
        "the unchosen arm stores its value through the branch:\n{init}"
    );
}

/// Free `len` calls in a module initializer lower to constant extents or
/// concrete view-length IR values.
#[test]
fn should_lower_len_intrinsic_module_initializers_to_ir() {
    let source = r#"module impl.anfinitlen;
let table: i32[4] = [1, 2, 3, 4];
let count: usize = len(table);
let text: str = "hello";
let width: usize = len(text);
func main(): i32 { return i32(count + width); }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitlen")
            .expect("the len initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        let assigns: Vec<&Value> = entry
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                clc::ir::Statement::Assign { value, .. } => Some(value),
                _ => None,
            })
            .collect();
        assert_eq!(assigns.len(), 4);
        assert!(matches!(assigns[1].kind, ValueKind::Int(4)));
        assert!(matches!(assigns[3].kind, ValueKind::Len { .. }));
    });
    let scratch = ScratchDir::new("initlen");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitlen(void)");
    assert!(init.contains("cl_impl_anfinitlen_count = 4u;"), "{init}");
    assert!(
        init.contains("cl_impl_anfinitlen_width = (cl_impl_anfinitlen_text).len;"),
        "{init}"
    );
}

/// A module initializer template with simple scalar placeholders lowers to
/// the IR template value with its planned placeholder forms.
#[test]
fn should_lower_scalar_placeholder_template_module_initializer_to_ir() {
    let source = r#"module impl.anfinitplaceholder;
let n: i32 = 7;
let text: str = $"value {n}";
func main(): i32 { return i32(len(text)); }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitplaceholder")
            .expect("the placeholder template initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(&value.kind, ValueKind::Call { callee, .. } if callee == "$cl_template__")
        )));
    });
    let scratch = ScratchDir::new("initplaceholder");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitplaceholder(void)");
    assert!(init.contains("cl_str_part_i32((i32)(cl_impl_anfinitplaceholder_n))"), "{init}");
    assert!(init.contains("cl_string_concat("), "{init}");
}

/// A simple `rawSlice` view-builder module initializer lowers into the IR
/// initializer body.
#[test]
fn should_lower_slice_view_intrinsic_module_initializer_to_ir() {
    let source = r#"module impl.anfinitview;
let view: u8[] = unsafe std.mem.rawSlice(raw u8(0), 2);
func main(): i32 { return i32(len(view)) - 2; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitview")
            .expect("the slice initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::RawView { .. })
        )));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        assert!(plan.initializer_body("impl.anfinitview").is_some());
    });
    let scratch = ScratchDir::new("initview");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitview(void)");
    assert!(init.contains("cl_impl_anfinitview_view"), "{init}");
}

/// An owned call result passed to `len` in a module initializer binds a
/// temporary owner and releases it through the IR initializer statements.
#[test]
fn should_lower_owned_len_operand_module_initializer_to_ir() {
    let source = r#"module impl.anfinitowned;
import { String, stringOf } from std.text;
let width: i32 = i32(len(stringOf("abc")));
func main(): i32 { return width; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitowned")
            .expect("the owned len initializer lowers to an IR function");
        assert!(!function.locals.is_empty(), "the owned temporary is declared");
        let all: Vec<&clc::ir::Statement> = function
            .blocks
            .iter()
            .flat_map(|block| block.statements.iter().map(|instr| &instr.statement))
            .collect();
        assert!(all.iter().any(|statement| matches!(
            statement,
            clc::ir::Statement::ReleaseTemp(_)
        )), "the owned temporary is released");
    });
    let scratch = ScratchDir::new("initowned");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitowned(void)");
    assert!(
        init.contains("cl_impl_anfinitowned_width = (i32)((cl_string_view(__cl_owned0)).len);"),
        "{init}"
    );
    assert!(init.contains("FreeString("), "the owned temporary is freed:\n{init}");
}

/// An owned template placeholder in a module initializer binds and releases
/// its source temporary while storing the view of the concatenated result.
#[test]
fn should_lower_owned_placeholder_template_module_initializer_to_ir() {
    let source = r#"module impl.anfinitownedtmpl;
import { String, stringOf } from std.text;
func nameOf(n: i32): String { return stringOf("v"); }
let label: str = $"v {nameOf(1)}";
func main(): i32 { return i32(len(label)); }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitownedtmpl")
            .expect("the owned placeholder initializer lowers to an IR function");
        let all: Vec<&clc::ir::Statement> = function
            .blocks
            .iter()
            .flat_map(|block| block.statements.iter().map(|instr| &instr.statement))
            .collect();
        assert!(all.iter().any(|statement| matches!(
            statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(&value.kind, ValueKind::Call { callee, .. } if callee == "$cl_template__")
        )));
        assert!(all.iter().any(|statement| matches!(
            statement,
            clc::ir::Statement::ReleaseTemp(_)
        )));
    });
    let scratch = ScratchDir::new("initownedtmpl");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitownedtmpl(void)");
    assert!(init.contains("cl_string_concat("), "{init}");
    assert!(init.contains("FreeString("), "the placeholder source is freed:\n{init}");
}

/// An owned placeholder template used only for its length in a module
/// initializer binds and releases its concatenated result through IR.
#[test]
fn should_lower_owned_template_len_module_initializer_to_ir() {
    let source = r#"module impl.anfinitownerlen;
import { String, stringOf } from std.text;
func nameOf(n: i32): String { return stringOf("v"); }
let width: i32 = i32(len($"w {nameOf(22)}"));
func main(): i32 { return width; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitownerlen")
            .expect("the template len initializer lowers to an IR function");
        let all: Vec<&clc::ir::Statement> = function
            .blocks
            .iter()
            .flat_map(|block| block.statements.iter().map(|instr| &instr.statement))
            .collect();
        assert!(all.iter().any(|statement| matches!(
            statement,
            clc::ir::Statement::ReleaseTemp(_)
        )));
    });
    let scratch = ScratchDir::new("initownerlen");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitownerlen(void)");
    assert!(init.contains("cl_string_concat("), "{init}");
    assert!(init.contains("FreeString("), "the template result is freed:\n{init}");
}

/// A simple `take` user call in a module initializer transfers its fresh
/// owned argument without the initializer releasing it.
#[test]
fn should_lower_take_argument_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitake;
import { String, stringOf } from std.text;
func consume(take xs: String): i32 { return i32(len(xs)); }
let width: i32 = consume(stringOf("abc"));
func main(): i32 { return width; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitake")
            .expect("the take call initializer lowers to an IR function");
        assert!(function.blocks[function.entry].statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Call { .. })
        )));
    });
    let scratch = ScratchDir::new("initake");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitake(void)");
    assert!(init.contains("cl_std_text_stringOf(cl_str(\"abc\"))"), "{init}");
    let after_call = init
        .split("__cl_tmp1 = cl_impl_anfinitake_consume(__cl_tmp0);")
        .nth(1)
        .expect("the take call is emitted");
    assert!(after_call.contains("__cl_tmp0 = NULL;"), "{init}");
    assert!(
        !after_call.contains("FreeString("),
        "a consumed fresh argument is not released by the initializer:\n{init}"
    );
}

/// An owned call result stored at a module-level `str` view lowers through
/// the IR initializer path, retaining the backing for the view.
#[test]
fn should_lower_view_direct_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitstrcall;
import { String, stringOf } from std.text;
let text: str = stringOf("abc");
func main(): i32 { return i32(len(text)); }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitstrcall")
            .expect("the view call initializer lowers to an IR function");
        assert!(function.blocks[function.entry].statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Call { .. })
        )));
    });
    let scratch = ScratchDir::new("initstrcall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitstrcall(void)");
    assert!(
        init.contains("cl_impl_anfinitstrcall_text = cl_string_view(cl_std_text_stringOf(cl_str(\"abc\")));"),
        "{init}"
    );
}

/// Copyable place reads and computed values inside struct and array literal
/// module initializers lower through the IR initializer path.
#[test]
fn should_lower_aggregate_place_reads_in_module_initializers_to_ir() {
    let source = r#"module impl.anfinitaggplace;
struct P { x: i32; y: i32; }
let a: i32 = 3;
let b: i32 = 4;
let p: P = P { x: a, y: b + 1 };
let xs: i32[2] = [a, b + 1];
func main(): i32 { return p.x + xs[1]; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitaggplace")
            .expect("the aggregate place initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::StructLit { .. })
        )));
        assert!(entry.statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::ArrayLit { .. })
        )));
    });
    let scratch = ScratchDir::new("initaggplace");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitaggplace(void)");
    assert!(init.contains("cl_impl_anfinitaggplace_p = (ClP){ cl_impl_anfinitaggplace_a, (i32)((u32)cl_impl_anfinitaggplace_b + (u32)1) };"), "{init}");
}

/// A module initializer that reads a later-declared global is ordered after
/// that provider in the IR initializer function.
#[test]
fn should_order_ir_module_initializers_by_dependency() {
    let source = r#"module impl.anfinitorder;
let a: i32 = b + 1;
let b: i32 = 4;
struct Holder { g: func(i32): i32; }
func qf(x: i32): i32 { return x + 30; }
let holder: Holder = Holder { g: qf };
func main(): i32 { return a + holder.g(5); }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitorder")
            .expect("the dependency-ordered initializer lowers to an IR function");
        let entry = &function.blocks[function.entry];
        let names: Vec<&str> = entry
            .statements
            .iter()
            .filter_map(|instr| match &instr.statement {
                clc::ir::Statement::Assign {
                    target:
                        clc::ir::Place {
                            base: clc::ir::PlaceBase::Global(id),
                            ..
                        },
                    ..
                } => Some(id.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["b", "a", "holder"]);
    });
    let scratch = ScratchDir::new("initorder");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitorder(void)");
    let b_at = init.find("cl_impl_anfinitorder_b = 4;").expect("b store");
    let a_at = init.find("cl_impl_anfinitorder_a = ").expect("a store");
    assert!(b_at < a_at, "the provider initializes before its reader:\n{init}");
    assert!(init.contains("cl_impl_anfinitorder_qf"), "the function value names its symbol:\n{init}");
}

/// A call through a func-typed global field uses the field signature's
/// `take` mode in the IR module initializer path.
#[test]
fn should_lower_callable_field_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitfieldcall;
import { String, stringOf } from std.text;
func consume(take xs: String): i32 { return i32(len(xs)); }
func go(xs: String): i32 { return i32(len(xs)) + 100; }
struct H { go: func(take String): i32; }
let h: H = H { go: consume };
let g: i32 = h.go(stringOf("abc"));
func main(): i32 { return g; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitfieldcall")
            .expect("the callable-field initializer lowers to an IR function");
        assert!(function.blocks[function.entry].statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Call { .. })
        )));
    });
    let scratch = ScratchDir::new("initfieldcall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitfieldcall(void)");
    assert!(init.contains("cl_std_text_stringOf(cl_str(\"abc\"))"), "{init}");
    assert!(init.contains("cl_impl_anfinitfieldcall_h"), "{init}");
}

/// A lend argument's owned temporary in a module initializer binds to an
/// owner local and releases after the call on the IR path.
#[test]
fn should_lower_lend_argument_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitlend;
import { String, stringOf } from std.text;
func first(xs: String): i32 { return i32(len(xs)); }
let width: i32 = first(stringOf("abc"));
func main(): i32 { return width; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitlend")
            .expect("the lend-call initializer lowers to an IR function");
        let all: Vec<&clc::ir::Statement> = function
            .blocks
            .iter()
            .flat_map(|block| block.statements.iter().map(|instr| &instr.statement))
            .collect();
        assert!(all.iter().any(|statement| matches!(
            statement,
            clc::ir::Statement::ReleaseTemp(_)
        )));
    });
}

/// A simple FFI call in a module initializer lowers through the IR
/// initializer path using the FFI signature's parameter modes.
#[test]
fn should_lower_simple_ffi_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitffi;
ffi probe {
    func probe_abs(n: i32): i32;
}
let v: i32 = probe_abs(-7);
func main(): i32 { return v; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitffi")
            .expect("the FFI initializer lowers to an IR function");
        assert!(function.blocks[function.entry].statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Call { .. })
        )));
    });
    let scratch = ScratchDir::new("initffi");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitffi(void)");
    assert!(init.contains("probe_abs("), "{init}");
}

/// An explicit generic direct call in a module initializer lowers through
/// the IR initializer path.
#[test]
fn should_lower_generic_direct_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitgeneric;
func id<T>(x: T): T { return x; }
let v: i32 = id<i32>(3);
func main(): i32 { return v; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let function = ownership
            .initializer_functions
            .get("impl.anfinitgeneric")
            .expect("the generic call initializer lowers to an IR function");
        assert!(function.blocks[function.entry].statements.iter().any(|instr| matches!(
            &instr.statement,
            clc::ir::Statement::Assign { value, .. }
                if matches!(value.kind, ValueKind::Call { .. })
        )));
    });
}

/// Move statements created in an IR initializer body are recorded as
/// `InitMove` facts on the initializer plan with a stable lookup key.
#[test]
fn should_record_initializer_move_facts_for_ir_moves() {
    let source = r#"module impl.anfinitmovefacts;
import { String, stringOf } from std.text;
func consume(take xs: String): i32 { return i32(len(xs)); }
let width: i32 = consume(stringOf("abc"));
func main(): i32 { return width; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let init_plan = plan
            .initializers()
            .iter()
            .find(|plan| plan.module == "impl.anfinitmovefacts" && plan.global == "width")
            .expect("the initializer plan exists");
        let facts: Vec<&actions::InitMove> = init_plan.moves().collect();
        assert!(!facts.is_empty(), "the IR move records an InitMove fact");
        let fact = facts[0];
        assert!(fact.slot.is_some(), "the move has a slot identity");
        assert_eq!(init_plan.move_at(fact.occurrence, fact.slot.as_ref()), Some(fact));
        assert!(matches!(
            fact.source,
            actions::MoveSource::Temp(_) | actions::MoveSource::Place(_)
        ));
        assert!(matches!(fact.strategy, actions::MoveStrategy::Direct));
    });
}

/// A template interpolating a module-level `str` value lowers through the
/// IR initializer path and copies the view into an owned template part.
#[test]
fn should_lower_string_placeholder_template_module_initializer_to_ir() {
    let source = r#"module impl.anfinitstrph;
let base: str = "hi";
let label: str = $"v {base}";
func main(): i32 { return i32(len(label)) - 4; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitstrph"),
            "the string placeholder initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initstrph");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitstrph(void)");
    assert!(init.contains("cl_text_str("), "{init}");
    assert!(init.contains("cl_str_part_owned(__cl_tmp0)"), "{init}");
}

/// An inferred generic direct call in a module initializer lowers through
/// the IR initializer path to its inferred instance symbol.
#[test]
fn should_lower_inferred_generic_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitinfergeneric;
func pick<T>(a: T, b: T): T { return a; }
let g: i32 = pick(1, 2);
func main(): i32 { return g - 1; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitinfergeneric"),
            "the inferred generic initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initinfergeneric");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitinfergeneric(void)");
    assert!(init.contains("cl_pick__i32(1, 2)"), "{init}");
}

/// A capture-less lambda value stored in a module global lowers through the
/// IR initializer path with its lifted identity.
#[test]
fn should_lower_lambda_value_module_initializer_to_ir() {
    let source = r#"module impl.anfinitlambda;
let f: func(): i32 = () => 3;
let g: i32 = f();
func main(): i32 { return g; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitlambda"),
            "the lambda-value initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initlambda");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitlambda(void)");
    assert!(init.contains("cl_impl_anfinitlambda_f = cl_lambda_0;"), "{init}");
    assert!(init.contains("cl_impl_anfinitlambda_g = cl_impl_anfinitlambda_f();"), "{init}");
}

/// View arrays and struct fields initialized from owned calls lower through
/// the IR initializer path while retaining their backing storage.
#[test]
fn should_lower_view_aggregate_owned_calls_module_initializer_to_ir() {
    let source = r#"module impl.anfinitviewagg;
import { stringOf } from std.text;
struct S { cells: str[1]; }
let a: str[2] = [stringOf("a"), stringOf("b")];
let s: S = S { cells: [stringOf("abc")] };
func main(): i32 { return i32(a[0][0]) + i32(s.cells[0][0]) - 194; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitviewagg"),
            "the view aggregate initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initviewagg");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitviewagg(void)");
    // The pinned first view element owns its backing in a scope owner rather
    // than an adopting alias, so the view array keeps the String alive; the
    // second element's backing is a reachable statement temporary and the
    // struct's view cell uses the next generated owner.
    assert!(init.contains("__cl_owned0 = cl_std_text_stringOf(cl_str(\"a\"));"), "{init}");
    assert!(init.contains("__cl_tmp0 = cl_std_text_stringOf(cl_str(\"b\"));"), "{init}");
    assert!(init.contains("cl_impl_anfinitviewagg_a[0] = cl_string_view(__cl_owned0);"), "{init}");
    assert!(init.contains("cl_impl_anfinitviewagg_a[1] = cl_string_view(__cl_tmp0);"), "{init}");
    assert!(init.contains("cl_impl_anfinitviewagg_s.cells[0] = cl_string_view(__cl_owned1);"), "{init}");
    assert!(!init.contains("__cl_itmp"), "{init}");
}

/// A scalar element read from a fixed-array call result lowers through the
/// IR initializer path.
#[test]
fn should_lower_fixed_array_call_element_module_initializer_to_ir() {
    let source = r#"module impl.anfinitcallindex;
func mkArr(): i32[2] { return [10, 20]; }
let v: i32 = mkArr()[1];
func main(): i32 { return v; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitcallindex"),
            "the indexed call initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initcallindex");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitcallindex(void)");
    assert!(init.contains("cl_impl_anfinitcallindex_mkArr("), "{init}");
    assert!(init.contains("cl_impl_anfinitcallindex_v ="), "{init}");
}

/// A copyable fixed-array call result passed as a call argument lowers through
/// the IR initializer path, binding one destination for the argument call.
#[test]
fn should_lower_fixed_array_call_argument_module_initializer_to_ir() {
    let source = r#"module impl.anfinitfixedarg;
func mk(): i32[2] { return [3, 4]; }
func sum(a: i32[2]): i32 { return a[0] + a[1]; }
let g: i32 = sum(mk());
func main(): i32 { return g - 7; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitfixedarg"),
            "the fixed-array argument initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initfixedarg");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitfixedarg(void)");
    assert!(init.contains("i32 __cl_owned0[2] = {0};"), "{init}");
    assert!(init.contains("memcpy(&(__cl_owned0), &(__cl_call), sizeof(__cl_owned0));"), "{init}");
    assert!(init.contains("cl_impl_anfinitfixedarg_sum(__cl_owned0)"), "{init}");
}

/// A scalar call placeholder inside a module-level template lowers through the
/// IR initializer path, binding the call once before the template call.
#[test]
fn should_lower_call_placeholder_template_module_initializer_to_ir() {
    let source = r#"module impl.anfinittmplcall;
func next(): i32 { return 3; }
let s: str = $"x{next()}";
func main(): i32 { return i32(len(s)) - 2; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinittmplcall"),
            "the call-placeholder template initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("inittmplcall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinittmplcall(void)");
    assert!(init.contains("__cl_tmp0 = cl_impl_anfinittmplcall_next();"), "{init}");
    assert!(init.contains("cl_str_part_i32((i32)(__cl_tmp0))"), "{init}");
}

/// A nullable member projection in one conditional arm lowers through the IR
/// initializer path, binding the fresh root under the arm guard and moving the
/// selected member into a retained view temporary.
#[test]
fn should_lower_fresh_member_arm_module_initializer_to_ir() {
    let source = r#"module impl.anfinitmemberarm;
import { String, stringOf } from std.text;
struct Box { name: String?; other: String?; }
func mkBox(has: bool): Box {
    if (has) { return Box { name: stringOf("ab"), other: stringOf("zz") }; }
    return Box { name: null, other: stringOf("cd") };
}
let c: bool = true;
let s: str? = c ? mkBox(true).name : stringOf("xy");
func main(): i32 {
    if (s == null) { return 9; }
    return i32(len(s)) - 2;
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitmemberarm"),
            "the fresh member-arm initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initmemberarm");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitmemberarm(void)");
    assert!(init.contains("__cl_tmp1 = cl_impl_anfinitmemberarm_mkBox(1);"), "{init}");
    assert!(init.contains("__cl_tmp2 = __cl_tmp1.name;"), "{init}");
    assert!(init.contains("__cl_tmp1.name = NULL;"), "{init}");
    assert!(init.contains("if (__cl_tmp1.other) { FreeString(__cl_tmp1.other); }"), "{init}");
}

/// Dot and free structural `len` initializers fold through IR without
/// materializing their fixed-array receivers.
#[test]
fn should_lower_structural_len_module_initializers_to_ir() {
    let source = r#"module impl.anfinitstructlen;
struct BoxA { arr: i32[2]; tag: i32; }
let b: BoxA = BoxA { arr: [1, 2], tag: 3 };
let dot_place: usize = b.arr.len();
let dot_literal: usize = BoxA { arr: [1, 2], tag: 3 }.arr.len();
let free_literal: usize = len(BoxA { arr: [1, 2], tag: 3 }.arr);
func main(): i32 { return i32(dot_place + dot_literal + free_literal) - 6; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitstructlen"),
            "the structural len initializers lower to an IR function"
        );
    });
    let scratch = ScratchDir::new("initstructlen");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitstructlen(void)");
    assert!(init.contains("cl_impl_anfinitstructlen_dot_place = 2u;"), "{init}");
    assert!(init.contains("cl_impl_anfinitstructlen_dot_literal = 2u;"), "{init}");
    assert!(init.contains("cl_impl_anfinitstructlen_free_literal = 2u;"), "{init}");
    assert!(!init.contains("__cl_itmp"), "{init}");
}

/// A simple module-function dot call initializer passes its receiver through
/// the IR initializer path.
#[test]
fn should_lower_module_dot_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitdotcall;
func add1(a: i32): i32 { return a + 1; }
const a: i32 = 5;
let g: i32 = a.add1();
func main(): i32 { return g - 6; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitdotcall"),
            "the dot-call initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initdotcall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitdotcall(void)");
    assert!(
        init.contains("cl_impl_anfinitdotcall_g = cl_impl_anfinitdotcall_add1(cl_impl_anfinitdotcall_a);"),
        "{init}"
    );
}

/// A folded structural `len` does not evaluate a discarded literal receiver's
/// division, and still lowers through the IR initializer path.
#[test]
fn should_lower_folded_discard_len_module_initializers_to_ir() {
    let source = r#"module impl.anfinitfolddiscard;
struct BoxA { arr: i32[2]; tag: i32; }
let d: i32 = 0;
let dot: usize = BoxA { arr: [4 / d, 2], tag: 1 }.arr.len();
let free: usize = len(BoxA { arr: [4 / d, 2], tag: 1 }.arr);
func main(): i32 { return i32(dot + free) - 4; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitfolddiscard"),
            "the folded-discard len initializers lower to an IR function"
        );
    });
    let scratch = ScratchDir::new("initfolddiscard");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitfolddiscard(void)");
    assert!(init.contains("cl_impl_anfinitfolddiscard_dot = 2u;"), "{init}");
    assert!(init.contains("cl_impl_anfinitfolddiscard_free = 2u;"), "{init}");
    assert!(!init.contains(" / "), "the discarded division must not be emitted:\n{init}");
    assert!(!init.contains("E11210"), "no division trap may run:\n{init}");
}

/// A receiver-bound generic dot call with simple copyable take arguments
/// lowers through the IR initializer path.
#[test]
fn should_lower_generic_dot_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitrecvdot;
struct Box<T> { tag: i32; }
func mergeBox<A, B>(take self: Box<A>, take x: Box<B>, take y: Box<B>): i32 {
    return x.tag + y.tag;
}
let xs: Box<str> = Box<str> { tag: 1 };
let yi: Box<i32> = Box<i32> { tag: 2 };
let zj: Box<i32> = Box<i32> { tag: 3 };
let r: i32 = xs.mergeBox(yi, zj);
func main(): i32 { return r - 5; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitrecvdot"),
            "the receiver-bound generic dot call lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initrecvdot");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitrecvdot(void)");
    assert!(
        init.contains("cl_impl_anfinitrecvdot_r = cl_mergeBox__str_i32("),
        "{init}"
    );
}

/// A conditional owned-call argument to a `take` parameter lowers through
/// the IR initializer path without the caller releasing the consumed arm.
#[test]
fn should_lower_take_conditional_argument_module_initializer_to_ir() {
    let source = r#"module impl.anfinitaketcond;
import { String, stringOf } from std.text;
func consume(take xs: String): i32 { return i32(len(xs)); }
let c: bool = true;
let g: i32 = consume(c ? stringOf("a") : stringOf("bb"));
func main(): i32 { return g - 1; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitaketcond"),
            "the conditional take argument lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("inittaketcond");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitaketcond(void)");
    assert!(
        init.contains("__cl_tmp0 = cl_impl_anfinitaketcond_consume(__cl_owned0);"),
        "{init}"
    );
    assert!(
        init.contains("cl_impl_anfinitaketcond_g = __cl_tmp0;"),
        "{init}"
    );
}

/// A template with a simple placeholder passed as a call argument lowers
/// through the IR initializer path and releases its owned temp.
#[test]
fn should_lower_template_call_argument_module_initializer_to_ir() {
    let source = r#"module impl.anfinittmplarg;
func mk(): i32[2] { return [3, 9]; }
func use(s: str): i32 { return i32(len(s)); }
let n: i32 = use($"{i32(mk()[0])}");
func main(): i32 { return n; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinittmplarg"),
            "the template argument initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("inittmplarg");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinittmplarg(void)");
    assert!(init.contains("cl_string_concat("), "{init}");
    assert!(
        init.contains("cl_impl_anfinittmplarg_n = cl_impl_anfinittmplarg_use(cl_string_view("),
        "{init}"
    );
}

/// Owned aggregate literal and conditional aggregate call arguments lower
/// through the IR initializer path with their owned temporaries released.
#[test]
fn should_lower_owned_aggregate_call_arguments_module_initializer_to_ir() {
    let source = r#"module impl.anfinitaggarg;
import { String, stringOf } from std.text;
struct PS { s: String; n: i32; }
let counter: i32 = 0;
let flag: bool = true;
func next(): i32 { counter = counter + 1; return counter; }
func psLen(p: PS, k: i32): i32 { return i32(len(p.s)) + p.n + k; }
let x: i32 = psLen(PS { s: stringOf("a"), n: next() }, 1);
let y: i32 = psLen(flag ? PS { s: stringOf("c"), n: counter } : PS { s: stringOf("d"), n: 9 }, next());
func main(): i32 { return x + y - 10; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitaggarg"),
            "the aggregate argument initializers lower to an IR function"
        );
    });
    let scratch = ScratchDir::new("initaggarg");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitaggarg(void)");
    assert!(
        init.contains("cl_impl_anfinitaggarg_x = cl_impl_anfinitaggarg_psLen("),
        "{init}"
    );
    assert!(
        init.contains("cl_impl_anfinitaggarg_y = cl_impl_anfinitaggarg_psLen("),
        "{init}"
    );
    assert!(init.contains("FreeString("), "{init}");
}


/// A member projection of an owned call result passed to a `take` parameter
/// lowers through the IR initializer path, moving the member out and releasing
/// the root's remaining fields.
#[test]
fn should_lower_take_projection_module_initializer_to_ir() {
    let source = r#"module impl.anfinitakeproj;
import { String, stringOf } from std.text;
func consume(take xs: String): i32 { return i32(len(xs)); }
struct Box { name: String; count: i32; }
func mkBox(): Box { return Box { name: stringOf("abc"), count: 3 }; }
let g: i32 = consume(mkBox().name);
func main(): i32 { return g - 3; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitakeproj"),
            "the take projection initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initakeproj");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitakeproj(void)");
    assert!(
        init.contains("cl_impl_anfinitakeproj_consume("),
        "{init}"
    );
    assert!(init.contains("__cl_tmp0.name = NULL;"), "{init}");
    assert!(init.contains("FreeString(__cl_tmp0.name)") || init.contains("FreeString("), "{init}");
}


/// Arithmetic binary expressions with non-owning calls lower through the IR
/// initializer path and keep left-to-right evaluation.
#[test]
fn should_lower_arithmetic_call_module_initializers_to_ir() {
    let source = r#"module impl.anfinitarith;
let counter: i32 = 0;
func next(): i32 { counter = counter + 1; return counter; }
let x: i32 = counter + next();
func main(): i32 { return x - 1; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitarith"),
            "the arithmetic call initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initarith");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitarith(void)");
    assert!(init.contains("__cl_tmp"), "{init}");
    assert!(init.contains("cl_impl_anfinitarith_x = "), "{init}");
}

/// Fixed-array conditional initializers and conditional fixed-array rows
/// lower through the IR initializer path, evaluating the condition once.
#[test]
fn should_lower_fixed_array_conditional_module_initializers_to_ir() {
    let source = r#"module impl.anfinitarrcond;
func mk(): i32[2] { return [6, 1]; }
func pick(): bool { return true; }
let y: i32[2] = [8, 8];
let g: i32[2] = pick() ? mk() : y;
let row: i32[2][2] = [pick() ? [1, 2] : [3, 4], [5, 6]];
func main(): i32 { return g[0] + row[0][0] - 7; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitarrcond"),
            "the fixed-array conditionals lower to an IR function"
        );
    });
    let scratch = ScratchDir::new("initarrcond");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitarrcond(void)");
    assert_eq!(
        init.matches("= cl_impl_anfinitarrcond_pick();").count(),
        2,
        "each conditional evaluates its condition call once in a statement: {init}"
    );
    assert_eq!(
        init.matches("if (__cl_tmp").count(),
        2,
        "each conditional branches on its stored condition: {init}"
    );
    assert!(init.contains("cl_impl_anfinitarrcond_mk(__cl_call_1);"), "{init}");
    assert!(init.contains("memcpy(&(cl_impl_anfinitarrcond_g), &(__cl_call_1), sizeof(cl_impl_anfinitarrcond_g));"), "{init}");
    assert!(init.contains("cl_impl_anfinitarrcond_row[0][0] = 1;"), "{init}");
}


/// Arithmetic binary initializers with owned-result calls lower through the
/// IR initializer path and release both temporaries after the store.
#[test]
fn should_lower_owned_arithmetic_call_module_initializers_to_ir() {
    let source = r#"module impl.anfinitownedarith;
import { String, stringOf } from std.text;
func size(s: str): i32 { return i32(len(s)); }
let x: i32 = size(stringOf("a")) + size(stringOf("bb"));
func main(): i32 { return x - 3; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitownedarith"),
            "the owned-result arithmetic initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initownedarith");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitownedarith(void)");
    assert_eq!(init.matches("cl_std_text_stringOf(").count(), 2, "{init}");
    assert!(init.contains("cl_impl_anfinitownedarith_x = "), "{init}");
    assert!(init.contains("FreeString("), "{init}");
}

/// A division with a call divisor at module level lowers through the IR
/// initializer path with a single planned trap and one evaluation.
#[test]
fn should_lower_division_call_module_initializer_to_ir() {
    let source = r#"module impl.anfinitdivcall;
let counter: i32 = 0;
func next(): i32 { counter = counter + 1; return counter; }
let d: i32 = 100 / next();
func main(): i32 { return d - 100; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitdivcall"),
            "the division call initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initdivcall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitdivcall(void)");
    assert_eq!(init.matches("cl_trap(\"E11210\"").count(), 1, "{init}");
    assert!(init.contains("cl_impl_anfinitdivcall_d = (100 / __cl_tmp0);"), "{init}");
}

/// A module initializer postfix update lowers through the IR path with an
/// unsigned-fill temporary and no emitted `++` operator.
#[test]
fn should_lower_update_module_initializer_to_ir() {
    let source = r#"module impl.anfinitupdate;
let counter: i32 = 5;
let b: i32 = counter++;
func main(): i32 { return b - 5 + counter - 6; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitupdate"),
            "the update initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initupdate");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitupdate(void)");
    assert!(init.contains("__cl_tmp0 = cl_impl_anfinitupdate_counter;"), "{init}");
    assert!(
        init.contains("cl_impl_anfinitupdate_counter = (i32)((u32)__cl_tmp0 + (u32)1);"),
        "{init}"
    );
    assert!(init.contains("cl_impl_anfinitupdate_b = __cl_tmp0;"), "{init}");
    assert!(!init.contains(")++"), "{init}");
}

/// An arithmetic initializer whose left operand carries a scheduled index
/// check and call still lowers through the IR path in evaluation order.
#[test]
fn should_lower_order_sensitive_arithmetic_module_initializer_to_ir() {
    let source = r#"module impl.anfinitarithorder;
let log: i32 = 0;
func idx(): i32 { log = log * 10 + 1; return 1; }
func mk(): i32[2] { log = log * 10 + 2; return [3, 0]; }
let s: u8[2] = [1, 2];
let x: i32 = i32(s[idx()]) + mk()[0];
func main(): i32 { return log; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitarithorder"),
            "the order-sensitive arithmetic initializer lowers to an IR function"
        );
    });
    let scratch = ScratchDir::new("initarithorder");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitarithorder(void)");
    assert!(init.contains("__cl_tmp0 = cl_impl_anfinitarithorder_idx();"), "{init}");
    assert!(init.contains("cl_impl_anfinitarithorder_mk(__cl_call);"), "{init}");
    assert!(init.contains("memcpy(&(__cl_tmp2), &(__cl_call), sizeof(__cl_tmp2));"), "{init}");
    assert!(init.contains("cl_impl_anfinitarithorder_x = "), "{init}");
    assert!(!init.contains("__cl_itmp"), "{init}");
}

/// An eager aggregate initializer with an earlier effect before a later check
/// lowers through the IR path, pinning the earlier effect ahead of the check.
#[test]
fn should_lower_eager_effect_check_aggregate_initializer_to_ir() {
    let source = r#"module impl.anfiniteagercheck;
import { println } from std.io;
struct Q { xs: i32[2]; k: i32; }
func say(n: i32): i32 { println($"say {n}"); return n; }
let arr: i32[2] = [1, 2];
let kk: i32 = 5;
let q: Q = Q { xs: [say(1), arr[kk]], k: 1 };
func main(): i32 { return q.k; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfiniteagercheck"),
            "the eager effect-check aggregate initializer lowers to IR"
        );
    });
    let scratch = ScratchDir::new("initeagercheck");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfiniteagercheck(void)");
    let say = init
        .find("__cl_tmp0 = cl_impl_anfiniteagercheck_say(1);")
        .expect("the earlier effect is pinned");
    let check = init
        .find("cl_trap(\"E11211\", \"index out of range\")")
        .expect("the later bounds check is emitted");
    assert!(say < check, "the effect must run before the check:\n{init}");
}

/// Pointer-member reads and updates through a raw-pointer call lower through
/// the IR initializer path and evaluate the pointer expression once.
#[test]
fn should_lower_pointer_member_and_update_module_initializers_to_ir() {
    let source = r#"module impl.anfinitptrreview;
struct G { a: i32; }
let g: G = G { a: 1 };
func getp(): raw G { return unsafe &g; }
let r: i32 = unsafe getp().a;
let w: i32 = unsafe (*getp()).a++;
func main(): i32 { return r + w - 2; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitptrreview"),
            "the pointer-member initializers lower to an IR function"
        );
    });
    let scratch = ScratchDir::new("initptrreview");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitptrreview(void)");
    assert!(init.contains("__cl_tmp0 = cl_impl_anfinitptrreview_getp();"), "{init}");
    assert!(init.contains("cl_impl_anfinitptrreview_r = __cl_tmp0->a;"), "{init}");
    assert!(init.contains("*(&((*(__cl_tmp1)).a)) = (i32)((u32)__cl_tmp2 + (u32)1);"), "{init}");
}

/// Nested owned-call arguments to a func-typed global and owned-call dot
/// receivers lower through the IR initializer path with their temporaries
/// released.
#[test]
fn should_lower_nested_owned_argument_and_owned_dot_receiver_to_ir() {
    let source = r#"module impl.anfinitnestedowned;
import { String, stringOf } from std.text;
func adopt(take s: String): String { return s; }
func size(s: String): i32 { return i32(len(s)); }
let f: func(String): i32 = size;
let x: i32 = f(adopt(stringOf("a")));
let y: i32 = stringOf("bb").size();
func main(): i32 { return x + y - 3; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        assert!(
            ownership
                .initializer_functions
                .contains_key("impl.anfinitnestedowned"),
            "the nested owned-argument initializers lower to an IR function"
        );
    });
    let scratch = ScratchDir::new("initnestedowned");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfinitnestedowned(void)");
    assert!(init.contains("cl_impl_anfinitnestedowned_f("), "{init}");
    assert!(init.contains("cl_impl_anfinitnestedowned_size("), "{init}");
    assert!(init.contains("FreeString("), "{init}");
}

/// `panic` lowers to an ordinary call with pure pointer and length arguments;
/// the string-accessor and C-length calls are bound to their own statements
/// so no call is nested in a call argument.
#[test]
fn should_lower_panic_to_a_normal_call_with_pure_pointer_and_length_arguments() {
    let source = r#"module impl.anfpanic;
import { String, stringOf } from std.text;
func pass(s: cstring): cstring { return s; }
func lit(): i32 { panic("boom"); return 0; }
func own(): i32 { panic(stringOf("x")); return 0; }
func cstr(): i32 { panic(pass("z")); return 0; }
func main(): i32 { return 0; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let calls_of = |function: &clc::ir::Function| -> (usize, usize, bool) {
            let mut panics = 0usize;
            let mut nested = 0usize;
            let mut has_length = false;
            for block in &function.blocks {
                for instr in &block.statements {
                    match &instr.statement {
                        clc::ir::Statement::Call { callee, args, receiver, .. } if callee == "panic" => {
                            panics += 1;
                            assert!(receiver.is_none(), "panic is a free call");
                            assert_eq!(args.len(), 2, "panic takes pointer and length");
                            for arg in args {
                                if has_effect(arg) {
                                    nested += 1;
                                }
                            }
                        }
                        clc::ir::Statement::Assign { value, .. } => {
                            if let ValueKind::Call { callee, .. } = &value.kind {
                                if callee == "$cl_runtime__cl_string_len" || callee == "$cl_runtime__cl_cstring_len" {
                                    has_length = true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            (panics, nested, has_length)
        };
        let lit = ownership.functions.iter().find(|f| f.name == "lit").expect("lit lowered");
        assert_eq!(calls_of(lit), (1, 0, false), "literal panic needs no length helper");
        let own = ownership.functions.iter().find(|f| f.name == "own").expect("own lowered");
        assert_eq!(calls_of(own), (1, 0, true), "owned String panic binds its length call");
        let cstr = ownership.functions.iter().find(|f| f.name == "cstr").expect("cstr lowered");
        assert_eq!(calls_of(cstr), (1, 0, true), "cstring panic binds its length call");
    });
}

/// A template placeholder's runtime checks are emitted in a loop condition,
/// even when the template result is bound to an evaluation owner.
#[test]
fn should_keep_template_placeholder_checks_in_loop_conditions() {
    let source = r#"module impl.anflooptemplatecheck;
func main(): i32 {
    let xs: i32[2] = [1, 2];
    let i: usize = 5;
    let z: i32 = 0;
    let n: i32 = 0;
    while (len($"x{xs[i]}") > 0 && n < 1) { n = n + 1; }
    while (len($"{10 / z}") > 0 && n < 2) { n = n + 1; }
    return n;
}
"#;
    let scratch = ScratchDir::new("looptemplatecheck");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anflooptemplatecheck_main(void)");
    assert_eq!(main.matches("cl_trap(\"E11211\"").count(), 1, "{main}");
    assert_eq!(main.matches("cl_trap(\"E11210\"").count(), 1, "{main}");
}

/// A generic `panic` keeps one message operand in the shared graph; each
/// concrete instance plans how its pointer and length are read.
#[test]
fn should_plan_generic_panic_message_forms_per_instance() {
    let source = r#"module impl.anfpanicplan;
import { String, stringOf } from std.text;
func stop<T>(message: T): void { panic(message); }
func main(): i32 {
    stop("boom");
    stop(stringOf("boom"));
    return 0;
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut forms = Vec::new();
        for (index, body) in program.bodies().iter().enumerate() {
            if !matches!(body.origin(), clc::ir::concrete::Origin::Instance { name, .. } if name == "stop") {
                continue;
            }
            let graph = &ownership.functions[body.function()];
            let (block, statement) = graph
                .blocks
                .iter()
                .enumerate()
                .find_map(|(block, block_data)| {
                    block_data
                        .statements
                        .iter()
                        .enumerate()
                        .find_map(|(statement, instr)| match &instr.statement {
                            clc::ir::Statement::Call { callee, args, receiver, .. }
                                if callee == "panic" && receiver.is_none() && args.len() == 1 =>
                            {
                                Some((block, statement))
                            }
                            _ => None,
                        })
                })
                .expect("the generic body calls panic with one message operand");
            let site = clc::ir::concrete::OperandSite {
                block,
                position: clc::ir::concrete::Position::Statement(statement),
                path: Vec::new(),
            };
            forms.push(
                plan.bodies()[index]
                    .panic_form(&site)
                    .expect("the instance plans its panic message form"),
            );
        }
        assert_eq!(forms.len(), 2, "one body per concrete instance");
        assert!(forms.contains(&clc::ir::actions::PanicForm::Str), "{forms:?}");
        assert!(forms.contains(&clc::ir::actions::PanicForm::String), "{forms:?}");
    });
}

/// Capturing lambda sites plan their signature, captures, capture modes and
/// source span for the backend's environment and call rendering.
#[test]
fn should_plan_capturing_closure_sites_and_captures() {
    let source = r#"module impl.anfclosureplan;
ffi lib { func apply(borrow cb: func(i32): i32, value: i32): i32; }
func demo(): i32 {
    let n: i32 = 1;
    return apply([n] (x: i32) => x + n, 1);
}
func main(): i32 { return demo() - 2; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        assert_eq!(ownership.hook_wrappers.len(), 1);
        let site = ownership.hook_wrappers[0].callbacks[0].closure.id;
        let closure = plan.closure(site).expect("the capturing lambda site is planned");
        assert_eq!(closure.id, site);
        assert_eq!(closure.params, vec![clc::types::Ty::i32_ty()]);
        assert_eq!(closure.returns, clc::types::Ty::i32_ty());
        assert_eq!(closure.captures.len(), 1);
        assert_eq!(closure.captures[0].name, "n");
        assert_eq!(closure.captures[0].ty, clc::types::Ty::i32_ty());
        assert_eq!(closure.captures[0].mode, clc::ir::actions::CaptureKind::Copy);
        assert!(closure.span.is_some(), "the lambda source span is planned");
        assert_eq!(
            plan.for_backend().closure(site).map(|closure| closure.id),
            Some(site),
            "the backend view exposes the planned closure"
        );
    });
}

/// Call forms and closure C names are planned per concrete body for named,
/// function-pointer, closure-parameter, and closure-literal calls.
#[test]
fn should_plan_call_forms_and_closure_symbols() {
    let source = r#"module impl.anfcallform;
func addOne(x: i32): i32 { return x + 1; }
func apply<T, F: func(T): T>(x: T, f: F): T { return f(x); }
func outer<T>(x: T): T { return apply(x, [x] (y: T) => y); }
func main(): i32 {
    let f: func(i32): i32 = addOne;
    let a: i32 = ((y: i32) => y + 1)(1);
    let b: i32 = f(2);
    let c: i32 = outer<i32>(3);
    addOne(c);
    return a + b + c - 9;
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut named = 0usize;
        let mut func_value = 0usize;
        let mut closure_param = 0usize;
        let mut closure_literal = 0usize;
        let mut closure_symbols = 0usize;
        let mut capturing_form = false;
        for (concrete_body, body_plan) in program.bodies().iter().zip(plan.bodies()) {
            let graph = &ownership.functions[concrete_body.function()];
            for (block_id, block) in graph.blocks.iter().enumerate() {
                for (index, instr) in block.statements.iter().enumerate() {
                    if let clc::ir::Statement::Call { .. } = &instr.statement {
                        let site = clc::ir::concrete::OperandSite {
                            block: block_id,
                            position: clc::ir::concrete::Position::Statement(index),
                            path: Vec::new(),
                        };
                        assert!(
                            body_plan.call_form(&site).is_some(),
                            "the call statement at {site:?} has no planned form"
                        );
                    }
                }
            }
            clc::ir::concrete::for_each_operand(graph, |site, value| {
                if let ValueKind::Call { callee, args, .. } = &value.kind {
                    if callee == "$cl_closure__" || callee == "$cl_closure_call__" || callee.starts_with("$cl_closure__") {
                        let is_value = callee.starts_with("$cl_closure__") && callee != "$cl_closure_call__";
                        if is_value {
                            let form = body_plan
                                .closure_form(site)
                                .expect("the closure value has a planned form");
                            assert_eq!(format!("$cl_closure__{}", form.lambda.site), *callee, "{form:?}");
                            assert!(
                                form.lambda.instance.is_none() || form.lambda.instance.as_deref() == concrete_body.key(),
                                "{form:?}"
                            );
                            assert!(!form.params.is_empty(), "the closure parameter types are planned");
                            capturing_form |= !args.is_empty();
                            closure_symbols += 1;
                        } else if let Some(form) = body_plan.call_form(site) {
                            match form {
                                clc::ir::actions::CallForm::ClosureLiteral => closure_literal += 1,
                                clc::ir::actions::CallForm::ClosureValue => {}
                                _ => panic!("a closure call has a closure form"),
                            }
                        }
                        return;
                    }
                }
                if matches!(value.kind, ValueKind::Call { .. }) {
                    match body_plan.call_form(site) {
                        Some(clc::ir::actions::CallForm::Named) => named += 1,
                        Some(clc::ir::actions::CallForm::FuncValue) => func_value += 1,
                        Some(clc::ir::actions::CallForm::ClosureParam) => closure_param += 1,
                        Some(clc::ir::actions::CallForm::ClosureLiteral) => closure_literal += 1,
                        Some(clc::ir::actions::CallForm::ClosureValue) => {}
                        None => panic!("the call at {site:?} has no planned form"),
                    }
                }
            });
        }
        assert!(named > 0, "named calls are planned");
        assert!(func_value > 0, "func-pointer calls are planned");
        assert!(closure_param > 0, "closure-parameter calls are planned");
        assert!(closure_literal > 0, "closure-literal calls are planned");
        assert!(closure_symbols > 0, "closure symbols are planned");
        assert!(capturing_form, "a capturing closure plans its environment type");
    });
}

/// Planned synchronous hook wrappers carry the wrapper, callback and closure
/// facts the backend emits without reading ownership records.
#[test]
fn should_plan_synchronous_hook_wrappers_and_callbacks() {
    let source = r#"module impl.anfhookplan;
ffi lib { func apply(borrow cb: func(i32): i32, value: i32): i32; }
func demo(): i32 {
    let n: i32 = 1;
    return apply([n] (x: i32) => x + n, 1);
}
func main(): i32 { return demo() - 2; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        assert_eq!(ownership.hook_wrappers.len(), 1, "one capturing hook wrapper");
        let wrapper = &ownership.hook_wrappers[0];
        assert_eq!(plan.hooks().len(), 1, "the plan carries the hook wrapper");
        let hook = &plan.hooks()[0];
        assert_eq!(format!("$cl_hookwrap__{}", hook.id), wrapper.name);
        assert_eq!(hook.callee, wrapper.callee);
        assert_eq!(hook.params, wrapper.params);
        assert_eq!(hook.modes, wrapper.modes);
        assert_eq!(hook.returns, wrapper.returns);
        assert_eq!(hook.callbacks.len(), 1);
        assert_eq!(hook.callbacks[0].arg, wrapper.callbacks[0].arg);
        assert_eq!(hook.callbacks[0].hook_id, wrapper.callbacks[0].hook_id);
        assert_eq!(hook.callbacks[0].closure, wrapper.callbacks[0].closure);
        assert_eq!(
            plan.for_backend().hooks().len(),
            1,
            "the backend view exposes the planned hooks"
        );
    });
}

/// IR initializer move facts stay attached to the binding whose expression
/// spans the move, including branch-local and post-store moves.
#[test]
fn should_attach_span_matched_initializer_move_facts() {
    let source = r#"module impl.anfinitmovefacts2;
import { String, stringOf } from std.text;
struct Box { v: String; }
func mkBox(): Box { return Box { v: stringOf("x") }; }
func consume(take xs: String): i32 { return i32(len(xs)); }
let c: bool = true;
let g: str = mkBox().v;
let h: i32 = consume(c ? stringOf("a") : stringOf("bb"));
func main(): i32 { return i32(len(g)) + h - 3; }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let find = |global: &str| {
            plan.initializers()
                .iter()
                .find(|plan| plan.module == "impl.anfinitmovefacts2" && plan.global == global)
                .expect("the initializer plan exists")
        };
        let g = find("g");
        assert!(
            g.moves().next().is_some(),
            "the post-store member move stays attached to g"
        );
        let h = find("h");
        assert!(
            h.moves().next().is_some(),
            "the branch-local take moves stay attached to h"
        );
        for fact in g.moves().chain(h.moves()) {
            assert_eq!(find(if fact.slot.as_ref().is_some_and(|slot| slot.global == "g") { "g" } else { "h" }).move_at(fact.occurrence, fact.slot.as_ref()), Some(fact));
        }
    });
}

/// An eagerly evaluated value-position update lowers to explicit read,
/// arithmetic and store statements, leaving no update operator in the IR.
#[test]
fn should_lower_eager_value_updates_to_explicit_statements() {
    let source = r#"module impl.anfupdate;
func bump(): i32 {
    let i: i32 = 0;
    let old: i32 = i++;
    let fresh: i32 = ++i;
    return old + fresh + i;
}
func guarded(c: bool): i32 {
    let i: i32 = 0;
    let r: bool = c && i++ > 0;
    return r ? i : 0;
}
func looped(): i32 {
    let n: i32 = 0;
    let count: i32 = 0;
    while (n++ < 3) { count = count + 1; }
    return count;
}
func main(): i32 { return bump() + guarded(true) + looped(); }
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: "main.clo".to_owned(),
                text: source.to_owned(),
            }],
            Mode::Full,
            true,
        );
        let (_, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let bump = ownership
            .functions
            .iter()
            .find(|function| function.name == "bump")
            .expect("the bump body");
        let mut update_nodes = 0usize;
        let mut binary_stores = 0usize;
        let mut reads = 0usize;
        for block in &bump.blocks {
            for instr in &block.statements {
                if let clc::ir::Statement::Assign { target, value } = &instr.statement {
                    if matches!(&value.kind, ValueKind::Unary { op, .. } if op.is_update()) {
                        update_nodes += 1;
                    }
                    if matches!(
                        *target,
                        clc::ir::Place { base: clc::ir::PlaceBase::Temp(_), .. }
                    ) && matches!(&value.kind, ValueKind::Index { .. } | ValueKind::Place(_)) {
                        reads += 1;
                    }
                    if matches!(
                        &value.kind,
                        ValueKind::Binary { op: clc::ast::BinaryOp::Add | clc::ast::BinaryOp::Sub, .. }
                    ) {
                        binary_stores += 1;
                    }
                }
            }
        }
        assert_eq!(update_nodes, 0, "no update value node remains in the eager body");
        assert!(reads >= 1, "the postfix update reads its old value into a temporary: {reads}");
        assert!(binary_stores >= 2, "the wrapped arithmetic is explicit: {binary_stores}");

        let guarded = ownership
            .functions
            .iter()
            .find(|function| function.name == "guarded")
            .expect("the guarded body");
        let guarded_updates = guarded
            .blocks
            .iter()
            .flat_map(|block| &block.statements)
            .filter(|instr| {
                matches!(
                    &instr.statement,
                    clc::ir::Statement::Assign { value: Value { kind: ValueKind::Unary { op, .. }, .. }, .. }
                        if op.is_update()
                )
            })
            .count();
        assert_eq!(
            guarded_updates, 0,
            "a guarded branch lowers its read-modify-write to statements"
        );
        let looped = ownership
            .functions
            .iter()
            .find(|function| function.name == "looped")
            .expect("the looped body");
        let loop_updates = looped
            .blocks
            .iter()
            .flat_map(|block| &block.statements)
            .filter(|instr| {
                matches!(
                    &instr.statement,
                    clc::ir::Statement::Assign { value: Value { kind: ValueKind::Unary { op, .. }, .. }, .. }
                        if op.is_update()
                )
            })
            .count();
        assert_eq!(
            loop_updates, 0,
            "a loop condition settles its read-modify-write into head statements"
        );
    });
}

/// Nested scalar calls settle into statement temporaries in source order, and
/// a scalar call in a loop condition runs in the structured loop head.
#[test]
fn should_extract_nested_scalar_calls_into_statements() {
    let source = r#"module impl.anfscalar;
func g(n: i32): i32 { return n; }
func f(a: i32, b: i32): i32 { return a + b; }
func main(): i32 {
    let x: i32 = f(g(1) + g(2), g(3));
    let n: i32 = 0;
    while (g(n) < 2) {
        n = n + 1;
    }
    return x + n;
}
"#;
    let scratch = ScratchDir::new("scalareffects");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfscalar_main(void)");
    let lines: Vec<&str> = main
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("#line"))
        .collect();
    let g_calls: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains("_g("))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(g_calls.len(), 4, "every g call runs once: {main}");
    for pair in g_calls.windows(2) {
        assert!(pair[0] < pair[1], "g calls keep source order: {main}");
    }
    assert!(
        lines.iter().all(|line| !line.contains("_f(__cl_tmp0,") || line.contains("__cl_tmp")),
        "the call arguments are stored temporaries: {main}"
    );
    let loop_head = lines
        .iter()
        .position(|line| line.trim() == "while (1) {")
        .expect("the loop keeps its structured form");
    assert!(
        lines[loop_head + 1].contains("=") && lines[loop_head + 1].contains("_g("),
        "the loop condition call stores in the loop head: {main}"
    );
    assert!(
        lines
            .iter()
            .skip(loop_head + 1)
            .take(4)
            .any(|line| line.contains("if (!(")),
        "the loop tests the stored condition: {main}"
    );
}

/// A non-owning view call passed as an argument settles into a statement
/// temporary instead of nesting in the call's argument list.
#[test]
fn should_extract_view_call_arguments_into_statements() {
    let source = r#"module impl.anfviewarg;
import { String, stringOf } from std.text;
func idView(s: String): str { return s; }
func size(v: str): i32 { return i32(len(v)); }
func main(): i32 {
    return size(idView(stringOf("abc"))) - 3;
}
"#;
    let scratch = ScratchDir::new("viewarg");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfviewarg_main(void)");
    assert!(
        main.contains("= cl_impl_anfviewarg_idView("),
        "the view call stores its result in a statement temporary: {main}"
    );
    assert!(
        main.contains("cl_impl_anfviewarg_size(__cl_tmp"),
        "the enclosing call reads the stored view: {main}"
    );
    assert!(
        !main.contains("_size(cl_impl_anfviewarg_idView("),
        "the view call is not nested in the argument list: {main}"
    );
}

/// A returned raw view settles its call operands into statement temporaries
/// before the return.
#[test]
fn should_settle_raw_view_return_operands_into_statements() {
    let source = r#"module impl.anfviewreturn;
import { String, stringOf, bytes } from std.text;
func main(): i32 {
    let s: String = stringOf("ab");
    return i32(len(bytes(s)));
}
"#;
    let scratch = ScratchDir::new("viewreturn");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let bytes = function_body(&c, "ClSlice_u8 cl_std_text_bytes(ClString s)");
    assert!(
        bytes.contains("= cl_string_ptr(s);"),
        "the pointer call stores before the return: {bytes}"
    );
    assert!(
        bytes.contains("= cl_string_len(s);"),
        "the length call stores before the return: {bytes}"
    );
    assert!(
        bytes.contains("return ((ClSlice_u8){ __cl_tmp0, (usize)(__cl_tmp1) });"),
        "the raw view reads the stored operands: {bytes}"
    );
}

/// Returned calls materialize into statement temporaries in both ordinary
/// functions and lifted lambda expression bodies.
#[test]
fn should_materialize_returned_calls_into_statements() {
    let source = r#"module impl.anfreturncall;
func one(): i32 { return 1; }
func invoke(): i32 { return one(); }
func makePair(): i32[2] { return [7, 9]; }
func copyPair(): i32[2] { return makePair(); }
func main(): i32 {
    let f: func(): i32 = () => one();
    return f() + invoke() + copyPair()[0] - 9;
}
"#;
    let scratch = ScratchDir::new("returncall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let fixed = function_body(&c, "static void cl_impl_anfreturncall_copyPair(i32 __cl_ret[2])");
    assert!(
        fixed.contains("__cl_tmp0[2] = {0};") && fixed.contains("memcpy(__cl_ret, &(__cl_tmp0)"),
        "the returned fixed-array call stores through a temporary: {fixed}"
    );
    for signature in [
        "static i32 cl_impl_anfreturncall_invoke(void)",
        "static i32 cl_lambda_0(void)",
    ] {
        let body = function_body(&c, signature);
        assert!(
            body.contains("__cl_tmp0 = cl_impl_anfreturncall_one();"),
            "{signature}: the returned call stores in a temporary: {body}"
        );
        assert!(
            body.contains("return __cl_tmp0;"),
            "{signature}: the return reads the stored call result: {body}"
        );
    }
}

/// Division, condition and slice check operands settle their trap and view
/// operands into pure temporaries, so the forced ANF verifier accepts them.
#[test]
fn should_purify_division_condition_and_slice_check_operands() {
    let sources = [
        r#"module impl.anfdivoperand;
func arr(): i32[2] { return [4, 5]; }
func main(): i32 {
    let xs: i32[2] = arr();
    let q: i32 = xs[0] / 2;
    if (xs[0] % 2 == 0) { return q; }
    return q;
}
"#,
        r#"module impl.anfsliceoperand;
import { String, stringOf, bytes } from std.text;
import { slice } from std.mem;
func takeView(v: u8[]): i32 { return i32(len(v)); }
func main(): i32 {
    let x: String = stringOf("ab");
    return takeView(slice(bytes(x), 0, 1));
}
"#,
        r#"module impl.anfconditionindex;
func main(): i32 {
    let xs: i32[2] = [1, 2];
    if (xs[0] != 0) { return 1; }
    return 0;
}
"#,
    ];
    for (index, source) in sources.iter().enumerate() {
        let scratch = ScratchDir::new(&format!("checkoperands{index}"));
        let source_path = scratch.path().join("main.clo");
        std::fs::write(&source_path, source).expect("write the program");
        let c_path = scratch.path().join("out.c");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
            .args([
                "--profile",
                "host",
                "-o",
                &c_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .output()
            .expect("spawn clc");
        assert!(
            output.status.success(),
            "case {index}: clc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// Returned struct-literal fields settle effect calls into temporaries.
#[test]
fn should_settle_returned_literal_fields_into_temporaries() {
    let source = r#"module impl.anfreturnlit;
struct P { a: i32; b: i32; }
func f(): i32 { return 1; }
func mk(): P { return P { a: f(), b: 2 }; }
func main(): i32 {
    let p: P = mk();
    return p.a - 1;
}
"#;
    let scratch = ScratchDir::new("returnlit");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let body = function_body(&c, "static ClP cl_impl_anfreturnlit_mk(void)");
    assert!(
        body.contains("= cl_impl_anfreturnlit_f();"),
        "the field call stores in a temporary: {body}"
    );
    assert!(
        body.contains("return (ClP){ __cl_tmp0, 2 };"),
        "the returned literal reads stored fields: {body}"
    );
}

/// Returned scalar traps and member bases settle into temporaries, and a
/// returned address-of value stores the whole address expression, not a copy
/// of its target.
#[test]
fn should_purify_returned_scalar_operands_and_member_bases() {
    let source = r#"module impl.anfreturnscalar;
struct S { y: i32; }
func id(s: S): S { return s; }
func pick(xs: i32[4], i: usize): i32 {
    return xs[i] + xs[0] / 2;
}
func field(): i32 {
    return id(S { y: 3 }).y;
}
func narrow(x: f64): i32 {
    return i32(x);
}
func main(): i32 {
    return pick([4, 2, 6, 8], 1) + field() + narrow(1.0) - 8;
}
"#;
    let scratch = ScratchDir::new("returnscalar");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let pick = function_body(
        &c,
        "static i32 cl_impl_anfreturnscalar_pick(i32 xs[4], usize i)",
    );
    assert!(pick.contains("__cl_tmp0 = xs[0];"), "the returned index stores: {pick}");
    assert!(pick.contains("__cl_tmp1 = xs[i];"), "the returned index stores: {pick}");
    assert!(
        pick.contains("__cl_tmp2 = (__cl_tmp0 / 2);"),
        "the returned division stores: {pick}"
    );
    assert!(
        pick.contains("return (i32)((u32)__cl_tmp1 + (u32)__cl_tmp2);"),
        "the return reads stored operands: {pick}"
    );
    let field = function_body(&c, "static i32 cl_impl_anfreturnscalar_field(void)");
    assert!(
        field.contains("__cl_tmp0 = cl_impl_anfreturnscalar_id((ClS){ 3 });"),
        "the member base call stores: {field}"
    );
    assert!(
        field.contains("return __cl_tmp0.y;"),
        "the return reads the stored base's field: {field}"
    );
    let narrow = function_body(&c, "static i32 cl_impl_anfreturnscalar_narrow(double x)");
    assert!(
        narrow.contains("__cl_tmp0 = (i32)(x);") && narrow.contains("return __cl_tmp0;"),
        "the returned float-to-integer cast stores: {narrow}"
    );

    let address = r#"module impl.anfreturnaddr;
let cell: i32[1] = [0];
func spot(): raw i32 {
    return unsafe raw i32(&cell[0]);
}
func main(): i32 { return 0; }
"#;
    let address_path = scratch.path().join("address.clo");
    std::fs::write(&address_path, address).expect("write the address program");
    let address_c = scratch.path().join("address.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &address_c.display().to_string(),
            &address_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "address clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&address_c).expect("read emitted address C");
    let spot = function_body(&c, "static i32 * cl_impl_anfreturnaddr_spot(void)");
    assert!(
        spot.contains("__cl_tmp0 = &(cl_impl_anfreturnaddr_cell[0]);"),
        "the whole address expression stores: {spot}"
    );
    assert!(
        spot.contains("return (i32 *)(__cl_tmp0);"),
        "the return reads the stored pointer: {spot}"
    );
}

/// Top-level effect and float-cast conditions settle into temporaries before
/// the branch or switch decides on them.
#[test]
fn should_purify_branch_condition_calls_and_casts() {
    let source = r#"module impl.anfcondcall;
func flag(): bool { return true; }
func pick(): i32 { return 2; }
func main(): i32 {
    let x: f64 = 1.0;
    if (flag()) { return 1; }
    if (i32(x) != 0) {
        switch (pick()) {
            case 2: return 2;
            default: return 0;
        }
    }
    return 0;
}
"#;
    let scratch = ScratchDir::new("condcall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfcondcall_main(void)");
    assert!(
        main.contains("__cl_tmp0 = cl_impl_anfcondcall_flag();")
            && main.contains("if (__cl_tmp0) {"),
        "the call condition stores before the branch: {main}"
    );
    assert!(
        main.contains("__cl_tmp1 = (i32)(x);")
            && main.contains("if ((__cl_tmp1 != 0)) {"),
        "the cast condition stores before the branch: {main}"
    );
    assert!(
        main.contains("__cl_tmp2 = cl_impl_anfcondcall_pick();")
            && main.contains("switch (__cl_tmp2)"),
        "the switch scrutinee stores before the switch: {main}"
    );
}

/// Lazy conditional and short-circuit values in pure-required positions split
/// their owner-free trapping arms into explicit branch blocks while keeping
/// lazy evaluation and structured loops.
#[test]
fn should_split_lazy_trapping_return_and_condition_branches() {
    let source = r#"module impl.anflazybranch;
let xs: i32[2] = [1, 2];
func pick(c: bool): i32 { return c ? xs[0] : 0; }
func both(c: bool): bool { return c && xs[0] == 1; }
func main(): i32 {
    let c: bool = true;
    let i: i32 = 0;
    if (c && xs[1] == 2) { i = i + 1; }
    while (c && xs[0] == 1) {
        i = i + 10;
        break;
    }
    return pick(true) + i + (both(true) ? 1 : 0) - 12;
}
"#;
    let scratch = ScratchDir::new("lazybranch");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let pick = function_body(&c, "static i32 cl_impl_anflazybranch_pick(bool c)");
    assert!(
        pick.contains("__cl_tmp2 = cl_impl_anflazybranch_xs[0];")
            && pick.contains("if (__cl_tmp0) {")
            && pick.contains("} else {"),
        "the returned conditional splits per arm: {pick}"
    );
    let both = function_body(&c, "static bool cl_impl_anflazybranch_both(bool c)");
    assert!(
        both.contains("__cl_tmp2 = cl_impl_anflazybranch_xs[0];")
            && both.contains("__cl_tmp1 = (__cl_tmp2 == 1);"),
        "the returned short-circuit splits its right operand: {both}"
    );
    let main = function_body(&c, "static i32 cl_impl_anflazybranch_main(void)");
    assert!(
        main.contains("__cl_tmp2 = cl_impl_anflazybranch_xs[1];")
            && main.contains("__cl_tmp1 = (__cl_tmp2 == 2);"),
        "the if condition splits its lazy right operand: {main}"
    );
    assert!(
        main.contains("while (1) {")
            && main.contains("__cl_tmp4 = c;")
            && main.contains("if (__cl_tmp4) {")
            && main.contains("__cl_tmp3 = (cl_impl_anflazybranch_xs[0] == 1);")
            && main.contains("if (!(__cl_tmp3)) break;"),
        "the while condition keeps a structured loop around its split condition: {main}"
    );
}

/// Scalar call elements of eager fixed-array literals settle into statement
/// temporaries in source order before the element stores.
#[test]
fn should_settle_scalar_array_literal_call_elements() {
    let source = r#"module impl.anflitcall;
func f(n: i32): i32 { return n; }
func main(): i32 {
    let xs: i32[2] = [f(1), f(2)];
    let rows: i32[2][2] = [[f(3), f(4)], [f(5), f(6)]];
    return xs[0] - 1;
}
"#;
    let scratch = ScratchDir::new("litcall");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anflitcall_main(void)");
    let ordered = [
        "__cl_tmp0 = cl_impl_anflitcall_f(1);",
        "__cl_tmp1 = cl_impl_anflitcall_f(2);",
        "xs[0] = __cl_tmp0;",
        "xs[1] = __cl_tmp1;",
        "__cl_tmp2 = cl_impl_anflitcall_f(3);",
        "__cl_tmp5 = cl_impl_anflitcall_f(6);",
        "rows[0][0] = __cl_tmp2;",
        "rows[1][1] = __cl_tmp5;",
    ];
    let mut at = 0usize;
    for needle in ordered {
        let found = main[at..]
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in order: {main}"));
        at += found + needle.len();
    }
}

/// Owner-free scalar call fields of an eager struct literal settle into
/// source-order temporaries before the literal store.
#[test]
fn should_settle_scalar_struct_literal_call_fields() {
    let source = r#"module impl.anflitstruct;
struct P { a: i32; b: i32; }
func f(n: i32): i32 { return n; }
func main(): i32 {
    let p: P = P { a: f(1), b: f(2) };
    let q: P = P { b: f(3), a: f(4) };
    return p.a + q.b - 4;
}
"#;
    let scratch = ScratchDir::new("litstruct");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anflitstruct_main(void)");
    let ordered = [
        "__cl_tmp0 = cl_impl_anflitstruct_f(1);",
        "__cl_tmp1 = cl_impl_anflitstruct_f(2);",
        "p = (ClP){ __cl_tmp0, __cl_tmp1 };",
        "__cl_tmp2 = cl_impl_anflitstruct_f(3);",
        "__cl_tmp3 = cl_impl_anflitstruct_f(4);",
        "q.b = __cl_tmp2;",
        "q.a = __cl_tmp3;",
    ];
    let mut at = 0usize;
    for needle in ordered {
        let found = main[at..]
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in order: {main}"));
        at += found + needle.len();
    }
}

/// Lazy condition calls whose arguments are owned places, structural `len`
/// operands that call a view-returning function, nested fixed-array index
/// checks and trap-bearing index expressions all lower to pure operands and
/// explicit branch CFG.
#[test]
fn should_purify_condition_lazy_calls_nested_rows_and_len_operands() {
    let source = r#"module impl.anfexampleshapes;
import { String, stringOf, bytes } from std.text;
struct Row { xs: i32[2]; }
let calls: i32 = 0;
func flag(x: i32): bool { calls = calls + 1; return x > 0; }
func textLen(): usize { let s: String = stringOf("abc"); return len(bytes(s)); }
func cond(r: Row, c: bool): bool { return c && flag(r.xs[0]) || flag(r.xs[1]); }
func nested(): i32 { let rows: i32[2][2] = [[1, 2], [3, 4]]; return rows[0][0]; }
func indexed(xs: i32[8], angle: i32): i32 { return xs[usize((angle + 4) % 8)]; }
func main(): i32 {
    let r: Row = Row { xs: [1, 2] };
    let xs: i32[8] = [1, 2, 3, 4, 5, 6, 7, 8];
    return (cond(r, true) ? 1 : 0) + nested() + indexed(xs, 1) + i32(textLen()) - 10;
}
"#;
    let scratch = ScratchDir::new("exampleshapes");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let cond = function_body(
        &c,
        "static bool cl_impl_anfexampleshapes_cond(ClRow r, bool c)",
    );
    let first = cond.find("__cl_tmp0 = c;").expect("the condition is stored");
    let first_call = cond
        .find("__cl_tmp1 = cl_impl_anfexampleshapes_flag(r.xs[0]);")
        .expect("the first guarded call reads the indexed element in place");
    let second_call = cond
        .find("__cl_tmp2 = cl_impl_anfexampleshapes_flag(r.xs[1]);")
        .expect("the second guarded call reads the indexed element in place");
    assert!(
        first < first_call && first_call < second_call,
        "the lazy condition calls split into ordered branches: {cond}"
    );
    let text_len = function_body(&c, "static usize cl_impl_anfexampleshapes_textLen(void)");
    assert!(
        text_len.contains("__cl_tmp0 = cl_std_text_bytes(s);")
            && text_len.contains("__cl_ret = (__cl_tmp0).len;"),
        "the len view call settles in a temporary: {text_len}"
    );
    let nested = function_body(&c, "static i32 cl_impl_anfexampleshapes_nested(void)");
    assert!(
        nested.contains("__cl_tmp0 = rows[0][0];"),
        "the nested fixed-array read settles into a temporary: {nested}"
    );
    let indexed = function_body(
        &c,
        "static i32 cl_impl_anfexampleshapes_indexed(i32 xs[8], i32 angle)",
    );
    assert!(
        indexed.contains("__cl_tmp0 = (usize)(((i32)((u32)angle + (u32)4) % 8));")
            && indexed.contains("if (((usize)(__cl_tmp0) >= (usize)(8))) cl_trap(\"E11211\", \"index out of range\");")
            && indexed.contains("__cl_tmp1 = xs[__cl_tmp0];"),
        "the trap-bearing index settles before its bounds check: {indexed}"
    );
}

/// Owned call elements of an eager owning array literal settle into adopted
/// temporaries before the element stores; view-array literals keep their
/// existing rejection and conversion paths.
#[test]
fn should_settle_owning_array_literal_calls_into_adopted_temporaries() {
    let source = r#"module impl.anfownedarr;
import { String, stringOf } from std.text;
func main(): i32 {
    let xs: String[2] = [stringOf("a"), stringOf("bb")];
    return i32(len(xs[1])) - 2;
}
"#;
    let scratch = ScratchDir::new("ownedarr");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfownedarr_main(void)");
    let ordered = [
        "__cl_tmp0 = cl_std_text_stringOf(cl_str(\"a\"));",
        "__cl_tmp1 = cl_std_text_stringOf(cl_str(\"bb\"));",
        "xs[0] = __cl_tmp0;",
        "__cl_tmp0 = NULL;",
        "xs[1] = __cl_tmp1;",
        "__cl_tmp1 = NULL;",
    ];
    let mut at = 0usize;
    for needle in ordered {
        let found = main[at..]
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in order: {main}"));
        at += found + needle.len();
    }
}

/// Returned generic field materializations settle into adopting statements,
/// and a discarded immediate closure call and a closure value are accepted as
/// statement-level call/closure forms by the forced ANF verifier.
#[test]
fn should_lower_generic_return_fields_and_closure_calls_under_forced_anf() {
    let sources = [
        r#"module impl.anfgenericswap;
struct P<T> { x: T; y: T; }
func swap<T>(p: P<T>): P<T> { return P<T> { x: p.y, y: p.x }; }
func main(): i32 {
    let p: P<i32> = swap(P<i32> { x: 1, y: 2 });
    return p.x - 2;
}
"#,
        r#"module impl.anfclosurecall;
func apply(f: func(i32): i32, v: i32): i32 { return f(v); }
func main(): i32 {
    let f: func(i32): i32 = (x: i32) => x * 2 + 1;
    let counter: i32 = 1;
    ([borrow counter] (n: i32) => { counter = counter + n; })(2);
    return apply(f, 1) + counter - 7;
}
"#,
    ];
    for (index, source) in sources.iter().enumerate() {
        let scratch = ScratchDir::new(&format!("genericswap{index}"));
        let source_path = scratch.path().join("main.clo");
        std::fs::write(&source_path, source).expect("write the program");
        let c_path = scratch.path().join("out.c");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
            .args([
                "--profile",
                "host",
                "-o",
                &c_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .output()
            .expect("spawn clc");
        assert!(
            output.status.success(),
            "case {index}: clc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}


/// A constant float-expression divisor whose cast truncates to zero emits
/// the typed zero placeholder after the float-range check, with no C division
/// by the constant zero.
#[test]
fn should_emit_a_typed_zero_placeholder_for_a_constant_float_divisor() {
    let source = r#"module impl.anfzerodiv;
func main(): i32 {
    let x: i32 = 7;
    let q: i32 = x / i32(f32(1 / 2 + 1 / 2));
    return q;
}
"#;
    let scratch = ScratchDir::new("zerodiv");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfzerodiv_main(void)");
    assert!(
        main.contains("if (1) cl_trap(\"E11210\", \"integer division by zero\");"),
        "the constant-zero divisor keeps the E11210 trap: {main}"
    );
    assert!(
        main.contains("q = ((void)(x), (i32)0);"),
        "the division lowers to the typed zero placeholder: {main}"
    );
    assert!(
        !main.contains("q = (x /"),
        "the C must not divide by the constant-zero expression: {main}"
    );
}

/// An owned element read passed to a read-only call parameter inside a
/// guarded branch stays an indexed read after its bounds check instead of
/// moving the element into a temporary.
#[test]
fn should_keep_an_owned_element_read_in_place_in_a_guarded_call_argument() {
    let source = r#"module impl.anfguardlend;
import { String, stringOf } from std.text;
func useS(s: String, n: i32): i32 { return n; }
func next(): i32 { return 1; }
func main(): i32 {
    let ss: String[2] = [stringOf("a"), stringOf("b")];
    let i: i32 = 1;
    let c: bool = true;
    let r: i32 = c ? useS(ss[i], next()) : 0;
    return r;
}
"#;
    let scratch = ScratchDir::new("guardlend");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfguardlend_main(void)");
    assert!(
        main.contains("if ((__cl_tmp2 < 0) || ((usize)(__cl_tmp2) >= (usize)(2))) cl_trap(\"E11211\", \"index out of range\");"),
        "the bounds check stays before the guarded call: {main}"
    );
    assert!(
        main.contains("cl_impl_anfguardlend_useS(ss[__cl_tmp2], __cl_tmp"),
        "the guarded call reads the owned element in place: {main}"
    );
    assert!(
        !main.contains("!= &(ss["),
        "the owned element read is not moved into a temporary: {main}"
    );
}

/// Non-finite constant float casts keep the expression form so strict C never
/// spells `inf.0` or `NaN.0` and the runtime float-range guard reports E11212.
#[test]
fn should_keep_non_finite_float_casts_in_expression_form() {
    let source = r#"module impl.anfnonfinite;
func main(): i32 {
    let a: i32 = i32(1.0 / 0.0);
    let b: i32 = i32(0.0 / 0.0);
    let c: i32 = i32(-1.0 / 0.0);
    return a + b + c;
}
"#;
    let scratch = ScratchDir::new("nonfinite");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfnonfinite_main(void)");
    assert!(
        main.contains("(1.0 / 0.0)") && main.contains("(0.0 / 0.0)"),
        "the non-finite float expressions stay in expression form: {main}"
    );
    assert!(
        !main.contains("inf.0") && !main.contains("NaN.0"),
        "non-finite literals are never spelled as invalid C: {main}"
    );
    let object = scratch.path().join("out.o");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-c",
            &c_path.display().to_string(),
            "-o",
            &object.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(
        built.status.success(),
        "strict C build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
}

/// Module-initializer view stores retain every backing owner the selected view
/// borrows, including a view array with pinned earlier elements, a run-time
/// indexed field, and a conditional root.
#[test]
fn should_retain_module_view_backings_for_pinned_elements_and_runtime_indices() {
    let source = r#"module impl.anfviewretain;
import { String, stringOf } from std.text;
struct Wrap { name: String; cells: str[2]; }
func idx(): usize { return 1; }
let flag: bool = false;
let views: str[2] = [
    Wrap { name: stringOf("owned1"), cells: [stringOf("A"), stringOf("B")] }.cells[0],
    Wrap { name: stringOf("owned2"), cells: [stringOf("C"), stringOf("D")] }.cells[0]
];
let runtime: str = Wrap { name: stringOf("owned3"), cells: [stringOf("E"), stringOf("F")] }.cells[idx()];
let chosen: str = (flag
    ? Wrap { name: stringOf("owned4"), cells: [stringOf("G"), stringOf("H")] }
    : Wrap { name: stringOf("owned5"), cells: [stringOf("I"), stringOf("J")] }).cells[idx()];
func main(): i32 {
    return i32(views[0][0]) - 65 + i32(views[1][0]) - 67
        + i32(runtime[0]) - 70 + i32(chosen[0]) - 74;
}
"#;
    let scratch = ScratchDir::new("viewretain");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(
        built.status.success(),
        "strict C build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert!(ran.status.success(), "the retained views must stay readable: {ran:?}");
    assert_eq!(ran.status.code(), Some(0), "the view bytes stay intact");
}

/// A discarded conditional reads a place arm without emptying it while the
/// fresh arm's owning temporary still releases after the branch.
#[test]
fn should_discard_a_conditional_place_arm_as_a_read() {
    let source = r#"module impl.anfconddiscard;
import { String, stringOf } from std.text;
func make1(): String { return stringOf("m1"); }
func main(): i32 {
    let ok: bool = true;
    let t: String = stringOf("t");
    ok ? make1() : t;
    return i32(len(t)) - 1;
}
"#;
    let scratch = ScratchDir::new("conddiscard");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfconddiscard_main(void)");
    let tail = main
        .split_once("if (ok) {")
        .map(|(_, rest)| rest)
        .unwrap_or_else(|| panic!("the discard branches on ok: {main}"));
    let else_arm = tail
        .split_once("} else {")
        .map(|(_, rest)| rest)
        .unwrap_or_else(|| panic!("the discard has an else arm: {main}"));
    let else_end = else_arm
        .find("\n    }")
        .map(|offset| &else_arm[..offset])
        .unwrap_or(else_arm);
    assert!(
        tail[..tail.find("} else {").unwrap_or(0)].contains("= cl_impl_anfconddiscard_make1();"),
        "the fresh arm runs in the chosen branch: {main}"
    );
    assert!(
        !else_end.contains("t = NULL;"),
        "the place arm stays a read: {main}"
    );
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(
        built.status.success(),
        "strict C build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0), "the place stays readable");
}

/// A module-level view built through nested reborrow helpers keeps the selected
/// backing alive while an unrelated temporary in the same initializer is
/// released.
#[test]
fn should_retain_a_reborrowed_module_view_backing_and_release_unrelated_temporaries() {
    let source = r#"module impl.anfreborrow;
import { String, stringOf } from std.text;
func asView(s: String): str { return s; }
func size(s: String): usize { return len(s); }
func pick(a: str, n: usize): str { return a; }
let v: str = pick(asView(stringOf("a")), size(stringOf("bb")));
func main(): i32 { return i32(v[0]) - 97; }
"#;
    let scratch = ScratchDir::new("reborrow");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfreborrow(void)");
    let after_store = init
        .split_once("cl_impl_anfreborrow_v = cl_impl_anfreborrow_pick(__cl_tmp0, __cl_tmp1);")
        .map(|(_, rest)| rest)
        .unwrap_or_else(|| panic!("the initializer stores the picked view: {init}"));
    let moved = after_store
        .find("__cl_owned0 = NULL;")
        .unwrap_or_else(|| panic!("the reborrowed backing is retained: {init}"));
    let freed = after_store
        .find("if (__cl_owned1) { FreeString(__cl_owned1); }")
        .unwrap_or_else(|| panic!("the unrelated temporary is released: {init}"));
    assert!(
        moved < freed,
        "the view backing moves out before cleanup frees the unrelated string: {init}"
    );
    let executable = scratch.path().join("out");
    let mut cc = Command::new("cc");
    cc.args([
        "-std=c99",
        "-O0",
        "-g",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-no-pie",
    ]);
    if std::env::var_os("RDC_ASAN").is_some() {
        cc.arg("-fsanitize=address");
    }
    let built = cc
        .args(["-o", &executable.display().to_string(), &c_path.display().to_string()])
        .output()
        .expect("spawn cc");
    assert!(
        built.status.success(),
        "C build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&ran.stderr));
    assert!(
        !String::from_utf8_lossy(&ran.stderr).contains("Sanitizer"),
        "the view backing must stay valid: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// A static module view field beside an unrelated owning temporary does not
/// retain that temporary past the initializer.
#[test]
fn should_release_an_unrelated_initializer_temporary_beside_a_static_view() {
    let source = r#"module impl.anfstaticview;
import { String, stringOf } from std.text;
func size(s: String): usize { return len(s); }
struct Lab { names: str[1]; n: usize; }
let lab: Lab = Lab { names: ["x"], n: size(stringOf("ab")) };
func main(): i32 { return i32(lab.names[0][0]) - 120 + i32(lab.n) - 2; }
"#;
    let scratch = ScratchDir::new("staticview");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let init = function_body(&c, "static void cl_init_impl_anfstaticview(void)");
    let after = init
        .split_once("cl_impl_anfstaticview_lab.n = __cl_tmp0;")
        .map(|(_, rest)| rest)
        .unwrap_or_else(|| panic!("the initializer stores the unrelated length: {init}"));
    assert!(
        after.contains("if (__cl_owned0) { FreeString(__cl_owned0); }"),
        "the unrelated initializer temporary is released: {init}"
    );
    assert!(
        !after.contains("cl_zero(&__cl_owned0)"),
        "the static view keeps no unused scope owner alive: {init}"
    );
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(
        built.status.success(),
        "strict C build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0));
}

/// A pinned owning call in a view-array element binds to a scope owner rather
/// than a non-owning adopting alias, so the view backing stays alive and is
/// released with the scope.
#[test]
fn should_keep_scope_owners_for_pinned_view_array_elements() {
    let source = r#"module impl.anfviewowners;
import { String, stringOf } from std.text;
func main(): i32 {
    let arr: str[2] = [stringOf("aa"), stringOf("bb")];
    return i32(arr[0][0]) - 97 + i32(arr[1][0]) - 98;
}
"#;
    let scratch = ScratchDir::new("viewowners");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let main = function_body(&c, "static i32 cl_impl_anfviewowners_main(void)");
    assert!(
        main.contains("__cl_owned0 = cl_std_text_stringOf(cl_str(\"aa\"));"),
        "the first view element keeps an owning backing: {main}"
    );
    assert!(
        main.contains("__cl_owned1 = cl_std_text_stringOf(cl_str(\"bb\"));"),
        "the second view element keeps an owning backing: {main}"
    );
    assert!(
        !main.contains("__cl_tmp0 = cl_std_text_stringOf(cl_str(\"aa\"));"),
        "the view element is not pinned to a non-owning adopting alias: {main}"
    );
    let executable = scratch.path().join("out");
    let mut cc = Command::new("cc");
    cc.args([
        "-std=c99",
        "-O0",
        "-g",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-no-pie",
    ]);
    if std::env::var_os("RDC_ASAN").is_some() {
        cc.arg("-fsanitize=address");
    }
    let built = cc
        .args(["-o", &executable.display().to_string(), &c_path.display().to_string()])
        .output()
        .expect("spawn cc");
    assert!(
        built.status.success(),
        "C build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0));
    assert!(
        !String::from_utf8_lossy(&ran.stderr).contains("Sanitizer"),
        "the view array backing must stay valid: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// A module whole-array view store retains its fresh backing owners and still
/// releases residual fields; a conditional whole-array view store and a
/// conditional local view store keep their backings alive to scope exit.
#[test]
fn should_keep_whole_array_view_backings_alive_and_release_residuals() {
    let sources = [
        r#"module impl.anfwholeview;
import { String, stringOf } from std.text;
struct W { cells: str[2]; k: String; }
let whole: str[2] = W { cells: [stringOf("P"), stringOf("Q")], k: stringOf("kk") }.cells;
func main(): i32 { return i32(whole[0][0]) - 80 + i32(whole[1][0]) - 81; }
"#,
        r#"module impl.anfcondwholeview;
import { String, stringOf } from std.text;
struct W { cells: str[2]; k: String; }
let flag: bool = true;
let whole: str[2] = flag ? W { cells: [stringOf("P"), stringOf("Q")], k: stringOf("kk") }.cells
                          : W { cells: [stringOf("R"), stringOf("S")], k: stringOf("ll") }.cells;
func main(): i32 { return i32(whole[0][0]) - 80 + i32(whole[1][0]) - 81; }
"#,
        r#"module impl.anflocalcondwholeview;
import { String, stringOf } from std.text;
struct W { cells: str[2]; }
func main(): i32 {
    let flag: bool = true;
    let whole: str[2] = flag ? W { cells: [stringOf("AB"), stringOf("CD")] }.cells
                             : W { cells: [stringOf("EF"), stringOf("GH")] }.cells;
    return i32(whole[0][0]) - 65 + i32(whole[1][0]) - 67;
}
"#,
        r#"module impl.anflocalcondview;
import { String, stringOf } from std.text;
struct W { cells: str[2]; }
func main(): i32 {
    let flag: bool = true;
    let one: str = flag ? W { cells: [stringOf("AB"), stringOf("CD")] }.cells[0]
                        : W { cells: [stringOf("EF"), stringOf("GH")] }.cells[1];
    return i32(one[0]) - 65;
}
"#,
    ];
    for (index, source) in sources.iter().enumerate() {
        let scratch = ScratchDir::new(&format!("wholeview{index}"));
        let source_path = scratch.path().join("main.clo");
        std::fs::write(&source_path, source).expect("write the program");
        let c_path = scratch.path().join("out.c");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .args([
                "--profile",
                "host",
                "-o",
                &c_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .output()
            .expect("spawn clc");
        assert!(
            output.status.success(),
            "case {index}: clc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let c = std::fs::read_to_string(&c_path).expect("read emitted C");
        if index == 0 {
            let tail = c
                .split("memcpy(&(cl_impl_anfwholeview_whole)")
                .nth(1)
                .unwrap_or("");
            assert!(
                tail.contains("__cl_owned0 = NULL;") && tail.contains("__cl_owned1 = NULL;"),
                "case {index}: the fresh view backings stay retained:\n{c}"
            );
        } else if index == 1 {
            let tail = c
                .split("memcpy(&(cl_impl_anfcondwholeview_whole)")
                .nth(1)
                .unwrap_or("");
            assert!(
                tail.contains("__cl_tmp0 = NULL;") && tail.contains("__cl_tmp1 = NULL;"),
                "case {index}: the fresh view backings stay retained:\n{c}"
            );
        } else {
            assert!(
                c.contains("__cl_owned0 = cl_std_text_stringOf("),
                "case {index}: the conditional view backing uses a scope owner:\n{c}"
            );
        }
        let executable = scratch.path().join("out");
        let mut cc = Command::new("cc");
        cc.args([
            "-std=c99",
            "-O0",
            "-g",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-no-pie",
        ]);
        if std::env::var_os("RDC_ASAN").is_some() {
            cc.arg("-fsanitize=address");
        }
        let built = cc
            .args(["-o", &executable.display().to_string(), &c_path.display().to_string()])
            .output()
            .expect("spawn cc");
        assert!(
            built.status.success(),
            "case {index}: C build failed: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let ran = Command::new(&executable).output().expect("run emitted program");
        assert_eq!(
            ran.status.code(),
            Some(0),
            "case {index}: stderr: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert!(
            !String::from_utf8_lossy(&ran.stderr).contains("Sanitizer"),
            "case {index}: the view backing must stay valid: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}

/// A generic float-to-integer cast keeps the E11212 check at its concrete
/// float instance and stays a plain conversion for integer instances.
#[test]
fn should_keep_the_generic_float_cast_range_check() {
    let source = r#"module impl.anfgenericcast;
func toInt<T>(x: T): i32 { return i32(x); }
func main(): i32 {
    let bad: i32 = toInt<f64>(1.0e30);
    return bad;
}
"#;
    let scratch = ScratchDir::new("genericcast");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(
        output.status.success(),
        "clc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-no-pie",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(
        built.status.success(),
        "C build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert!(!ran.status.success(), "the out-of-range cast must trap");
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("E11212"),
        "the out-of-range cast reports E11212: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let good = r#"module impl.anfgenericcastok;
func toInt<T>(x: T): i32 { return i32(x); }
func main(): i32 { return toInt<i32>(7) - 7; }
"#;
    let scratch = ScratchDir::new("genericcastok");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, good).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(output.status.success(), "clc failed: {}", String::from_utf8_lossy(&output.stderr));
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-no-pie",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(built.status.success(), "C build failed: {}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&ran.stderr));
}

/// Conditional values stored through indexed and raw stores keep their arm
/// runtime checks on the evaluated path only.
#[test]
fn should_keep_deferred_checks_in_conditional_indexed_and_raw_stores() {
    let taken = [
        (
            "bounds",
            r#"module impl.anfcondstorebounds;
import { String, stringOf } from std.text;
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [1, 2];
    let out: String[2] = [stringOf("x"), stringOf("y")];
    let c: bool = true;
    let k: usize = 1;
    let i: usize = 5;
    out[k] = c ? f(arr[i]) : stringOf("b");
    return 0;
}
"#,
            "E11211",
        ),
        (
            "division",
            r#"module impl.anfcondstorediv;
import { String, stringOf } from std.text;
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let out: String[2] = [stringOf("x"), stringOf("y")];
    let c: bool = true;
    let k: usize = 1;
    let d: i32 = 0;
    out[k] = c ? f(10 / d) : stringOf("b");
    return 0;
}
"#,
            "E11210",
        ),
        (
            "raw",
            r#"module impl.anfcondstoreraw;
import { String, stringOf } from std.text;
struct S { out: String[2]; }
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [7, 8];
    let b: S = S { out: [stringOf("x"), stringOf("y")] };
    let c: bool = true;
    let k: usize = 1;
    let i: usize = 5;
    unsafe {
        let p: raw S = &b;
        (*p).out[k] = c ? f(arr[i]) : stringOf("b");
    }
    return 0;
}
"#,
            "E11211",
        ),
    ];
    for (tag, source, code) in taken {
        let scratch = ScratchDir::new(&format!("condstore{tag}"));
        let source_path = scratch.path().join("main.clo");
        std::fs::write(&source_path, source).expect("write the program");
        let c_path = scratch.path().join("out.c");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .args([
                "--profile",
                "host",
                "-o",
                &c_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .output()
            .expect("spawn clc");
        assert!(output.status.success(), "{tag}: clc failed: {}", String::from_utf8_lossy(&output.stderr));
        let executable = scratch.path().join("out");
        let built = Command::new("cc")
            .args([
                "-std=c99",
                "-O0",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-no-pie",
                "-o",
                &executable.display().to_string(),
                &c_path.display().to_string(),
            ])
            .output()
            .expect("spawn cc");
        assert!(built.status.success(), "{tag}: C build failed: {}", String::from_utf8_lossy(&built.stderr));
        let ran = Command::new(&executable).output().expect("run emitted program");
        assert!(!ran.status.success(), "{tag}: the taken arm must trap");
        assert!(
            String::from_utf8_lossy(&ran.stderr).contains(code),
            "{tag}: expected {code}, stderr: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
    let untaken = r#"module impl.anfcondstoreuntaken;
import { String, stringOf } from std.text;
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [1, 2];
    let out: String[2] = [stringOf("x"), stringOf("y")];
    let c: bool = false;
    let k: usize = 1;
    let i: usize = 5;
    out[k] = c ? f(arr[i]) : stringOf("b");
    return i32(len(out[1])) - 1;
}
"#;
    let scratch = ScratchDir::new("condstoreuntaken");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, untaken).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(output.status.success(), "untaken: clc failed: {}", String::from_utf8_lossy(&output.stderr));
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-no-pie",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(built.status.success(), "untaken: C build failed: {}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0), "untaken: stderr: {}", String::from_utf8_lossy(&ran.stderr));
}

/// Assert conditions and discarded expressions settle their effect-bearing
/// operands so the forced ANF verifier accepts them.
#[test]
fn should_accept_assert_and_discarded_intrinsics_under_forced_anf() {
    let sources = [
        r#"module impl.anfassertcall;
func c(): bool { return true; }
func main(): i32 { assert(c()); return 0; }
"#,
        r#"module impl.anfassertindex;
func main(): i32 {
    let xs: i32[2] = [1, 2];
    let bad: i32 = 5;
    assert(xs[bad] == 0);
    return 0;
}
"#,
        r#"module impl.anfassertmsg;
func c(): bool { return true; }
func main(): i32 { assert(c(), "message"); return 0; }
"#,
        r#"module impl.anfdiscarded;
struct S { a: i32; }
func s(): str { return "abc"; }
func mk(): S { return S { a: 1 }; }
func n(): usize { return 2; }
let x: u8 = 1;
func main(): i32 {
    len(s());
    mk().a;
    unsafe {
        let p: raw u8 = &x;
        writeVolatile8(p, 2);
        readVolatile8(p);
        std.mem.rawSlice<u8>(p, n());
        std.mem.rawStr(p, n());
    }
    return 0;
}
"#,
        r#"module impl.anfdiscardedcond;
import { String, stringOf } from std.text;
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [1, 2];
    let i: usize = 5;
    let c: bool = true;
    c ? f(arr[i]) : stringOf("b");
    return 0;
}
"#,
    ];
    for (index, source) in sources.iter().enumerate() {
        let scratch = ScratchDir::new(&format!("forcedanf{index}"));
        let source_path = scratch.path().join("main.clo");
        std::fs::write(&source_path, source).expect("write the program");
        let c_path = scratch.path().join("out.c");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .env("CLORRAINE_FORCE_ANF_VERIFIER", "1")
            .args([
                "--profile",
                "host",
                "-o",
                &c_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .output()
            .expect("spawn clc");
        assert!(
            output.status.success(),
            "case {index}: clc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// A conditional text conversion over a consumed place does not double-free
/// the moved backing.
#[test]
fn should_not_double_free_a_conditional_text_arm() {
    let source = r#"module impl.anftextarm;
import { println } from std.io;
import { String, stringOf } from std.text;
import { text } from std.fmt;
struct S { a: String; b: i32; }
func id(take s: String): String { return s; }
func main(): i32 {
    let obj: S = S { a: stringOf("old"), b: 0 };
    let c: bool = true;
    obj = c ? S { a: text(id(obj.a)), b: 1 } : S { a: stringOf("new"), b: 2 };
    println($"{obj.a} {obj.b}");
    return 0;
}
"#;
    let scratch = ScratchDir::new("textarm");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(output.status.success(), "clc failed: {}", String::from_utf8_lossy(&output.stderr));
    let executable = scratch.path().join("out");
    let mut cc = Command::new("cc");
    cc.args([
        "-std=c99",
        "-O0",
        "-g",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-no-pie",
    ]);
    if std::env::var_os("RDC_ASAN").is_some() {
        cc.arg("-fsanitize=address");
    }
    let built = cc
        .args(["-o", &executable.display().to_string(), &c_path.display().to_string()])
        .output()
        .expect("spawn cc");
    assert!(built.status.success(), "C build failed: {}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&ran.stderr));
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "old 1");
    assert!(!String::from_utf8_lossy(&ran.stderr).contains("Sanitizer"));
}

/// Each eager bounds check emits one trap even when a value is settled twice.
#[test]
fn should_emit_one_trap_for_settled_dynamic_view_checks() {
    let source = r#"module impl.anfonecheck;
func set(borrow v: u8[]): void {
    v[0] = 50;
}
func first<T>(xs: T[]): T {
    return xs[0];
}
func main(): i32 {
    let a: u8[2] = [1, 2];
    let v: u8[] = unsafe std.mem.rawSlice<u8>(raw u8(&a[0]), 2);
    set(v);
    return i32(first<u8>(v)) - 50;
}
"#;
    let scratch = ScratchDir::new("onecheck");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(output.status.success(), "clc failed: {}", String::from_utf8_lossy(&output.stderr));
    let c = std::fs::read_to_string(&c_path).expect("read emitted C");
    let set = function_body(&c, "static void cl_impl_anfonecheck_set(ClSlice_u8 v)");
    assert_eq!(set.matches("E11211").count(), 1, "one store check:\n{set}");
    let first = function_body(&c, "static u8 cl_first__u8(ClSlice_u8 xs)");
    assert_eq!(first.matches("E11211").count(), 1, "one return read check:\n{first}");
}

/// Conditional fields nested in owning literals keep their deferred checks on
/// the evaluated arm, including indexed, raw and array-literal stores.
#[test]
fn should_keep_nested_conditional_literal_checks() {
    let cases = [
        (
            "local",
            r#"module impl.anfnestedlocal;
import { String, stringOf } from std.text;
struct H { s: String; n: i32; }
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [1, 2];
    let c: bool = true;
    let i: usize = 5;
    let h: H = H { s: c ? f(arr[i]) : stringOf("b"), n: 2 };
    return 0;
}
"#,
            "E11211",
        ),
        (
            "indexed",
            r#"module impl.anfnestedindexed;
import { String, stringOf } from std.text;
struct H { s: String; n: i32; }
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [1, 2];
    let c: bool = true;
    let k: usize = 1;
    let i: usize = 5;
    let out: H[2] = [H { s: stringOf("x"), n: 0 }, H { s: stringOf("y"), n: 0 }];
    out[k] = H { s: c ? f(arr[i]) : stringOf("b"), n: 2 };
    return 0;
}
"#,
            "E11211",
        ),
        (
            "raw",
            r#"module impl.anfnestedraw;
import { String, stringOf } from std.text;
struct H { s: String; n: i32; }
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [1, 2];
    let c: bool = true;
    let i: usize = 5;
    let h: H = H { s: stringOf("x"), n: 0 };
    unsafe {
        let p: raw H = &h;
        *p = H { s: c ? f(arr[i]) : stringOf("b"), n: 2 };
    }
    return 0;
}
"#,
            "E11211",
        ),
        (
            "division",
            r#"module impl.anfnesteddiv;
import { String, stringOf } from std.text;
struct H { s: String; n: i32; }
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let c: bool = true;
    let d: i32 = 0;
    let h: H = H { s: c ? f(10 / d) : stringOf("b"), n: 2 };
    return 0;
}
"#,
            "E11210",
        ),
        (
            "cast",
            r#"module impl.anfnestedcast;
import { String, stringOf } from std.text;
struct H { s: String; n: i32; }
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let c: bool = true;
    let x: f64 = 1.0e30;
    let h: H = H { s: c ? f(i32(x)) : stringOf("b"), n: 2 };
    return 0;
}
"#,
            "E11212",
        ),
    ];
    for (tag, source, code) in cases {
        let scratch = ScratchDir::new(&format!("nestedcond{tag}"));
        let source_path = scratch.path().join("main.clo");
        std::fs::write(&source_path, source).expect("write the program");
        let c_path = scratch.path().join("out.c");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .args([
                "--profile",
                "host",
                "-o",
                &c_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .output()
            .expect("spawn clc");
        assert!(output.status.success(), "{tag}: clc failed: {}", String::from_utf8_lossy(&output.stderr));
        let executable = scratch.path().join("out");
        let built = Command::new("cc")
            .args([
                "-std=c99",
                "-O0",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-no-pie",
                "-o",
                &executable.display().to_string(),
                &c_path.display().to_string(),
            ])
            .output()
            .expect("spawn cc");
        assert!(built.status.success(), "{tag}: C build failed: {}", String::from_utf8_lossy(&built.stderr));
        let ran = Command::new(&executable).output().expect("run emitted program");
        assert!(!ran.status.success(), "{tag}: the taken arm must trap");
        assert!(
            String::from_utf8_lossy(&ran.stderr).contains(code),
            "{tag}: expected {code}, stderr: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
    let untaken = r#"module impl.anfnesteduntaken;
import { String, stringOf } from std.text;
struct H { s: String; n: i32; }
func f(x: i32): String { return stringOf("a"); }
func main(): i32 {
    let arr: i32[2] = [1, 2];
    let c: bool = false;
    let k: usize = 1;
    let i: usize = 5;
    let out: H[2] = [H { s: stringOf("x"), n: 0 }, H { s: stringOf("y"), n: 0 }];
    out[k] = H { s: c ? f(arr[i]) : stringOf("b"), n: 2 };
    return i32(len(out[1].s)) - 1;
}
"#;
    let scratch = ScratchDir::new("nestedconduntaken");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, untaken).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(output.status.success(), "untaken: clc failed: {}", String::from_utf8_lossy(&output.stderr));
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-no-pie",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(built.status.success(), "untaken: C build failed: {}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert_eq!(ran.status.code(), Some(0), "untaken: stderr: {}", String::from_utf8_lossy(&ran.stderr));
}

/// Discarded projections release their fresh roots and checked literal fields
/// keep strict C builds warning-free.
#[test]
fn should_release_discarded_projection_roots_and_keep_checked_fields() {
    let cases = [
        r#"module impl.anfdiscardproj;
import { String, stringOf } from std.text;
struct S { a: String; b: String; }
func mk(): S { return S { a: stringOf("aa"), b: stringOf("bb") }; }
func main(): i32 { mk().a; return 0; }
"#,
        r#"module impl.anfdiscardlitproj;
import { String, stringOf } from std.text;
struct S { a: String; b: String; }
func a(): String { return stringOf("aa"); }
func b(): String { return stringOf("bb"); }
func main(): i32 {
    let n: i32 = 0;
    while (n < 2) { S { a: a(), b: b() }.a; n = n + 1; }
    assert(true, S { a: a(), b: b() }.a);
    return 0;
}
"#,
    ];
    for (index, source) in cases.iter().enumerate() {
        let scratch = ScratchDir::new(&format!("discardproj{index}"));
        let source_path = scratch.path().join("main.clo");
        std::fs::write(&source_path, source).expect("write the program");
        let c_path = scratch.path().join("out.c");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .args([
                "--profile",
                "host",
                "-o",
                &c_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .output()
            .expect("spawn clc");
        assert!(output.status.success(), "case {index}: clc failed: {}", String::from_utf8_lossy(&output.stderr));
        let executable = scratch.path().join("out");
        let mut cc = Command::new("cc");
        cc.args([
            "-std=c99",
            "-O0",
            "-g",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-no-pie",
        ]);
        if std::env::var_os("RDC_ASAN").is_some() {
            cc.arg("-fsanitize=address");
        }
        let built = cc
            .args(["-o", &executable.display().to_string(), &c_path.display().to_string()])
            .output()
            .expect("spawn cc");
        assert!(built.status.success(), "case {index}: C build failed: {}", String::from_utf8_lossy(&built.stderr));
        let ran = Command::new(&executable).output().expect("run emitted program");
        assert_eq!(ran.status.code(), Some(0), "case {index}: stderr: {}", String::from_utf8_lossy(&ran.stderr));
        assert!(!String::from_utf8_lossy(&ran.stderr).contains("Sanitizer"));
    }
    let checked = r#"module impl.anfdiscardchecked;
struct S { a: i32; b: i32; }
func bad(): i32 { return 5; }
func main(): i32 {
    let xs: i32[2] = [1, 2];
    S { a: 1, b: xs[bad()] };
    return 0;
}
"#;
    let scratch = ScratchDir::new("discardchecked");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, checked).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args([
            "--profile",
            "host",
            "-o",
            &c_path.display().to_string(),
            &source_path.display().to_string(),
        ])
        .output()
        .expect("spawn clc");
    assert!(output.status.success(), "checked: clc failed: {}", String::from_utf8_lossy(&output.stderr));
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-no-pie",
            "-o",
            &executable.display().to_string(),
            &c_path.display().to_string(),
        ])
        .output()
        .expect("spawn cc");
    assert!(built.status.success(), "checked: strict C build failed: {}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&executable).output().expect("run emitted program");
    assert!(!ran.status.success(), "checked: the bounds check must trap");
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("E11211"),
        "checked: expected E11211, stderr: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
}
