//! Seeded defects in reads, emptyings, lends, adoption, initializers and
//! recipes, and the walk's step bound.

use super::seeds::{caught, clean, named, ops, sites, statement_at, LOOP, ONE};
use super::tests::{reported, seeded, seeded_files};
use super::Invariant;
use crate::ir::actions::{Deleter, Operation, RecipeKind, SlotKind, Target};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{Place, PlaceBase, Projection, Statement, Terminator, ValueKind};
use crate::own::OwnershipOutput;

const FIELDS: &str = r#"module t;
import { String, stringOf } from std.text;
import { print } from std.io;
struct Pair { a: String; b: String; }
func show(p: Pair): i32 { return 0; }
func fields(): i32 {
    let p: Pair = Pair { a: stringOf("a"), b: stringOf("b") };
    let t: String = p.a;
    print(p.b);
    p.a = stringOf("c");
    print(t);
    return show(p);
}
func main(): i32 { return fields(); }
"#;

/// Rewrites the read of `p.b` between the move of `p.a` and its refill.
fn read_whole(ownership: &mut OwnershipOutput, projections: Vec<Projection>) {
    let graph = ownership.functions.iter_mut().find(|function| function.name == "fields").expect("fields");
    for block in &mut graph.blocks {
        for instr in &mut block.statements {
            if let Statement::Call { args, .. } = &mut instr.statement {
                if let Some(ValueKind::Place(place)) = args.first_mut().map(|arg| &mut arg.kind) {
                    if matches!(&place.base, PlaceBase::Local(name) if name == "p") && place.projections == [Projection::Field("b".to_owned())] {
                        place.projections = projections;
                        return;
                    }
                }
            }
        }
    }
    panic!("no read of p.b");
}

/// A whole read of a partly moved struct is a read after move.
#[test]
fn a_whole_read_of_a_partly_moved_struct_is_reported() {
    clean(FIELDS);
    let result = seeded(FIELDS, |ownership| read_whole(ownership, Vec::new()), |_, _| {});
    assert_eq!(caught(result, "t::fields"), Invariant::ReadAfterMove);
}

/// A null-safe release of an emptied field keeps it moved for a later read.
#[test]
fn a_release_of_an_emptied_place_does_not_hide_a_later_read() {
    let result = seeded(
        FIELDS,
        |ownership| read_whole(ownership, vec![Projection::Field("a".to_owned())]),
        |fixture, plan| {
            let label = "t::fields";
            let graph = fixture.graph(label);
            let moved = sites(graph, |statement| matches!(statement, Statement::Move { target, .. } if named(target, "t")));
            let recipe = ops(fixture, plan, label, &moved[0])
                .iter()
                .find_map(|op| match op {
                    Operation::Release { recipe, .. } => Some(*recipe),
                    _ => None,
                })
                .expect("the fill of t releases its old value");
            let field = Place { base: PlaceBase::Local("p".to_owned()), projections: vec![Projection::Field("a".to_owned())], ty: crate::types::Ty::handle("String") };
            ops(fixture, plan, label, &moved[0]).push(Operation::Release { target: Target::Place(field), recipe });
        },
    );
    assert_eq!(caught(result, "t::fields"), Invariant::ReadAfterMove);
}

/// Emptying a live owner nothing transferred loses its value.
#[test]
fn a_clear_of_a_live_owner_nothing_transferred_is_reported() {
    clean(ONE);
    let result = seeded(ONE, |_| {}, |fixture, plan| {
        let label = "t::one";
        let graph = fixture.graph(label);
        let fill = sites(graph, |statement| matches!(statement, Statement::Assign { target, .. } if named(target, "s")));
        let s = Place { base: PlaceBase::Local("s".to_owned()), projections: Vec::new(), ty: crate::types::Ty::handle("String") };
        ops(fixture, plan, label, &fill[0]).push(Operation::Clear { target: Target::Place(s) });
    });
    assert_eq!(caught(result, "t::one"), Invariant::MissingDrop);
}

