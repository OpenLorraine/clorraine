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

/// An exit runs only the `defer` blocks its path reached, but releases every
/// drop its scope registers: a drop registered past the exit holds an empty
/// slot there, so its release frees nothing and the scope keeps one cleanup.
#[test]
fn should_run_only_the_reached_defers_on_an_early_return_before_a_defer() {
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
    assert!(
        exits.contains(&vec!["b".to_owned(), "a".to_owned()]),
        "the early return skips the unreached defer and releases b (empty there) and a: {exits:?}"
    );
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

/// An initializer's plan names the type arguments a call that writes none
/// instantiates its generic callee with, and the release recipe of each
/// expression by its number in source pre-order.
#[test]
fn should_plan_initializer_call_type_arguments_and_release_recipes() {
    let views = clc::stack::run_on_compiler_stack(|| {
        let text = r#"
module impl.inits;
import { String, stringOf } from std.text;
func pick<T>(take a: T, take b: T): T { return a; }
let n: i32 = pick(3, 4);
let w: i32 = i32(len(pick(stringOf("a"), stringOf("bc"))));
func main(): i32 { return n - 3 + w - 1; }
"#;
        let analysis = analyze(Profile::Host, vec![SourceFile { path: "typeargs.clo".to_owned(), text: text.to_owned() }], Mode::Full, true);
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        planned
            .initializers()
            .iter()
            .filter(|init| init.module == "impl.inits")
            .map(|init| {
                let args: Vec<Vec<Ty>> = init.calls().iter().map(|call| init.call_type_args(call.span).to_vec()).collect();
                let releases: Vec<bool> = init.calls().iter().map(|call| init.release_at(call.occurrence).is_some()).collect();
                (init.global.clone(), args, releases, init.release_at(0).is_some())
            })
            .collect::<Vec<_>>()
    });
    let n = views.iter().find(|(global, ..)| global == "n").expect("n");
    assert_eq!(n.1, vec![vec![Ty::i32_ty()]], "the call infers its argument from the integers: {n:?}");
    assert_eq!(n.2, vec![false], "an integer result owns nothing: {n:?}");
    let w = views.iter().find(|(global, ..)| global == "w").expect("w");
    assert!(w.1.contains(&vec![Ty::handle("String")]), "the call infers String: {w:?}");
    assert!(w.2.contains(&true), "the String the call returns is released by a recipe: {w:?}");
    assert!(!w.3, "the integer the binding stores owns nothing: {w:?}");
}

/// An initializer's plan names the operands it pins, the owned slot a pinned
/// copy holds, the positions a store empties once their value moved into
/// that copy, and, for an owned element read a copy cannot take over, the
/// run-time index it pins instead.
#[test]
fn should_plan_initializer_pins_emptyings_and_pinned_indexes() {
    let views = clc::stack::run_on_compiler_stack(|| {
        let text = r#"
module impl.inits;
import { String, stringOf } from std.text;
struct P { a: String; }
struct Q { a: String; n: i32; }
func next(): i32 { return 1; }
func two(p: P, n: i32): i32 { return i32(len(p.a)) + n; }
func three(q: Q, n: i32): i32 { return i32(len(q.a)) + q.n + n; }
func pair(): P[2] { return [P { a: stringOf("p") }, P { a: stringOf("qq") }]; }
let idx: usize = 1;
let count: i32 = 2;
let g: i32 = three(Q { a: stringOf("x"), n: count }, next());
let h: i32 = two(pair()[idx], next());
func main(): i32 { return g + h - 7; }
"#;
        let analysis = analyze(Profile::Host, vec![SourceFile { path: "pins.clo".to_owned(), text: text.to_owned() }], Mode::Full, true);
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        planned
            .initializers()
            .iter()
            .filter(|init| init.module == "impl.inits")
            .map(|init| {
                let pins: Vec<(Option<u32>, Option<u32>, bool)> = init
                    .pins()
                    .iter()
                    .map(|pin| {
                        let owned = pin.occurrence.and_then(|occurrence| init.release_at(occurrence)).is_some();
                        (pin.occurrence, pin.slot.as_ref().map(|slot| slot.occurrence), owned)
                    })
                    .collect();
                let emptied: Vec<bool> = init
                    .emptyings()
                    .iter()
                    .map(|emptying| emptying.occurrence.and_then(|occurrence| init.release_at(occurrence)).is_some())
                    .collect();
                (init.global.clone(), pins, emptied, init.unpinned().to_vec())
            })
            .collect::<Vec<_>>()
    });
    let g = views.iter().find(|(global, ..)| global == "g").expect("g");
    assert_eq!(g.1.len(), 1, "the literal is pinned ahead of the later call: {g:?}");
    let (pinned, slot, owned) = g.1[0];
    assert!(owned && slot.is_some() && slot == pinned, "the copy holds the owned slot made at the literal: {g:?}");
    assert_eq!(g.2, vec![true], "the String the literal moved into the copy is emptied: {g:?}");
    assert!(g.3.is_empty(), "nothing owned stays in place: {g:?}");
    let h = views.iter().find(|(global, ..)| global == "h").expect("h");
    // A copy of an element read at a run-time index could not take over it,
    // so the element read stays in place and its index is pinned instead.
    assert_eq!(h.1.len(), 1, "one pin: {h:?}");
    let (pinned, slot, owned) = h.1[0];
    assert!(pinned.is_some() && slot.is_none() && !owned, "the index is pinned, with no owned slot: {h:?}");
    assert!(h.3.is_empty(), "nothing is left in place unpinned: {h:?}");
}

/// The kind of every slot of each initializer of module `impl.inits`, by
/// binding.
fn initializer_slot_kinds(tag: &str, text: &str) -> Vec<(String, Vec<actions::SlotKind>)> {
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
            .map(|init| (init.global.clone(), init.slots().iter().map(|slot| slot.kind).collect()))
            .collect()
    })
}

