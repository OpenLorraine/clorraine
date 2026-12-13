//! Specification tests for the ordered cleanup comparison.
//!
//! Before the C backend's own release decisions are replaced by the planned
//! concrete actions, a debug build compares the two: the front end derives
//! an expected manifest from the action plan, the printer records the
//! releases and emptyings it actually commits, and a pure comparison reports
//! every way the two disagree.
//!
//! A manifest lists one entry per emitted body, in emission order, including
//! bodies with no events. Each body's events are compared as ordered
//! sequences: an event that is missing, extra, out of order, or recorded
//! under another conditional arm is a difference that names the body and the
//! site. Multiplicity counts, so a duplicated release is a difference even
//! when every kind of event still appears, and two instances of one generic
//! body that trade their events are both reported even though their totals
//! are unchanged.
//!
//! The mutation group builds two manifests by hand and changes one fact at a
//! time; an identical pair compares clean. The derivation group compiles a
//! real program and checks that the expected manifest lists every prepared
//! body in emission order, with zero-event bodies present and unused generic
//! declarations absent.

use std::collections::BTreeSet;

use clc::analysis::{analyze, Mode, SourceFile};
use clc::codegen::shadow::{compare, Difference};
use clc::diag::Severity;
use clc::ir::actions;
use clc::ir::concrete::{self, OperandSite, Origin, Position};
use clc::ir::shadow::{self, BodyEvents, BodyKey, Event, EventKind, EventSite, EventTarget, Manifest};
use clc::profile::Profile;

// ---------------------------------------------------------------------------
// Building manifests by hand.
// ---------------------------------------------------------------------------

/// The key of a declared function.
fn declared(module: &str, name: &str) -> BodyKey {
    BodyKey { module: module.to_owned(), name: name.to_owned(), key: None, lifted_site: None }
}

/// The key of one instance of a generic function.
fn instance(module: &str, name: &str, key: &str) -> BodyKey {
    BodyKey { module: module.to_owned(), name: name.to_owned(), key: Some(key.to_owned()), lifted_site: None }
}

/// The key of a lifted lambda: no module or name, its lambda site, and the
/// enclosing instance's key (or none for the single shared emission).
fn lifted(site: usize, enclosing: Option<&str>) -> BodyKey {
    BodyKey { module: String::new(), name: String::new(), key: enclosing.map(str::to_owned), lifted_site: Some(site) }
}

/// The root site of statement `index` in `block`.
fn stmt(block: usize, index: usize) -> OperandSite {
    OperandSite { block, position: Position::Statement(index), path: Vec::new() }
}

/// An event site at statement `index` of `block`, unguarded and outside exit
/// cleanup.
fn at(block: usize, index: usize) -> EventSite {
    EventSite { block, position: Position::Statement(index), path: Vec::new(), guard: Vec::new(), exit: None }
}

/// The same site with a conditional arm path.
fn guarded(mut site: EventSite, guard: &[u32]) -> EventSite {
    site.guard = guard.to_vec();
    site
}

/// The same site inside the cleanup of the exit whose marker is `exit`.
fn on_exit(mut site: EventSite, exit: OperandSite) -> EventSite {
    site.exit = Some(exit);
    site
}

/// The same site at a nested operand path.
fn nested(mut site: EventSite, path: &[u32]) -> EventSite {
    site.path = path.to_vec();
    site
}

/// A release of the place `place`, of the type keyed `ty`.
fn release(site: EventSite, place: &str, ty: &str) -> Event {
    Event { site, kind: EventKind::Release, target: EventTarget::Place(place.to_owned()), ty: ty.to_owned() }
}

/// A release of the compiler temporary `temp`.
fn release_temp(site: EventSite, temp: u32, ty: &str) -> Event {
    Event { site, kind: EventKind::Release, target: EventTarget::Temp(temp), ty: ty.to_owned() }
}

