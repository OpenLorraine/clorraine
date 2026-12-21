//! Specification tests for the IR ownership verifier.
//!
//! After the concrete bodies are prepared and their ownership operations
//! planned, and before any C is written, the verifier checks every concrete
//! body (each specialization of a generic body on its own) against the
//! codegen chapter's cleanup ladder, its "zero is empty" move model and its
//! drop rules. It derives each obligation from the lowered graph and the
//! lowering's own origin records, independently of the operations it checks:
//!
//! * every owned place is released or explicitly transferred on every path
//!   that leaves its scope through the ladder (fallthrough, `return`, `break`,
//!   `continue`), and a statement temporary at its statement boundary;
//! * a transferred source is physically emptied before later cleanup;
//! * a release targets a live or provably empty place, and releasing an empty
//!   place is valid, but the same live value is never released twice;
//! * a moved-from place is not read before it is filled again;
//! * a live occupant is never replaced without being released or transferred;
//! * every exit runs exactly the reached `defer` blocks, newest first,
//!   interleaved with the drops, and resumes the right continuation.
//! * an A-normal-form body keeps every effect at statement level: a call is
//!   only the whole right-hand side of an assignment, adoption, pointer
//!   store or discard, update operators and retired effect forms are not
//!   nested in values, statement guards are gone, check operands and planned
//!   conditions are pure, and every check site has a planned decision.
//!
//! Paths that abort without the ladder (`panic`, a failed `assert`, a runtime
//! trap) are exempt, but only the abort edge itself: the side of a possible
//! trap that carries on is checked like any other path. Borrowed parameters,
//! deleter inputs and lent snapshots are not owners; an adopted temporary
//! hands its obligation to its consumer.
//!
//! `verify` returns the first deterministic violation as an invariant name,
//! the function (`module::name`, plus `<key>` for an instance of a generic
//! function) and the IR position (`block B statement I` or
//! `block B terminator`); its text is
//! `IR verifier: <invariant> in <function> at <position>`.
//!
//! The violation group starts from real programs that verify clean, changes
//! one fact (a graph statement before planning, or one planned operation of
//! one body after planning) and requires the named invariant at the right
//! function and position. Each change keeps every other obligation in place.
//!
//! The clean group verifies the shapes the model must accept, and every
//! program of the run suite, in both helper modes.
//!
//! The driver group runs the debug `clc` with `CLORRAINE_FORCE_IR_VERIFIER=1`:
//! the run must stop with the fixed internal-error panic (exit status 101) and
//! write no output, deterministically; a release `clc` ignores the switch. A
//! decision that cannot be made (an unresolved type) stops planning in debug
//! and release builds alike, before anything is rendered.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ast::{Mode as ParamMode, UnaryOp};
use clc::diag::Severity;
use clc::ir::actions::{self, ActionPlan, Operation, RecipeId, Target};
use clc::ir::concrete::{self, ConcreteBody, OperandSite, Origin, Position};
use clc::ir::verify::{self, Invariant, Violation};
use clc::ir::{Builder, CheckCode, CheckOperands, Function, Instr, Param, Place, PlaceBase, Projection, Release, ReleaseTarget, Statement, Terminator, Value, ValueKind};
use clc::own::OwnershipOutput;
use clc::profile::Profile;
use clc::span::Span;
use clc::types::{Ty, TyKind};

// ---------------------------------------------------------------------------
// The verdict, copied out of the compiler thread.
// ---------------------------------------------------------------------------

/// The eight invariants the verifier names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    MissingDrop,
    ReadAfterMove,
    DoubleRelease,
    MissingSourceEmptying,
    LiveOverwrite,
    InvalidCleanupContinuation,
    NestedEffect,
    InvalidMove,
}

impl Kind {
    /// The fixed name the report spells.
    fn name(self) -> &'static str {
        match self {
            Kind::MissingDrop => "missing drop",
            Kind::ReadAfterMove => "read after move",
            Kind::DoubleRelease => "double release",
            Kind::MissingSourceEmptying => "missing source emptying",
            Kind::LiveOverwrite => "live overwrite",
            Kind::InvalidCleanupContinuation => "invalid cleanup continuation",
            Kind::NestedEffect => "nested effect",
            Kind::InvalidMove => "invalid move",
        }
    }

    /// Every invariant.
    fn all() -> [Kind; 8] {
        [
            Kind::MissingDrop,
            Kind::ReadAfterMove,
            Kind::DoubleRelease,
            Kind::MissingSourceEmptying,
            Kind::LiveOverwrite,
            Kind::InvalidCleanupContinuation,
            Kind::NestedEffect,
            Kind::InvalidMove,
        ]
    }
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Report {
    kind: Kind,
    /// The invariant's name as the verifier spells it.
    name: String,
    function: String,
    position: String,
    /// The violation's display text.
    text: String,
}

/// The verifier's answer for one program.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    Clean,
    Violation(Report),
}

/// Copies the verifier's result.
fn copy_verdict(result: Result<(), Violation>) -> Verdict {
    match result {
        Ok(()) => Verdict::Clean,
        Err(violation) => {
            #[allow(unreachable_patterns)]
            let kind = match &violation.invariant {
                Invariant::MissingDrop => Kind::MissingDrop,
                Invariant::ReadAfterMove => Kind::ReadAfterMove,
                Invariant::DoubleRelease => Kind::DoubleRelease,
                Invariant::MissingSourceEmptying => Kind::MissingSourceEmptying,
                Invariant::LiveOverwrite => Kind::LiveOverwrite,
                Invariant::InvalidCleanupContinuation => Kind::InvalidCleanupContinuation,
                Invariant::NestedEffect => Kind::NestedEffect,
                Invariant::InvalidMove => Kind::InvalidMove,
                _ => panic!("the verifier reported an invariant outside the documented eight: {violation}"),
            };
            Verdict::Violation(Report {
                kind,
                name: violation.invariant.name().to_string(),
                function: violation.function.to_string(),
                position: violation.position.to_string(),
                text: violation.to_string(),
            })
        }
    }
}

/// A parsed IR position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pos {
    Statement { block: usize, index: usize },
    Terminator { block: usize },
    Initializer { occurrence: usize, slot: usize },
}

impl Pos {
    /// The block of a body position.
    fn block(self) -> Option<usize> {
        match self {
            Pos::Statement { block, .. } | Pos::Terminator { block } => Some(block),
            Pos::Initializer { .. } => None,
        }
    }
}

/// Parses `block B statement I`, `block B terminator` or
/// `initializer O slot S`.
fn parse_position(text: &str) -> Option<Pos> {
    let words: Vec<&str> = text.split(' ').collect();
    match words.as_slice() {
        ["block", block, "statement", index] => {
            Some(Pos::Statement { block: block.parse().ok()?, index: index.parse().ok()? })
        }
        ["block", block, "terminator"] => Some(Pos::Terminator { block: block.parse().ok()? }),
        ["initializer", occurrence, "slot", slot] => {
            Some(Pos::Initializer { occurrence: occurrence.parse().ok()?, slot: slot.parse().ok()? })
        }
        _ => None,
    }
}

/// The report's parts agree with each other: the name is the invariant's
/// fixed name, the position is well formed, and the text is the fixed form.
fn check_report(tag: &str, report: &Report) {
    assert_eq!(report.name, report.kind.name(), "{tag}: the invariant spells its fixed name: {report:?}");
    assert!(
        parse_position(&report.position).is_some(),
        "{tag}: the position is `block B statement I`, `block B terminator` or `initializer O slot S`: {report:?}"
    );
    assert!(!report.function.is_empty(), "{tag}: the report names a function: {report:?}");
    assert_eq!(
        report.text,
        format!("IR verifier: {} in {} at {}", report.name, report.function, report.position),
        "{tag}: the violation's text has the fixed form"
    );
}

/// Where a violation must be reported.
enum At {
    /// Exactly this position.
    Exactly(String),
    /// One of these positions.
    AnyOf(Vec<String>),
    /// Any statement or the terminator of one of these blocks.
    InBlocks(Vec<usize>),
    /// Any well-formed position of the function.
    Anywhere,
}

/// Requires a verdict naming `kind` in `function` at `at`.
fn expect_violation(tag: &str, verdict: &Verdict, kind: Kind, function: &str, at: At) {
    let report = match verdict {
        Verdict::Violation(report) => report,
        Verdict::Clean => panic!("{tag}: the change must fail verification with `{}` in {function}", kind.name()),
    };
    check_report(tag, report);
    assert_eq!(report.kind, kind, "{tag}: the violation is `{}`: {}", kind.name(), report.text);
    assert_eq!(report.function, function, "{tag}: the violation names the changed function: {}", report.text);
    match at {
        At::Exactly(position) => {
            assert_eq!(report.position, position, "{tag}: the violation names the changed position: {}", report.text)
        }
        At::AnyOf(positions) => assert!(
            positions.contains(&report.position),
            "{tag}: the violation names one of {positions:?}: {}",
            report.text
        ),
        At::InBlocks(blocks) => {
            let block = parse_position(&report.position).and_then(Pos::block);
            assert!(
                block.is_some_and(|block| blocks.contains(&block)),
                "{tag}: the violation names a position in blocks {blocks:?}: {}",
                report.text
            );
        }
        At::Anywhere => {}
    }
}

/// Requires a clean verdict.
fn expect_clean(tag: &str, verdict: &Verdict) {
    if let Verdict::Violation(report) = verdict {
        panic!("{tag}: the program must verify clean, but the verifier reported {}", report.text);
    }
}

// ---------------------------------------------------------------------------
// Preparing, planning, editing and verifying one program.
// ---------------------------------------------------------------------------