/// A dot call on a binding path passes the binding as the first argument, so
/// the next argument meets the second formal: a `String` there is taken by
/// the callee, and one lent there is the initializer's. A `String` at a
/// generic `take T` formal with an explicit `T = str` widens to a view and
/// stays the initializer's.
#[test]
fn should_align_path_receivers_and_explicit_type_arguments_with_their_formals() {
    let kinds = initializer_slot_kinds(
        "init-formals",
        r#"
module impl.inits;
import { String, stringOf } from std.text;
const k: i32 = 2;
func eat(c: i32, take s: String): i32 { return c + i32(len(s)); }
func look(c: i32, s: String): i32 { return c + i32(len(s)); }
func count<T>(first: T, take value: T): i32 { return 1; }
let a: i32 = k.eat(stringOf("xyz"));
let b: i32 = k.look(stringOf("pq"));
let c: i32 = count<str>("z", stringOf("m"));
func main(): i32 { return a + b + c - 13; }
"#,
    );
    let of = |global: &str| kinds.iter().find(|(name, _)| name == global).map(|(_, kinds)| kinds.clone()).expect("the binding");
    assert_eq!(of("a"), vec![actions::SlotKind::Adopted], "a String at a taken formal after a path receiver");
    assert_eq!(of("b"), vec![actions::SlotKind::Owned], "a String lent after a path receiver");
    assert_eq!(of("c"), vec![actions::SlotKind::Owned], "a String widened at `take T` with `T = str`");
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

/// A discarded fresh fixed-array conditional lowers each arm to its own
/// statement-local destination that the discard releases; the same discard of
/// duplicable elements releases nothing, and a struct conditional with an
/// owning place arm binds only the fresh arm's result.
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
    assert_eq!(
        discards.len(),
        4,
        "each fixed-array conditional arm keeps its own discard: {discards:?}"
    );
    for owned in &discards[..2] {
        assert!(
            matches!(owned.as_slice(), [actions::Operation::Release { target: actions::Target::Pointee(_), .. }]),
            "the owned fixed-array discard releases its destination: {owned:?}"
        );
    }
    for plain in &discards[2..] {
        assert_eq!(plain, &vec![actions::Operation::NoWork], "duplicable elements release nothing");
    }
    let temp_releases = main
        .graph
        .blocks
        .iter()
        .flat_map(|block| &block.statements)
        .filter(|instr| matches!(instr.statement, Statement::ReleaseTemp(_)))
        .count();
    assert_eq!(temp_releases, 1, "only the fresh struct arm binds a released statement temporary");
}

/// A discarded fixed-array conditional that owns nothing still gives each arm
/// its own discard destination with no release. A discarded struct conditional
/// whose arms call lowers to explicit branch blocks instead of a discard
/// statement.
#[test]
fn should_plan_the_copy_of_a_discarded_conditional_that_owns_nothing() {
    let bodies = plan_mutated(
        vec![(
            "plaindiscard.clo",
            r#"
module impl.plaindiscard;
struct P { x: i32; }
func plain(): i32[2] { return [1, 2]; }
func point(): P { return P { x: 1 }; }
func main(): i32 {
    let flag: bool = true;
    flag ? plain() : plain();
    flag ? point() : point();
    return 0;
}
"#,
        )],
        |_| {},
    )
    .expect("plans");
    let main = &bodies.iter().find(|(name, _)| name == "main").expect("main").1;
    let mut discards = Vec::new();
    for (block, statements) in main.graph.blocks.iter().map(|block| &block.statements).enumerate() {
        for (index, instr) in statements.iter().enumerate() {
            if matches!(instr.statement, Statement::Discard { .. }) {
                discards.push(clc::ir::concrete::OperandSite {
                    block,
                    position: clc::ir::concrete::Position::Statement(index),
                    path: Vec::new(),
                });
            }
        }
    }
    assert_eq!(
        discards.len(),
        2,
        "both fixed-array arms keep their own discard; the effectful struct conditional lowers to branch blocks"
    );
    for site in &discards {
        assert_eq!(
            main.plan.operations(site),
            Some(&[actions::Operation::NoWork][..]),
            "a duplicable fixed-array discard releases nothing"
        );
        assert!(
            main.plan.conditional(site).is_none(),
            "the arm is planned as its own discard, not a deferred conditional"
        );
    }
    let struct_branches = main
        .graph
        .blocks
        .iter()
        .filter(|block| matches!(block.terminator, clc::ir::Terminator::Branch { .. }))
        .count();
    assert!(struct_branches >= 2, "the effectful conditionals lower to explicit branches");
}

