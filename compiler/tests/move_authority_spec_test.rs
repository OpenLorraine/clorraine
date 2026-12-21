//! Specification tests for the concrete move authority: canonical
//! move facts, alias capture, discard forms, initializer moves, verifier
//! seeds and runtime behavior.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ast::ScalarType;
use clc::ir::actions::{self, AliasCapture, BodyPlan, DiscardForm, MoveSource, MoveStrategy};
use clc::ir::concrete::{self, for_each_operand, OperandSite, Origin, Position};
use clc::ir::verify::{self, Invariant};
use clc::ir::{Instr, Statement, Value, ValueKind};
use clc::profile::Profile;
use clc::types::{Ty, TyKind};

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("clc-move-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create scratch");
        Self { path }
    }

    fn path(&self) -> &PathBuf {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn statement_index(site: &OperandSite) -> usize {
    match site.position {
        Position::Statement(index) => index,
        Position::Terminator => panic!("not a statement"),
    }
}

const MOVE_PROGRAM: &str = r#"module spec.move.basic;
import { String, stringOf } from std.text;
func main(): i32 {
    let s: String = stringOf("abc");
    let c: bool = true;
    let x: String = stringOf("x");
    let y: String = stringOf("y");
    let t: String = c ? x : y;
    unsafe {
        let p: raw String = &s;
        let q: raw String = &t;
        *p = *q;
    }
    return i32(len(t)) - 1;
}
"#;

const GENERIC_DISCARD: &str = r#"module spec.move.genericdiscard;
import { String, stringOf } from std.text;
func mk<T>(take v: T): T { return v; }
func f<T>(ok: bool, take x: T, take y: T): T {
    ok ? mk<T>(y) : x;
    return x;
}
func main(): i32 {
    let r: String[2] = f<String[2]>(true, [stringOf("xa"), stringOf("xb")], [stringOf("ya"), stringOf("yb")]);
    return i32(len(r[0])) - 2;
}
"#;

const DISCARD_FIXED: &str = r#"module spec.move.discard;
func plain(): i32[2] { return [1, 2]; }
func main(): i32 {
    let flag: bool = true;
    flag ? plain() : plain();
    return 0;
}
"#;

const INITIALIZER: &str = r#"module spec.move.init;
import { String, stringOf } from std.text;
func consume(take xs: String): i32 { return i32(len(xs)); }
let width: i32 = consume(stringOf("abc"));
func main(): i32 { return width - 3; }
"#;

#[test]
fn should_record_canonical_move_facts_and_expose_them_through_plan_view() {
    let source = MOVE_PROGRAM.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "move.clo".to_owned(), text: source }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("type-checks");
        let loaded = analysis.loaded.as_ref().expect("loaded");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
        verify::verify_program(loaded, sema, ownership, &program, &planned)
            .unwrap_or_else(|violation| panic!("the plan verifies: {violation}"));
        let view = planned.for_backend();
        let index = program
            .bodies()
            .iter()
            .position(|body| matches!(body.origin(), Origin::Declared { name, .. } if name == "main"))
            .expect("main");
        let graph = &ownership.functions[program.bodies()[index].function()];
        let body = &planned.bodies()[index];
        let mut operand_sites = 0usize;
        for_each_operand(graph, |site, value| {
            operand_sites += 1;
            let fact = body.move_plan(site).unwrap_or_else(|| panic!("move fact at {site:?} for {value:?}"));
            assert_eq!(view.move_plan(index, site), Some(fact), "PlanView delegates to BodyPlan");
            if let ValueKind::Place(place) = &value.kind {
                assert_eq!(fact.source, MoveSource::Place(place.clone()));
            }
        });
        assert!(operand_sites > 0, "the body has operands");
        let stores: Vec<&OperandSite> = body
            .sites()
            .into_iter()
            .filter(|site| {
                matches!(site.position, Position::Statement(_))
                    && matches!(
                        &graph.blocks[site.block].statements[statement_index(site)].statement,
                        Statement::StorePointer { .. }
                    )
            })
            .collect();
        let store = stores.first().expect("a pointer store");
        let fact = body.move_plan(store).expect("the pointer store move fact");
        let alias: &AliasCapture = fact.alias.as_ref().expect("the raw alias store captures its address");
        assert!(!alias.consumed_range, "a raw alias store is a direct capture");
        assert!(matches!(fact.strategy, MoveStrategy::Saved { .. } | MoveStrategy::CopyThenEmpty), "{fact:?}");
        assert!(matches!(fact.source, MoveSource::Place(_) | MoveSource::Pointee(_) | MoveSource::Projection { .. }), "{fact:?}");
        assert!(body.conditional_sites().iter().any(|site| {
            body.move_plan(site).is_some_and(|fact| matches!(fact.strategy, MoveStrategy::Conditional { .. }))
        }), "the owned conditional records its conditional strategy");
    });
}