/// An emptying of the place `place`; an emptying carries no type.
fn clear(site: EventSite, place: &str) -> Event {
    Event { site, kind: EventKind::Clear, target: EventTarget::Place(place.to_owned()), ty: String::new() }
}

/// A release of the old value kept in the save slot.
fn release_save(site: EventSite, ty: &str) -> Event {
    Event { site, kind: EventKind::ReleaseSave, target: EventTarget::Saved, ty: ty.to_owned() }
}

/// An emptying of the save slot.
fn clear_save(site: EventSite) -> Event {
    Event { site, kind: EventKind::ClearSave, target: EventTarget::Saved, ty: String::new() }
}

/// A run of the deferred body registered at `site`.
fn defer_run(site: EventSite) -> Event {
    Event { site, kind: EventKind::DeferRun, target: EventTarget::Pointee, ty: String::new() }
}

/// One body's entry.
fn body(key: BodyKey, events: Vec<Event>) -> BodyEvents {
    BodyEvents { body: key, events }
}

/// The marker of the normal end of `main`'s outer scope.
fn main_end() -> OperandSite {
    stmt(41, 13)
}

/// The marker of an early return out of `main`'s outer scope.
fn main_early() -> OperandSite {
    stmt(23, 6)
}

/// A manifest with a declared body that releases, empties, saves and runs a
/// defer on two exits; two instances of one generic body with equal totals;
/// a body whose owned conditional releases only its chosen arm; a
/// zero-event declared body; and an empty lifted lambda.
fn baseline() -> Manifest {
    let main = vec![
        // A replacement that keeps the old value through the store.
        release_save(at(3, 2), "String"),
        clear_save(at(3, 4)),
        // A transfer out of `t`, then the release of a statement temporary.
        clear(at(5, 1), "t"),
        release_temp(nested(at(5, 1), &[0, 1]), 2, "String"),
        // The early exit: `s` is dropped, then the reached defer runs.
        release(on_exit(at(23, 4), main_early()), "s", "String"),
        defer_run(on_exit(at(23, 5), main_early())),
        // The normal end: `u`, the print-only defer, then `s`.
        release(on_exit(at(41, 9), main_end()), "u", "String"),
        defer_run(on_exit(at(41, 10), main_end())),
        release(on_exit(at(41, 11), main_end()), "s", "String"),
    ];
    Manifest {
        bodies: vec![
            body(declared("probe.cleanup", "main"), main),
            body(declared("probe.cleanup", "add"), Vec::new()),
            body(
                instance("probe.cleanup", "keep", "String"),
                vec![release(at(7, 3), "x", "String"), clear(at(8, 0), "y")],
            ),
            body(
                instance("probe.cleanup", "keep", "Label"),
                vec![release(at(7, 3), "x", "Label"), clear(at(8, 0), "y")],
            ),
            body(
                declared("probe.cleanup", "pick"),
                vec![
                    clear(guarded(nested(at(11, 2), &[1]), &[1]), "a"),
                    clear(guarded(nested(at(11, 2), &[1]), &[2]), "b"),
                    release(at(17, 5), "r", "String"),
                ],
            ),
            body(lifted(37, Some("String")), Vec::new()),
        ],
    }
}

// ---------------------------------------------------------------------------
// Checking reported differences.
// ---------------------------------------------------------------------------

/// The keys every difference names, without repeats.
fn named_bodies(differences: &[Difference]) -> BTreeSet<String> {
    differences.iter().map(|difference| format!("{:?}", difference.body)).collect()
}

/// Requires that the differences name exactly the `offending` bodies: every
/// offending body at least once and no other body.
fn assert_names_exactly(tag: &str, differences: &[Difference], offending: &[BodyKey]) {
    let all = render(differences);
    assert!(!differences.is_empty(), "{tag}: the mutation must be reported; nothing was");
    let expected: BTreeSet<String> = offending.iter().map(|key| format!("{key:?}")).collect();
    assert_eq!(named_bodies(differences), expected, "{tag}: the differences name exactly the offending bodies:\n{all}");
}

