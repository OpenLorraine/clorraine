//! Implementation tests of the ownership plan's exits, parameters and
//! recipes.
//!
//! The specification suite pins the operations at stores, drops and
//! materializations; these tests pin the effective cleanup of each scope exit
//! (only the registrations the path reached, newest first), the parameter
//! forms, the hidden fixed-array result, and the expression availability of a
//! recipe.

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ast::Mode as ParamMode;
use clc::ir::actions::{self, CleanupStep, ParameterForm, RecipeKind};
use clc::ir::concrete::{self, Origin};
use clc::ir::{Function, PlaceBase, Statement};
use clc::profile::Profile;
use clc::types::{Ty, TyKind};

/// One planned body with its graph.
struct Planned {
    graph: Function,
    plan: actions::BodyPlan,
}

/// One planned program.
struct Program {
    bodies: Vec<(String, Planned)>,
    recipes: Vec<actions::Recipe>,
    /// How a taken `String` is passed, asked of the program's own type table.
    taken_string: ParameterForm,
}

/// Analyzes, prepares and plans one host program on the compiler thread.
fn plan(tag: &str, text: &str) -> Program {
    let tag = tag.to_owned();
    let text = text.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(Profile::Host, vec![SourceFile { path: format!("{tag}.clo"), text }], Mode::Full, true);
        let (sema, ownership) = analysis.typed.as_ref().unwrap_or_else(|| panic!("{tag}: must type-check"));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let bodies = program
            .bodies()
            .iter()
            .zip(planned.bodies())
            .map(|(body, plan)| {
                let name = match body.origin() {
                    Origin::Declared { name, .. } | Origin::Instance { name, .. } => name.clone(),
                    Origin::Lifted { site, .. } => format!("lambda {site}"),
                };
                (name, Planned { graph: ownership.functions[body.function()].clone(), plan: plan.clone() })
            })
            .collect();
        let taken_string = actions::parameter_form(&sema.table, &Ty::handle("String"), ParamMode::Take);
        Program { bodies, recipes: planned.recipes().to_vec(), taken_string }
    })
}

impl Program {
    fn body(&self, name: &str) -> &Planned {
        &self.bodies.iter().find(|(found, _)| found == name).unwrap_or_else(|| panic!("no body {name}")).1
    }
}

impl Planned {
    /// The names of the locals the cleanups of `scope` drop, and `defer` for a
    /// deferred run, one list per exit in block order.
    fn exits_of(&self, scope: usize) -> Vec<Vec<String>> {
        self.plan
            .cleanups()
            .iter()
            .filter(|cleanup| cleanup.scope == scope)
            .map(|cleanup| {
                cleanup
                    .steps
                    .iter()
                    .map(|step| match step {
                        CleanupStep::Drop(site) => {
                            let clc::ir::concrete::Position::Statement(index) = site.position else {
                                panic!("a drop step names a statement")
                            };
                            match &self.graph.blocks[site.block].statements[index].statement {
                                Statement::Drop { place, .. } => match &place.base {
                                    PlaceBase::Local(name) | PlaceBase::Param(name) => name.clone(),
                                    other => format!("{other:?}"),
                                },
                                other => panic!("a drop step names a drop, not {other:?}"),
                            }
                        }
                        CleanupStep::Defer { .. } => "defer".to_owned(),
                    })
                    .collect()
            })
            .collect()
    }