#[test]
fn should_plan_fixed_array_discard_form_and_keep_generic_discard_clean() {
    let source = DISCARD_FIXED.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "discard.clo".to_owned(), text: source }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("type-checks");
        let loaded = analysis.loaded.as_ref().expect("loaded");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
        let instance = program
            .bodies()
            .iter()
            .position(|body| matches!(body.origin(), Origin::Declared { name, .. } if name == "main"))
            .expect("main");
        let graph = &ownership.functions[program.bodies()[instance].function()];
        let body = &planned.bodies()[instance];
        let discard = body
            .sites()
            .into_iter()
            .find(|site| {
                matches!(site.position, Position::Statement(_))
                    && matches!(graph.blocks[site.block].statements[statement_index(site)].statement, Statement::Discard { .. })
            })
            .expect("the fixed-array conditional is discarded");
        assert_eq!(
            body.discard_form(discard),
            Some(DiscardForm::FixedArrayDestination),
            "the fixed-array conditional uses its fixed-array destination"
        );
        assert_eq!(planned.for_backend().discard_form(instance, discard), Some(DiscardForm::FixedArrayDestination));
    });
    // The generic instance type-checks, plans, verifies and runs cleanly.
    should_run_a_generic_fixed_array_discard_cleanly();
}

/// The generic discard planner substitutes the concrete instance type for
/// the discarded value, so the same generic body classifies its discard as a
/// fixed-array destination at `String[2]` and a plain value at `String`.
#[test]
fn should_classify_generic_discard_by_its_concrete_instance_type() {
    let source = r#"module spec.move.genericforms;
import { String, stringOf } from std.text;
func mk<T>(take v: T): T { return v; }
func f<T>(ok: bool, take x: T, take y: T): T {
    ok ? mk<T>(y) : x;
    return x;
}
func main(): i32 {
    let r: String[2] = f<String[2]>(true, [stringOf("xa"), stringOf("xb")], [stringOf("ya"), stringOf("yb")]);
    let s: String = f<String>(true, stringOf("sa"), stringOf("sb"));
    return i32(len(r[0])) + i32(len(s)) - 4;
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let mut analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "forms.clo".to_owned(), text: source.to_owned() }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_mut().expect("type-checks");
        let loaded = analysis.loaded.as_ref().expect("loaded");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
        let fixed_body = program
            .bodies()
            .iter()
            .position(|body| {
                matches!(body.origin(), Origin::Instance { name, .. } if name == "f")
                    && body.bindings().get("T").is_some_and(Ty::is_fixed_array)
            })
            .expect("the fixed-array instance");
        let plain_body = program
            .bodies()
            .iter()
            .position(|body| {
                matches!(body.origin(), Origin::Instance { name, .. } if name == "f")
                    && body.bindings().get("T").is_some_and(|ty| !ty.is_fixed_array())
            })
            .expect("the plain instance");
        let graph_index = program.bodies()[fixed_body].function();
        let span = ownership
            .functions
            .iter()
            .flat_map(|function| function.blocks.iter())
            .flat_map(|block| block.statements.iter())
            .next()
            .map(|instr| instr.span)
            .expect("a source span");
        let graph = &mut ownership.functions[graph_index];
        let param_ty = graph
            .params
            .iter()
            .find(|param| param.ty.is_param())
            .map(|param| param.ty.clone())
            .expect("a generic parameter");
        let bool_ty = Ty { kind: TyKind::Scalar(ScalarType::Bool), nullable: false };
        let y = clc::ir::Place::param("y").with_type(param_ty.clone());
        let conditional = Value::new(
            param_ty.clone(),
            ValueKind::Conditional {
                condition: Box::new(Value::new(bool_ty, ValueKind::Bool(true))),
                then_value: Box::new(Value::new(param_ty.clone(), ValueKind::Int(0))),
                else_value: Box::new(Value::new(param_ty, ValueKind::Place(y))),
            },
        );
        let entry = graph.entry;
        let block_position = graph.blocks.iter().position(|block| block.id == entry).unwrap_or(0);
        let block_id = graph.blocks[block_position].id;
        graph.blocks[block_position]
            .statements
            .push(Instr { span, statement: Statement::Discard { value: conditional } });
        let statement = graph.blocks[block_position].statements.len() - 1;
        let site = OperandSite {
            block: block_id,
            position: Position::Statement(statement),
            path: Vec::new(),
        };
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
        assert_eq!(
            planned.bodies()[fixed_body].discard_form(&site),
            Some(DiscardForm::FixedArrayDestination),
            "the fixed-array instance uses the fixed-array destination"
        );
        assert_eq!(
            planned.bodies()[plain_body].discard_form(&site),
            Some(DiscardForm::Value),
            "the plain instance has no destination"
        );
    });
}