/// Requires a difference that names `key` at the site `block`/`index` with
/// the exit `exit`, whose rendering names the body and the position.
fn assert_site_reported(tag: &str, differences: &[Difference], key: &BodyKey, block: usize, index: usize, exit: Option<&OperandSite>) {
    let all = render(differences);
    let found = differences.iter().find(|difference| {
        difference.body == *key
            && difference.site.as_ref().is_some_and(|site| {
                site.block == block && site.position == Position::Statement(index) && site.exit.as_ref() == exit
            })
    });
    let difference =
        found.unwrap_or_else(|| panic!("{tag}: no difference names {key:?} at block {block} statement {index} exit {exit:?}:\n{all}"));
    let text = difference.to_string();
    assert!(text.contains(&key.module) && text.contains(&key.name), "{tag}: the report names the body: {text}");
    if let Some(instance_key) = &key.key {
        assert!(text.contains(instance_key.as_str()), "{tag}: the report names the instance key: {text}");
    }
    assert!(
        text.contains(&block.to_string()) && text.contains(&index.to_string()),
        "{tag}: the report names the block and position: {text}"
    );
    assert!(!difference.reason.trim().is_empty(), "{tag}: the difference says why: {difference:?}");
}

/// Every difference, one per line.
fn render(differences: &[Difference]) -> String {
    differences.iter().map(|difference| format!("  {difference}\n")).collect()
}

/// The events of the body keyed `key` in `manifest`, for mutation.
fn events_of<'m>(manifest: &'m mut Manifest, key: &BodyKey) -> &'m mut Vec<Event> {
    let entry = manifest.bodies.iter_mut().find(|entry| entry.body == *key).expect("the body is in the manifest");
    &mut entry.events
}

// ---------------------------------------------------------------------------
// Mutations.
// ---------------------------------------------------------------------------

/// Two identical manifests compare clean, and comparing a manifest with
/// itself reports nothing.
#[test]
fn identical_manifests_have_no_differences() {
    let expected = baseline();
    let actual = baseline();
    assert!(compare(&expected, &actual).is_empty(), "identical manifests differ:\n{}", render(&compare(&expected, &actual)));
    assert!(compare(&expected, &expected).is_empty(), "a manifest differs from itself");
    let empty = Manifest { bodies: Vec::new() };
    assert!(compare(&empty, &empty).is_empty(), "two empty manifests differ");
}

/// Two instances of one generic body that trade their events keep the same
/// totals, but each now releases the other's type: both instances are
/// reported at the release site, and no other body is.
#[test]
fn swapping_events_between_instances_with_equal_totals_names_both_instances() {
    let expected = baseline();
    let mut actual = baseline();
    let string_key = instance("probe.cleanup", "keep", "String");
    let label_key = instance("probe.cleanup", "keep", "Label");
    let string_events = events_of(&mut actual, &string_key).clone();
    let label_events = events_of(&mut actual, &label_key).clone();
    *events_of(&mut actual, &string_key) = label_events;
    *events_of(&mut actual, &label_key) = string_events;
    let differences = compare(&expected, &actual);
    assert_names_exactly("instance swap", &differences, &[string_key.clone(), label_key.clone()]);
    assert_site_reported("instance swap", &differences, &string_key, 7, 3, None);
    assert_site_reported("instance swap", &differences, &label_key, 7, 3, None);
}