const BORROWS: &str = r#"module t;
import { String, stringOf } from std.text;
func lend(borrow s: String): i32 { return i32(len(s)); }
func replace(borrow s: String): i32 { s = stringOf("new"); return 0; }
func slot(borrow s: String?): i32 { s = stringOf("x"); return 0; }
func main(): i32 {
    let a: String = stringOf("a");
    let b: String? = null;
    return lend(a) - 1 + replace(a) + slot(b);
}
"#;

/// A `borrow` parameter holds the caller's value: releasing it without
/// replacing it is a double release; a replacement and an out-slot are clean.
#[test]
fn a_release_of_a_borrowed_parameter_is_reported() {
    clean(BORROWS);
    let result = seeded(BORROWS, |_| {}, |fixture, plan| {
        let label = "t::lend";
        let index = fixture.index(label);
        let recipe = plan
            .recipes()
            .iter()
            .position(|recipe| recipe.ty == crate::types::Ty::handle("String"))
            .expect("the String recipe");
        let site = OperandSite { block: 0, position: Position::Terminator, path: Vec::new() };
        let s = Place { base: PlaceBase::Param("s".to_owned()), projections: Vec::new(), ty: crate::types::Ty::handle("String") };
        plan.bodies_mut()[index]
            .operations_mut(&site)
            .expect("the return's entry")
            .push(Operation::Release { target: Target::Place(s), recipe: clc_ir::build::recipe_id(recipe as u32) });
    });
    assert_eq!(caught(result, "t::lend"), Invariant::DoubleRelease);
}

const SNAPSHOTS: &str = r#"module t;
import { String, stringOf } from std.text;
struct Wrap<T> { xs: T[2]; }
func view(a: str, b: i32): i32 { return i32(len(a)) * 10 + b; }
func updated<T>(w: Wrap<T>, i: i32): i32 {
    let k: i32 = i;
    return view(w.xs[0], k++);
}
func main(): i32 {
    let w: Wrap<String> = Wrap<String> { xs: [stringOf("abcd"), stringOf("e")] };
    return updated<String>(w, 5) - 45;
}
"#;

/// A lent snapshot of an element of a borrowed value is not an owner.
#[test]
fn a_release_of_a_lent_element_snapshot_is_reported() {
    clean(SNAPSHOTS);
    let result = seeded(SNAPSHOTS, |_| {}, |fixture, plan| {
        let label = "t::updated<String>";
        let graph = fixture.graph(label);
        let snapshot = sites(graph, |statement| matches!(statement, Statement::Adopt { target, .. } if matches!(target.base, PlaceBase::Temp(_))));
        assert_eq!(snapshot.len(), 1, "one lent snapshot");
        let Statement::Adopt { target, .. } = statement_at(graph, &snapshot[0]) else { unreachable!() };
        let target = target.clone();
        let recipe = plan.recipes().iter().position(|recipe| recipe.ty == crate::types::Ty::handle("String")).expect("String");
        ops(fixture, plan, label, &snapshot[0])
            .push(Operation::Release { target: Target::Place(target), recipe: clc_ir::build::recipe_id(recipe as u32) });
    });
    assert_eq!(caught(result, "t::updated<String>"), Invariant::DoubleRelease);
}


const ADOPTED: &str = r#"module t;
import { println } from std.io;
import { String, stringOf } from std.text;
struct InnerA { a: String[2]; }
struct PA { inner: InnerA; b: String; }
func mkPair(): String[2] { return [stringOf("1"), stringOf("x")]; }
func main(): i32 {
    let p: PA = PA { inner: InnerA { a: mkPair() }, b: stringOf("b") };
    println(p.b);
    return 0;
}
"#;

