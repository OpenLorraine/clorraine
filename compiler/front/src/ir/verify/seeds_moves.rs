//! Seeded defects for the move authority: a missing or corrupted move,
//! alias, discard or initializer move fact reports `invalid move` at the
//! standard position.

use super::seeds::sites;
use super::tests::seeded;
use super::Invariant;
use crate::ir::actions::{DiscardForm, MoveSource, MoveStrategy, Operation};
use crate::ir::concrete::{for_each_operand, OperandSite, Position};
use crate::ir::{Statement, ValueKind};

const MOVE: &str = r#"module t;
import { String, stringOf } from std.text;
func main(): i32 {
    let s: String = stringOf("a");
    s = stringOf("b");
    return i32(len(s));
}
"#;

const POINTER: &str = r#"module t;
import { String, stringOf } from std.text;
func main(): i32 {
    let s: String = stringOf("a");
    let u: String = stringOf("b");
    unsafe {
        let p: raw String = &s;
        let q: raw String = &u;
        *p = *q;
    }
    return 0;
}
"#;

const DISCARD: &str = r#"module t;
func main(): i32 {
    let a: i32[2] = [1, 2];
    a[0];
    return 0;
}
"#;

const INIT: &str = r#"module t;
import { String, stringOf } from std.text;
func consume(take xs: String): i32 { return i32(len(xs)); }
let width: i32 = consume(stringOf("abc"));
func main(): i32 { return width; }
"#;

fn expect_invalid(result: Result<(), super::Violation>, function: &str, prefix: &str) {
    let violation = result.expect_err("the corrupted plan must fail verification");
    assert_eq!(violation.invariant, Invariant::InvalidMove, "{violation}");
    assert_eq!(violation.function, function, "{violation}");
    assert!(violation.position.starts_with(prefix), "{violation}");
}

/// The first operand site of `graph` whose value matches `pred`.
fn operand_site(graph: &crate::ir::Function, pred: impl Fn(&ValueKind) -> bool) -> OperandSite {
    let mut found = None;
    for_each_operand(graph, |site, value| {
        if found.is_none() && pred(&value.kind) {
            found = Some(site.clone());
        }
    });
    found.expect("a matching operand site")
}

#[test]
fn a_missing_move_fact_is_reported() {
    let graph = {
        let result = seeded(MOVE, |_| {}, |_, _| {});
        assert!(result.is_ok(), "{result:?}");
        crate::analysis::analyze(
            crate::profile::Profile::Host,
            vec![crate::analysis::SourceFile { path: "t.clo".to_owned(), text: MOVE.to_owned() }],
            crate::analysis::Mode::Full,
            true,
        )
        .typed
        .expect("type-checked")
        .1
        .functions
        .into_iter()
        .find(|function| function.name == "main")
        .expect("main")
    };
    let site = operand_site(&graph, |kind| matches!(kind, ValueKind::Place(_) | ValueKind::Temp(_)));
    let result = seeded(MOVE, |_| {}, move |fixture, plan| {
        let index = fixture.index("t::main");
        assert!(plan.bodies_mut()[index].forget_move(&site).is_some(), "the fact is present");
    });
    expect_invalid(result, "t::main", "block ");
}