/// Two cleanup steps of one exit that run in the opposite order are
/// reported, even though every step still runs exactly once on that exit.
#[test]
fn swapping_order_within_one_exit_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let main = declared("probe.cleanup", "main");
    let events = events_of(&mut actual, &main);
    let first = events.iter().position(|event| event.site.exit == Some(main_end())).expect("an end-of-scope event");
    events.swap(first, first + 1);
    let differences = compare(&expected, &actual);
    assert_names_exactly("exit order", &differences, &[main.clone()]);
    let exit = main_end();
    assert!(
        differences.iter().all(|difference| difference.site.as_ref().is_some_and(|site| site.exit == Some(exit.clone()))),
        "exit order: every difference is on the reordered exit:\n{}",
        render(&differences)
    );
    assert_site_reported("exit order", &differences, &main, 41, 9, Some(&exit));
}

/// Two events at one site that run in the opposite order are reported.
#[test]
fn swapping_order_at_one_site_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let main = declared("probe.cleanup", "main");
    let events = events_of(&mut actual, &main);
    let first = events.iter().position(|event| event.site.block == 5).expect("the transfer site");
    events.swap(first, first + 1);
    let differences = compare(&expected, &actual);
    assert_names_exactly("site order", &differences, &[main.clone()]);
    assert_site_reported("site order", &differences, &main, 5, 1, None);
}

/// An emptying that the plan puts on one conditional arm but the printer
/// commits on the other arm is reported, although the site and the event
/// are otherwise the same.
#[test]
fn moving_an_event_to_another_guard_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let pick = declared("probe.cleanup", "pick");
    let events = events_of(&mut actual, &pick);
    let arm = events.iter().position(|event| event.site.guard == [1]).expect("the first arm's emptying");
    events[arm].site.guard = vec![2];
    let differences = compare(&expected, &actual);
    assert_names_exactly("guard move", &differences, &[pick.clone()]);
    assert_site_reported("guard move", &differences, &pick, 11, 2, None);
    assert!(
        differences.iter().any(|difference| {
            difference.expected.as_ref().is_some_and(|event| event.site.guard == [1])
                || difference.actual.as_ref().is_some_and(|event| event.site.guard == [2] && event.target == EventTarget::Place("a".to_owned()))
        }),
        "guard move: a difference carries the moved event:\n{}",
        render(&differences)
    );
}

/// A release committed twice is reported as an extra event: the count of a
/// repeated event matters, not just its presence.
#[test]
fn duplicating_one_release_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let pick = declared("probe.cleanup", "pick");
    let events = events_of(&mut actual, &pick);
    let at_release = events.iter().position(|event| event.kind == EventKind::Release).expect("a release");
    let copy = events[at_release].clone();
    events.insert(at_release + 1, copy.clone());
    let differences = compare(&expected, &actual);
    assert_names_exactly("duplicate", &differences, &[pick.clone()]);
    assert_site_reported("duplicate", &differences, &pick, 17, 5, None);
    assert!(
        differences.iter().any(|difference| difference.expected.is_none() && difference.actual.as_ref() == Some(&copy)),
        "duplicate: the second copy is an extra event:\n{}",
        render(&differences)
    );
    assert_eq!(
        differences.len(),
        1,
        "duplicate: one extra event is one difference:\n{}",
        render(&differences)
    );
}

/// A release that the printer never commits is reported as a missing event
/// naming the expected release.
#[test]
fn omitting_one_release_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let main = declared("probe.cleanup", "main");
    let events = events_of(&mut actual, &main);
    let early = events
        .iter()
        .position(|event| event.kind == EventKind::Release && event.site.exit == Some(main_early()))
        .expect("the early exit's release");
    let removed = events.remove(early);
    let differences = compare(&expected, &actual);
    assert_names_exactly("omission", &differences, &[main.clone()]);
    assert_site_reported("omission", &differences, &main, 23, 4, Some(&main_early()));
    assert!(
        differences.iter().any(|difference| difference.expected.as_ref() == Some(&removed) && difference.actual.is_none()),
        "omission: the release is reported as missing:\n{}",
        render(&differences)
    );
}