/// A literal stored field by field and an array literal stored element by
/// element keep the operations of each part where its own site finds them:
/// an element read from a place moves it, a fresh element is only stored, and
/// a field that owns nothing has no work.
#[test]
fn should_locate_the_operations_of_each_literal_field_and_array_element() {
    let bodies = plan_mutated(
        vec![(
            "parts.clo",
            r#"
module impl.parts;
import { String, stringOf } from std.text;
struct W { xs: String[2]; n: i32; }
func main(): i32 {
    let a = stringOf("a");
    let w = W { xs: [stringOf("b"), stringOf("c")], n: 1 };
    w = W { xs: [a, stringOf("d")], n: 2 };
    return w.n - 2;
}
"#,
        )],
        |_| {},
    )
    .expect("plans");
    let main = &bodies.iter().find(|(name, _)| name == "main").expect("main").1;
    let site = statement_site(main, |statement| {
        assigns(statement, "w")
            && matches!(statement, Statement::Assign { value, .. }
                if matches!(&value.kind, clc::ir::ValueKind::StructLit { fields, .. } if matches!(fields[1].1.kind, clc::ir::ValueKind::Int(2))))
    });
    let part = |path: &[u32]| main.plan.part(&below(&site, path));
    let moved = part(&[0, 0, 0]).expect("the first element is a part");
    assert!(
        matches!(moved.first(), Some(actions::Operation::Store { transfer: true, .. }))
            && moved.iter().any(|op| matches!(op, actions::Operation::Clear { .. })),
        "the element moves its source: {moved:?}"
    );
    let fresh = part(&[0, 0, 1]).expect("the second element is a part");
    assert!(
        matches!(
            fresh,
            [
                actions::Operation::Store { transfer: true, .. },
                actions::Operation::Clear { target: actions::Target::Temp(_), .. }
            ]
        ),
        "a fresh element moves through its adopted temporary and clears it: {fresh:?}"
    );
    let field = part(&[0, 0]).expect("the array field is a part");
    assert!(field.len() > moved.len() + fresh.len(), "the field holds its elements' work: {field:?}");
    assert_eq!(part(&[0, 1]), Some(&[][..]), "a field that owns nothing has no work");
    assert_eq!(main.plan.part(&site), None, "the statement itself is not a part");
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

/// A value the type stage leaves unknown in the declaration itself (a member
/// of an imported enum) owns nothing: its store plans no work instead of
/// failing as an unresolved obligation, and the program still plans.
#[test]
fn should_plan_no_work_for_a_store_the_declaration_left_untyped() {
    let planned = clc::stack::run_on_compiler_stack(|| {
        let files = vec![
            SourceFile {
                path: "main.clo".to_owned(),
                text: "module impl.untyped;\nimport { Color } from impl.colors;\nfunc main(): i32 {\n    let q = Color.green;\n    switch (q) {\n        case Color.green: return 0;\n        default: return 1;\n    }\n    return 2;\n}\n".to_owned(),
            },
            SourceFile {
                path: "colors.clo".to_owned(),
                text: "module impl.colors;\nexport enum Color: u8 { red, green, blue }\n".to_owned(),
            },
        ];
        let analysis = analyze(Profile::Host, files, Mode::Full, true);
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, false).map_err(|error| error.to_string())?;
        let index = program
            .bodies()
            .iter()
            .position(|body| matches!(body.origin(), Origin::Declared { name, .. } if name == "main"))
            .expect("main is prepared");
        let graph = ownership.functions[program.bodies()[index].function()].clone();
        Ok::<_, String>((graph, plan.bodies()[index].clone()))
    });
    let (graph, plan) = planned.expect("an untyped store plans");
    let store = graph.blocks[0]
        .statements
        .iter()
        .position(|instr| matches!(&instr.statement, Statement::Assign { target, .. } if target.ty.is_unknown()))
        .expect("the untyped local is stored");
    let site = clc::ir::concrete::OperandSite {
        block: 0,
        position: clc::ir::concrete::Position::Statement(store),
        path: Vec::new(),
    };
    assert!(
        matches!(plan.operations(&site), Some([actions::Operation::Store { transfer: false, .. }])),
        "the untyped store copies and releases nothing: {:?}",
        plan.operations(&site)
    );
}

/// Analyzes, prepares and plans a program after `mutate` edits the lowered
/// output, returning each body's graph and plan or the planning error.
fn plan_mutated(
    files: Vec<(&'static str, &'static str)>,
    mutate: impl FnOnce(&mut clc::own::OwnershipOutput) + Send + 'static,
) -> Result<Vec<(String, Planned)>, String> {
    clc::stack::run_on_compiler_stack(move || {
        let sources = files
            .into_iter()
            .map(|(path, text)| SourceFile { path: path.to_owned(), text: text.to_owned() })
            .collect();
        let mut analysis = analyze(Profile::Host, sources, Mode::Full, true);
        let errors: Vec<String> = analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == clc::diag::Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect();
        assert!(errors.is_empty(), "the program compiles: {errors:?}");
        let loaded = analysis.loaded.take().expect("a loaded program");
        let (sema, mut ownership) = analysis.typed.take().expect("the program type-checks");
        mutate(&mut ownership);
        let program = concrete::prepare(&loaded, &sema, &ownership).map_err(|error| error.to_string())?;
        let plan = actions::plan(&loaded, &sema, &ownership, &program, false).map_err(|error| error.to_string())?;
        Ok(program
            .bodies()
            .iter()
            .zip(plan.bodies())
            .map(|(body, plan)| {
                let name = match body.origin() {
                    Origin::Declared { name, .. } | Origin::Instance { name, .. } => name.clone(),
                    Origin::Lifted { site, .. } => format!("lambda {site}"),
                };
                (name, Planned { graph: ownership.functions[body.function()].clone(), plan: plan.clone() })
            })
            .collect())
    })
}