/// An adopted temporary its consumer stored belongs to the consumer: a later
/// release of it is a double release.
#[test]
fn a_release_of_an_adopted_temporary_after_its_consumer_is_reported() {
    clean(ADOPTED);
    let result = seeded(ADOPTED, |_| {}, |fixture, plan| {
        let label = "t::main";
        let graph = fixture.graph(label);
        let adopt = sites(graph, |statement| matches!(statement, Statement::Adopt { .. }));
        let Statement::Adopt { target, .. } = statement_at(graph, &adopt[0]) else { unreachable!() };
        let target = target.clone();
        let consumer = sites(graph, |statement| matches!(statement, Statement::Assign { target, .. } if named(target, "p")));
        let recipe = ops(fixture, plan, label, &consumer[0])
            .iter()
            .find_map(|op| match op {
                Operation::Release { recipe, .. } => Some(*recipe),
                _ => None,
            })
            .expect("the fill of p releases its old value");
        // Release the adopted temporary with the recipe its type takes.
        let inner = plan
            .recipes()
            .iter()
            .position(|found| matches!(&found.kind, RecipeKind::Struct { ty, .. } if ty.display() == "InnerA"))
            .map(|at| clc_ir::build::recipe_id(at as u32))
            .unwrap_or(recipe);
        let planned = ops(fixture, plan, label, &consumer[0]);
        let store = planned
            .iter()
            .position(|op| matches!(op, Operation::Store { target: Target::Place(place), .. } if named(place, "p")))
            .expect("the store into p");
        planned.insert(store + 1, Operation::Release { target: Target::Place(target), recipe: inner });
    });
    assert_eq!(caught(result, "t::main"), Invariant::DoubleRelease);
}

/// A block left through `Unreachable` with no running `defer` body is a path
/// the cleanup ladder does not continue.
#[test]
fn an_unreachable_tail_outside_a_running_defer_is_reported() {
    clean(LOOP);
    let result = seeded(
        LOOP,
        |ownership| {
            let graph = ownership.functions.iter_mut().find(|function| function.name == "brk").expect("brk");
            let block = graph
                .blocks
                .iter()
                .position(|block| matches!(block.terminator, Terminator::Goto(_)))
                .expect("a jump");
            graph.blocks[block].terminator = Terminator::Unreachable;
        },
        |_, _| {},
    );
    assert_eq!(caught(result, "t::brk"), Invariant::InvalidCleanupContinuation);
}

const INIT: &str = r#"module t;
import { String, stringOf } from std.text;
func eat(take s: String): i32 { return i32(len(s)); }
func size(s: String): i32 { return i32(len(s)); }
let taken: i32 = eat(stringOf("abc"));
let lent: i32 = size(stringOf("abcd"));
func main(): i32 { return taken + lent - 7; }
"#;

/// A slot a `take` formal consumes is never the initializer's to release,
/// whatever its recorded kind; a slot only lent to a call is.
#[test]
fn initializer_slots_follow_the_call_modes_not_their_recorded_kind() {
    clean(INIT);
    let taken = seeded(INIT, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "taken").expect("taken");
        let slot = init.slots_mut().iter_mut().find(|slot| slot.kind == SlotKind::Adopted).expect("the taken string");
        slot.kind = SlotKind::Owned;
        let id = slot.id.clone();
        let recipe = Some(clc_ir::build::recipe_id(0));
        slot.recipe = recipe;
        init.releases_mut().push(id);
    });
    assert_eq!(caught(taken, "t::taken"), Invariant::DoubleRelease);
    let lent = seeded(INIT, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "lent").expect("lent");
        let slot = init.slots_mut().iter_mut().find(|slot| slot.kind == SlotKind::Owned).expect("the lent string");
        slot.kind = SlotKind::Adopted;
        init.releases_mut().clear();
    });
    assert_eq!(caught(lent, "t::lent"), Invariant::MissingDrop);
}