/// A lifted lambda with no events still has a body entry; an actual
/// manifest without it reports that body as missing.
#[test]
fn omitting_an_empty_lambda_body_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let lambda = lifted(37, Some("String"));
    actual.bodies.retain(|entry| entry.body != lambda);
    let differences = compare(&expected, &actual);
    assert_names_exactly("empty lambda", &differences, &[lambda.clone()]);
    assert!(
        differences.iter().all(|difference| difference.site.is_none()),
        "empty lambda: a missing body has no event site:\n{}",
        render(&differences)
    );
    assert!(differences.iter().all(|difference| !difference.to_string().trim().is_empty()));
}

/// A declared body with no events is compared too: dropping it from the
/// actual manifest is reported.
#[test]
fn omitting_a_zero_event_declared_body_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let add = declared("probe.cleanup", "add");
    actual.bodies.retain(|entry| entry.body != add);
    let differences = compare(&expected, &actual);
    assert_names_exactly("empty body", &differences, &[add.clone()]);
    assert!(differences.iter().all(|difference| difference.to_string().contains("add")), "{}", render(&differences));
}

/// A print-only defer that runs on another exit than the plan says is
/// reported, although it owns nothing and still runs exactly once.
#[test]
fn redirecting_a_print_only_defer_run_to_another_exit_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let main = declared("probe.cleanup", "main");
    let events = events_of(&mut actual, &main);
    let run = events
        .iter()
        .position(|event| event.kind == EventKind::DeferRun && event.site.exit == Some(main_end()))
        .expect("the print-only defer run");
    events[run].site.exit = Some(main_early());
    let differences = compare(&expected, &actual);
    assert_names_exactly("defer redirect", &differences, &[main.clone()]);
    assert_site_reported("defer redirect", &differences, &main, 41, 10, Some(&main_end()));
    assert!(
        differences.iter().any(|difference| difference.actual.as_ref().is_some_and(|event| {
            event.kind == EventKind::DeferRun && event.site.exit == Some(main_early())
        })),
        "defer redirect: the run on the wrong exit is reported:\n{}",
        render(&differences)
    );
}

/// A body the plan does not list is reported as extra, by its key.
#[test]
fn adding_a_body_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    let extra = instance("probe.cleanup", "keep", "i32");
    actual.bodies.insert(4, body(extra.clone(), Vec::new()));
    let differences = compare(&expected, &actual);
    assert_names_exactly("extra body", &differences, &[extra.clone()]);
    assert!(
        differences.iter().any(|difference| difference.to_string().contains("keep") && difference.to_string().contains("i32")),
        "extra body: the report names the added body:\n{}",
        render(&differences)
    );
}

/// Two bodies emitted in the opposite order are reported: the body list is
/// compared in order.
#[test]
fn reordering_bodies_is_reported() {
    let expected = baseline();
    let mut actual = baseline();
    actual.bodies.swap(0, 1);
    let differences = compare(&expected, &actual);
    assert!(!differences.is_empty(), "reordered bodies must be reported");
    let named = named_bodies(&differences);
    let main = format!("{:?}", declared("probe.cleanup", "main"));
    let add = format!("{:?}", declared("probe.cleanup", "add"));
    assert!(named.contains(&main) || named.contains(&add), "reorder: a moved body is named:\n{}", render(&differences));
}

/// The comparison is pure: it leaves both manifests unchanged and gives the
/// same differences every time.
#[test]
fn the_comparison_is_pure_and_repeatable() {
    let expected = baseline();
    let mut actual = baseline();
    events_of(&mut actual, &declared("probe.cleanup", "main")).pop();
    let before = (expected.clone(), actual.clone());
    let first = compare(&expected, &actual);
    let second = compare(&expected, &actual);
    assert_eq!(first, second, "the comparison is repeatable");
    assert_eq!((expected, actual), before, "the comparison leaves its inputs alone");
}

// ---------------------------------------------------------------------------
// Deriving the expected manifest from a compiled program.
// ---------------------------------------------------------------------------