#[test]
fn a_move_out_of_an_element_nobody_named_is_reported() {
    const ELEMENT: &str = r#"module t;
import { String, stringOf } from std.text;
struct Held { a: String[2]; }
func main(): i32 {
    let h: Held = Held { a: [stringOf("a"), stringOf("b")] };
    let g: Held = h;
    return i32(len(g.a[0]));
}
"#;
    let edited = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::clone(&edited);
    let result = seeded(
        ELEMENT,
        move |ownership| {
            let (_, function) = ownership.functions.iter_mut().map(|function| ((), function)).last().expect("main");
            for instr in function.blocks.iter_mut().flat_map(|block| block.statements.iter_mut()) {
                if let Statement::Move { source, .. } = &mut instr.statement {
                    source.projections.push(crate::ir::Projection::Field("a".to_owned()));
                    source.projections.push(crate::ir::Projection::Element(None));
                    seen.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
        },
        |_, _| {},
    );
    assert!(edited.load(std::sync::atomic::Ordering::Relaxed), "the program moves a value");
    expect_invalid(result, "t::main", "block ");
}

#[test]
fn a_corrupted_move_source_is_reported() {
    let result = seeded(MOVE, |_| {}, move |fixture, plan| {
        let index = fixture.index("t::main");
        let graph = fixture.graph("t::main");
        let site = operand_site(graph, |kind| matches!(kind, ValueKind::Place(_)));
        let fact = plan.bodies_mut()[index].moves_mut().get_mut(&site).expect("the move fact");
        fact.source = MoveSource::Temp(999);
    });
    expect_invalid(result, "t::main", "block ");
}

#[test]
fn a_missing_alias_capture_is_reported() {
    let result = seeded(POINTER, |_| {}, move |fixture, plan| {
        let index = fixture.index("t::main");
        let graph = fixture.graph("t::main");
        let stores = sites(graph, |statement| matches!(statement, Statement::StorePointer { .. }));
        let site = stores.first().expect("a pointer store").clone();
        let fact = plan.bodies_mut()[index].moves_mut().get_mut(&site).expect("the pointer store move fact");
        assert!(fact.alias.is_some(), "the pointer store records an alias capture");
        fact.alias = None;
    });
    expect_invalid(result, "t::main", "block ");
}

#[test]
fn an_empty_move_empties_is_reported() {
    let result = seeded(POINTER, |_| {}, move |fixture, plan| {
        let index = fixture.index("t::main");
        let graph = fixture.graph("t::main");
        let stores = sites(graph, |statement| matches!(statement, Statement::StorePointer { .. }));
        let site = stores.first().expect("a pointer store").clone();
        let fact = plan.bodies_mut()[index].moves_mut().get_mut(&site).expect("the pointer store move fact");
        assert!(!fact.empties.is_empty(), "the pointer store empties its pointee");
        fact.empties.clear();
    });
    expect_invalid(result, "t::main", "block ");
}

#[test]
fn a_wrong_move_strategy_is_reported() {
    let result = seeded(POINTER, |_| {}, move |fixture, plan| {
        let index = fixture.index("t::main");
        let graph = fixture.graph("t::main");
        let stores = sites(graph, |statement| matches!(statement, Statement::StorePointer { .. }));
        let site = stores.first().expect("a pointer store").clone();
        let fact = plan.bodies_mut()[index].moves_mut().get_mut(&site).expect("the pointer store move fact");
        fact.strategy = MoveStrategy::Direct;
    });
    expect_invalid(result, "t::main", "block ");
}

#[test]
fn a_missing_or_wrong_discard_form_is_reported() {
    let missing = seeded(DISCARD, |_| {}, move |fixture, plan| {
        let index = fixture.index("t::main");
        let graph = fixture.graph("t::main");
        let site = sites(graph, |statement| matches!(statement, Statement::Discard { .. }))
            .into_iter()
            .next()
            .expect("a discard");
        assert_eq!(plan.bodies_mut()[index].forget_discard_form(&site), Some(DiscardForm::Value));
    });
    expect_invalid(missing, "t::main", "block ");
    let wrong = seeded(DISCARD, |_| {}, move |fixture, plan| {
        let index = fixture.index("t::main");
        let graph = fixture.graph("t::main");
        let site = sites(graph, |statement| matches!(statement, Statement::Discard { .. }))
            .into_iter()
            .next()
            .expect("a discard");
        plan.bodies_mut()[index].discards_mut().insert(site, DiscardForm::Destination);
    });
    expect_invalid(wrong, "t::main", "block ");
}

#[test]
fn an_initializer_move_fact_removal_or_corruption_is_reported() {
    let missing = seeded(INIT, |_| {}, |fixture, plan| {
        let _ = fixture;
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "width").expect("width");
        let fact = init.moves().next().expect("an initializer move fact");
        let (occurrence, slot) = (fact.occurrence, fact.slot.clone());
        assert!(init.forget_move(occurrence, slot.as_ref()).is_some());
    });
    expect_invalid(missing, "t::width", "initializer ");
    let bad_source = seeded(INIT, |_| {}, |_fixture, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "width").expect("width");
        let (key, fact) = init.moves_mut().iter_mut().next().expect("an initializer move fact");
        let _ = key;
        fact.source = MoveSource::Pointee(OperandSite { block: 0, position: Position::Terminator, path: Vec::new() });
    });
    expect_invalid(bad_source, "t::width", "initializer ");
    let bad_empties = seeded(INIT, |_| {}, |_fixture, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "width").expect("width");
        init.moves_mut().values_mut().next().expect("an initializer move fact").empties.clear();
    });
    expect_invalid(bad_empties, "t::width", "initializer ");
    let bad_strategy = seeded(INIT, |_| {}, |_fixture, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "width").expect("width");
        init.moves_mut().values_mut().next().expect("an initializer move fact").strategy =
            MoveStrategy::Conditional { form: crate::ir::actions::ConditionalForm::Branch };
    });
    expect_invalid(bad_strategy, "t::width", "initializer ");
}

const RENEWED: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
func renew(borrow p: P): P { p.s = stringOf("two"); return P { s: stringOf("three"), n: 3 }; }
func f(p: raw P): void { unsafe { *p = renew(borrow *p); } }
func main(): i32 { return 0; }
"#;

