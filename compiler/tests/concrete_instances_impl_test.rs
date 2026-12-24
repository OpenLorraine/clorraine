//! Implementation tests of concrete body preparation and ownership origins.
//!
//! The specification suite pins which bodies exist and their slot types; these
//! tests pin the internal records the later ownership checks read: operand
//! sites, per-call type arguments, frame sizing inputs, and the origin records
//! the lowering keeps independently of the drops and move-outs it emits.

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ast::Mode as ParamMode;
use clc::ir::concrete::{self, Origin, OperandSite, Position};
use clc::ir::origins::{self, DrainKind, Lifetime, Owner, Role};
use clc::ir::{Function, ReleaseTarget};
use clc::profile::Profile;
use clc::types::{Ty, TyKind};

/// What one analyzed program yields: its lowered graphs and its prepared bodies.
struct Prepared {
    functions: Vec<Function>,
    program: concrete::ConcreteProgram,
}

/// Analyzes one host program and prepares its bodies on the compiler thread.
fn prepare(tag: &str, text: &str) -> Prepared {
    let tag = tag.to_owned();
    let text = text.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile {
                path: format!("{tag}.clo"),
                text,
            }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis
            .typed
            .as_ref()
            .unwrap_or_else(|| panic!("{tag}: the program must type-check"));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership)
            .unwrap_or_else(|error| panic!("{tag}: preparation failed: {error}"));
        Prepared {
            functions: ownership.functions.clone(),
            program,
        }
    })
}

impl Prepared {
    /// The first declared graph with a name.
    fn graph(&self, name: &str) -> &Function {
        self.functions
            .iter()
            .find(|function| function.name == name && function.lambda_site.is_none())
            .unwrap_or_else(|| panic!("no graph named {name}"))
    }
}

/// The binding owner whose IR name is `name` or `name#<n>`.
fn binding_named(owner: &Owner, name: &str) -> bool {
    matches!(owner, Owner::Binding(ir) if ir == name || ir.starts_with(&format!("{name}#")))
}

const OWNERS: &str = r#"
module impl.owners;
import { String, stringOf } from std.text;

func view(s: str): i32 { return i32(len(s)); }
func eat(take s: String): void {}

func main(): i32 {
    let a = stringOf("a");
    {
        let b = stringOf("bb");
        eat(b);
    }
    let n = view(stringOf("tmp"));
    eat(a);
    return n - 3;
}
"#;

#[test]
fn should_register_each_owner_once_in_its_own_scope() {
    let prepared = prepare("owners", OWNERS);
    let main = prepared.graph("main");
    let origins = origins::of(main);
    let a: Vec<_> = origins.registrations.iter().filter(|entry| binding_named(&entry.owner, "a")).collect();
    let b: Vec<_> = origins.registrations.iter().filter(|entry| binding_named(&entry.owner, "b")).collect();
    assert_eq!(a.len(), 1, "one registration of a: {:#?}", origins.registrations);
    assert_eq!(b.len(), 1, "one registration of b: {:#?}", origins.registrations);
    assert_eq!(a[0].role, Role::Local);
    assert!(a[0].owns && b[0].owns, "both locals own a String");
    assert_ne!(a[0].scope, b[0].scope, "the inner block's local has its own scope");
    assert!(
        main.scopes.get(b[0].scope).is_some(),
        "a registration names a real scope id, not a depth"
    );
    assert!(a[0].order < b[0].order, "registration order follows the source");
    assert!(
        origins.registrations.iter().any(|entry| entry.role == Role::Generated
            || entry.role == Role::StatementTemp),
        "the fresh argument of `view` is a generated owner or a statement temporary"
    );
}

#[test]
fn should_record_call_modes_and_operands_before_the_move_out() {
    let prepared = prepare("owners-calls", OWNERS);
    let origins = origins::of(prepared.graph("main"));
    let eats: Vec<_> = origins.calls.iter().filter(|call| call.callee == "eat").collect();
    assert_eq!(eats.len(), 2, "two calls of eat: {:#?}", origins.calls);
    let names: Vec<String> = eats
        .iter()
        .map(|call| match call.operands[0].as_ref().map(|place| &place.base) {
            Some(clc::ir::PlaceBase::Local(name)) => name.clone(),
            other => panic!("a take of a local reads the local's place, not {other:?}"),
        })
        .collect();
    assert!(names[0].starts_with('b') && names[1].starts_with('a'), "the caller's places: {names:?}");
    for call in &eats {
        assert_eq!(call.modes, vec![ParamMode::Take]);
        assert_eq!(call.lowered, vec![ParamMode::Take]);
    }
    let views: Vec<_> = origins.calls.iter().filter(|call| call.callee == "view").collect();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].modes, vec![ParamMode::None]);
}