/// A dot call on another module's binding is checked by the modes of that
/// module's function, not by those of a function of the caller with its name.
#[test]
fn an_initializer_dot_call_follows_the_modes_of_the_function_it_reaches() {
    let files = [
        (
            "t.clo",
            "module t;\nimport { String, stringOf } from std.text;\nfunc look(n: i32, take s: String): i32 { return n; }\nfunc eat(n: i32, s: String): i32 { return n; }\n\
             let lent: i32 = lib.count.look(stringOf(\"abc\"));\nlet taken: i32 = lib.count.eat(stringOf(\"abc\"));\nfunc main(): i32 { return lent - taken; }\n",
        ),
        (
            "lib.clo",
            "module lib;\nimport { String } from std.text;\nexport let count: i32 = 3;\n\
             export func look(take n: i32, s: String): i32 { return n + i32(len(s)); }\nexport func eat(take n: i32, take s: String): i32 { return n + i32(len(s)); }\n",
        ),
    ];
    assert_eq!(seeded_files(&files, |_| {}, |_, _| {}), Ok(()));
    let lost = seeded_files(&files, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "lent").expect("lent");
        let slot = init.slots_mut().iter_mut().find(|slot| slot.kind == SlotKind::Owned).expect("the lent string");
        slot.kind = SlotKind::Adopted;
        init.releases_mut().clear();
    });
    assert_eq!(caught(lost, "t::lent"), Invariant::MissingDrop);
    let twice = seeded_files(&files, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "taken").expect("taken");
        let slot = init.slots_mut().iter_mut().find(|slot| slot.kind == SlotKind::Adopted).expect("the taken string");
        slot.kind = SlotKind::Owned;
        let id = slot.id.clone();
        let recipe = Some(clc_ir::build::recipe_id(0));
        slot.recipe = recipe;
        init.releases_mut().push(id);
    });
    assert_eq!(caught(twice, "t::taken"), Invariant::DoubleRelease);
}

const VIEW_INIT: &str = r#"module t;
import { String, stringOf } from std.text;
struct P { name: String; tag: String; }
func mk(): P { return P { name: stringOf("nm"), tag: stringOf("tg") }; }
let v: str = mk().name;
func main(): i32 { return i32(len(v)) - 2; }
"#;

/// A view binding keeps one position of a released slot: that position must
/// be emptied first.
#[test]
fn an_initializer_view_position_without_its_clear_is_reported() {
    clean(VIEW_INIT);
    let result = seeded(VIEW_INIT, |_| {}, |_, plan| {
        let init = plan.initializers_mut().iter_mut().find(|init| init.global == "v").expect("v");
        assert!(!init.clears_mut().is_empty(), "the kept position is emptied");
        init.clears_mut().clear();
    });
    caught(result, "t::v");
}

/// A handle recipe whose deleter is not the type's declared one, and a saved
/// value released by the recipe of another type.
#[test]
fn a_release_by_the_wrong_deleter_or_saved_type_is_reported() {
    clean(ONE);
    let deleter = seeded(ONE, |_| {}, |_, plan| {
        for recipe in plan.recipes_mut() {
            if let RecipeKind::Handle { deleter } = &mut recipe.kind {
                *deleter = Deleter::Builtin("FreeOther".to_owned());
            }
        }
    });
    // Every `String` release now calls the wrong deleter, the first one in
    // the standard library.
    assert_eq!(reported(deleter).0, Invariant::MissingDrop);
    const SAVED: &str = r#"module t;
import { String, stringOf } from std.text;
struct Pair { a: String; b: String; }
func mkP(): Pair { return Pair { a: stringOf("a"), b: stringOf("b") }; }
func pick(c: bool): i32 {
    let p: Pair = mkP();
    p = c ? mkP() : mkP();
    return i32(len(p.a)) - 1;
}
func main(): i32 { return pick(true); }
"#;
    clean(SAVED);
    let saved = seeded(SAVED, |_| {}, |fixture, plan| {
        let label = "t::pick";
        let string = plan
            .recipes()
            .iter()
            .position(|recipe| matches!(recipe.kind, RecipeKind::Handle { .. }))
            .map(|at| clc_ir::build::recipe_id(at as u32))
            .expect("a String recipe");
        let graph = fixture.graph(label);
        let fills = sites(graph, |statement| matches!(statement, Statement::Assign { target, .. } if named(target, "p")));
        assert!(fills.len() >= 2, "the conditional store into p");
        let ops = ops(fixture, plan, label, &fills[1]);
        let mut changed = false;
        for op in ops.iter_mut() {
            if let Operation::ReleaseSaved { recipe, .. } = op {
                *recipe = string;
                changed = true;
            }
        }
        assert!(changed, "the conditional store saves the old Pair: {ops:?}");
    });
    assert_eq!(caught(saved, "t::pick"), Invariant::MissingDrop);
}