/// The site of the first statement of `body` that `pick` accepts.
fn statement_site(body: &Planned, pick: impl Fn(&Statement) -> bool) -> clc::ir::concrete::OperandSite {
    for (block, statements) in body.graph.blocks.iter().map(|block| &block.statements).enumerate() {
        if let Some(index) = statements.iter().position(|instr| pick(&instr.statement)) {
            return clc::ir::concrete::OperandSite {
                block,
                position: clc::ir::concrete::Position::Statement(index),
                path: Vec::new(),
            };
        }
    }
    panic!("no such statement")
}

/// The site `path` below `site`.
fn below(site: &clc::ir::concrete::OperandSite, path: &[u32]) -> clc::ir::concrete::OperandSite {
    clc::ir::concrete::OperandSite { block: site.block, position: site.position, path: path.to_vec() }
}

/// True for an assignment to the local `name`.
fn assigns(statement: &Statement, name: &str) -> bool {
    matches!(statement, Statement::Assign { target, .. } if matches!(&target.base, PlaceBase::Local(local) if local == name) && target.projections.is_empty())
}

const CONDITIONALS: &str = r#"
module impl.conditionals;
import { String, stringOf } from std.text;
func consume(take s: String): i32 { return 1; }
func mk(): String[2] { return [stringOf("a"), stringOf("b")]; }
func mk2(): String[2] { return [stringOf("c"), stringOf("d")]; }
func yes(): bool { return true; }
func pick(flag: bool): i32 {
    let s = stringOf("s");
    let t = stringOf("t");
    s = flag ? s : t;
    return 0;
}
func carried(flag: bool): i32 {
    let s = stringOf("s");
    let t = stringOf("t");
    return consume(flag ? s : t);
}
func arrays(): i32 {
    let a: String[2] = mk();
    a = yes() ? mk() : mk2();
    return 0;
}
func dupOf(s: String): String { return stringOf("d"); }
func swapped(): i32 {
    let a: String[2] = mk();
    a = [stringOf("c"), dupOf(a[0])];
    return 0;
}
func storages(flag: bool): i32 {
    let a: String[2] = mk();
    let b: String[2] = mk2();
    let c: String[2] = mk();
    a = flag ? b : c;
    return 0;
}
func main(): i32 { return pick(true) + carried(false) + arrays() + swapped() + storages(true) - 1; }
"#;

/// An owned conditional store saves the old value, stores the chosen arm,
/// and releases the save; the arm that names the destination stores the save
/// back and empties it, and only the other arm empties its own source.
#[test]
fn should_move_only_the_chosen_arm_of_an_owned_conditional_store() {
    let bodies = plan_mutated(vec![("conditionals.clo", CONDITIONALS)], |_| {}).expect("plans");
    let pick = &bodies.iter().find(|(name, _)| name == "pick").expect("pick").1;
    let site = statement_site(pick, |statement| {
        assigns(statement, "s") && matches!(statement, Statement::Assign { value, .. } if matches!(value.kind, clc::ir::ValueKind::Conditional { .. }))
    });
    let ops = pick.plan.operations(&site).expect("the store decides");
    assert!(
        matches!(
            ops,
            [actions::Operation::SaveOld { slot: 0, .. }, actions::Operation::Store { transfer: true, .. }, actions::Operation::ReleaseSaved { slot: 0, .. }]
        ),
        "save, store, release the save: {ops:?}"
    );
    let arms = &pick.plan.conditional(&below(&site, &[0])).expect("the conditional's arms").arms;
    assert_eq!(arms.len(), 2, "two leaf arms: {arms:?}");
    assert_eq!(arms[0].entry, actions::ArmEntry::Restore, "the arm naming the destination restores: {arms:?}");
    assert!(
        matches!(arms[0].operations.as_slice(), [actions::Operation::Store { .. }, actions::Operation::Clear { target: actions::Target::Saved(0) }]),
        "the restoring arm empties the save: {:?}",
        arms[0].operations
    );
    assert_eq!(arms[1].entry, actions::ArmEntry::Transfer);
    assert!(
        matches!(arms[1].operations.as_slice(), [actions::Operation::Store { .. }, actions::Operation::Clear { target: actions::Target::Place(place) }] if matches!(&place.base, PlaceBase::Local(name) if name == "t")),
        "the other arm empties only its own source: {:?}",
        arms[1].operations
    );
}

/// A conditional taken by a callee empties only the chosen arm's source, on
/// that arm's path, never both arms at the carrier.
#[test]
fn should_empty_only_the_chosen_arm_of_a_taken_conditional() {
    let bodies = plan_mutated(vec![("conditionals.clo", CONDITIONALS)], |_| {}).expect("plans");
    let carried = &bodies.iter().find(|(name, _)| name == "carried").expect("carried").1;
    let named = |target: &actions::Target, local: &str| {
        matches!(target, actions::Target::Place(place) if matches!(&place.base, PlaceBase::Local(name) if name == local))
    };
    for site in carried.plan.sites() {
        for op in carried.plan.operations(site).unwrap_or_default() {
            if let actions::Operation::Clear { target } = op {
                assert!(!named(target, "s") && !named(target, "t"), "no unconditional arm clear at {site:?}: {op:?}");
            }
        }
    }
    let arm_clears: Vec<_> = carried
        .plan
        .sites()
        .into_iter()
        .flat_map(|site| {
            (0..4u32).filter_map(move |depth| {
                let mut path = site.path.clone();
                path.extend(std::iter::repeat(0).take(depth as usize));
                Some(below(site, &path))
            })
        })
        .filter_map(|site| carried.plan.conditional(&site).cloned())
        .collect();
    assert!(!arm_clears.is_empty(), "the taken conditional has a per-arm plan");
    let plan = &arm_clears[0];
    assert_eq!(plan.arms.len(), 2);
    assert!(named(match &plan.arms[0].operations.last() { Some(actions::Operation::Clear { target }) => target, other => panic!("{other:?}") }, "s"));
    assert!(named(match &plan.arms[1].operations.last() { Some(actions::Operation::Clear { target }) => target, other => panic!("{other:?}") }, "t"));
}