/// One prepared body as an edit sees it: the function label the verifier
/// names it by, and its lowered graph.
#[derive(Clone, Debug)]
struct Body {
    label: String,
    graph: Function,
}

/// The prepared program, parallel to the plan's bodies.
struct Prepared {
    bodies: Vec<Body>,
}

impl Prepared {
    /// The index of the one body labelled `label`.
    fn index(&self, tag: &str, label: &str) -> usize {
        let found: Vec<usize> =
            self.bodies.iter().enumerate().filter(|(_, body)| body.label == label).map(|(at, _)| at).collect();
        let labels: Vec<&str> = self.bodies.iter().map(|body| body.label.as_str()).collect();
        assert_eq!(found.len(), 1, "{tag}: expected one prepared body {label}; bodies: {labels:?}");
        found[0]
    }

    /// The graph of the one body labelled `label`.
    fn graph(&self, tag: &str, label: &str) -> &Function {
        &self.bodies[self.index(tag, label)].graph
    }
}

/// The label of a concrete body: `module::name`, plus `<key>` for an
/// instance, or `lambda <site>` (plus `<key>`) for a lifted lambda.
fn label(body: &ConcreteBody) -> String {
    match body.origin() {
        Origin::Declared { module, name } => format!("{module}::{name}"),
        Origin::Instance { module, name, .. } => {
            format!("{module}::{name}<{}>", body.key().expect("an instance has a key"))
        }
        Origin::Lifted { site, .. } => match body.key() {
            Some(key) => format!("lambda {site}<{key}>"),
            None => format!("lambda {site}"),
        },
    }
}

/// Analyzes `files` on the host profile, lets `graph_edit` change the lowered
/// graphs, prepares and plans the program in the given helper mode, lets
/// `plan_edit` change the plan, and verifies the result twice: the verifier
/// must give the same verdict and text both times.
fn verify_with(
    tag: &str,
    files: &[(&str, &str)],
    forced: bool,
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Prepared, &mut ActionPlan) + Send + 'static,
) -> Verdict {
    verify_rule(tag, files, forced, false, graph_edit, plan_edit)
}

/// [`verify_with`], choosing whether the direct verifier enforces nested effects.
fn verify_rule(
    tag: &str,
    files: &[(&str, &str)],
    forced: bool,
    enforce_nested: bool,
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Prepared, &mut ActionPlan) + Send + 'static,
) -> Verdict {
    let tag = tag.to_owned();
    let files: Vec<SourceFile> =
        files.iter().map(|(path, text)| SourceFile { path: (*path).to_owned(), text: (*text).to_owned() }).collect();
    clc::stack::run_on_compiler_stack(move || {
        let mut analysis = analyze(Profile::Host, files, Mode::Full, true);
        let errors: Vec<String> = analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect();
        assert!(errors.is_empty(), "{tag}: the program must analyze cleanly; errors: {errors:?}");
        let loaded = analysis.loaded.take().expect("a loaded program");
        let (sema, mut ownership) = analysis.typed.take().unwrap_or_else(|| panic!("{tag}: must type-check"));
        graph_edit(&mut ownership);
        let program = concrete::prepare(&loaded, &sema, &ownership)
            .unwrap_or_else(|error| panic!("{tag}: concrete preparation failed: {error}"));
        let mut plan = actions::plan(&loaded, &sema, &ownership, &program, forced)
            .unwrap_or_else(|error| panic!("{tag}: action planning failed: {error}"));
        let prepared = Prepared {
            bodies: program
                .bodies()
                .iter()
                .map(|body| Body { label: label(body), graph: ownership.functions[body.function()].clone() })
                .collect(),
        };
        assert_eq!(plan.bodies().len(), prepared.bodies.len(), "{tag}: one body plan per prepared body");
        plan_edit(&prepared, &mut plan);
        let run = |ownership: &OwnershipOutput, program: &concrete::ConcreteProgram, plan: &ActionPlan| {
            if enforce_nested {
                verify::verify_anf(ownership, program, plan, &sema.table)
            } else {
                verify::verify(ownership, program, plan, &sema.table)
            }
        };
        let first = copy_verdict(run(&ownership, &program, &plan));
        let second = copy_verdict(run(&ownership, &program, &plan));
        assert_eq!(first, second, "{tag}: the same input gives the same verdict and report text");
        if let Verdict::Violation(report) = &first {
            check_report(&tag, report);
        }
        first
    })
}

/// Verifies one unchanged host program in the ordinary helper mode.
fn verify_program(tag: &str, text: &str) -> Verdict {
    verify_with(tag, &[(&format!("{tag}.clo"), text)], false, |_| {}, |_, _| {})
}

/// Verifies one host program after `plan_edit` changes its plan.
fn verify_plan_edit(tag: &str, text: &str, plan_edit: impl FnOnce(&Prepared, &mut ActionPlan) + Send + 'static) -> Verdict {
    verify_with(tag, &[(&format!("{tag}.clo"), text)], false, |_| {}, plan_edit)
}

/// Verifies one host program after `graph_edit` changes its lowered graphs.
fn verify_graph_edit(tag: &str, text: &str, graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static) -> Verdict {
    verify_with(tag, &[(&format!("{tag}.clo"), text)], false, graph_edit, |_, _| {})
}

/// Like [`verify_with`], choosing whether the direct A-normal-form verifier
/// enforces the nested-effect invariant.
fn verify_with_rule(
    tag: &str,
    text: &str,
    enforce_nested: bool,
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Prepared, &mut ActionPlan) + Send + 'static,
) -> Verdict {
    verify_rule(tag, &[(&format!("{tag}.clo"), text)], false, enforce_nested, graph_edit, plan_edit)
}

/// Verifies one unchanged host program with the direct nested-effect rule on.
fn verify_anf_program(tag: &str, text: &str) -> Verdict {
    verify_with_rule(tag, text, true, |_| {}, |_, _| {})
}

/// Verifies one host program after `graph_edit` with the nested-effect rule on.
fn verify_anf_graph_edit(tag: &str, text: &str, graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static) -> Verdict {
    verify_with_rule(tag, text, true, graph_edit, |_, _| {})
}

/// Verifies one host program after graph and plan edits with the nested-effect rule on.
fn verify_anf_edit(
    tag: &str,
    text: &str,
    graph_edit: impl FnOnce(&mut OwnershipOutput) + Send + 'static,
    plan_edit: impl FnOnce(&Prepared, &mut ActionPlan) + Send + 'static,
) -> Verdict {
    verify_with_rule(tag, text, true, graph_edit, plan_edit)
}

// ---------------------------------------------------------------------------
// Finding sites and editing operations.
// ---------------------------------------------------------------------------

/// The site of a statement or terminator itself.
fn root(block: usize, position: Position) -> OperandSite {
    OperandSite { block, position, path: Vec::new() }
}

/// The verifier's spelling of a statement or terminator site.
fn position_of(site: &OperandSite) -> String {
    match site.position {
        Position::Statement(index) => format!("block {} statement {index}", site.block),
        Position::Terminator => format!("block {} terminator", site.block),
    }
}

/// True when `place` is the plain local or parameter `name`.
fn is_named(place: &Place, name: &str) -> bool {
    place.projections.is_empty()
        && matches!(&place.base, PlaceBase::Local(local) | PlaceBase::Param(local) if local == name)
}

/// True when the operation target is the plain local or parameter `name`.
fn target_named(target: &Target, name: &str) -> bool {
    matches!(target, Target::Place(place) if is_named(place, name))
}

/// The root sites of every statement of `graph` matching `pred`, in block
/// and statement order.
fn sites_where(graph: &Function, pred: impl Fn(&Statement) -> bool) -> Vec<OperandSite> {
    let mut found = Vec::new();
    for (block, data) in graph.blocks.iter().enumerate() {
        for (index, instr) in data.statements.iter().enumerate() {
            if pred(&instr.statement) {
                found.push(root(block, Position::Statement(index)));
            }
        }
    }
    found
}

/// The one root site of a statement of `graph` matching `pred`.
fn site_where(tag: &str, what: &str, graph: &Function, pred: impl Fn(&Statement) -> bool) -> OperandSite {
    let found = sites_where(graph, pred);
    assert_eq!(found.len(), 1, "{tag}: expected one {what} in {}; found {found:?}", graph.name);
    found[0].clone()
}

/// The sites of every scope drop of the plain local or parameter `name`.
fn drops_of(graph: &Function, name: &str) -> Vec<OperandSite> {
    sites_where(graph, |statement| matches!(statement, Statement::Drop { place, .. } if is_named(place, name)))
}

/// The statement at a statement site.
fn statement_at<'g>(graph: &'g Function, site: &OperandSite) -> &'g Statement {
    let Position::Statement(index) = site.position else { panic!("{site:?} is not a statement") };
    &graph.blocks[site.block].statements[index].statement
}

/// The planned operations at `site` of the body at `index`, for editing.
fn ops_mut<'p>(tag: &str, plan: &'p mut ActionPlan, index: usize, site: &OperandSite) -> &'p mut Vec<Operation> {
    plan.bodies_mut()[index]
        .operations_mut(site)
        .unwrap_or_else(|| panic!("{tag}: the plan has no entry at {site:?}"))
}

/// The planned operations at `site` of the body at `index`.
fn ops_at<'p>(tag: &str, plan: &'p ActionPlan, index: usize, site: &OperandSite) -> &'p [Operation] {
    plan.bodies()[index].operations(site).unwrap_or_else(|| panic!("{tag}: the plan has no entry at {site:?}"))
}