    /// The scope a local's scope drop belongs to.
    fn scope_of(&self, local: &str) -> usize {
        self.graph
            .blocks
            .iter()
            .flat_map(|block| &block.statements)
            .find_map(|instr| match &instr.statement {
                Statement::Drop { place, scope, .. } if matches!(&place.base, PlaceBase::Local(name) if name == local) => Some(*scope),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no drop of {local}"))
    }
}

#[test]
fn should_run_only_the_reached_prefix_on_an_early_return_before_a_defer() {
    let program = plan(
        "early",
        r#"
module impl.early;
import { stringOf } from std.text;
import { println } from std.io;
func f(early: bool): i32 {
    let a = stringOf("a");
    if (early) { return 1; }
    defer { println("late"); }
    let b = stringOf("b");
    return i32(len(a)) + i32(len(b)) + 1;
}
func main(): i32 { return f(true) + f(false) - 4; }
"#,
    );
    let f = program.body("f");
    let scope = f.scope_of("a");
    let exits = f.exits_of(scope);
    assert!(exits.contains(&vec!["a".to_owned()]), "the early return releases a only: {exits:?}");
    assert!(
        exits.contains(&vec!["b".to_owned(), "defer".to_owned(), "a".to_owned()]),
        "the late return releases b, runs the defer, then releases a: {exits:?}"
    );
    assert!(
        !exits.iter().any(|steps| steps.len() == 1 && steps[0] == "defer"),
        "the early exit never runs the unreached defer: {exits:?}"
    );
}

#[test]
fn should_run_only_the_own_branch_registration_on_sibling_returns() {
    let program = plan(
        "siblings",
        r#"
module impl.siblings;
import { println } from std.io;
func f(which: bool): i32 {
    if (which) {
        defer { println("first"); }
        return 1;
    } else {
        defer { println("second"); }
        return 2;
    }
}
func main(): i32 { return f(true) + f(false) - 3; }
"#,
    );
    let f = program.body("f");
    let defers: Vec<(u32, usize)> = f
        .plan
        .cleanups()
        .iter()
        .flat_map(|cleanup| {
            cleanup.steps.iter().filter_map(move |step| match step {
                CleanupStep::Defer { order, .. } => Some((*order, cleanup.scope)),
                CleanupStep::Drop(_) => None,
            })
        })
        .collect();
    assert_eq!(defers.len(), 2, "each return runs its own defer once: {defers:?}");
    assert_ne!(defers[0].1, defers[1].1, "the two defers belong to sibling scopes");
    for cleanup in f.plan.cleanups() {
        let runs = cleanup.steps.iter().filter(|step| matches!(step, CleanupStep::Defer { .. })).count();
        assert!(runs <= 1, "no exit runs a sibling's defer: {:?}", cleanup.steps);
    }
}

#[test]
fn should_record_an_exit_for_a_parameter_scope_left_without_a_marker() {
    let program = plan(
        "params",
        r#"
module impl.params;
import { String, stringOf } from std.text;
func eat(take s: String): i32 { return 0; }
func keep(take s: String): void {}
func main(): i32 {
    keep(stringOf("x"));
    return eat(stringOf("y"));
}
"#,
    );
    let keep = program.body("keep");
    assert!(
        keep.plan
            .cleanups()
            .iter()
            .any(|cleanup| cleanup.marker.is_none() && !cleanup.steps.is_empty()),
        "the taken parameter is released on the markerless fallthrough: {:?}",
        keep.plan.cleanups()
    );
}

#[test]
fn should_pass_nullable_and_uncopyable_borrows_by_pointer() {
    let program = plan(
        "forms",
        r#"
module impl.forms;
import { String, stringOf } from std.text;
struct Bag { s: String; n: i32; }
struct Pair { a: i32; b: i32; }
func f(borrow slot: String?, borrow bag: Bag, borrow pair: Pair, take s: String, n: i32): i32 { return n; }
func grid(): i32[2] { return [1, 2]; }
func main(): i32 {
    let slot: String? = null;
    let bag = Bag { s: stringOf("b"), n: 1 };
    let pair = Pair { a: 1, b: 2 };
    let g = grid();
    return f(slot, bag, pair, stringOf("s"), g[0]) - 1;
}
"#,
    );
    let f = program.body("f");
    assert_eq!(
        f.plan.parameter_forms(),
        &[ParameterForm::ByPointer, ParameterForm::ByPointer, ParameterForm::ByValue, ParameterForm::ByValue, ParameterForm::ByValue],
        "a nullable borrow and an uncopyable struct borrow pass the address"
    );
    assert!(!f.plan.hidden_result());
    assert!(program.body("grid").plan.hidden_result(), "a fixed-array result uses the hidden destination");
    assert_eq!(program.taken_string, ParameterForm::ByValue);
}

#[test]
fn should_mark_a_growable_array_of_owned_elements_as_having_no_expression_form() {
    let program = plan(
        "expressions",
        r#"
module impl.expressions;
import { String, stringOf } from std.text;
import { Array, arrayNew, push } from std.mem;
struct Two { a: String; b: String; }
func main(): i32 {
    let names: Array<String> = arrayNew<String>();
    push<String>(names, stringOf("n"));
    let two = Two { a: stringOf("a"), b: stringOf("b") };
    return 0;
}
"#,
    );
    let growable = program
        .recipes
        .iter()
        .find(|recipe| matches!(&recipe.kind, RecipeKind::Growable { element: Some(_), .. }))
        .expect("a growable recipe with element releases");
    assert!(!growable.expression, "an element loop has no expression form");
    let two = program
        .recipes
        .iter()
        .find(|recipe| matches!(&recipe.ty.kind, TyKind::Struct(name, _) if name == "Two"))
        .expect("the Two recipe");
    assert!(two.expression, "a struct of handles releases as one expression");
}

/// What one initializer plan says, copied out of the compiler thread.
#[derive(Debug)]
struct InitView {
    global: String,
    retains: bool,
    keeps_owners: bool,
    owned: usize,
    call_modes: Vec<Vec<ParamMode>>,
}

fn initializers(tag: &str, text: &str) -> Vec<InitView> {
    let tag = tag.to_owned();
    let text = text.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(Profile::Host, vec![SourceFile { path: format!("{tag}.clo"), text }], Mode::Full, true);
        let (sema, ownership) = analysis.typed.as_ref().unwrap_or_else(|| panic!("{tag}: must type-check"));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        planned
            .initializers()
            .iter()
            .filter(|init| init.module == "impl.inits")
            .map(|init| InitView {
                global: init.global.clone(),
                retains: init.retains,
                keeps_owners: init.keeps_owners,
                owned: init.occurrences().filter(|occurrence| occurrence.release.is_some()).count(),
                call_modes: init.occurrences().filter_map(|occurrence| occurrence.modes.clone()).collect(),
            })
            .collect()
    })
}