#[test]
fn should_record_a_widened_take_as_a_lend_in_the_lowered_modes() {
    let prepared = prepare(
        "widened",
        r#"
module impl.widened;
import { String, stringOf } from std.text;
func observe(take s: str): i32 { return i32(len(s)); }
func main(): i32 {
    let s = stringOf("ab");
    return observe(s) - 2;
}
"#,
    );
    let origins = origins::of(prepared.graph("main"));
    let call = origins.calls.iter().find(|call| call.callee == "observe").expect("the call");
    assert_eq!(call.modes, vec![ParamMode::Take], "the declared mode");
    assert_ne!(call.lowered, vec![ParamMode::Take], "a String seen as a view is lent");
}

#[test]
fn should_drain_statement_temporaries_at_the_statement_end() {
    let prepared = prepare("owners-drains", OWNERS);
    let origins = origins::of(prepared.graph("main"));
    assert!(
        origins
            .drains
            .iter()
            .any(|drain| drain.kind == DrainKind::StatementEnd && !drain.releases.is_empty()),
        "the fresh `view` argument is drained when its statement ends: {:#?}",
        origins.drains
    );
}

#[test]
fn should_record_a_normal_exit_for_each_scope_left_by_fallthrough() {
    let prepared = prepare("owners-exits", OWNERS);
    let main = prepared.graph("main");
    let origins = origins::of(main);
    let inner = origins
        .registrations
        .iter()
        .find(|entry| binding_named(&entry.owner, "b"))
        .expect("b")
        .scope;
    let exits: Vec<_> = origins.scope_exits.iter().filter(|exit| exit.scope == inner).collect();
    assert_eq!(exits.len(), 1, "the inner block is left once, by fallthrough");
    let block = &main.blocks[exits[0].at.block];
    assert!(exits[0].at.index <= block.statements.len(), "the exit point lies in its block");
}

#[test]
fn should_keep_no_origin_from_a_discarded_loop_or_defer_probe() {
    let prepared = prepare(
        "probes",
        r#"
module impl.probes;
import { stringOf } from std.text;
import { println } from std.io;
func main(): i32 {
    let i: i32 = 0;
    while (i < 3) {
        let s = stringOf("x");
        defer {
            let d = stringOf("d");
            println(d);
        }
        if (i > 5) { return 1; }
        i = i + 1;
    }
    return 0;
}
"#,
    );
    let origins = origins::of(prepared.graph("main"));
    let s = origins.registrations.iter().filter(|entry| binding_named(&entry.owner, "s")).count();
    assert_eq!(s, 1, "the speculative loop pass keeps no registration: {:#?}", origins.registrations);
    // The deferred block is lowered once for real; the checks of it at the
    // loop's normal exit and at the early return run on discarded copies.
    let d = origins.registrations.iter().filter(|entry| binding_named(&entry.owner, "d")).count();
    assert_eq!(d, 1, "the defer probes keep no registration: {:#?}", origins.registrations);
}

#[test]
fn should_keep_a_lifted_lambda_s_origins_on_its_own_body() {
    let prepared = prepare(
        "lifted",
        r#"
module impl.lifted;
import { stringOf } from std.text;
func main(): i32 {
    let outer = stringOf("o");
    let f: func(i32): i32 = (n: i32) => n + i32(len(stringOf("in")));
    return f(1) + i32(len(outer)) - 4;
}
"#,
    );
    let main = origins::of(prepared.graph("main"));
    assert!(main.registrations.iter().any(|entry| binding_named(&entry.owner, "outer")));
    assert!(
        !main.registrations.iter().any(|entry| binding_named(&entry.owner, "n")),
        "the lambda's parameter belongs to the lifted body"
    );
    let lifted = prepared
        .functions
        .iter()
        .find(|function| function.lambda_site.is_some())
        .expect("a lifted body");
    let own = origins::of(lifted);
    assert!(
        own.registrations
            .iter()
            .any(|entry| binding_named(&entry.owner, "n") && entry.role == Role::Parameter),
        "the lifted body registers its own parameter: {:#?}",
        own.registrations
    );
    assert!(!own.registrations.iter().any(|entry| binding_named(&entry.owner, "outer")));
    assert!(
        own.registrations.iter().all(|entry| entry.at.block < lifted.blocks.len()),
        "every lifted record points into the lifted graph"
    );
}