/// The recipe of the first release planned at `site`.
fn release_recipe(tag: &str, plan: &ActionPlan, index: usize, site: &OperandSite) -> RecipeId {
    ops_at(tag, plan, index, site)
        .iter()
        .find_map(|op| match op {
            Operation::Release { recipe, .. } => Some(*recipe),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{tag}: no release planned at {site:?}"))
}

/// True when the operations release something.
fn releases(ops: &[Operation]) -> bool {
    ops.iter().any(|op| matches!(op, Operation::Release { .. } | Operation::ReleaseSaved { .. }))
}

/// Replaces the release planned at each site by no work, after checking
/// that each site does release.
fn remove_releases(tag: &str, plan: &mut ActionPlan, index: usize, sites: &[OperandSite]) {
    for site in sites {
        let ops = ops_mut(tag, plan, index, site);
        assert!(releases(ops), "{tag}: the unchanged plan releases at {site:?}: {ops:?}");
        *ops = vec![Operation::NoWork];
    }
}

// ---------------------------------------------------------------------------
// Programs.
// ---------------------------------------------------------------------------

/// Loops left through `break`, `continue` and their condition, nested two
/// deep, with owners in every loop body.
const LOOPS: &str = r#"module spec.verify.loops;

import { String, stringOf } from std.text;
import { print } from std.io;

func breakOnly(n: i32): i32 {
    let k: i32 = 0;
    while (k < n) {
        let s: String = stringOf("x");
        print(s);
        break;
    }
    return k;
}

func continueOnly(n: i32): i32 {
    let k: i32 = 0;
    while (k < n) {
        k = k + 1;
        let s: String = stringOf("y");
        print(s);
        continue;
    }
    return k;
}

func nested(n: i32): i32 {
    let total: i32 = 0;
    for (let i: i32 = 0; i < n; i++) {
        let a: String = stringOf("a");
        print(a);
        if (i == 1) {
            continue;
        }
        for (let j: i32 = 0; j < n; j++) {
            let b: String = stringOf("b");
            print(b);
            if (j == 2) {
                break;
            }
            total = total + 1;
        }
        if (i == 3) {
            break;
        }
    }
    return total;
}

func main(): i32 {
    return breakOnly(1) + continueOnly(2) + nested(4) - 8;
}
"#;

/// A struct whose first field is moved out, the other field read, the moved
/// field filled again and then read.
const FIELDS: &str = r#"module spec.verify.fields;

import { String, stringOf } from std.text;
import { print } from std.io;

struct Pair { a: String; b: String; }

func fields(): i32 {
    let p: Pair = Pair { a: stringOf("a"), b: stringOf("b") };
    let t: String = p.a;
    print(p.b);
    p.a = stringOf("c");
    print(p.a);
    print(t);
    return 0;
}

func main(): i32 {
    return fields();
}
"#;

/// A borrowed `T` read pinned before a later argument's update: at
/// `T = String` the lowering snapshots the caller's value into a temporary
/// that lends it, and nothing in the callee owns it.
const ALIAS: &str = r#"module spec.verify.alias;

import { String, stringOf } from std.text;

func view(a: str, b: i32): i32 {
    return i32(len(a)) * 10 + b;
}

func updated<T>(value: T, i: i32): i32 {
    let k: i32 = i;
    return view(value, k++);
}

func main(): i32 {
    let s: String = stringOf("abcd");
    return updated<String>(s, 5) - 45;
}
"#;

/// One generic body that transfers its taken parameter into a local and
/// returns it, used first at `i32` and then at `String`.
const GENERIC: &str = r#"module spec.verify.generic;

import { String, stringOf } from std.text;
import { print } from std.io;

func pass<T>(take x: T): T {
    let y: T = x;
    return y;
}

func main(): i32 {
    let i: i32 = pass<i32>(1);
    let w: String = pass<String>(stringOf("w"));
    print(w);
    return i - 1;
}
"#;

/// Two fills of one owner: the first over the zeroed declaration, the second
/// over the live first value.
const STORES: &str = r#"module spec.verify.stores;

import { String, stringOf } from std.text;
import { print } from std.io;

func overwrite(): i32 {
    let s: String = stringOf("a");
    s = stringOf("b");
    print(s);
    return 0;
}

func main(): i32 {
    return overwrite();
}
"#;

/// Two reached `defer` blocks with no ownership effect in one scope, and a
/// `defer` registered in one branch only.
const DEFERS: &str = r#"module spec.verify.defers;

import { print } from std.io;

func twoDefers(): i32 {
    print("body");
    defer { print("first"); }
    defer { print("second"); }
    return 0;
}

func sibling(flag: bool): i32 {
    if (flag) {
        defer { print("inner"); }
        print("then");
    } else {
        print("else");
    }
    return 0;
}

func main(): i32 {
    return twoDefers() + sibling(true);
}
"#;

/// Owners live across a `panic` branch, a possibly failing `assert`, a
/// possibly trapping division and a possibly trapping index, and a control
/// with the same branch shape and no abort.
const ABORTS: &str = r#"module spec.verify.aborts;

import { String, stringOf } from std.text;
import { print } from std.io;

func panicky(flag: bool): i32 {
    let s: String = stringOf("p");
    if (flag) {
        let t: String = stringOf("t");
        print(t);
        panic("stop");
    }
    print(s);
    return 0;
}

func calm(flag: bool): i32 {
    let s: String = stringOf("p");
    if (flag) {
        let t: String = stringOf("t");
        print(t);
        print("go on");
    }
    print(s);
    return 0;
}

func asserted(flag: bool): i32 {
    let s: String = stringOf("a");
    assert(flag, "must hold");
    print(s);
    return 0;
}

func trapped(d: i32): i32 {
    let s: String = stringOf("t");
    let q: i32 = 10 / d;
    print(s);
    return q;
}

func indexed(i: usize): i32 {
    let s: String = stringOf("i");
    let xs: u32[2] = [1, 2];
    let v: u32 = xs[i];
    print(s);
    return i32(v);
}

func main(): i32 {
    return panicky(false) + calm(false) + asserted(true) + trapped(1) + indexed(0) - 11;
}
"#;

/// The shapes the model must accept: a conditional move before a scope drop,
/// an early exit past an owner not yet declared, a statement temporary,
/// borrowed and `const` parameters, a handle deleter's own input, and a
/// pending result a returning `defer` overrides.
const SHAPES: &str = r#"module spec.verify.shapes;

import { String, stringOf } from std.text;
import { print } from std.io;

export handle Tok freedBy releaseTok;

ffi verifyshapes {
    func verify_shapes_alloc(id: u32): Tok;
    func verify_shapes_free(take t: Tok): void;
}

export func tok(id: u32): Tok {
    return verify_shapes_alloc(id);
}

export func releaseTok(take t: Tok): void {
    verify_shapes_free(take t);
}

func consume(take s: String): i32 {
    return 1;
}

func show(s: String): i32 {
    print(s);
    return 1;
}

func peek(const s: String): i32 {
    return i32(len(s));
}

func condMove(flag: bool): i32 {
    let s: String = stringOf("c");
    if (flag) {
        consume(take s);
    }
    return 0;
}

func early(flag: bool): i32 {
    if (flag) {
        return 1;
    }
    let s: String = stringOf("e");
    print(s);
    return 0;
}

func temps(): i32 {
    print(stringOf("t"));
    return 0;
}

func preempted(i: i32): String {
    defer {
        if (i == 2) {
            return stringOf("deferred");
        }
    }
    return stringOf("ordinary");
}

func main(): i32 {
    let s: String = stringOf("m");
    let t: Tok = tok(1);
    let p: String = preempted(2);
    print(p);
    return condMove(true) + early(false) + temps() + show(s) + peek(s) - 4;
}
"#;

/// Every program of this suite, by tag.
const PROGRAMS: [(&str, &str); 8] = [
    ("loops", LOOPS),
    ("fields", FIELDS),
    ("alias", ALIAS),
    ("generic", GENERIC),
    ("stores", STORES),
    ("defers", DEFERS),
    ("aborts", ABORTS),
    ("shapes", SHAPES),
];

// ---------------------------------------------------------------------------
// Violations.
// ---------------------------------------------------------------------------

/// A loop body left only through `break` releases its owner on that edge;
/// replacing that one release by no work leaves the owner live past the
/// scope, which is a missing drop on the break edge.
#[test]
fn should_report_a_missing_drop_when_the_only_break_edge_release_is_removed() {
    let tag = "break-release";
    expect_clean(tag, &verify_program(tag, LOOPS));
    let function = "spec.verify.loops::breakOnly";
    let block = lowered(tag, LOOPS, "breakOnly", move |graph| {
        let drops = drops_of(graph, "s");
        assert_eq!(drops.len(), 1, "{tag}: the break is the only exit of the loop body: {drops:?}");
        assert!(
            matches!(graph.blocks[drops[0].block].terminator, Terminator::Goto(_)),
            "{tag}: the release sits on the break edge"
        );
        drops[0].block
    });
    let verdict = verify_plan_edit(tag, LOOPS, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let drops = drops_of(prepared.graph(tag, function), "s");
        remove_releases(tag, plan, index, &drops);
    });
    expect_violation(tag, &verdict, Kind::MissingDrop, function, At::InBlocks(vec![block]));
}

/// A loop body left only through `continue` releases its owner on that edge;
/// removing that release is a missing drop on the continue edge.
#[test]
fn should_report_a_missing_drop_when_the_only_continue_edge_release_is_removed() {
    let tag = "continue-release";
    let function = "spec.verify.loops::continueOnly";
    let block = lowered(tag, LOOPS, "continueOnly", move |graph| {
        let drops = drops_of(graph, "s");
        assert_eq!(drops.len(), 1, "{tag}: the continue is the only exit of the loop body: {drops:?}");
        drops[0].block
    });
    let verdict = verify_plan_edit(tag, LOOPS, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let drops = drops_of(prepared.graph(tag, function), "s");
        remove_releases(tag, plan, index, &drops);
    });
    expect_violation(tag, &verdict, Kind::MissingDrop, function, At::InBlocks(vec![block]));
}