#[test]
fn should_plan_module_initializer_owners_and_call_modes() {
    let plans = initializers(
        "inits",
        r#"
module impl.inits;
import { String, stringOf } from std.text;
func measure(take s: String, t: str): i32 { return i32(len(s)) + i32(len(t)); }
func view(s: str): str { return s; }
let width: i32 = measure(stringOf("ab"), stringOf("cd"));
let shown: str = view(stringOf("kept"));
func main(): i32 { return width - 4 + i32(len(shown)) - 4; }
"#,
    );
    let width = plans.iter().find(|plan| plan.global == "width").expect("width");
    assert_eq!(width.owned, 2, "both fresh Strings own storage: {width:?}");
    assert!(
        width.call_modes.contains(&vec![ParamMode::Take, ParamMode::None]),
        "the named call records its declared modes: {width:?}"
    );
    assert!(!width.retains && !width.keeps_owners, "an integer destination copies its bytes: {width:?}");
    let shown = plans.iter().find(|plan| plan.global == "shown").expect("shown");
    assert!(shown.retains && shown.keeps_owners, "a view destination keeps what it points into: {shown:?}");
}

impl Planned {
    /// The operations planned at each `Discard` statement, in block order.
    fn discards(&self) -> Vec<Vec<actions::Operation>> {
        let mut found = Vec::new();
        for (block_id, block) in self.graph.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                if matches!(instr.statement, Statement::Discard { .. }) {
                    let site = clc::ir::concrete::OperandSite {
                        block: block_id,
                        position: clc::ir::concrete::Position::Statement(index),
                        path: Vec::new(),
                    };
                    found.push(self.plan.operations(&site).expect("a discard has an entry").to_vec());
                }
            }
        }
        found
    }

    /// The superseded-result gate of every value return, in block order.
    fn result_gates(&self) -> Vec<Option<actions::SupersedeGate>> {
        self.graph
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| matches!(&block.terminator, clc::ir::Terminator::Return { value: Some(_), .. }))
            .map(|(block_id, _)| {
                let site = clc::ir::concrete::OperandSite {
                    block: block_id,
                    position: clc::ir::concrete::Position::Terminator,
                    path: Vec::new(),
                };
                self.plan.result_continuation(&site).map(|continuation| continuation.gate)
            })
            .collect()
    }
}

/// A discarded fresh fixed-array conditional of owned elements is evaluated
/// into a statement-local destination that the discard releases; the same
/// discard of duplicable elements releases nothing, and a struct conditional
/// with an owning place arm stays a read.
#[test]
fn should_release_the_destination_of_a_discarded_fresh_conditional() {
    let program = plan(
        "discard",
        r#"
module impl.discard;
import { String, stringOf } from std.text;
struct Named { name: String; }
func owned(): String[2] { return [stringOf("a"), stringOf("b")]; }
func plain(): i32[2] { return [1, 2]; }
func fresh(): Named { return Named { name: stringOf("n") }; }
func main(): i32 {
    let flag: bool = true;
    let kept = Named { name: stringOf("k") };
    flag ? owned() : owned();
    flag ? plain() : plain();
    flag ? kept : fresh();
    return 0;
}
"#,
    );
    let main = program.body("main");
    let discards = main.discards();
    assert_eq!(discards.len(), 3, "three discarded conditionals: {discards:?}");
    assert!(
        matches!(discards[0].as_slice(), [actions::Operation::Release { target: actions::Target::Pointee(_), .. }]),
        "the owned fixed-array discard releases its destination: {:?}",
        discards[0]
    );
    assert_eq!(discards[1], vec![actions::Operation::NoWork], "duplicable elements release nothing");
    assert_eq!(discards[2], vec![actions::Operation::NoWork], "an owning place arm stays a read");
}

/// A value return inside a `defer` body always releases the pending result it
/// supersedes; a later ordinary return does so once such a store ran, and a
/// body without a returning `defer` supersedes nothing.
#[test]
fn should_release_a_pending_result_superseded_by_a_deferred_return() {
    let program = plan(
        "supersede",
        r#"
module impl.supersede;
import { String, stringOf } from std.text;
func preempted(i: i32): String {
    defer {
        if (i == 2) {
            return stringOf("deferred");
        }
    }
    return stringOf("ordinary");
}
func plain(): String { return stringOf("plain"); }
func count(i: i32): i32 {
    defer {
        if (i == 2) {
            return 3;
        }
    }
    return i;
}
func main(): i32 {
    let a = preempted(2);
    let b = plain();
    return count(1) - 1;
}
"#,
    );
    let gates = program.body("preempted").result_gates();
    assert!(gates.contains(&Some(actions::SupersedeGate::Always)), "the deferred return always supersedes: {gates:?}");
    assert!(gates.iter().all(Option::is_some), "every value return of the preempted body decides: {gates:?}");
    assert_eq!(program.body("plain").result_gates(), vec![None], "no defer, nothing superseded");
    assert!(
        program.body("count").result_gates().iter().all(Option::is_none),
        "a result that owns nothing has nothing to release"
    );
}