const REACHED: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
let held: raw P = null;
func renew(): P { unsafe { (*held).s = stringOf("two"); } return P { s: stringOf("three"), n: 3 }; }
func f(p: raw P): void { unsafe { *p = renew(); } }
func main(): i32 { return 0; }
"#;

/// Calls that reach the destination of a store under another name: through a
/// pointer in a struct, a pointer whose origin nothing names, a writable slice,
/// a slice that is the target itself, and a pointer beside a lambda.
const UNNAMED: [&str; 5] = [
    r#"module t;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct K { p: raw P; }
func renew(k: K): P { unsafe { (*k.p).s = stringOf("two"); } return P { s: stringOf("three"), n: 3 }; }
func f(k: K): void { unsafe { *k.p = renew(k); } }
func main(): i32 { return 0; }
"#,
    r#"module t;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
func renew(p: raw P): P { unsafe { (*p).s = stringOf("two"); } return P { s: stringOf("three"), n: 3 }; }
func f(borrow a: P[2], i: i32, p: raw P): void { unsafe { a[i] = renew(p); } }
func main(): i32 { return 0; }
"#,
    r#"module t;
import { String, stringOf } from std.text;
import { slice } from std.mem;
func renew(borrow s: String[]): String { s[0] = stringOf("two"); return stringOf("three"); }
func f(borrow a: String[2], i: i32): void { a[i] = renew(borrow slice(a, 0, 2)); }
func main(): i32 { return 0; }
"#,
    r#"module t;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
func renew(p: raw P): P { unsafe { (*p).s = stringOf("two"); } return P { s: stringOf("three"), n: 3 }; }
func f(take w: P[], i: i32, p: raw P): void { unsafe { w[i] = renew(p); } }
func main(): i32 { return 0; }
"#,
    r#"module t;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
func f(p: raw P): void { unsafe { *p = g(p, (q: raw P) => { unsafe { (*q).s = stringOf("two"); } return P { s: stringOf("three"), n: 3 }; }); } }
func g<F: func(raw P): P>(p: raw P, h: F): P { return h(p); }
func main(): i32 { return 0; }
"#,
];

/// The violation of `source` after `edit` changed the plan of the pointer store
/// in `t::f`.
fn with_store(source: &'static str, edit: impl Fn(&mut Vec<Operation>) + Send + 'static) -> Invariant {
    super::seeds::clean(source);
    let result = seeded(source, |_| {}, move |fixture, plan| {
        let site = sites(fixture.graph("t::f"), |statement| matches!(statement, Statement::StorePointer { .. })).remove(0);
        let ops = super::seeds::ops(fixture, plan, "t::f", &site);
        let saves = ops.iter().filter(|op| matches!(op, Operation::SaveOld { .. })).count();
        assert_eq!(saves, 2, "the store saves before and after the call: {ops:?}");
        edit(ops);
    });
    super::seeds::caught(result, "t::f")
}

/// A callee that may change the pointee runs between two saves: a plan with one
/// releases a value the callee has already released.
#[test]
fn a_store_that_saves_only_before_its_call_is_reported() {
    for source in [RENEWED, REACHED].into_iter().chain(UNNAMED) {
        let found = with_store(source, |ops| {
            let second = ops.iter().rposition(|op| matches!(op, Operation::SaveOld { .. })).expect("a save");
            let Operation::SaveOld { slot: gone, .. } = ops.remove(second) else { unreachable!() };
            for op in ops.iter_mut() {
                if let Operation::ReleaseSaved { slot, .. } = op {
                    if *slot == gone {
                        *slot = 0;
                    }
                }
            }
        });
        assert_eq!(found, Invariant::DoubleRelease);
    }
}

const READS_ITS_TARGET: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct K { p: raw P; }
let held: raw P = null;
func plus(s: String): String { return stringOf($"{s}+"); }
func size(v: str): String { return stringOf(v); }
func view(s: String): str { return s; }
func text(): String { let p: raw P = held; return unsafe plus(p.s); }
func hold(p: raw P): void { held = p; }
func STORE
func main(): i32 { return 0; }
"#;