/// An owned fixed-array conditional always saves, and each of its storage
/// arms compares addresses with the destination; an array literal that reads
/// the destination is staged before the old array is saved.
#[test]
fn should_save_owned_fixed_array_conditionals_and_compare_self_reads() {
    let bodies = plan_mutated(vec![("conditionals.clo", CONDITIONALS)], |_| {}).expect("plans");
    let body = |name: &str| &bodies.iter().find(|(found, _)| found == name).expect("body").1;
    let arrays = body("arrays");
    let site = statement_site(arrays, |statement| {
        assigns(statement, "a") && matches!(statement, Statement::Assign { value, .. } if matches!(value.kind, clc::ir::ValueKind::Conditional { .. }))
    });
    assert!(
        matches!(arrays.plan.operations(&site), Some([actions::Operation::SaveOld { .. }, actions::Operation::Store { .. }, actions::Operation::ReleaseSaved { .. }])),
        "{:?}",
        arrays.plan.operations(&site)
    );
    let swapped = body("swapped");
    let site = statement_site(swapped, |statement| {
        assigns(statement, "a") && matches!(statement, Statement::Assign { value, .. } if matches!(value.kind, clc::ir::ValueKind::ArrayLit { .. }))
    });
    let ops = swapped.plan.operations(&site).expect("the store decides");
    // The literal's calls evaluate into adopted temporaries first, so the old
    // array is released before its element stores and the temporaries clear.
    assert!(
        matches!(ops.first(), Some(actions::Operation::Release { .. })),
        "the old array releases before the literal stores: {ops:?}"
    );
    assert!(
        matches!(
            &ops[ops.len().saturating_sub(4)..],
            [
                actions::Operation::Store { .. },
                actions::Operation::Clear { target: actions::Target::Temp(0) },
                actions::Operation::Store { .. },
                actions::Operation::Clear { target: actions::Target::Temp(1) }
            ]
        ),
        "the element stores clear their adopted temporaries: {ops:?}"
    );
    let storages = body("storages");
    let site = statement_site(storages, |statement| {
        assigns(statement, "a") && matches!(statement, Statement::Assign { value, .. } if matches!(value.kind, clc::ir::ValueKind::Conditional { .. }))
    });
    let arms = &storages.plan.conditional(&below(&site, &[0])).expect("arms").arms;
    assert!(
        arms.iter().all(|arm| arm.entry == actions::ArmEntry::RestoreWhenSameAddress
            && matches!(arm.operations.first(), Some(actions::Operation::CompareAddresses { .. }))),
        "every storage arm into a fixed array compares addresses: {arms:?}"
    );
}

const LITERALS: &str = r#"
module impl.literals;
import { String, stringOf } from std.text;
struct Box1 { items: String[2]; }
struct S { name: String; tag: i32[2]; }
func nm(n: i32): String { return stringOf("n"); }
func replaced(): i32 {
    let b = Box1 { items: [stringOf("a"), stringOf("b")] };
    let c = Box1 { items: [stringOf("e"), stringOf("f")] };
    b = Box1 { items: [stringOf("c"), stringOf("d")] };
    b = c;
    return 0;
}
func reread(): i32 {
    let s = S { name: stringOf("x"), tag: [1, 2] };
    s = S { name: nm(s.tag[0]), tag: [3, 4] };
    return 0;
}
func main(): i32 { return replaced() + reread(); }
"#;

/// Replacing a struct whose only owned storage is a fixed-array field
/// releases the old value, whether the new value is a literal stored field
/// by field or another place; a literal that reads the destination is staged
/// before the old value is released.
#[test]
fn should_release_aggregate_replacements_and_stage_self_reading_literals() {
    let bodies = plan_mutated(vec![("literals.clo", LITERALS)], |_| {}).expect("plans");
    let body = |name: &str| &bodies.iter().find(|(found, _)| found == name).expect("body").1;
    let replaced = body("replaced");
    let mut releasing = 0;
    for site in replaced.plan.sites() {
        let ops = replaced.plan.operations(site).unwrap_or_default();
        let position = site.position;
        if let clc::ir::concrete::Position::Statement(index) = position {
            if site.path.is_empty() && assigns(&replaced.graph.blocks[site.block].statements[index].statement, "b") {
                assert!(ops.iter().any(|op| matches!(op, actions::Operation::Release { .. })), "a replacement of b releases: {ops:?}");
                releasing += 1;
            }
        }
    }
    assert!(releasing >= 2, "both replacements of b are planned");
    let reread = body("reread");
    let site = statement_site(reread, |statement| {
        assigns(statement, "s")
            && matches!(
                statement,
                Statement::Assign { value, .. }
                    if matches!(
                        &value.kind,
                        clc::ir::ValueKind::StructLit { fields, .. }
                            if matches!(
                                &fields[1].1.kind,
                                clc::ir::ValueKind::ArrayLit { elements, .. }
                                    if matches!(elements.first().map(|element| &element.kind), Some(clc::ir::ValueKind::Int(3)))
                            )
                    )
            )
    });
    let index = match site.position {
        clc::ir::concrete::Position::Statement(index) => index,
        _ => panic!("the reread write is a statement"),
    };
    assert!(
        reread.graph.blocks[site.block].statements[..index].iter().any(|instr| {
            matches!(
                &instr.statement,
                Statement::Adopt { value, .. }
                    if matches!(&value.kind, clc::ir::ValueKind::Call { callee, .. } if callee == "nm")
            )
        }),
        "the self-reading call settles before the replacement releases the old value"
    );
    let ops = reread.plan.operations(&site).expect("decides");
    assert!(
        matches!(ops.first(), Some(actions::Operation::Release { .. }))
            && ops.iter().any(|op| matches!(op, actions::Operation::Store { transfer: true, .. })),
        "the replacement releases the old value and moves the fresh literal: {ops:?}"
    );
}