/// Contradictory move facts on a projection site and an initializer site
/// report `invalid move` rather than being accepted.
#[test]
fn should_reject_contradictory_projection_and_initializer_move_facts() {
    let source = r#"module spec.move.contradict;
import { String, stringOf } from std.text;
struct W { v: i32; s: String; }
func mkW(n: i32): W { return W { v: n + 1, s: stringOf("m") }; }
func main(): i32 {
    let ok: bool = true;
    let c: bool = false;
    let u: W = W { v: 7, s: stringOf("u") };
    let q: W = ok ? W { v: (c ? u : mkW(2)).v, s: stringOf("a") } : W { v: 3, s: stringOf("b") };
    return q.v - 3;
}
"#;
    let member = clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "member.clo".to_owned(), text: source.to_owned() }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("type-checks");
        let loaded = analysis.loaded.as_ref().expect("loaded");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
        let mut planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
        let index = program
            .bodies()
            .iter()
            .position(|body| matches!(body.origin(), Origin::Declared { name, .. } if name == "main"))
            .expect("main");
        let graph = &ownership.functions[program.bodies()[index].function()];
        let mut site = None;
        for_each_operand(graph, |found, value| {
            if site.is_none() && matches!(value.kind, ValueKind::Member { .. }) {
                site = Some(found.clone());
            }
        });
        let site = site.expect("a member operand");
        planned.bodies_mut()[index].moves_mut().get_mut(&site).expect("fact").source = MoveSource::Temp(999);
        verify::verify_program(loaded, sema, ownership, &program, &planned)
    });
    assert_eq!(member.expect_err("contradictory member source").invariant, Invariant::InvalidMove);
    let initializer = clc::stack::run_on_compiler_stack(move || {
        let source = INITIALIZER.to_owned();
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "init.clo".to_owned(), text: source }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("type-checks");
        let loaded = analysis.loaded.as_ref().expect("loaded");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
        let mut planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
        let init = planned
            .initializers_mut()
            .iter_mut()
            .find(|init| init.module == "spec.move.init" && init.global == "width")
            .expect("the initializer plan");
        let fact = init.moves_mut().values_mut().next().expect("an initializer move fact");
        fact.source = MoveSource::Place(clc::ir::Place::local("bogus").with_type(Ty::handle("String")));
        verify::verify_program(loaded, sema, ownership, &program, &planned)
    });
    assert_eq!(initializer.expect_err("contradictory initializer source").invariant, Invariant::InvalidMove);
}

#[test]
fn should_record_initializer_move_facts_and_expose_them() {
    let source = INITIALIZER.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "init.clo".to_owned(), text: source }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("type-checks");
        let loaded = analysis.loaded.as_ref().expect("loaded");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
        let init = planned
            .initializers()
            .iter()
            .find(|init| init.module == "spec.move.init" && init.global == "width")
            .expect("the initializer plan");
        let fact = init.moves().next().expect("an initializer move fact");
        assert!(fact.slot.is_some(), "the initializer move names its slot");
        assert_eq!(
            planned.for_backend().initializer_move("spec.move.init", "width", fact.occurrence, fact.slot.as_ref()),
            Some(fact)
        );
    });
}