/// A plan that releases the destination before a value that reads it computes
/// that value from nothing, however the value reaches the storage.
#[test]
fn a_store_that_releases_what_its_value_reads_is_reported() {
    for function in [
        "f(): void { let v: P = P { s: stringOf(\"a\"), n: 1 }; v.s = plus(v.s); }",
        "f(): void { let v: P = P { s: stringOf(\"a\"), n: 1 }; let p: raw P = null; unsafe { p = &v; p.s = plus(v.s); } }",
        "f(): void { let v: P = P { s: stringOf(\"a\"), n: 1 }; let p: raw P = null; unsafe { p = &v; v.s = plus(p.s); } }",
        "f(): void { let v: P = P { s: stringOf(\"a\"), n: 1 }; unsafe { hold(&v); } v.s = text(); }",
        "f(): void { let v: String = stringOf(\"a\"); let t: str = view(v); v = size(t); }",
        "f(i: i32): void { let v: P[2] = [P { s: stringOf(\"a\"), n: 1 }, P { s: stringOf(\"b\"), n: 1 }]; unsafe { hold(&v[1]); } v[i].s = text(); }",
        "f(p: raw P, q: raw P): void { unsafe { p.s = plus(q.s); } }",
        "f(borrow v: P): void { v.s = text(); }",
        "f(borrow a: P[2]): void { for (borrow e in a) { e.s = plus(a[0].s); } }",
        "f(borrow v: P, k: K): void { unsafe { v.s = plus(k.p.s); } }",
    ] {
        let source: &'static str = Box::leak(READS_ITS_TARGET.replace("STORE", function).into_boxed_str());
        super::seeds::clean(source);
        let result = seeded(source, |_| {}, move |fixture, plan| {
            // The last owned store of the function is the one under test.
            let stores = sites(fixture.graph("t::f"), |statement| matches!(statement, Statement::StorePointer { .. } | Statement::Assign { .. }));
            let released = |op: &Operation| matches!(op, Operation::ReleaseSaved { .. } | Operation::Release { .. });
            let site = stores.into_iter().rfind(|site| super::seeds::ops(fixture, plan, "t::f", site).iter().any(released)).expect("an owned store");
            let ops = super::seeds::ops(fixture, plan, "t::f", &site);
            let safe = ops.iter().any(|op| matches!(op, Operation::Stage { .. } | Operation::SaveOld { .. }));
            assert!(safe, "the value is computed first: {ops:?}");
            let target = ops.iter().find_map(|op| if let Operation::Store { target, .. } = op { Some(target.clone()) } else { None });
            let recipe = ops.iter().find_map(|op| match op {
                Operation::ReleaseSaved { recipe, .. } | Operation::Release { recipe, .. } => Some(*recipe),
                _ => None,
            });
            let (target, recipe) = (target.expect("a store"), recipe.expect("a release"));
            *ops = vec![Operation::Release { target: target.clone(), recipe }, Operation::Store { target, transfer: true }];
        });
        assert_eq!(super::seeds::caught(result, "t::f"), Invariant::ReadAfterMove, "{function}");
    }
}

/// A move into storage that may be the source empties the source only when the
/// addresses differ: a plan without the comparison loses the value.
#[test]
fn a_move_that_may_be_onto_itself_and_does_not_compare_is_reported() {
    for function in [
        "f(): void { let v: P = P { s: stringOf(\"a\"), n: 1 }; let p: raw P = null; unsafe { p = &v; p.s = v.s; } }",
        "f(): void { let v: P = P { s: stringOf(\"a\"), n: 1 }; let p: raw P = null; unsafe { p = &v; v.s = p.s; } }",
        "f(): void { let v: P = P { s: stringOf(\"a\"), n: 1 }; let p: raw P = null; unsafe { p = &v; p[0] = v; } }",
    ] {
        let source: &'static str = Box::leak(READS_ITS_TARGET.replace("STORE", function).into_boxed_str());
        super::seeds::clean(source);
        let result = seeded(source, |_| {}, move |fixture, plan| {
            let stores = sites(fixture.graph("t::f"), |statement| {
                matches!(statement, Statement::StorePointer { .. } | Statement::Assign { .. } | Statement::Move { .. })
            });
            let compares = |op: &Operation| matches!(op, Operation::CompareAddresses { .. });
            let site = stores.into_iter().rfind(|site| super::seeds::ops(fixture, plan, "t::f", site).iter().any(compares)).expect("a comparison");
            let ops = super::seeds::ops(fixture, plan, "t::f", &site);
            ops.retain(|op| !compares(op));
        });
        assert_eq!(super::seeds::caught(result, "t::f"), Invariant::InvalidMove, "{function}");
    }
}

/// The first of two saves holds what the second one accounts for, so a plan
/// that releases both releases it twice.
#[test]
fn a_store_that_releases_both_saves_is_reported() {
    for source in [RENEWED, REACHED] {
        let found = with_store(source, |ops| {
            let at = ops.iter().position(|op| matches!(op, Operation::ReleaseSaved { .. })).expect("a release");
            let Operation::ReleaseSaved { recipe, .. } = ops[at].clone() else { unreachable!() };
            ops.push(Operation::ReleaseSaved { slot: 0, recipe });
        });
        assert_eq!(found, Invariant::DoubleRelease);
    }
}