/// A move whose source is reached through a value of a type parameter is an
/// obligation of the instance: an unknown type there stops planning instead
/// of planning no work.
#[test]
fn should_reject_an_untyped_source_reached_through_a_type_parameter() {
    let program = "module impl.opaque;\nimport { String, stringOf } from std.text;\nfunc g<T>(x: T): i32 { return 0; }\nfunc main(): i32 { let s = stringOf(\"s\"); return g<String>(s); }\n";
    let graph = |source_param: bool| {
        move |ownership: &mut clc::own::OwnershipOutput| {
            let at = ownership.functions.iter().position(|function| function.name == "g").expect("g");
            let module = ownership.functions[at].module.clone();
            let param_ty = Ty { kind: TyKind::Param("T".to_owned()), nullable: false };
            let mut builder = clc::ir::Builder::new(
                "g",
                vec![clc::ir::Param { name: "x".to_owned(), ty: param_ty.clone(), mode: ParamMode::Borrow }],
                Ty::i32_ty(),
            );
            builder.add_scope(None, false, clc::span::Span::default());
            builder.add_local("y", Ty::unknown());
            let root = if source_param { clc::ir::PlaceBase::Param("x".to_owned()) } else { clc::ir::PlaceBase::Local("y".to_owned()) };
            let root_ty = if source_param { param_ty } else { Ty::unknown() };
            let mut source = clc::ir::Place { base: root, projections: vec![clc::ir::Projection::Field("v".to_owned())], ty: Ty::unknown() };
            if !source_param {
                source.projections.clear();
                source.ty = root_ty;
            }
            let target = clc::ir::Place { base: clc::ir::PlaceBase::Local("y".to_owned()), projections: Vec::new(), ty: Ty::unknown() };
            builder.emit(Statement::Move { target, source });
            builder.terminate(clc::ir::Terminator::Return { value: Some(clc::ir::Value::new(Ty::i32_ty(), clc::ir::ValueKind::Int(0))), releases: Vec::new() });
            let mut function = builder.finish();
            function.module = module;
            ownership.functions[at] = function;
        }
    };
    let error = plan_mutated(vec![("opaque.clo", program)], graph(true)).err().expect("a member of T with an unknown type is an obligation");
    assert!(error.contains("g<String>"), "the error names the instance: {error}");
    plan_mutated(vec![("opaque.clo", program)], graph(false)).expect("the same untyped move with no type-parameter origin plans");
}

/// A handle release whose deleter cannot be named stops planning.
#[test]
fn should_reject_a_handle_release_without_a_deleter() {
    let files = vec![
        ("tok.clo", "module impl.tok;\nexport handle Tok freedBy releaseTok;\nffi impltok {\n    func impl_tok_alloc(id: u32): Tok;\n    func impl_tok_free(take t: Tok): void;\n}\nexport func tok(id: u32): Tok { return impl_tok_alloc(id); }\nexport func releaseTok(take t: Tok): void { impl_tok_free(take t); }\n"),
        ("main.clo", "module impl.usetok;\nimport { Tok, tok } from impl.tok;\nfunc main(): i32 { let t: Tok = tok(1); return 0; }\n"),
    ];
    plan_mutated(files.clone(), |_| {}).expect("a named deleter plans");
    let error = plan_mutated(files, |ownership| ownership.deleter_identities.clear()).err().expect("no deleter stops planning");
    assert!(error.contains("Tok"), "the error names the handle: {error}");
}