/// A removed or corrupted move fact reports `invalid move` at the standard
/// position.
#[test]
fn should_report_removed_and_corrupted_move_facts() {
    let cases: Vec<(&str, Box<dyn Fn(&mut BodyPlan, &OperandSite) + Send>)> = vec![
        (
            "missing move",
            Box::new(|body, site| {
                assert!(body.forget_move(site).is_some());
            }),
        ),
        (
            "corrupted source",
            Box::new(|body, site| {
                body.moves_mut().get_mut(site).expect("fact").source = MoveSource::Temp(999);
            }),
        ),
        (
            "corrupted strategy",
            Box::new(|body, site| {
                body.moves_mut().get_mut(site).expect("fact").strategy = MoveStrategy::Conditional {
                    form: actions::ConditionalForm::Branch,
                };
            }),
        ),
        (
            "bogus saved strategy",
            Box::new(|body, site| {
                body.moves_mut().get_mut(site).expect("fact").strategy = MoveStrategy::Saved { slot: 7 };
            }),
        ),
        (
            "bogus extra emptying",
            Box::new(|body, site| {
                body.moves_mut().get_mut(site).expect("fact").empties.push(MoveSource::Temp(999));
            }),
        ),
        (
            "bogus consumed alias",
            Box::new(|body, site| {
                let fact = body.moves_mut().get_mut(site).expect("fact");
                fact.alias = Some(AliasCapture {
                    captured: site.clone(),
                    target: fact.source.clone(),
                    consumed_range: true,
                });
            }),
        ),
    ];
    for (tag, mutate) in cases {
        let source = MOVE_PROGRAM.to_owned();
        let tag = tag.to_owned();
        let outcome = clc::stack::run_on_compiler_stack(move || {
            let analysis = analyze(
                Profile::Host,
                vec![SourceFile { path: "move.clo".to_owned(), text: source }],
                Mode::Full,
                true,
            );
            let (sema, ownership) = analysis.typed.as_ref().expect("type-checks");
            let loaded = analysis.loaded.as_ref().expect("loaded");
            let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
            let mut planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
            let index = program
                .bodies()
                .iter()
                .position(|body| matches!(body.origin(), Origin::Declared { name, .. } if name == "main"))
                .expect("main");
            let graph = &ownership.functions[program.bodies()[index].function()];
            let mut site = None;
            for_each_operand(graph, |found, value| {
                if site.is_none() && matches!(value.kind, ValueKind::Place(_)) {
                    site = Some(found.clone());
                }
            });
            let site = site.expect("a place operand");
            mutate(&mut planned.bodies_mut()[index], &site);
            verify::verify_program(loaded, sema, ownership, &program, &planned).expect_err("the corrupted plan fails")
        });
        assert_eq!(outcome.invariant, Invariant::InvalidMove, "{tag}: {outcome}");
        assert_eq!(outcome.function, "spec.move.basic::main", "{tag}: {outcome}");
        assert!(outcome.position.starts_with("block "), "{tag}: {outcome}");
    }
}

#[test]
fn should_run_a_generic_fixed_array_discard_cleanly() {
    assert_eq!(run_checked("genericdiscard", GENERIC_DISCARD), "");
}