const GUARDED: &str = r#"module t;
import { String, stringOf } from std.text;
func consume(take s: String): i32 { return 1; }
func g(c: bool): i32 {
    let s: String = stringOf("s");
    let a: String = stringOf("a");
    let n: i32 = consume(take s);
    let m: i32 = c ? i32(len(a)) : n;
    return m;
}
func main(): i32 { return g(true) - 1; }
"#;

/// A read in a `?:` arm whose condition no branch on the path decides is
/// checked like any read: reading a moved place there is reported.
#[test]
fn a_guarded_read_of_a_moved_place_is_reported() {
    clean(GUARDED);
    let result = seeded(
        GUARDED,
        |ownership| {
            let graph = ownership.functions.iter_mut().find(|function| function.name == "g").expect("g");
            fn rename(value: &mut crate::ir::Value) -> bool {
                if let ValueKind::Place(place) = &mut value.kind {
                    if matches!(&place.base, PlaceBase::Local(name) if name == "a") {
                        place.base = PlaceBase::Local("s".to_owned());
                        return true;
                    }
                }
                match &mut value.kind {
                    ValueKind::Conditional { then_value, .. } => rename(then_value),
                    ValueKind::Call { args, .. } => args.iter_mut().any(rename),
                    ValueKind::Len { value, .. } => rename(value),
                    ValueKind::RawView { pointer, length, .. } => {
                        rename(pointer) || rename(length)
                    }
                    ValueKind::SliceView { source, lo, hi, .. } => {
                        rename(source) || rename(lo) || rename(hi)
                    }
                    ValueKind::Cast { value, .. } => rename(value),
                    _ => false,
                }
            }
            let renamed = graph.blocks.iter_mut().flat_map(|block| &mut block.statements).any(|instr| match &mut instr.statement {
                Statement::Assign { target, value } if named(target, "m") => rename(value),
                _ => false,
            });
            assert!(renamed, "the arm reads a");
        },
        |_, _| {},
    );
    assert_eq!(caught(result, "t::g"), Invariant::ReadAfterMove);
}

/// A walk that does not reach its fixed point within the step bound is an
/// internal error, not a pass.
#[test]
#[should_panic(expected = "did not reach a fixed point")]
fn exhausting_the_step_bound_is_an_internal_error() {
    let text = LOOP.to_owned();
    let outcome = crate::stack::spawn_with_stack(256 * 1024 * 1024, move || {
        let mut analysis = crate::analysis::analyze(
            crate::profile::Profile::Host,
            vec![crate::analysis::SourceFile { path: "t.clo".to_owned(), text }],
            crate::analysis::Mode::Full,
            true,
        );
        let loaded = analysis.loaded.take().expect("a loaded program");
        let (sema, ownership) = analysis.typed.take().expect("the program type-checks");
        let program = crate::ir::concrete::prepare(&loaded, &sema, &ownership).expect("prepared");
        let plan = crate::ir::actions::plan(&loaded, &sema, &ownership, &program, false).expect("planned");
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            super::verify_limited(&ownership, &program, &plan, &sema.table, 2)
        }))
        .map_err(|payload| {
            payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
                .unwrap_or_default()
        })
    })
    .expect("the test thread starts");
    if let Err(message) = outcome {
        panic!("{message}");
    }
}