/// The `.clo` programs of the repository's corpus: each directory that holds
/// sources is one program, and a directory whose sources do not analyze
/// together contributes each file alone.
fn corpus_programs() -> Vec<Vec<std::path::PathBuf>> {
    fn walk(dir: &std::path::Path, out: &mut Vec<Vec<std::path::PathBuf>>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        let files: Vec<_> = entries.iter().filter(|path| path.extension().is_some_and(|ext| ext == "clo")).cloned().collect();
        if !files.is_empty() {
            out.push(files);
        }
        for path in entries.iter().filter(|path| path.is_dir()) {
            walk(path, out);
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut out = Vec::new();
    for dir in ["spec/tests/run", "spec/tests/corpus", "examples", "benchmarks", "tools/fuzz"] {
        walk(&root.join(dir), &mut out);
    }
    out
}

/// The plan's helper inventory, and the printer's, for one program in one
/// helper mode, or `None` when the program does not analyze on the host.
fn inventories(files: Vec<std::path::PathBuf>, forced: bool) -> Option<(Vec<(String, String)>, Vec<(String, String)>)> {
    clc::stack::run_on_compiler_stack(move || {
        let sources = files
            .iter()
            .map(|path| SourceFile { path: path.display().to_string(), text: std::fs::read_to_string(path).expect("readable") })
            .collect();
        let analysis = analyze(Profile::Host, sources, Mode::Full, true);
        if analysis.diagnostics.exit_code() != 0 {
            return None;
        }
        let (sema, ownership) = analysis.typed.as_ref()?;
        let loaded = analysis.loaded.as_ref()?;
        let program = concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = actions::plan(loaded, sema, ownership, &program, forced).expect("planned");
        let planned = plan
            .helpers()
            .iter()
            .map(|helper| (format!("{:?}", helper.family), helper.key.clone()))
            .collect();
        let mut diagnostics = clc::diag::Diagnostics::new(false, None);
        let declarations = clc::ir::declarations::collect(loaded, sema, ownership, &program, &plan);
        let lowered = clc::backend::Lowered::new(ownership, &declarations, &analysis.sources);
        let (structs, arrays) = clc::codegen::test_support::planned_drop_helpers(
            lowered,
            plan.for_backend(),
            Profile::Host,
            clc::backend::Reports::new(&mut diagnostics),
        );
        let printer = structs
            .into_iter()
            .map(|key| ("Struct".to_owned(), key))
            .chain(arrays.into_iter().map(|key| ("Array".to_owned(), key)))
            .collect();
        Some((planned, printer))
    })
}

/// Across the corpus, in ordinary and forced helper modes, the plan names
/// exactly the release helpers the printer generates, in the same order.
#[test]
fn should_match_the_printer_helper_inventory_across_the_corpus() {
    let mut compared = 0;
    for program in corpus_programs() {
        for forced in [false, true] {
            let groups = match inventories(program.clone(), forced) {
                Some(found) => vec![(program.clone(), found)],
                None => program
                    .iter()
                    .filter_map(|file| inventories(vec![file.clone()], forced).map(|found| (vec![file.clone()], found)))
                    .collect(),
            };
            for (files, (planned, printer)) in groups {
                assert_eq!(planned, printer, "{files:?} (forced: {forced}): the plan's helper inventory is the printer's");
                compared += 1;
            }
        }
    }
    assert!(compared >= 60, "the corpus is compared: {compared} program and mode pairs");
}

const ARMS: &str = r#"
module impl.arms;
import { String, stringOf } from std.text;
struct S { name: String; n: i32; }
struct H { name: String; }
func literals(flag: bool): i32 {
    let a = stringOf("a");
    let b = stringOf("b");
    let s = S { name: stringOf("s"), n: 0 };
    s = flag ? S { name: a, n: 1 } : S { name: b, n: 2 };
    return s.n;
}
func through(flag: bool): i32 {
    let h = H { name: stringOf("h") };
    let t = stringOf("t");
    unsafe {
        let p: raw H = &h;
        (*p).name = flag ? h.name : t;
    }
    return 0;
}
func main(): i32 { return literals(true) + through(false) - 1; }
"#;

/// A struct-literal arm empties the source of every owned field it moves,
/// on its own path only.
#[test]
fn should_empty_the_owned_field_sources_of_a_literal_arm() {
    let bodies = plan_mutated(vec![("arms.clo", ARMS)], |_| {}).expect("plans");
    let literals = &bodies.iter().find(|(name, _)| name == "literals").expect("literals").1;
    let site = statement_site(literals, |statement| {
        assigns(statement, "s") && matches!(statement, Statement::Assign { value, .. } if matches!(value.kind, clc::ir::ValueKind::Conditional { .. }))
    });
    let arms = &literals.plan.conditional(&below(&site, &[0])).expect("arms").arms;
    let cleared = |arm: &actions::ArmPlan, local: &str| {
        arm.operations.iter().any(|op| matches!(op, actions::Operation::Clear { target: actions::Target::Place(place) } if matches!(&place.base, PlaceBase::Local(name) if name == local)))
    };
    assert_eq!(arms.len(), 2);
    assert!(cleared(&arms[0], "a") && !cleared(&arms[0], "b"), "the first arm empties only a: {arms:?}");
    assert!(cleared(&arms[1], "b") && !cleared(&arms[1], "a"), "the second arm empties only b: {arms:?}");
}

/// A store through a pointer whose place cannot be named still saves, and a
/// projected arm compares addresses with the destination.
#[test]
fn should_compare_a_projected_arm_with_an_unnamed_pointer_destination() {
    let bodies = plan_mutated(vec![("arms.clo", ARMS)], |_| {}).expect("plans");
    let through = &bodies.iter().find(|(name, _)| name == "through").expect("through").1;
    let site = statement_site(through, |statement| {
        matches!(statement, Statement::StorePointer { value, .. } if matches!(value.kind, clc::ir::ValueKind::Conditional { .. }))
            || matches!(statement, Statement::Assign { value, .. } if matches!(value.kind, clc::ir::ValueKind::Conditional { .. }))
    });
    let path: &[u32] = match &through.graph.blocks[site.block].statements[match site.position { clc::ir::concrete::Position::Statement(i) => i, _ => unreachable!() }].statement {
        Statement::StorePointer { .. } => &[1],
        _ => &[0],
    };
    let plan = through.plan.conditional(&below(&site, path)).expect("arms");
    let projected = plan.arms.iter().find(|arm| arm.entry == actions::ArmEntry::RestoreWhenSameAddress);
    assert!(projected.is_some(), "the projected arm compares addresses: {:?}", plan.arms);
}

const RAW_READS: &str = r#"
module impl.rawreads;
import { String, stringOf } from std.text;
struct Wrap { name: String; }
func clone(s: String): String { return stringOf("c"); }
func unrelated(): i32 {
    let w = Wrap { name: stringOf("w") };
    let s = stringOf("s");
    unsafe {
        let p: raw Wrap = &w;
        s = clone(p.name);
    }
    return 0;
}
func same(): i32 {
    let w = Wrap { name: stringOf("w") };
    unsafe {
        let p: raw Wrap = &w;
        w.name = clone(p.name);
    }
    return 0;
}
func main(): i32 { return unrelated() + same(); }
"#;

/// A right side that reads through a raw pointer keeps the old value alive
/// only when the destination is reachable through one: its address is taken
/// in the body. An unrelated local keeps the ordinary release-first form.
#[test]
fn should_save_for_a_raw_read_only_when_the_destination_is_reachable() {
    let bodies = plan_mutated(vec![("rawreads.clo", RAW_READS)], |_| {}).expect("plans");
    let body = |name: &str| &bodies.iter().find(|(found, _)| found == name).expect("body").1;
    let unrelated = body("unrelated");
    let site = statement_site(unrelated, |statement| {
        assigns(statement, "s") && matches!(statement, Statement::Assign { value, .. } if matches!(&value.kind, clc::ir::ValueKind::Call { callee, .. } if callee == "clone"))
    });
    let ops = unrelated.plan.operations(&site).expect("decides");
    assert!(!ops.iter().any(|op| matches!(op, actions::Operation::SaveOld { .. })), "an unrelated local is not saved: {ops:?}");
    let same = body("same");
    let site = statement_site(same, |statement| {
        matches!(statement, Statement::Assign { target, value } if matches!(&target.base, PlaceBase::Local(name) if name == "w")
            && matches!(&value.kind, clc::ir::ValueKind::Call { callee, .. } if callee == "clone"))
    });
    let ops = same.plan.operations(&site).expect("decides");
    assert!(
        matches!(ops.first(), Some(actions::Operation::SaveOld { .. })) && matches!(ops.last(), Some(actions::Operation::ReleaseSaved { .. })),
        "a destination whose address is taken keeps its old value through the store: {ops:?}"
    );
}

const RAW_REACH: &str = r#"
module impl.rawreach;
import { String, stringOf } from std.text;
struct Wrap { xs: String[2]; }
func clone(s: String): String { return stringOf("c"); }
func mk(): String[2] { return [stringOf("a"), stringOf("b")]; }
func indexed(i: usize): i32 {
    let ws: Wrap[2] = [Wrap { xs: mk() }, Wrap { xs: mk() }];
    unsafe {
        let p: raw Wrap = &ws[i];
        ws[0].xs = p.xs;
    }
    return 0;
}
func captured(i: usize): i32 {
    let w = Wrap { xs: mk() };
    let total: i32 = 0;
    unsafe {
        let p: raw Wrap = &w;
        total = ([p] (k: usize) => {
            let xs: String[2] = [stringOf("x"), stringOf("y")];
            xs[k] = clone(p.xs[0]);
            return 1;
        })(i);
    }
    return total;
}
func main(): i32 { return indexed(1) + captured(0) - 1; }
"#;

/// An address taken through a run-time index makes the indexed root
/// reachable, so a raw read into it keeps the old value through the store; a
/// captured raw pointer cannot reach a lambda's own local array, so a store
/// into that local keeps the release-first form.
#[test]
fn should_follow_raw_reachability_through_indexes_and_lambda_locals() {
    let bodies = plan_mutated(vec![("rawreach.clo", RAW_REACH)], |_| {}).expect("plans");
    let indexed = &bodies.iter().find(|(name, _)| name == "indexed").expect("indexed").1;
    let site = statement_site(indexed, |statement| {
        matches!(statement, Statement::Move { target, .. } | Statement::Assign { target, .. }
            if matches!(&target.base, PlaceBase::Local(name) if name == "ws") && !target.projections.is_empty())
    });
    let ops = indexed.plan.operations(&site).expect("decides");
    assert!(matches!(ops.first(), Some(actions::Operation::SaveOld { .. })), "the indexed root keeps its old value: {ops:?}");
    let lambda = bodies
        .iter()
        .find(|(name, planned)| name.starts_with("lambda") && planned.graph.blocks.iter().flat_map(|block| &block.statements).any(|instr| matches!(instr.statement, Statement::StorePointer { .. } | Statement::Assign { .. })))
        .map(|(_, planned)| planned)
        .expect("the lambda body");
    let saves: Vec<_> = lambda
        .plan
        .sites()
        .into_iter()
        .filter_map(|site| lambda.plan.operations(site))
        .filter(|ops| ops.iter().any(|op| matches!(op, actions::Operation::SaveOld { .. })))
        .collect();
    assert!(saves.is_empty(), "the lambda's own array is not reachable through the capture: {saves:?}");
}