/// Compiles and runs one host program under strict C99 and ASan/LSan.
fn run_checked(tag: &str, source: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write source");
    let c_path = scratch.path().join("out.c");
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", c_path.to_str().unwrap(), source_path.to_str().unwrap()])
        .output()
        .expect("spawn clc");
    assert!(output.status.success(), "{tag}: clc failed: {}", String::from_utf8_lossy(&output.stderr));
    let executable = scratch.path().join("out");
    let built = Command::new("cc")
        .args([
            "-std=c99",
            "-O0",
            "-g",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fsanitize=address",
            "-no-pie",
            "-o",
            executable.to_str().unwrap(),
            c_path.to_str().unwrap(),
        ])
        .output()
        .expect("spawn cc");
    assert!(built.status.success(), "{tag}: C build failed: {}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new("timeout")
        .args(["30", executable.to_str().unwrap()])
        .env("ASAN_OPTIONS", "detect_leaks=1:symbolize=0:handle_segv=0")
        .output()
        .expect("run program");
    let stdout = String::from_utf8_lossy(&ran.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(0), "{tag}: rc {:?}, output:\n{stdout}\nstderr:\n{stderr}", ran.status.code());
    assert!(!stderr.contains("Sanitizer"), "{tag}: sanitizer report:\n{stderr}");
    stdout
}

/// Narrowed Phase-4 move shapes: generic lent conditional snapshots, raw
/// pointer aliases, conditional literal fields and initializer conditionals
/// run cleanly with the expected values.
#[test]
fn should_keep_the_phase_four_move_shapes_runtime_clean() {
    let cases: [(&str, &str, &str); 7] = [
        (
            "generic-lent-index",
            r#"module spec.move.genericindex;
import { String, stringOf } from std.text;
import { println } from std.io;
func view<T>(a: T, b: i32): i32 { return b; }
func f<T>(run: bool, d: bool, xs: T[3], b: T): i32 {
    let k: i32 = 0;
    while (k < 2 && view<T>(run ? (d ? xs[k] : b) : b, k++) >= 0) { }
    return k;
}
func main(): i32 {
    let xs: String[3] = [stringOf("a"), stringOf("b"), stringOf("c")];
    let b: String = stringOf("z");
    let n: i32 = f<String>(true, true, xs, b);
    println($"n {n} {xs[0]} {xs[1]} {xs[2]} {b}");
    return n - 2;
}
"#,
            "n 2 a b c z\n",
        ),
        (
            "raw-pointer-alias",
            r#"module spec.move.rawalias;
import { String, stringOf } from std.text;
import { println } from std.io;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"note {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func rawBump(r: raw Pair): String { unsafe { (*r).b = stringOf("rawnew"); } return stringOf("rr"); }
func run(ok: bool): void {
    let p: Pair = mkP();
    let r: raw Pair = unsafe &p;
    p = ok ? Pair { a: rawBump(r), b: note("w") } : mkP();
    println($"{p.a} {p.b}");
}
func main(): i32 { run(true); run(false); return 0; }
"#,
            "note ma\nnote mb\nnote w\nrr w\nnote ma\nnote mb\nnote ma\nnote mb\nma mb\n",
        ),
        (
            "conditional-literal-field",
            r#"module spec.move.condfield;
import { String, stringOf } from std.text;
import { println } from std.io;
struct W { v: i32; s: String; }
func mkW(n: i32): W { return W { v: n + 1, s: stringOf("m") }; }
func main(): i32 {
    let ok: bool = true;
    let c: bool = false;
    let u: W = W { v: 7, s: stringOf("u") };
    let q: W = ok ? W { v: (c ? u : mkW(2)).v, s: stringOf("a") } : W { v: 3, s: stringOf("b") };
    println($"{q.v} {q.s}");
    return 0;
}
"#,
            "3 a\n",
        ),
        (
            "conditional-fixed-field",
            r#"module spec.move.condfixed;
import { String, stringOf } from std.text;
import { println } from std.io;
struct W { v: String[2]; s: String; }
func mkW(y: String): W { return W { v: [stringOf("m0"), stringOf("m1")], s: stringOf("m") }; }
func main(): i32 {
    let ok: bool = true;
    let c: bool = false;
    let w: W = W { v: [stringOf("w0"), stringOf("w1")], s: stringOf("w") };
    let y: String = stringOf("y");
    let q: W = ok ? W { v: (c ? w : mkW(y)).v, s: stringOf("a") } : W { v: [stringOf("b0"), stringOf("b1")], s: stringOf("b") };
    println($"{q.v[0]} {q.v[1]} {q.s}");
    return 0;
}
"#,
            "m0 m1 a\n",
        ),
        (
            "initializer-conditional-field",
            r#"module spec.move.initcond;
import { String, stringOf } from std.text;
import { println } from std.io;
struct P { a: String; }
struct K { p: P; n: i32; }
struct Q { p: P; s: String; }
struct KS { ks: K[2]; s: String; }
func note(t: str): String { return stringOf(t); }
func mkQ(): Q { return Q { p: P { a: stringOf("qa") }, s: stringOf("qs") }; }
func cntK(k: K): i32 { return i32(len(k.p.a)) + k.n; }
func cntKS(ks: KS): i32 { return cntK(ks.ks[0]) + cntK(ks.ks[1]) + i32(len(ks.s)); }
let c: bool = true;
let g: i32 = cntKS(KS { ks: [K { p: (c ? mkQ() : mkQ()).p, n: 1 }, K { p: (c ? mkQ() : mkQ()).p, n: 2 }], s: note("s") });
func main(): i32 { println($"g {g}"); return g - 8; }
"#,
            "g 8\n",
        ),
        (
            "short-circuit-conditional-element",
            r#"module spec.move.shortcircuit;
import { String, stringOf } from std.text;
import { println } from std.io;
struct T { a: String; n: i32; }
func pairT(): T[2] { return [T { a: stringOf("p"), n: 10 }, T { a: stringOf("q"), n: 20 }]; }
func lone(): T { return T { a: stringOf("z"), n: 90 }; }
func useT(t: T, k: i32): i32 { return t.n + k; }
func one(): i32 { return 1; }
func main(): i32 {
    let c: bool = true;
    let r: bool = c && useT(c ? pairT()[1] : lone(), one()) > 0;
    let s: i32 = c ? useT(c ? pairT()[1] : lone(), one()) : 0;
    println($"r {r} s {s}");
    return 0;
}
"#,
            "r true s 21\n",
        ),
        (
            "raw-pointer-destination",
            r#"module spec.move.rawdestination;
import { String, stringOf } from std.text;
import { println } from std.io;
struct Pair { a: String; b: String; }
func note(t: str): String { println($"note {t}"); return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func bump(borrow p: Pair): String { println($"bump {p.a}{p.b}"); p.b = stringOf("new"); return stringOf("r"); }
func run(ok: bool): void {
    let p: Pair = mkP();
    unsafe {
        let r: raw Pair = &p;
        *r = ok ? Pair { a: bump(p), b: note("w") } : mkP();
    }
    println($"{p.a} {p.b}");
}
func main(): i32 { run(true); run(false); return 0; }
"#,
            "note ma\nnote mb\nbump mamb\nnote w\nr w\nnote ma\nnote mb\nnote ma\nnote mb\nma mb\n",
        ),
    ];
    for (tag, source, expected) in cases {
        assert_eq!(run_checked(tag, source), expected, "{tag}");
    }
}

/// Additional narrowed move shapes from the independent reviews: direct
/// fresh arms on guarded paths, raw alias reassignment/fields/conditional
/// initialization and arrow aliases, and fixed-array raw element stores.
#[test]
fn should_keep_narrowed_move_shapes_runtime_clean() {
    let cases: [(&str, &str); 3] = [
        (
            "direct-fresh-arms",
            r#"module spec.move.directfresharms;
import { String, stringOf } from std.text;
func view<T>(a: T, b: i32): i32 { return b; }
func guarded<T>(run: bool, b: T): i32 {
    let k: i32 = 0;
    let r: i32 = ((k == 0) && view<T>(run ? stringOf("fresh") : b, k++) >= 0) ? 1 : 0;
    return r + k;
}
func concrete(run: bool, b: String): i32 {
    let k: i32 = 0;
    let r: i32 = ((k == 0) && view<String>(run ? stringOf("fresh") : b, k++) >= 0) ? 1 : 0;
    return r + k;
}
func looped<T>(run: bool, b: T): i32 {
    let k: i32 = 0;
    while (k < 2 && view<T>(run ? stringOf("fresh") : b, k++) >= 0) { }
    return k;
}
func mk(): String { return stringOf("make"); }
func nested(go: bool, q: bool, a: String, b: String): i32 {
    let k: i32 = 0;
    let r: i32 = ((k == 0) && view<String>(go ? (q ? a : mk()) : b, k++) >= 0) ? 1 : 0;
    let l: i32 = 0;
    while (l < 2 && view<String>(go ? (q ? a : mk()) : b, l++) >= 0) { }
    return r + k + l;
}
func pick(a: String, b: i32): i32 { return i32(len(a)) + b; }
func ordering(): i32 {
    let a: String = stringOf("aa");
    let b: String = stringOf("b");
    let k: i32 = 0;
    let n: i32 = 0;
    while (k < 1 && pick(k == 0 ? a : b, k++) < 2) { n = n + 1; }
    return n;
}
func main(): i32 {
    let b: String = stringOf("place");
    let a: i32 = guarded<String>(false, b);
    let c: i32 = concrete(false, b);
    let d: i32 = looped<String>(true, b);
    let e: i32 = looped<String>(false, b);
    let f: i32 = nested(true, false, stringOf("aa"), b);
    let g: i32 = ordering();
    if (a != 2 || c != 2 || d != 2 || e != 2 || f != 4 || g != 0) { return 1; }
    return i32(len(b)) - 5;
}
"#,
        ),
        (
            "raw-alias-forms",
            r#"module spec.move.rawaliasforms;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
struct Holder { r: raw Pair; }
func note(t: str): String { return stringOf(t); }
func mkP(): Pair { return Pair { a: note("ma"), b: note("mb") }; }
func rawBump(r: raw Pair): String { unsafe { (*r).b = stringOf("rawnew"); } return stringOf("rr"); }
func later(ok: bool): i32 {
    let p: Pair = mkP();
    let other: Pair = mkP();
    let r: raw Pair = unsafe &p;
    p = ok ? Pair { a: rawBump(r), b: note("w") } : mkP();
    r = unsafe &other;
    if (ok && (i32(len(p.a)) != 2 || i32(len(p.b)) != 1)) { return 1; }
    if (i32(len(other.a)) != 2 || i32(len(other.b)) != 2) { return 1; }
    return 0;
}
func field(ok: bool): i32 {
    let p: Pair = mkP();
    let h: Holder = Holder { r: unsafe &p };
    p = ok ? Pair { a: rawBump(h.r), b: note("w") } : mkP();
    if (ok && (i32(len(p.a)) != 2 || i32(len(p.b)) != 1)) { return 1; }
    return 0;
}
func branch(flag: bool): i32 {
    let p: Pair = mkP();
    let q: Pair = mkP();
    let r: raw Pair = unsafe &p;
    if (flag) { r = unsafe &q; }
    p = true ? Pair { a: rawBump(r), b: note("w") } : mkP();
    if (i32(len(p.a)) != 2 || i32(len(p.b)) != 1) { return 1; }
    if (flag && i32(len(q.b)) != 6) { return 1; }
    if (!flag && i32(len(q.b)) != 2) { return 1; }
    return 0;
}
func addressed(): i32 {
    let p: Pair = mkP();
    let r: raw Pair = unsafe &p;
    p = true ? Pair { a: rawBump(unsafe &(*r)), b: note("w") } : mkP();
    return (i32(len(p.a)) != 2 || i32(len(p.b)) != 1) ? 1 : 0;
}
func conditional(ok: bool): i32 {
    let p: Pair = mkP();
    let q: Pair = mkP();
    let r: raw Pair = unsafe (ok ? &p : &q);
    p = true ? Pair { a: rawBump(r), b: note("w") } : mkP();
    if (i32(len(p.a)) != 2 || i32(len(p.b)) != 1) { return 1; }
    if (!ok && i32(len(q.b)) != 6) { return 1; }
    if (ok && i32(len(q.b)) != 2) { return 1; }
    return 0;
}
func main(): i32 {
    return later(true) + later(false) + field(true) + field(false)
        + branch(false) + branch(true) + addressed() + conditional(true) + conditional(false);
}
"#,
        ),
        (
            "raw-alias-fixed-element",
            r#"module spec.move.rawarrayelem;
import { String, stringOf } from std.text;
func rawBump(r: raw String, t: str): String {
    unsafe { *r = stringOf("rawnew"); }
    return stringOf(t);
}
func run(ok: bool): i32 {
    let q: String[2] = [stringOf("a"), stringOf("b")];
    let r: raw String = unsafe raw String(&q[0]);
    q = ok ? [rawBump(r, "x"), stringOf("y")] : [stringOf("p"), stringOf("q")];
    if (i32(len(q[0])) != 1 || i32(len(q[1])) != 1) { return 1; }
    return 0;
}
func main(): i32 { return run(true) + run(false); }
"#,
        ),
    ];
    for (tag, source) in cases {
        assert_eq!(run_checked(tag, source), "", "{tag}");
    }
}