#[test]
fn should_record_the_body_scope_promotion_of_a_kept_owner() {
    let prepared = prepare(
        "promotion",
        r#"
module impl.promotion;
import { stringOf, bytes } from std.text;
func main(): i32 {
    let d: u8[] = bytes(stringOf("kept"));
    return i32(len(d)) - 4;
}
"#,
    );
    let main = prepared.graph("main");
    let origins = origins::of(main);
    let generated: Vec<_> = origins
        .registrations
        .iter()
        .filter(|entry| entry.role == Role::Generated)
        .collect();
    assert!(!generated.is_empty(), "the fresh argument has a generated owner");
    let body = origins
        .lifetimes
        .iter()
        .filter(|change| change.owner == generated[0].owner)
        .last()
        .map(|change| change.lifetime);
    assert!(
        matches!(body, Some(Lifetime::Scope(scope)) if main.scopes[scope].parent.is_none()),
        "an owner whose view is stored in a local is kept for the function body: {:#?}",
        origins.lifetimes
    );
}

const GENERIC: &str = r#"
module impl.generic;
import { String, stringOf } from std.text;
struct W<T> { v: T; }
func pass<T>(take x: T): T { return x; }
func wrap<T>(take x: T): W<T> {
    let y: T = pass<T>(x);
    return W<T> { v: y };
}
func main(): i32 {
    let w = wrap<String>(stringOf("ab"));
    let n = wrap<i32>(3);
    return i32(len(w.v)) + n.v - 5;
}
"#;

#[test]
fn should_number_operands_once_for_every_instance_of_a_graph() {
    let prepared = prepare("sites", GENERIC);
    let wraps: Vec<_> = prepared
        .program
        .bodies()
        .iter()
        .filter(|body| matches!(body.origin(), Origin::Instance { name, .. } if name == "wrap"))
        .collect();
    assert_eq!(wraps.len(), 2);
    assert_eq!(wraps[0].function(), wraps[1].function(), "the instances share one graph");
    let graph = &prepared.functions[wraps[0].function()];
    let mut first = Vec::new();
    concrete::for_each_operand(graph, |site, _| first.push(site.clone()));
    let mut second = Vec::new();
    concrete::for_each_operand(graph, |site, _| second.push(site.clone()));
    assert_eq!(first, second, "the numbering is deterministic");
    let mut sorted = first.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), first.len(), "every operand has its own site");
    // The returned struct literal is the return's root operand, and its one
    // field is the literal's first child.
    let returns: Vec<&OperandSite> = first
        .iter()
        .filter(|site| site.position == Position::Terminator && site.path.len() == 1)
        .collect();
    assert!(!returns.is_empty(), "a returned value is numbered at its terminator");
    for root in returns {
        let mut child = root.path.clone();
        child.push(0);
        assert!(
            first.iter().any(|site| site.block == root.block && site.position == root.position && site.path == child),
            "a nested operand follows its root"
        );
    }
}