/// Analyzes `text` and answers `query` about the unchanged lowered graph of
/// the declared function `name`.
fn lowered<R: Send + 'static>(tag: &str, text: &str, name: &str, query: impl FnOnce(&Function) -> R + Send + 'static) -> R {
    let tag = tag.to_owned();
    let text = text.to_owned();
    let name = name.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis =
            analyze(Profile::Host, vec![SourceFile { path: format!("{tag}.clo"), text }], Mode::Full, true);
        let (_, ownership) = analysis.typed.as_ref().unwrap_or_else(|| panic!("{tag}: must type-check"));
        let graph = ownership
            .functions
            .iter()
            .find(|function| function.name == name && function.lambda_site.is_none())
            .unwrap_or_else(|| panic!("{tag}: no lowered {name}"));
        query(graph)
    })
}

/// After `p.a` is moved out, reading `p.a` before it is filled again is a
/// read after move at that read. The unchanged program reads the other field
/// at the same statement and verifies clean.
#[test]
fn should_report_a_read_after_move_of_a_transferred_field_before_its_refill() {
    let tag = "field-read";
    expect_clean(tag, &verify_program(tag, FIELDS));
    let function = "spec.verify.fields::fields";
    let site = lowered(tag, FIELDS, "fields", sibling_read);
    let verdict = verify_graph_edit(tag, FIELDS, |ownership| {
        let at = ownership.functions.iter().position(|function| function.name == "fields").expect("fields");
        let graph = &mut ownership.functions[at];
        let site = sibling_read(graph);
        let Position::Statement(index) = site.position else { unreachable!() };
        let Statement::Call { args, .. } = &mut graph.blocks[site.block].statements[index].statement else {
            unreachable!()
        };
        let ValueKind::Place(place) = &mut args[0].kind else { unreachable!() };
        place.projections = vec![Projection::Field("a".to_owned())];
    });
    expect_violation(tag, &verdict, Kind::ReadAfterMove, function, At::Exactly(position_of(&site)));
}

/// The call statement that reads `p.b` between the move of `p.a` and its
/// refill.
fn sibling_read(graph: &Function) -> OperandSite {
    let field = |place: &Place, name: &str| {
        matches!(&place.base, PlaceBase::Local(local) if local == "p")
            && place.projections == [Projection::Field(name.to_owned())]
    };
    let moved = site_where("field-read", "move of p.a", graph, |statement| {
        matches!(statement, Statement::Move { source, .. } if field(source, "a"))
    });
    let refill = site_where("field-read", "refill of p.a", graph, |statement| {
        matches!(statement, Statement::Assign { target, .. } if field(target, "a"))
    });
    let read = site_where("field-read", "read of p.b", graph, |statement| {
        matches!(statement, Statement::Call { args, .. }
            if args.len() == 1 && matches!(&args[0].kind, ValueKind::Place(place) if field(place, "b")))
    });
    assert!(moved < read && read < refill, "the read of p.b sits between the move of p.a and its refill");
    read
}

/// A lent snapshot of a borrowed `T` names the caller's live value at
/// `T = String`. Releasing it releases a second alias of a value its owner
/// still holds: a double release at that release.
#[test]
fn should_report_a_double_release_of_a_lent_snapshot_of_a_live_value() {
    let tag = "lent-alias";
    expect_clean(tag, &verify_program(tag, ALIAS));
    let function = "spec.verify.alias::updated<String>";
    let site = lowered(tag, ALIAS, "updated", snapshot_site);
    let verdict = verify_plan_edit(tag, ALIAS, move |prepared, plan| {
        let main = prepared.index(tag, "spec.verify.alias::main");
        let owner = drops_of(prepared.graph(tag, "spec.verify.alias::main"), "s");
        assert_eq!(owner.len(), 1, "{tag}: main drops its String once");
        let recipe = release_recipe(tag, plan, main, &owner[0]);
        let index = prepared.index(tag, function);
        let graph = prepared.graph(tag, function);
        let site = snapshot_site(graph);
        let Statement::Adopt { target, .. } = statement_at(graph, &site) else { unreachable!() };
        let target = target.clone();
        let ops = ops_mut(tag, plan, index, &site);
        assert!(!releases(ops), "{tag}: the unchanged plan never releases the lent snapshot: {ops:?}");
        ops.push(Operation::Release { target: Target::Place(target), recipe });
    });
    expect_violation(tag, &verdict, Kind::DoubleRelease, function, At::Exactly(position_of(&site)));
}

/// The statement that snapshots the borrowed parameter `value` into a
/// temporary.
fn snapshot_site(graph: &Function) -> OperandSite {
    site_where("lent-alias", "snapshot of value", graph, |statement| {
        matches!(statement, Statement::Adopt { target, value }
            if matches!(target.base, PlaceBase::Temp(_))
                && matches!(&value.kind, ValueKind::Place(place) if is_named(place, "value")))
    })
}

/// The owning instance of a generic body empties the source it transfers.
/// Keeping that instance's transfer and its later drop of the source but
/// removing the emptying fails verification for that instance alone; the
/// copy instance, verified first, stays clean, and the same edit applied to
/// the copy instance changes nothing.
#[test]
fn should_report_missing_source_emptying_for_the_owning_specialization_alone() {
    let tag = "instance-clear";
    expect_clean(tag, &verify_program(tag, GENERIC));
    let owning = "spec.verify.generic::pass<String>";
    let copying = "spec.verify.generic::pass<i32>";
    let (transfer, source_drop) = lowered(tag, GENERIC, "pass", move |graph| {
        let transfer = transfer_site(graph);
        let drops = drops_of(graph, "x");
        assert_eq!(drops.len(), 1, "{tag}: the source keeps one scope drop");
        assert_eq!(drops[0].block, transfer.block, "{tag}: one straight-line body");
        (transfer, drops[0].clone())
    });
    let block = transfer.block;

    let clear_of_x = |op: &Operation| matches!(op, Operation::Clear { target } if target_named(target, "x"));
    let verdict = verify_plan_edit(tag, GENERIC, move |prepared, plan| {
        assert!(
            prepared.index(tag, copying) < prepared.index(tag, owning),
            "{tag}: the copy instance is verified before the owning one"
        );
        let copy = prepared.index(tag, copying);
        let site = transfer_site(prepared.graph(tag, copying));
        assert!(
            !ops_at(tag, plan, copy, &site).iter().any(clear_of_x),
            "{tag}: the copy instance empties nothing"
        );
        let index = prepared.index(tag, owning);
        let ops = ops_mut(tag, plan, index, &site);
        assert!(
            ops.iter().any(|op| matches!(op, Operation::Store { transfer: true, .. })),
            "{tag}: the owning instance transfers: {ops:?}"
        );
        assert_eq!(ops.iter().filter(|op| clear_of_x(*op)).count(), 1, "{tag}: and empties x once: {ops:?}");
        ops.retain(|op| !clear_of_x(op));
        let drops = drops_of(prepared.graph(tag, owning), "x");
        assert!(releases(ops_at(tag, plan, index, &drops[0])), "{tag}: the later drop of x is kept");
    });
    let mut positions = vec![position_of(&transfer), position_of(&source_drop)];
    if let Position::Statement(drop) = source_drop.position {
        if drop > 0 {
            // The scope exit marker that starts the source's cleanup.
            positions.push(format!("block {block} statement {}", drop - 1));
        }
    }
    expect_violation(tag, &verdict, Kind::MissingSourceEmptying, owning, At::AnyOf(positions));

    let verdict = verify_plan_edit(tag, GENERIC, move |prepared, plan| {
        let copy = prepared.index(tag, copying);
        let site = transfer_site(prepared.graph(tag, copying));
        ops_mut(tag, plan, copy, &site).retain(|op| !clear_of_x(op));
    });
    expect_clean(&format!("{tag}: the copy instance alone"), &verdict);
}

/// The transfer of `x` into `y`.
fn transfer_site(graph: &Function) -> OperandSite {
    site_where("instance-clear", "transfer of x", graph, |statement| {
        matches!(statement, Statement::Move { target, source } if is_named(target, "y") && is_named(source, "x"))
    })
}

/// The sites of the first and second fills of `s` in `overwrite`.
fn fills(graph: &Function) -> (OperandSite, OperandSite) {
    let found = sites_where(graph, |statement| matches!(statement, Statement::Assign { target, .. } if is_named(target, "s")));
    assert_eq!(found.len(), 2, "two fills of s: {found:?}");
    (found[0].clone(), found[1].clone())
}

/// Removes the release of the old `s` from the chosen fills.
fn strip_fill_releases(tag: &'static str, first: bool, second: bool) -> Verdict {
    verify_plan_edit(tag, STORES, move |prepared, plan| {
        let function = "spec.verify.stores::overwrite";
        let index = prepared.index(tag, function);
        let (one, two) = fills(prepared.graph(tag, function));
        for (site, chosen) in [(one, first), (two, second)] {
            if chosen {
                let ops = ops_mut(tag, plan, index, &site);
                let before = ops.len();
                ops.retain(|op| !matches!(op, Operation::Release { target, .. } if target_named(target, "s")));
                assert_eq!(ops.len() + 1, before, "{tag}: the fill releases the old s once");
                assert!(
                    ops.iter().any(|op| matches!(op, Operation::Store { .. })),
                    "{tag}: the fill still stores"
                );
            }
        }
    })
}