/// A program with an owned local and a statement temporary, a print-only
/// defer, a scalar-only function, a generic body used at `String` and `i32`,
/// an unused generic declaration, a lambda whose type depends on the
/// generic body's type parameter (one body per instance), and a lambda in a
/// declared function (one shared body).
const PROGRAM: &str = r#"module probe.manifest;
import { println } from std.io;
import { String, stringOf } from std.text;

func add(a: i32, b: i32): i32 {
    return a + b;
}

func unused<T>(take x: T): T {
    return x;
}

func keep<T>(take x: T, n: i32): i32 {
    let dependent: func(T): i32 = (item: T) => 1;
    let y: T = x;
    return dependent(y) + n - 1;
}

func owned(): i32 {
    let s: String = stringOf("abc");
    defer { println("done"); }
    println(s);
    return add(1, 2);
}

func main(): i32 {
    let g = (k: i32) => k * 2;
    let total = owned() + keep<String>(stringOf("k"), 1) + keep<i32>(4, 1);
    return g(total) - 10;
}
"#;

/// The key a prepared body's manifest entry carries.
fn key_of(origin: &Origin, key: Option<&str>) -> BodyKey {
    match origin {
        Origin::Declared { module, name } => declared(module, name),
        Origin::Instance { module, name, .. } => BodyKey {
            module: module.clone(),
            name: name.clone(),
            key: key.map(str::to_owned),
            lifted_site: None,
        },
        Origin::Lifted { site, enclosing } => lifted(*site, enclosing.as_deref()),
    }
}

/// What one derivation produced, copied off the compiler thread.
struct Derived {
    /// The keys of the prepared bodies, in emission order.
    prepared: Vec<BodyKey>,
    /// The type key of the owned local `s` of `owned`.
    string_key: String,
    /// The derived manifest.
    manifest: Manifest,
}

/// Analyzes, prepares, plans and derives the expected manifest of `text`.
fn derive(tag: &str, text: &str, forced: bool) -> Derived {
    let tag = tag.to_owned();
    let files = vec![SourceFile { path: format!("{tag}.clo"), text: text.to_owned() }];
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(Profile::Host, files, Mode::Full, true);
        let errors: Vec<String> = analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect();
        assert!(errors.is_empty(), "{tag}: the program must analyze cleanly; errors: {errors:?}");
        let (sema, ownership) = analysis.typed.as_ref().expect("a typed program");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = concrete::prepare(loaded, sema, ownership).unwrap_or_else(|error| panic!("{tag}: preparation failed: {error}"));
        let plan = actions::plan(loaded, sema, ownership, &program, forced).unwrap_or_else(|error| panic!("{tag}: planning failed: {error}"));
        let manifest = shadow::manifest(&program, &plan);
        let prepared = program.bodies().iter().map(|body| key_of(body.origin(), body.key())).collect();
        let owned = program
            .bodies()
            .iter()
            .find(|body| matches!(body.origin(), Origin::Declared { name, .. } if name == "owned"))
            .expect("the owned body");
        let graph = &ownership.functions[owned.function()];
        let at = graph.locals.iter().position(|local| local.name == "s").expect("the local s");
        let string_key = clc::backend::types::type_key(&owned.local_types()[at]);
        Derived { prepared, string_key, manifest }
    })
}