#[test]
fn should_substitute_the_type_arguments_of_each_call_per_instance() {
    let prepared = prepare("call-args", GENERIC);
    let mut seen = Vec::new();
    for body in prepared.program.bodies() {
        let Origin::Instance { name, .. } = body.origin() else {
            continue;
        };
        if name != "wrap" {
            continue;
        }
        let graph = &prepared.functions[body.function()];
        let mut args = Vec::new();
        for (block_id, block) in graph.blocks.iter().enumerate() {
            for index in 0..block.statements.len() {
                let site = OperandSite {
                    block: block_id,
                    position: Position::Statement(index),
                    path: Vec::new(),
                };
                if let Some(types) = body.call_type_args(&site) {
                    args.extend(types.iter().cloned());
                }
            }
        }
        concrete::for_each_operand(graph, |site, _| {
            if let Some(types) = body.call_type_args(site) {
                args.extend(types.iter().cloned());
            }
        });
        assert_eq!(args.len(), 1, "one explicit type argument in wrap: {args:?}");
        seen.push(args[0].clone());
    }
    assert!(seen.iter().any(|ty| matches!(ty.kind, TyKind::Handle(ref name) if name == "String")));
    assert!(seen.contains(&Ty::i32_ty()));
}

#[test]
fn should_size_the_frame_from_substituted_recorded_types() {
    let prepared = prepare("frame", GENERIC);
    // Every value of the program's own functions takes four bytes, a type
    // parameter's too once it is substituted; one left open would count nothing.
    let own = |body: &&concrete::ConcreteBody| match body.origin() {
        concrete::Origin::Declared { module, .. } | concrete::Origin::Instance { module, .. } => module == "impl.generic",
        concrete::Origin::Lifted { .. } => false,
    };
    let bodies: Vec<_> = prepared.program.bodies().iter().filter(own).collect();
    assert_eq!(bodies.len(), 5, "main and two instances each of wrap and pass");
    for body in bodies {
        let graph = &prepared.functions[body.function()];
        let values = graph.params.len() + graph.locals.len() + graph.temps.len();
        assert_eq!(body.frame_bytes(), 4 * values, "{:?}", body.origin());
    }
}

#[test]
fn should_keep_release_targets_in_a_drain_newest_first() {
    let prepared = prepare(
        "drain-order",
        r#"
module impl.order;
import { String, stringOf } from std.text;
func two(a: str, b: str): i32 { return i32(len(a) + len(b)); }
func main(): i32 {
    return two(stringOf("a"), stringOf("bb")) - 3;
}
"#,
    );
    let origins = origins::of(prepared.graph("main"));
    let drain = origins
        .drains
        .iter()
        .find(|drain| drain.releases.len() >= 2)
        .unwrap_or_else(|| panic!("a drain releases both arguments: {:#?}", origins.drains));
    // Each release names its owner; owners registered later are released
    // first, so the registration positions strictly decrease.
    let positions: Vec<usize> = drain
        .releases
        .iter()
        .map(|release| {
            let owner = match &release.target {
                ReleaseTarget::Temp(temp) => Owner::Temp(*temp),
                ReleaseTarget::Owner(place) => match &place.base {
                    clc::ir::PlaceBase::Local(name) => Owner::Binding(name.clone()),
                    other => panic!("an unexpected release root {other:?}"),
                },
            };
            origins
                .registrations
                .iter()
                .position(|entry| entry.owner == owner)
                .unwrap_or_else(|| panic!("{owner:?} was released without a registration"))
        })
        .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] > pair[1]),
        "the drain releases its owners newest first: {positions:?}"
    );
}

#[test]
fn should_record_the_do_while_condition_owners_an_earlier_return_owes() {
    // A `do ... while` body's return is lowered before the condition, so the
    // condition's owners are added to that return afterwards; the record keeps
    // the owed list apart from the return's own list.
    let mut builder = clc::ir::Builder::new("f", Vec::new(), Ty::void());
    builder.terminate(clc::ir::Terminator::Return {
        value: None,
        releases: Vec::new(),
    });
    let owed = clc::ir::Release {
        target: ReleaseTarget::Temp(0),
        ty: Ty::i32_ty(),
    };
    builder.append_return_releases(&[0], std::slice::from_ref(&owed));
    builder.append_return_releases(&[0], &[]);
    let function = builder.finish();
    let origins = origins::of(&function);
    assert_eq!(origins.retroactive.len(), 1, "an empty list records nothing");
    assert_eq!(origins.retroactive[0].returns, vec![0]);
    assert_eq!(origins.retroactive[0].releases.len(), 1);
    let clc::ir::Terminator::Return { releases, .. } = &function.blocks[0].terminator else {
        panic!("the block is a return");
    };
    assert_eq!(releases.len(), 1, "the return carries the owed release");
}