/// The second fill of `s` replaces a live value: without its release the
/// old value is overwritten, which is a live overwrite at that store.
#[test]
fn should_report_a_live_overwrite_when_a_fill_replaces_a_live_occupant_without_release() {
    let tag = "live-overwrite";
    expect_clean(tag, &verify_program(tag, STORES));
    let second = position_of(&lowered(tag, STORES, "overwrite", move |graph| fills(graph).1));
    let function = "spec.verify.stores::overwrite";
    expect_violation(tag, &strip_fill_releases(tag, false, true), Kind::LiveOverwrite, function, At::Exactly(second.clone()));
    // With both fills' releases removed the first store still fills a zeroed
    // declaration, so the violation is at the second store.
    expect_violation(
        "live-overwrite-both",
        &strip_fill_releases("live-overwrite-both", true, true),
        Kind::LiveOverwrite,
        function,
        At::Exactly(second),
    );
}

/// The first fill of `s` stores into the zeroed declaration: removing its
/// release of the (empty) old value overwrites nothing live.
#[test]
fn should_accept_a_first_fill_without_release_over_zeroed_storage() {
    let tag = "zero-fill";
    expect_clean(tag, &strip_fill_releases(tag, true, false));
}

/// The graph's registration of one of two reached, ownership-neutral `defer`
/// blocks is removed while the lowering's own record of where it runs stays:
/// the exit no longer runs a reached `defer`.
#[test]
fn should_report_an_invalid_cleanup_continuation_when_a_reached_defer_is_omitted() {
    let tag = "defer-omitted";
    expect_clean(tag, &verify_program(tag, DEFERS));
    let verdict = verify_graph_edit(tag, DEFERS, |ownership| {
        let graph = twodefers_mut(ownership);
        let registrations = defer_sites(graph);
        assert_eq!(registrations.len(), 2, "two defer registrations");
        let Position::Statement(index) = registrations[0].position else { unreachable!() };
        graph.blocks[registrations[0].block].statements[index].statement = Statement::Nop;
    });
    expect_violation(tag, &verdict, Kind::InvalidCleanupContinuation, "spec.verify.defers::twoDefers", At::Anywhere);
}

/// The two registrations trade their order numbers, so the exit runs the
/// first-registered block first. Cleanup runs in reverse order of the
/// registrations the path reached, so this is a reordering.
#[test]
fn should_report_an_invalid_cleanup_continuation_when_reached_defers_are_reordered() {
    let tag = "defer-reordered";
    let verdict = verify_graph_edit(tag, DEFERS, |ownership| {
        let graph = twodefers_mut(ownership);
        let registrations = defer_sites(graph);
        assert_eq!(registrations.len(), 2, "two defer registrations");
        let orders: Vec<u32> = registrations.iter().map(|site| defer_of(graph, site).1).collect();
        assert!(orders[0] < orders[1], "the first registration has the lower order: {orders:?}");
        for (site, order) in registrations.iter().zip([orders[1], orders[0]]) {
            let Position::Statement(index) = site.position else { unreachable!() };
            if let Statement::Defer { order: slot, .. } = &mut graph.blocks[site.block].statements[index].statement {
                *slot = order;
            }
        }
    });
    expect_violation(tag, &verdict, Kind::InvalidCleanupContinuation, "spec.verify.defers::twoDefers", At::Anywhere);
}

/// The normal tail of the newer `defer` block, which resumes the older
/// registrations, is sent into the older block's body instead: a sibling
/// entry that no activation reaches.
#[test]
fn should_report_an_invalid_cleanup_continuation_when_a_defer_tail_is_misrouted() {
    let tag = "defer-misrouted";
    let verdict = verify_graph_edit(tag, DEFERS, |ownership| {
        let graph = twodefers_mut(ownership);
        let registrations = defer_sites(graph);
        assert_eq!(registrations.len(), 2, "two defer registrations");
        let (older, _) = defer_of(graph, &registrations[0]);
        let (newer, _) = defer_of(graph, &registrations[1]);
        assert!(
            matches!(graph.blocks[newer].terminator, Terminator::Unreachable),
            "the newer block's normal tail resumes the older registrations"
        );
        graph.blocks[newer].terminator = Terminator::Goto(older);
    });
    expect_violation(tag, &verdict, Kind::InvalidCleanupContinuation, "spec.verify.defers::twoDefers", At::Anywhere);
}

/// The deferred body's entry block and the registration order of the `defer`
/// at `site`.
fn defer_of(graph: &Function, site: &OperandSite) -> (usize, u32) {
    match statement_at(graph, site) {
        Statement::Defer { block, order, .. } => (*block, *order),
        other => panic!("{site:?} is a defer registration, not {other:?}"),
    }
}

/// The lowered `twoDefers`.
fn twodefers_mut(ownership: &mut OwnershipOutput) -> &mut Function {
    let at = ownership.functions.iter().position(|function| function.name == "twoDefers").expect("twoDefers");
    &mut ownership.functions[at]
}

/// The sites of every `defer` registration.
fn defer_sites(graph: &Function) -> Vec<OperandSite> {
    sites_where(graph, |statement| matches!(statement, Statement::Defer { .. }))
}

/// A release removed from a statement temporary's drain leaves the
/// temporary live past its statement: a missing drop.
#[test]
fn should_report_a_missing_drop_when_a_statement_temporary_release_is_removed() {
    let tag = "temp-release";
    let function = "spec.verify.shapes::temps";
    let verdict = verify_plan_edit(tag, SHAPES, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let drains = sites_where(prepared.graph(tag, function), |statement| matches!(statement, Statement::ReleaseTemp(_)));
        assert_eq!(drains.len(), 1, "{tag}: one statement temporary is released: {drains:?}");
        remove_releases(tag, plan, index, &drains);
    });
    expect_violation(tag, &verdict, Kind::MissingDrop, function, At::Anywhere);
}

/// An early return before `s` is declared drops `s` while it is still the
/// zeroed declaration, which is valid. The normal exit holds the live value:
/// without its release that exit is a missing drop, reported there and not at
/// the early exit.
#[test]
fn should_report_a_missing_drop_at_the_normal_exit_and_not_at_an_early_exit_over_zero_storage() {
    let tag = "early-exit";
    let function = "spec.verify.shapes::early";
    let block = lowered(tag, SHAPES, "early", move |graph| {
        let drops = drops_of(graph, "s");
        assert_eq!(drops.len(), 1, "{tag}: one scope drop of s: {drops:?}");
        drops[0].block
    });
    let verdict = verify_plan_edit(tag, SHAPES, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let drops = drops_of(prepared.graph(tag, function), "s");
        remove_releases(tag, plan, index, &drops);
    });
    expect_violation(tag, &verdict, Kind::MissingDrop, function, At::InBlocks(vec![block]));
}

/// A conditional move empties `s` on one branch only; the scope drop is
/// still needed for the other branch, so removing it is a missing drop.
#[test]
fn should_report_a_missing_drop_when_the_drop_after_a_conditional_move_is_removed() {
    let tag = "conditional-move";
    let function = "spec.verify.shapes::condMove";
    let verdict = verify_plan_edit(tag, SHAPES, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let drops = drops_of(prepared.graph(tag, function), "s");
        remove_releases(tag, plan, index, &drops);
    });
    let block = lowered(tag, SHAPES, "condMove", move |graph| drops_of(graph, "s")[0].block);
    expect_violation(tag, &verdict, Kind::MissingDrop, function, At::InBlocks(vec![block]));
}

// ---------------------------------------------------------------------------
// Abort edges.
// ---------------------------------------------------------------------------

/// The releases planned at drops that follow a `panic` call in its own
/// block: the edge only the aborting path takes.
fn after_panic(graph: &Function) -> Vec<OperandSite> {
    let panic = site_where("abort", "panic call", graph, |statement| {
        matches!(statement, Statement::Call { callee, .. } if callee == "panic")
    });
    let Position::Statement(at) = panic.position else { unreachable!() };
    sites_where(graph, |statement| matches!(statement, Statement::Drop { .. }))
        .into_iter()
        .filter(|site| site.block == panic.block && matches!(site.position, Position::Statement(index) if index > at))
        .collect()
}

/// `panic` aborts without the ladder, so the drop of `t` that follows it is
/// on an abort-only edge: removing that release still verifies clean.
#[test]
fn should_accept_removing_a_release_on_the_abort_only_edge_of_a_panic() {
    let tag = "panic-edge";
    expect_clean(tag, &verify_program(tag, ABORTS));
    let function = "spec.verify.aborts::panicky";
    let verdict = verify_plan_edit(tag, ABORTS, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let sites = after_panic(prepared.graph(tag, function));
        assert!(!sites.is_empty(), "{tag}: the lowering drops t after the panic call");
        remove_releases(tag, plan, index, &sites);
    });
    expect_clean(tag, &verdict);
}

/// The side of the `panic` branch that carries on still owes the release of
/// `s`: removing it is a missing drop.
#[test]
fn should_report_a_missing_drop_on_the_surviving_side_of_a_panic() {
    let tag = "panic-survivor";
    let function = "spec.verify.aborts::panicky";
    let block = lowered(tag, ABORTS, "panicky", move |graph| drops_of(graph, "s")[0].block);
    let verdict = verify_plan_edit(tag, ABORTS, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let drops = drops_of(prepared.graph(tag, function), "s");
        assert_eq!(drops.len(), 1, "{tag}: one scope drop of s");
        remove_releases(tag, plan, index, &drops);
    });
    expect_violation(tag, &verdict, Kind::MissingDrop, function, At::InBlocks(vec![block]));
}