/// The derived manifest lists one entry per prepared body, in emission
/// order, including bodies with no events, and no entry for a generic
/// declaration that is never instantiated.
#[test]
fn a_derived_manifest_lists_every_prepared_body_in_emission_order() {
    for forced in [false, true] {
        let tag = if forced { "manifest_forced" } else { "manifest" };
        let derived = derive(tag, PROGRAM, forced);
        let listed: Vec<BodyKey> = derived.manifest.bodies.iter().map(|entry| entry.body.clone()).collect();
        assert_eq!(listed, derived.prepared, "{tag}: one entry per prepared body, in emission order");
        assert!(
            listed.iter().all(|key| key.name != "unused"),
            "{tag}: an unused generic declaration has no body: {listed:?}"
        );
        let events = |key: &BodyKey| -> &Vec<Event> {
            &derived.manifest.bodies.iter().find(|entry| entry.body == *key).unwrap_or_else(|| panic!("{tag}: no entry for {key:?}")).events
        };
        assert!(events(&declared("probe.manifest", "add")).is_empty(), "{tag}: a scalar-only body has no events");
        assert!(
            events(&instance("probe.manifest", "keep", "i32")).is_empty(),
            "{tag}: the integer instance owns nothing: {:?}",
            events(&instance("probe.manifest", "keep", "i32"))
        );
        let lambdas: Vec<&BodyKey> = listed.iter().filter(|key| key.lifted_site.is_some()).collect();
        assert!(lambdas.len() >= 2, "{tag}: the lifted lambdas have entries: {listed:?}");
        for key in &lambdas {
            assert!(key.module.is_empty() && key.name.is_empty(), "{tag}: a lifted key has no module or name: {key:?}");
        }
        assert!(
            lambdas.iter().any(|key| key.key.is_none()) && lambdas.iter().any(|key| key.key.is_some()),
            "{tag}: the shared lambda has no key and the per-instance lambda carries its enclosing key: {lambdas:?}"
        );
    }
}

/// The owning bodies carry the planned events: the owned local's release
/// with its concrete type key on the exit that ends its scope, the defer run
/// with no type, and the taken parameter's release at the owning instance.
#[test]
fn a_derived_manifest_carries_releases_defer_runs_and_types() {
    let derived = derive("manifest_events", PROGRAM, false);
    let owned = &derived.manifest.bodies.iter().find(|entry| entry.body == declared("probe.manifest", "owned")).expect("owned").events;
    let releases: Vec<&Event> = owned.iter().filter(|event| event.kind == EventKind::Release).collect();
    assert!(
        releases.iter().any(|event| event.ty == derived.string_key && event.site.exit.is_some()),
        "the owned local is released on its scope's exit with its type key {}: {owned:?}",
        derived.string_key
    );
    let runs: Vec<&Event> = owned.iter().filter(|event| event.kind == EventKind::DeferRun).collect();
    assert!(!runs.is_empty(), "the print-only defer run is an event: {owned:?}");
    assert!(runs.iter().all(|event| event.ty.is_empty() && event.site.exit.is_some()), "a defer run has no type and runs on an exit: {runs:?}");
    for entry in &derived.manifest.bodies {
        for event in &entry.events {
            match event.kind {
                EventKind::Release | EventKind::ReleaseSave => {
                    assert!(!event.ty.is_empty(), "a release names its type: {:?} {event:?}", entry.body)
                }
                EventKind::Clear | EventKind::ClearSave | EventKind::DeferRun => {
                    assert!(event.ty.is_empty(), "only releases carry a type: {:?} {event:?}", entry.body)
                }
            }
        }
    }
    let string_instance =
        &derived.manifest.bodies.iter().find(|entry| entry.body == instance("probe.manifest", "keep", &derived.string_key)).expect("keep<String>").events;
    assert!(
        string_instance.iter().any(|event| event.kind == EventKind::Release && event.ty == derived.string_key),
        "the owning instance releases its owned local: {string_instance:?}"
    );
}

/// Deriving a manifest twice gives the same manifest, and it compares clean
/// against itself.
#[test]
fn a_derived_manifest_is_deterministic() {
    let first = derive("manifest_repeat", PROGRAM, false).manifest;
    let second = derive("manifest_repeat", PROGRAM, false).manifest;
    assert!(first.bodies.iter().any(|entry| !entry.events.is_empty()), "the program's owning bodies have events: {first:?}");
    assert_eq!(first, second, "the derivation is deterministic");
    assert!(compare(&first, &second).is_empty(), "a derived manifest compares clean against its repeat");
}