/// The same branch without the `panic` ends normally, so the drop of `t` is
/// owed: the exemption comes from the abort, not from the branch shape.
#[test]
fn should_report_a_missing_drop_in_the_same_branch_without_an_abort() {
    let tag = "calm-branch";
    let function = "spec.verify.aborts::calm";
    let block = lowered(tag, ABORTS, "calm", move |graph| drops_of(graph, "t")[0].block);
    let verdict = verify_plan_edit(tag, ABORTS, move |prepared, plan| {
        let index = prepared.index(tag, function);
        let drops = drops_of(prepared.graph(tag, function), "t");
        assert_eq!(drops.len(), 1, "{tag}: one scope drop of t");
        remove_releases(tag, plan, index, &drops);
    });
    expect_violation(tag, &verdict, Kind::MissingDrop, function, At::InBlocks(vec![block]));
}

/// Removes the release of `s` from the function `name` of the abort program
/// and requires a missing drop at its exit: the success side of a possible
/// abort is not exempt.
fn check_survivor(tag: &'static str, name: &'static str) {
    let function = format!("spec.verify.aborts::{name}");
    let block = lowered(tag, ABORTS, name, move |graph| drops_of(graph, "s")[0].block);
    let label = function.clone();
    let verdict = verify_plan_edit(tag, ABORTS, move |prepared, plan| {
        let index = prepared.index(tag, &label);
        let drops = drops_of(prepared.graph(tag, &label), "s");
        assert_eq!(drops.len(), 1, "{tag}: one scope drop of s");
        remove_releases(tag, plan, index, &drops);
    });
    expect_violation(tag, &verdict, Kind::MissingDrop, &function, At::InBlocks(vec![block]));
}

/// A passing `assert` carries on: the owner it was guarding is still owed
/// its release.
#[test]
fn should_report_a_missing_drop_on_the_success_side_of_an_assert() {
    check_survivor("assert-survivor", "asserted");
}

/// A division that did not trap carries on: the owner is still owed its
/// release.
#[test]
fn should_report_a_missing_drop_on_the_success_side_of_a_division_trap() {
    check_survivor("division-survivor", "trapped");
}

/// An index that was in range carries on: the owner is still owed its
/// release.
#[test]
fn should_report_a_missing_drop_on_the_success_side_of_an_index_trap() {
    check_survivor("index-survivor", "indexed");
}

// ---------------------------------------------------------------------------
// Clean shapes.
// ---------------------------------------------------------------------------

/// Every program of this suite verifies clean, in the ordinary and the
/// forced-helper mode: loops left by fallthrough, `break` and `continue`,
/// nested; a partial field move with an unrelated field read, a refill and a
/// read after it; an adopted temporary; a lent snapshot; a copy and an owning
/// instance; `defer` registrations; abort paths; a conditional move before a
/// scope drop; an early exit over zero storage; a statement temporary;
/// borrowed, `const` and deleter parameters; and a pending result overridden
/// by a returning `defer`.
#[test]
fn should_verify_every_program_of_this_suite_clean() {
    for (tag, text) in PROGRAMS {
        for forced in [false, true] {
            let verdict = verify_with(tag, &[(&format!("{tag}.clo"), text)], forced, |_| {}, |_, _| {});
            expect_clean(&format!("{tag} (forced helpers: {forced})"), &verdict);
        }
    }
}

/// Releasing an already released or moved-from place again is a null-safe
/// release of empty storage: doubling the scope release of a possibly moved
/// owner and of a live owner both verify clean.
#[test]
fn should_accept_a_repeated_release_of_an_emptied_place() {
    let tag = "repeated-empty";
    let verdict = verify_plan_edit(tag, SHAPES, move |prepared, plan| {
        for (function, name) in [("spec.verify.shapes::condMove", "s"), ("spec.verify.shapes::main", "s")] {
            let index = prepared.index(tag, function);
            let drops = drops_of(prepared.graph(tag, function), name);
            assert_eq!(drops.len(), 1, "{tag}: {function} drops {name} once");
            let ops = ops_mut(tag, plan, index, &drops[0]);
            let release = ops
                .iter()
                .find(|op| matches!(op, Operation::Release { target, .. } if target_named(target, name)))
                .cloned()
                .unwrap_or_else(|| panic!("{tag}: {function} releases {name} at its drop"));
            ops.push(release);
        }
    });
    expect_clean(tag, &verdict);
}

/// The repository's run suite: every program, each compiled alone.
fn run_suite() -> Vec<(String, String)> {
    let dir = repo_root().join("spec").join("tests").join("run");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "clo"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
            (path.file_name().expect("a file name").to_string_lossy().into_owned(), text)
        })
        .collect()
}

/// Every program of the run suite verifies clean in both helper modes; their
/// faults happen at run time and change nothing the verifier checks.
#[test]
fn should_verify_every_run_suite_program_clean() {
    let programs = run_suite();
    assert!(programs.len() >= 6, "the run suite has its programs: {}", programs.len());
    for (name, text) in programs {
        for forced in [false, true] {
            let verdict = verify_with(&name, &[(&name, &text)], forced, |_| {}, |_, _| {});
            expect_clean(&format!("{name} (forced helpers: {forced})"), &verdict);
        }
    }
}

// ---------------------------------------------------------------------------
// Unresolved decisions.
// ---------------------------------------------------------------------------

/// A program with one empty function the hand-built graphs replace.
const CONTRIVED: &str = r#"module spec.verify.contrived;

func probe(): void {
}

func main(): i32 {
    probe();
    return 0;
}
"#;

/// Plans the contrived program with `probe` replaced by `graph`; returns the
/// planning error's function, site and text, or `None` when planning
/// succeeded.
fn plan_contrived(graph: Function) -> Option<(String, Option<OperandSite>, String)> {
    clc::stack::run_on_compiler_stack(move || {
        let mut analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "contrived.clo".to_owned(), text: CONTRIVED.to_owned() }],
            Mode::Full,
            true,
        );
        let loaded = analysis.loaded.take().expect("a loaded program");
        let (sema, mut ownership) = analysis.typed.take().expect("the program type-checks");
        let at = ownership
            .functions
            .iter()
            .position(|function| function.name == "probe" && function.lambda_site.is_none())
            .expect("the lowered probe");
        let module = ownership.functions[at].module.clone();
        let mut graph = graph;
        graph.module = module;
        ownership.functions[at] = graph;
        let program = match concrete::prepare(&loaded, &sema, &ownership) {
            Ok(program) => program,
            Err(error) => return Some((error.function.clone(), None, error.to_string())),
        };
        match actions::plan(&loaded, &sema, &ownership, &program, false) {
            Ok(_) => None,
            Err(error) => Some((error.function.clone(), error.site.clone(), error.to_string())),
        }
    })
}

/// A graph for `probe` whose only temporary has type `ty` and is released by
/// a statement (or by the return when `on_return` is set).
fn release_graph(ty: Ty, on_return: bool) -> Function {
    let mut builder = Builder::new("probe", Vec::new(), Ty::void());
    builder.add_scope(None, false, Span::default());
    let temp = builder.add_temp(ty.clone());
    let release = Release { target: ReleaseTarget::Temp(temp), ty };
    if on_return {
        builder.terminate(Terminator::Return { value: None, releases: vec![release] });
    } else {
        builder.emit(Statement::ReleaseTemp(release));
        builder.terminate(Terminator::Return { value: None, releases: Vec::new() });
    }
    builder.finish()
}

/// A release whose type cannot be resolved stops planning with an error
/// naming the function and the release's site, in debug and release builds:
/// it never plans as a copy or a skipped release. The same graph with a
/// `String` temporary plans.
#[test]
fn should_stop_planning_at_an_unresolved_release_in_every_build() {
    for (on_return, site) in [(false, root(0, Position::Statement(0))), (true, root(0, Position::Terminator))] {
        let tag = if on_return { "unresolved-return" } else { "unresolved-statement" };
        let failure = plan_contrived(release_graph(Ty::unknown(), on_return))
            .unwrap_or_else(|| panic!("{tag}: an unresolved release must stop planning before any C is written"));
        let (function, error_site, message) = failure;
        assert!(function.contains("probe"), "{tag}: the error names the function: {function}: {message}");
        assert_eq!(error_site, Some(site), "{tag}: the error names the release's site: {message}");
        assert_eq!(
            plan_contrived(release_graph(Ty::handle("String"), on_return)),
            None,
            "{tag}: the resolved release plans"
        );
    }
}

/// A transfer whose source is reached through a value of a type parameter is
/// an obligation of the instance: an unknown type there stops planning for
/// that instance instead of planning a copy.
#[test]
fn should_stop_planning_at_an_untyped_source_reached_through_a_type_parameter() {
    let program = "module spec.verify.opaque;\nimport { String, stringOf } from std.text;\nfunc g<T>(x: T): i32 { return 0; }\nfunc main(): i32 { let s = stringOf(\"s\"); return g<String>(s); }\n";
    let plan_with_graph = |through_param: bool| -> Option<String> {
        let text = program.to_owned();
        clc::stack::run_on_compiler_stack(move || {
            let mut analysis =
                analyze(Profile::Host, vec![SourceFile { path: "opaque.clo".to_owned(), text }], Mode::Full, true);
            let loaded = analysis.loaded.take().expect("a loaded program");
            let (sema, mut ownership) = analysis.typed.take().expect("the program type-checks");
            let at = ownership.functions.iter().position(|function| function.name == "g").expect("g");
            let module = ownership.functions[at].module.clone();
            let param_ty = Ty { kind: TyKind::Param("T".to_owned()), nullable: false };
            let mut builder = Builder::new(
                "g",
                vec![Param { name: "x".to_owned(), ty: param_ty.clone(), mode: ParamMode::Borrow }],
                Ty::i32_ty(),
            );
            builder.add_scope(None, false, Span::default());
            builder.add_local("y", Ty::unknown());
            let source = if through_param {
                Place { base: PlaceBase::Param("x".to_owned()), projections: vec![Projection::Field("v".to_owned())], ty: Ty::unknown() }
            } else {
                Place { base: PlaceBase::Local("y".to_owned()), projections: Vec::new(), ty: Ty::unknown() }
            };
            let target = Place { base: PlaceBase::Local("y".to_owned()), projections: Vec::new(), ty: Ty::unknown() };
            builder.emit(Statement::Move { target, source });
            builder.terminate(Terminator::Return {
                value: Some(Value::new(Ty::i32_ty(), ValueKind::Int(0))),
                releases: Vec::new(),
            });
            let mut function = builder.finish();
            function.module = module;
            ownership.functions[at] = function;
            let program = match concrete::prepare(&loaded, &sema, &ownership) {
                Ok(program) => program,
                Err(error) => return Some(error.to_string()),
            };
            actions::plan(&loaded, &sema, &ownership, &program, false).err().map(|error| error.to_string())
        })
    };
    let error = plan_with_graph(true).expect("a member of T with an unknown type is an obligation that stops planning");
    assert!(error.contains("g<String>"), "the error names the instance: {error}");
    assert_eq!(plan_with_graph(false), None, "the same untyped move with no type-parameter origin plans");
}

// ---------------------------------------------------------------------------
// A-normal-form nested effects.
// ---------------------------------------------------------------------------

const ANF: &str = r#"module spec.verify.anf;

func helper(): i32 { return 7; }

func clean(a: i32, b: i32, c: bool): i32 {
    let sum: i32 = a + b;
    let pick: i32 = c ? a : b;
    let call: i32 = helper();
    let result: i32 = sum + pick + call;
    return result;
}

func main(): i32 {
    let r: i32 = clean(1, 2, true);
    return r;
}
"#;

const ANF_CHECK: &str = r#"module spec.verify.anfcheck;

func helper(): i32 { return 7; }

func indexed(xs: i32[4], i: i32): i32 {
    let y: i32 = xs[i];
    return y;
}

func main(): i32 { return 0; }
"#;

/// A call to `helper` returning `ty`.
fn nested_call(ty: Ty) -> Value {
    Value::new(
        ty,
        ValueKind::Call {
            callee: "helper".to_owned(),
            type_args: Vec::new(),
            args: Vec::new(),
            receiver: None,
        },
    )
}

/// The lowered declared function `name` of the test program, mutably.
fn named_function_mut<'a>(tag: &str, ownership: &'a mut OwnershipOutput, name: &str) -> &'a mut Function {
    ownership
        .functions
        .iter_mut()
        .find(|function| function.name == name && function.lambda_site.is_none())
        .unwrap_or_else(|| panic!("{tag}: no lowered function {name}"))
}

/// The value assigned to the local `name` in `graph`.
fn named_assign_value_mut<'g>(tag: &str, graph: &'g mut Function, name: &str) -> &'g mut Value {
    for block in &mut graph.blocks {
        for instr in &mut block.statements {
            if let Statement::Assign { target, value } = &mut instr.statement {
                if is_named(target, name) {
                    return value;
                }
            }
        }
    }
    panic!("{tag}: no assignment to {name}");
}

/// Inserts a bounds check over the pure operands of the first indexed read;
/// when `nested`, the index operand is a call instead.
fn inject_bounds_check(tag: &str, graph: &mut Function, nested: bool) {
    let entry = graph.entry;
    let mut found = None;
    for block in &graph.blocks {
        for instr in &block.statements {
            if let Statement::Assign {
                value: Value { kind: ValueKind::Index { base, index }, .. },
                ..
            } = &instr.statement
            {
                found = Some((base.as_ref().clone(), index.as_ref().clone(), instr.span.clone()));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let (base, index, span) = found.unwrap_or_else(|| panic!("{tag}: an indexed read"));
    let index = if nested {
        let ty = index.ty.clone();
        nested_call(ty)
    } else {
        index
    };
    let statement = Statement::Check {
        code: CheckCode::Bounds,
        operands: CheckOperands::Bounds { base, index },
    };
    graph.blocks[entry].statements.insert(0, Instr { span, statement });
}

/// Inserts an obsolete statement-level guard at the entry of `graph`.
fn inject_guards(tag: &str, graph: &mut Function) {
    let entry = graph.entry;
    let span = graph.blocks[entry]
        .statements
        .first()
        .map(|instr| instr.span.clone())
        .unwrap_or_else(|| panic!("{tag}: an entry statement"));
    graph.blocks[entry].statements.insert(
        0,
        Instr {
            span,
            statement: Statement::Guards { checks: Vec::new() },
        },
    );
}

/// A clean A-normal-form graph passes the direct nested-effect verifier.
#[test]
fn should_verify_a_clean_anf_graph_with_the_nested_effect_rule_enabled() {
    let tag = "anf-clean";
    expect_clean(tag, &verify_anf_program(tag, ANF));
}

/// A call injected into a binary operand is reported at the assignment.
#[test]
fn should_report_a_nested_effect_for_a_call_in_a_binary_operand() {
    let tag = "anf-binary-call";
    let function = "spec.verify.anf::clean";
    let at = lowered(tag, ANF, "clean", move |graph| {
        let site = site_where(tag, "sum fill", graph, |statement| {
            matches!(statement, Statement::Assign { target, .. } if is_named(target, "sum"))
        });
        position_of(&site)
    });
    let verdict = verify_anf_graph_edit(tag, ANF, move |ownership| {
        let graph = named_function_mut(tag, ownership, "clean");
        let value = named_assign_value_mut(tag, graph, "sum");
        let ValueKind::Binary { left, .. } = &mut value.kind else {
            panic!("{tag}: sum is a binary expression");
        };
        let ty = left.ty.clone();
        **left = nested_call(ty);
    });
    expect_violation(tag, &verdict, Kind::NestedEffect, function, At::Exactly(at));
}

/// A call injected into a conditional arm is reported at the assignment.
#[test]
fn should_report_a_nested_effect_for_a_call_in_a_conditional_arm() {
    let tag = "anf-conditional-call";
    let function = "spec.verify.anf::clean";
    let at = lowered(tag, ANF, "clean", move |graph| {
        let site = site_where(tag, "pick fill", graph, |statement| {
            matches!(statement, Statement::Assign { target, .. } if is_named(target, "pick"))
        });
        position_of(&site)
    });
    let verdict = verify_anf_graph_edit(tag, ANF, move |ownership| {
        let graph = named_function_mut(tag, ownership, "clean");
        let value = named_assign_value_mut(tag, graph, "pick");
        let ValueKind::Conditional { then_value, .. } = &mut value.kind else {
            panic!("{tag}: pick is a conditional expression");
        };
        let ty = then_value.ty.clone();
        **then_value = nested_call(ty);
    });
    expect_violation(tag, &verdict, Kind::NestedEffect, function, At::Exactly(at));
}

/// Pure check operands with a planned decision verify clean.
#[test]
fn should_accept_a_check_statement_with_pure_operands() {
    let tag = "anf-check-clean";
    let verdict = verify_anf_graph_edit(tag, ANF_CHECK, move |ownership| {
        let graph = named_function_mut(tag, ownership, "indexed");
        inject_bounds_check(tag, graph, false);
    });
    expect_clean(tag, &verdict);
}

/// A call injected into a check operand is reported at the check statement.
#[test]
fn should_report_a_nested_effect_for_a_call_in_a_check_operand() {
    let tag = "anf-check-call";
    let function = "spec.verify.anfcheck::indexed";
    let at = lowered(tag, ANF_CHECK, "indexed", move |graph| {
        format!("block {} statement 0", graph.entry)
    });
    let verdict = verify_anf_graph_edit(tag, ANF_CHECK, move |ownership| {
        let graph = named_function_mut(tag, ownership, "indexed");
        inject_bounds_check(tag, graph, true);
    });
    expect_violation(tag, &verdict, Kind::NestedEffect, function, At::Exactly(at));
}

/// A check statement with no planned decision is reported at the check site.
#[test]
fn should_report_a_nested_effect_for_a_check_without_a_planned_decision() {
    let tag = "anf-check-decision";
    let function = "spec.verify.anfcheck::indexed";
    let at = lowered(tag, ANF_CHECK, "indexed", move |graph| {
        format!("block {} statement 0", graph.entry)
    });
    let expected = at.clone();
    let verdict = verify_anf_edit(
        tag,
        ANF_CHECK,
        move |ownership| {
            let graph = named_function_mut(tag, ownership, "indexed");
            inject_bounds_check(tag, graph, false);
        },
        move |prepared, plan| {
            let index = prepared.index(tag, function);
            plan.bodies_mut()[index].forget_check(&root(0, Position::Statement(0)));
        },
    );
    expect_violation(tag, &verdict, Kind::NestedEffect, function, At::Exactly(expected));
}

/// An update operator or an obsolete guard statement is a nested effect.
#[test]
fn should_report_a_nested_effect_for_an_update_value_and_statement_guards() {
    let function = "spec.verify.anf::clean";
    let update_tag = "anf-update";
    let at = lowered(update_tag, ANF, "clean", move |graph| {
        let site = site_where(update_tag, "sum fill", graph, |statement| {
            matches!(statement, Statement::Assign { target, .. } if is_named(target, "sum"))
        });
        position_of(&site)
    });
    let verdict = verify_anf_graph_edit(update_tag, ANF, move |ownership| {
        let graph = named_function_mut(update_tag, ownership, "clean");
        let value = named_assign_value_mut(update_tag, graph, "sum");
        let ValueKind::Binary { left, .. } = &mut value.kind else {
            panic!("{update_tag}: sum is a binary expression");
        };
        let ty = left.ty.clone();
        let operand = left.clone();
        **left = Value::new(
            ty,
            ValueKind::Unary {
                op: UnaryOp::PostIncrement,
                operand,
            },
        );
    });
    expect_violation(update_tag, &verdict, Kind::NestedEffect, function, At::Exactly(at));

    let guard_tag = "anf-guards";
    let guard_at = lowered(guard_tag, ANF, "clean", move |graph| {
        format!("block {} statement 0", graph.entry)
    });
    let verdict = verify_anf_graph_edit(guard_tag, ANF, move |ownership| {
        let graph = named_function_mut(guard_tag, ownership, "clean");
        inject_guards(guard_tag, graph);
    });
    expect_violation(guard_tag, &verdict, Kind::NestedEffect, function, At::Exactly(guard_at));
}

/// A call injected into a return value is reported at the terminator.
#[test]
fn should_report_a_nested_effect_for_a_call_in_a_terminator_value() {
    let tag = "anf-return-call";
    let function = "spec.verify.anf::clean";
    let at = lowered(tag, ANF, "clean", move |graph| {
        let block = graph
            .blocks
            .iter()
            .position(|block| matches!(block.terminator, Terminator::Return { .. }))
            .unwrap_or_else(|| panic!("{tag}: a return terminator"));
        format!("block {block} terminator")
    });
    let verdict = verify_anf_graph_edit(tag, ANF, move |ownership| {
        let graph = named_function_mut(tag, ownership, "clean");
        let block = graph
            .blocks
            .iter_mut()
            .find(|block| matches!(block.terminator, Terminator::Return { value: Some(_), .. }))
            .unwrap_or_else(|| panic!("{tag}: a value return"));
        let Terminator::Return { value: Some(value), .. } = &mut block.terminator else {
            unreachable!()
        };
        let ty = value.ty.clone();
        *value = nested_call(ty);
    });
    expect_violation(tag, &verdict, Kind::NestedEffect, function, At::Exactly(at));
}

/// Default enforcement stays off until the lowering is A-normal form.
#[test]
#[ignore = "nested effect default enforcement is enabled once lowering is A-normal form"]
fn should_enforce_nested_effect_by_default_once_lowering_is_anf() {
    let tag = "anf-default";
    let function = "spec.verify.anf::clean";
    let at = lowered(tag, ANF, "clean", move |graph| {
        let site = site_where(tag, "sum fill", graph, |statement| {
            matches!(statement, Statement::Assign { target, .. } if is_named(target, "sum"))
        });
        position_of(&site)
    });
    let verdict = verify_graph_edit(tag, ANF, move |ownership| {
        let graph = named_function_mut(tag, ownership, "clean");
        let value = named_assign_value_mut(tag, graph, "sum");
        let ValueKind::Binary { left, .. } = &mut value.kind else {
            panic!("{tag}: sum is a binary expression");
        };
        let ty = left.ty.clone();
        **left = nested_call(ty);
    });
    expect_violation(tag, &verdict, Kind::NestedEffect, function, At::Exactly(at));
}

// ---------------------------------------------------------------------------
// The driver.
// ---------------------------------------------------------------------------

/// How long one compiler run may take before it counts as a hang.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(120);

/// The exit status of a compiler panic.
const PANIC_STATUS: i32 = 101;

/// The fixed prefix of the verifier's internal error.
const ICE_PREFIX: &str = "internal compiler error: IR verifier: ";

/// A program with owners the forced fault can name.
const DRIVEN: &str = r#"module spec.verify.driven;

import { String, stringOf } from std.text;
import { print } from std.io;

func echo(take s: String): String {
    let t: String = s;
    return t;
}

func main(): i32 {
    let a: String = stringOf("a");
    let b: String = echo(stringOf("b"));
    print(a);
    print(b);
    return 0;
}
"#;

/// The repository root.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the compiler crate sits under the repository root").to_path_buf()
}

/// A scratch directory under the repository's build tree that removes itself
/// when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = repo_root().join("build").join("tmp").join(format!("clc-verifier-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// What one compiler run produced.
#[derive(Debug)]
struct Run {
    status: Option<i32>,
    stderr: String,
    /// The bytes of the `-o` file after the run, if it exists.
    c: Option<Vec<u8>>,
}

/// Runs the built `clc` on `input` in `dir`, writing `-o` to `out`, with or
/// without the forcing switch. When `sentinel` is set, `out` is created with
/// that content first.
fn run_clc(dir: &Path, input: &str, out: &Path, forced: bool, sentinel: Option<&[u8]>) -> Run {
    let _ = std::fs::remove_file(out);
    if let Some(bytes) = sentinel {
        std::fs::write(out, bytes).expect("write the sentinel output");
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_clc"));
    command
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()))
        .env("LC_ALL", "C")
        .arg("--profile")
        .arg("host")
        .arg("-o")
        .arg(out)
        .arg(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if forced {
        command.env("CLORRAINE_FORCE_IR_VERIFIER", "1");
    }
    let mut child = command.spawn().unwrap_or_else(|err| panic!("cannot run clc: {err}"));
    let deadline = Instant::now() + COMPILE_TIMEOUT;
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                timed_out = true;
                break;
            }
            Err(err) => panic!("cannot wait for clc: {err}"),
        }
    }
    let output: Output = child.wait_with_output().unwrap_or_else(|err| panic!("cannot collect clc output: {err}"));
    assert!(!timed_out, "clc ran past {COMPILE_TIMEOUT:?}");
    Run {
        status: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        c: std::fs::read(out).ok(),
    }
}

/// Splits the internal-error text into its invariant, function and
/// position.
fn parse_ice(line: &str) -> Option<(String, String, String)> {
    let rest = &line[line.find(ICE_PREFIX)? + ICE_PREFIX.len()..];
    let kind = Kind::all().into_iter().find(|kind| rest.starts_with(&format!("{} in ", kind.name())))?;
    let rest = &rest[kind.name().len() + " in ".len()..];
    let (function, position) = rest.rsplit_once(" at ")?;
    Some((kind.name().to_owned(), function.to_owned(), position.trim_end().to_owned()))
}

/// In a debug build the forcing switch makes `clc` stop with the verifier's
/// fixed internal error after the panic header, exit 101 and write no
/// output: no `-o` file is created, and an existing one keeps its bytes. Two
/// runs report the same invariant, function and position in identical
/// standard error.
#[test]
fn should_stop_the_debug_driver_with_the_fixed_internal_error_under_the_forcing_switch() {
    if !cfg!(debug_assertions) {
        return;
    }
    let scratch = ScratchDir::new("forced");
    std::fs::write(scratch.path.join("driven.clo"), DRIVEN).expect("write the program");
    let out = scratch.path.join("driven.c");

    let clean = run_clc(&scratch.path, "driven.clo", &out, false, None);
    assert_eq!(clean.status, Some(0), "the program compiles without the switch: {}", clean.stderr);
    assert!(clean.c.is_some(), "the program writes its C without the switch");

    let first = run_clc(&scratch.path, "driven.clo", &out, true, None);
    assert_eq!(first.status, Some(PANIC_STATUS), "the forced verifier failure exits 101: {}", first.stderr);
    assert!(first.c.is_none(), "the forced verifier failure creates no output file");
    let header = first.stderr.find("panicked at").unwrap_or_else(|| panic!("a panic header: {}", first.stderr));
    let ice = first.stderr.find(ICE_PREFIX).unwrap_or_else(|| panic!("the fixed internal error: {}", first.stderr));
    assert!(header < ice, "the internal error follows the panic header: {}", first.stderr);
    let line = first.stderr[ice..].lines().next().expect("the internal error line");
    let (_, function, position) =
        parse_ice(line).unwrap_or_else(|| panic!("`<invariant> in <function> at <position>`: {line}"));
    assert!(
        function.contains("::") || function.starts_with("lambda "),
        "the internal error names a function: {line}"
    );
    assert!(parse_position(&position).is_some(), "the internal error names an IR position: {line}");
    assert!(
        !first.stderr.lines().any(|line| line.starts_with("error ") || line.starts_with("warning ")),
        "no source diagnostic is reported: {}",
        first.stderr
    );

    let second = run_clc(&scratch.path, "driven.clo", &out, true, None);
    assert_eq!(second.status, Some(PANIC_STATUS), "the second forced run exits 101 too");
    assert!(second.c.is_none(), "the second forced run creates no output file");
    assert_eq!(second.stderr, first.stderr, "the forced failure is deterministic");

    let sentinel = b"/* sentinel: the compiler must not touch this file */\n";
    let third = run_clc(&scratch.path, "driven.clo", &out, true, Some(sentinel));
    assert_eq!(third.status, Some(PANIC_STATUS), "a forced run over an existing output exits 101");
    assert_eq!(third.c.as_deref(), Some(&sentinel[..]), "an existing output file keeps its bytes");
    assert_eq!(third.stderr, first.stderr, "the same report with an existing output file");
}

/// A release `clc` has no verifier: the forcing switch changes nothing, and
/// the program compiles to the same C as without it.
#[test]
fn should_ignore_the_forcing_switch_in_a_release_driver() {
    if cfg!(debug_assertions) {
        return;
    }
    let scratch = ScratchDir::new("release");
    std::fs::write(scratch.path.join("driven.clo"), DRIVEN).expect("write the program");
    let out = scratch.path.join("driven.c");
    let plain = run_clc(&scratch.path, "driven.clo", &out, false, None);
    let forced = run_clc(&scratch.path, "driven.clo", &out, true, None);
    assert_eq!(plain.status, Some(0), "the program compiles: {}", plain.stderr);
    assert_eq!(forced.status, Some(0), "the switch is ignored: {}", forced.stderr);
    assert!(plain.c.is_some(), "the program writes its C");
    assert_eq!(forced.c, plain.c, "the switch does not change the output");
    assert!(!forced.stderr.contains(ICE_PREFIX), "no verifier report: {}", forced.stderr);
}
