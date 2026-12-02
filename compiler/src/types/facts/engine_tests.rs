//! Unit pins of the type-facts engine: summaries, the worklist, the work
//! counters, by-value cycles, witnesses, and the old walks' answers.

use super::cycles::{CycleKind, Cycles, Growth};
use super::defs::FactId;
use super::reference;
use super::summary::Counters;
use super::witness::witness;
use crate::analysis::{analyze, Mode, SourceFile};
use crate::ast::Item;
use crate::diag::Diagnostics;
use crate::load::Loaded;
use crate::parse::Parser;
use crate::profile::Profile;
use crate::span::SourceMap;
use crate::types::{AbiLayout, Ty, TyKind, TypeTable};

/// Parses and loads one module from source, with an empty `main`, and builds
/// its table.
fn program(declarations: &str) -> (Loaded, TypeTable) {
    let mut source_map = SourceMap::new();
    let mut diagnostics = Diagnostics::new(false, None);
    let source = format!("module test;\n{declarations}func main(): i32 {{ return 0; }}\n");
    let id = source_map.add_file("test.clo".to_owned(), source);
    let parsed = Parser::new(&source_map, id, &mut diagnostics).parse_program();
    let loaded = crate::load::load(vec![(id, parsed)], &mut diagnostics);
    assert_eq!(diagnostics.error_count(), 0, "the test source must load");
    let table = TypeTable::build(&loaded, AbiLayout::host());
    (loaded, table)
}

/// The table of a program, for tests that need no source order.
fn table(declarations: &str) -> TypeTable {
    program(declarations).1
}

/// The struct type `name` with no arguments.
fn named(name: &str) -> Ty {
    Ty::struct_(name)
}

/// The instance `name<args>`.
fn instance(name: &str, args: Vec<Ty>) -> Ty {
    Ty::struct_with(name, args)
}

/// `chain(n, leaf)` as in the specification suite.
fn chain(n: usize, leaf: &str) -> String {
    let mut text = format!("struct S0 {{ {leaf}; }}\n");
    for i in 1..=n {
        text.push_str(&format!("struct S{i} {{ a: S{}; }}\n", i - 1));
    }
    text
}

/// `diamond(n, leaf)`.
fn diamond(n: usize, leaf: &str) -> String {
    let mut text = format!("struct D0 {{ {leaf}; }}\n");
    for i in 1..=n {
        text.push_str(&format!("struct D{i} {{ a: D{p}; b: D{p}; }}\n", p = i - 1));
    }
    text
}

/// `ring(k)`: a ring of structs linked by `Box` forwards and `raw` backwards.
fn ring(k: usize) -> String {
    let mut text = String::new();
    for i in 0..k {
        let extra = if i == k - 1 { " p: raw u8;" } else { "" };
        text.push_str(&format!("struct C{i} {{ n: Box<C{}>?; b: raw C{};{extra} }}\n", (i + 1) % k, (i + k - 1) % k));
    }
    text
}

/// A tree node with `arity` boxed children and a leaf field.
fn tree(arity: usize, leaf: &str) -> String {
    let children: Vec<String> = (0..arity).map(|c| format!("c{c}: Box<T>?;")).collect();
    format!("struct T {{ {} {leaf}; }}\n", children.join(" "))
}

/// `W` nested `n` times around `inner`.
fn wrapped(n: usize, inner: Ty) -> Ty {
    (0..n).fold(inner, |ty, _| instance("W", vec![ty]))
}

/// The total work a table's engine has counted.
fn work(table: &TypeTable) -> usize {
    let Counters { rises, evaluations, folds, .. } = table.facts().counters.get();
    rises + evaluations + folds
}

#[test]
fn summaries_hold_through_fields_arrays_and_held_arguments() {
    let table = table(
        "struct L { s: String; }\nstruct P { a: i32; b: L; }\nstruct A { xs: L[3]; }\nstruct V { xs: L[]; }\nstruct W<T> { v: T; }\nstruct R<T> { p: raw T; }\nstruct G<T> { w: W<T>; }\n",
    );
    for owner in ["L", "P", "A"] {
        let summary = table.fact_summary(owner, FactId::OwnsMoveOnly).expect("a summary");
        assert!(summary.holds, "{owner} owns a String");
    }
    let view = table.fact_summary("V", FactId::OwnsMoveOnly).expect("a summary");
    assert!(!view.holds && view.depends.is_empty(), "a slice owns nothing");
    let w = table.fact_summary("W", FactId::OwnsMoveOnly).expect("a summary");
    assert_eq!((w.holds, w.depends.clone(), w.depends_first.clone()), (false, vec![(FactId::OwnsMoveOnly, 0)], vec![0]));
    let r = table.fact_summary("R", FactId::OwnsMoveOnly).expect("a summary");
    assert!(!r.holds && r.depends.is_empty(), "a raw pointee is not held");
    let g = table.fact_summary("G", FactId::OwnsMoveOnly).expect("a summary");
    assert_eq!(g.depends, vec![(FactId::OwnsMoveOnly, 0)], "G holds T through W");
    assert!(!table.duplicable(&instance("G", vec![Ty::handle("String")])));
    assert!(table.duplicable(&instance("G", vec![Ty::i32_ty()])));
    assert!(table.duplicable(&instance("R", vec![Ty::handle("String")])));
}

#[test]
fn summaries_are_exact_on_box_cycles_and_polymorphic_recursion() {
    let table = table(
        "struct N { v: i32; next: Box<N>?; }\nstruct L<T> { v: T; next: Box<L<L<T>>>?; }\nstruct Q<T> { v: T; next: raw Q<Q<T>>; }\nstruct A { b: B; }\nstruct B { a: A; s: String; }\n",
    );
    // A `Box` owns its element, so a list node owns something whatever T is.
    assert!(!table.duplicable(&named("N")));
    assert!(table.fact_summary("L", FactId::OwnsMoveOnly).expect("L").holds);
    let q = table.fact_summary("Q", FactId::OwnsMoveOnly).expect("Q");
    assert_eq!((q.holds, q.depends.clone()), (false, vec![(FactId::OwnsMoveOnly, 0)]));
    assert!(table.duplicable(&instance("Q", vec![Ty::i32_ty()])));
    // A by-value cycle (an error the type stage reports) still answers.
    assert!(!table.duplicable(&named("A")));
    assert!(!table.duplicable(&named("B")));
}

#[test]
fn the_worklist_settles_a_twenty_thousand_struct_ring() {
    let table = table(&ring(20_000));
    assert!(!table.duplicable(&named("C0")), "every ring member owns a Box");
    let counters = table.facts().counters.get();
    // Each of the 40,000 fields is evaluated a bounded number of times per fact.
    assert!(counters.evaluations <= 3 * 40_000 * FactId::COUNT, "{counters:?}");
}

#[test]
fn the_worklist_settles_a_twenty_thousand_struct_by_value_cycle() {
    // An erroneous program, but the engine must still answer, and linearly:
    // the one owner at the end of the cycle raises every summary once.
    let mut source = String::new();
    for i in 0..19_999 {
        source.push_str(&format!("struct C{i} {{ a: C{}; }}\n", i + 1));
    }
    source.push_str("struct C19999 { a: C0; s: String; }\n");
    let table = table(&source);
    assert!(!table.duplicable(&named("C0")));
    let counters = table.facts().counters.get();
    assert!(counters.evaluations <= 3 * 20_001 * FactId::COUNT, "{counters:?}");
}

/// The work for two sizes of one shape, to check it grows linearly.
fn ratio(small: usize, large: usize) -> f64 {
    large as f64 / small as f64
}

#[test]
fn the_work_is_linear_in_chain_length_diamond_depth_ring_size_and_tree_fan_out() {
    let measure = |declarations: String, query: Ty| {
        let table = table(&declarations);
        assert!(!table.duplicable(&query));
        work(&table)
    };
    let chain_work = (measure(chain(2000, "s: String"), named("S2000")), measure(chain(4000, "s: String"), named("S4000")));
    assert!(ratio(chain_work.0, chain_work.1) <= 2.2, "chain: {chain_work:?}");
    let diamond_work = (measure(diamond(200, "s: String"), named("D200")), measure(diamond(400, "s: String"), named("D400")));
    assert!(ratio(diamond_work.0, diamond_work.1) <= 2.2, "diamond: {diamond_work:?}");
    let ring_work = (measure(ring(2000), named("C0")), measure(ring(4000), named("C0")));
    assert!(ratio(ring_work.0, ring_work.1) <= 2.2, "ring: {ring_work:?}");
    let tree_work = (measure(tree(50, "v: i32"), named("T")), measure(tree(100, "v: i32"), named("T")));
    assert!(ratio(tree_work.0, tree_work.1) <= 2.2, "tree: {tree_work:?}");
}

#[test]
fn a_concrete_answer_folds_the_term_once_per_node() {
    let table = table("struct W<T> { v: T; }\n");
    let before = table.facts().counters.get().folds;
    assert!(!table.duplicable(&wrapped(40, Ty::handle("String"))));
    let forty = table.facts().counters.get().folds - before;
    let before = table.facts().counters.get().folds;
    assert!(!table.duplicable(&wrapped(80, Ty::handle("String"))));
    let eighty = table.facts().counters.get().folds - before;
    // Each new level is folded once; the levels already answered are kept.
    assert!(forty <= 2 * 41 && eighty <= 2 * 41, "{forty} {eighty}");
}

/// The cycle kind reported for a program's first cyclic struct, if any.
fn cycle_of(declarations: &str, name: &str) -> Option<CycleKind> {
    let (loaded, table) = program(declarations);
    Cycles::find(&table, &loaded).report_at(name).map(|report| report.kind.clone())
}

/// A path of `Struct.field` hops.
fn path(hops: &[&str]) -> CycleKind {
    CycleKind::ContainsItself(hops.iter().map(|hop| (*hop).to_owned()).collect())
}

#[test]
fn cycles_that_close_and_cycles_that_grow_are_told_apart() {
    assert_eq!(cycle_of("struct A { a: A; }\n", "A"), Some(path(&["A.a"])));
    assert_eq!(cycle_of("struct A { b: B; }\nstruct B { a: A; }\n", "A"), Some(path(&["A.b", "B.a"])));
    assert_eq!(cycle_of("struct B { a: A; }\nstruct A { b: B; }\n", "B"), Some(path(&["B.a", "A.b"])));
    assert_eq!(cycle_of("struct A { xs: A[2]; }\n", "A"), Some(path(&["A.xs"])));
    assert_eq!(
        cycle_of("struct C0 { a: C1; }\nstruct C1 { a: C2; }\nstruct C2 { a: C0; }\n", "C0"),
        Some(path(&["C0.a", "C1.a", "C2.a"]))
    );
    assert_eq!(cycle_of("struct W<T> { v: T; }\nstruct A { w: W<A>; }\n", "A"), Some(path(&["A.w", "W.v"])));
    assert_eq!(
        cycle_of("struct W<T> { v: T; }\nstruct A { w: W<B>; }\nstruct B { a: A; }\n", "A"),
        Some(path(&["A.w", "W.v", "B.a"]))
    );
    assert_eq!(cycle_of("struct Box<T> { inner: T; }\nstruct S { b: Box<S>; }\n", "S"), Some(path(&["S.b", "Box.inner"])));
    assert!(matches!(
        cycle_of("struct W<V> { v: V; }\nstruct A<T> { b: B<W<T>>; }\nstruct B<U> { a: A<i32>; }\n", "A"),
        Some(CycleKind::ContainsItself(_))
    ));
    assert_eq!(cycle_of("struct P<T> { x: T; }\nstruct Q { p: P<Q>; }\n", "Q"), Some(path(&["Q.p", "P.x"])));
    assert_eq!(cycle_of("struct Wrapper<T> { inner: T; }\nstruct Nest<T> { next: Nest<Wrapper<T>>; }\n", "Nest"), Some(CycleKind::Grows));
    assert_eq!(cycle_of("struct L<T> { v: T; next: L<L<T>>; }\n", "L"), Some(CycleKind::Grows));
    // Not held by value: no cycle.
    assert_eq!(cycle_of("struct Array<T> { data: raw T; n: usize; }\nstruct Node { kids: Array<Node>; v: i32; }\n", "Node"), None);
    assert_eq!(cycle_of("struct P<T> { p: raw T; }\nstruct M { q: P<M>; }\n", "M"), None);
}

/// `xchain(k)` as in the specification suite: every level branches into two
/// wrappers.
fn xchain(k: usize) -> String {
    let mut text = String::from("struct A<T> { v: T; }\nstruct B<T> { v: T; }\nstruct X0<T> { v: T; }\n");
    for level in 1..=k {
        text.push_str(&format!("struct X{level}<T> {{ a: X{p}<A<T>>; b: X{p}<B<T>>; }}\n", p = level - 1));
    }
    text
}

/// A ring of `k` structs that hold each other by value; `extra` is added to
/// the first one before its link.
fn by_value_ring(k: usize, extra: &str) -> String {
    (0..k)
        .map(|i| {
            let extra = if i == 0 { extra } else { "" };
            format!("struct C{i} {{ {extra}a: C{}; }}\n", (i + 1) % k)
        })
        .collect()
}

/// The `C{i}.a` hops of `by_value_ring(k, ..)`.
fn ring_hops(k: usize) -> CycleKind {
    CycleKind::ContainsItself((0..k).map(|i| format!("C{i}.a")).collect())
}

#[test]
fn a_cycle_path_names_every_hop_however_large_or_crowded_the_cycle_is() {
    // More structs than the generic-instance budget.
    assert_eq!(cycle_of(&by_value_ring(20_000, ""), "C0"), Some(ring_hops(20_000)));
    // A branching instance next to the link reaches no struct of the cycle.
    let crowded = format!("{}{}", xchain(24), by_value_ring(20, "x: X24<i32>; "));
    assert_eq!(cycle_of(&crowded, "C0"), Some(ring_hops(20)));
    // More struct fields before the link than the budget.
    let mut wide: String = (0..4100).map(|i| format!("struct F{i} {{ v: u8; }}\n")).collect();
    let fields: String = (0..4100).map(|i| format!("x{i}: F{i}; ")).collect();
    wide.push_str(&format!("struct A {{ {fields}b: B; }}\nstruct B {{ a: A; }}\n"));
    assert_eq!(cycle_of(&wide, "A"), Some(path(&["A.b", "B.a"])));
}

#[test]
fn a_cycle_through_an_extent_left_unfolded_is_left_to_that_extent() {
    // The extent measures the struct it lies in, so it stays unfolded and
    // the field is a slice: nothing is held inline, and the type stage
    // reports the extent as not constant instead.
    assert_eq!(cycle_of("struct W<T> { v: T[sizeof(A)]; }\nstruct A { w: W<A>; }\n", "A"), None);
    assert_eq!(cycle_of("let N: usize = 4;\nstruct W<T> { v: T[N]; }\nstruct A { w: W<A>; }\n", "A"), None);
    // A folded extent still holds its element inline.
    assert_eq!(
        cycle_of("const N: usize = 4;\nstruct W<T> { v: T[N]; }\nstruct A { w: W<A>; }\n", "A"),
        Some(path(&["A.w", "W.v"]))
    );
}

#[test]
fn the_growth_check_answers_each_declaration_on_its_own() {
    let mut declarations = xchain(13);
    declarations.push_str("struct P<A, B> { a: A; b: B; }\nstruct S0<T> { v: T; }\n");
    for k in 1..=12 {
        declarations.push_str(&format!("struct S{k}<T> {{ f: S{}<P<T, T>>; }}\n", k - 1));
    }
    for copy in 1..=24 {
        declarations.push_str(&format!("struct R{copy}<T> {{ f: X13<T>; g: S12<T>; }}\n"));
    }
    let table = table(&declarations);
    let alone = Growth::default().field_past_bounds(&table, "R24");
    let growth = Growth::default();
    let forwards: Vec<Option<usize>> = (1..=24).map(|copy| growth.field_past_bounds(&table, &format!("R{copy}"))).collect();
    let backwards: Vec<Option<usize>> = (1..=24).rev().map(|copy| growth.field_past_bounds(&table, &format!("R{copy}"))).collect();
    assert!(forwards.iter().chain(&backwards).all(|answer| *answer == alone), "{alone:?} {forwards:?} {backwards:?}");
}

#[test]
fn the_growth_check_reports_a_doubling_chain_and_bounds_a_branching_one() {
    let mut doubling = String::from("struct P<A, B> { a: A; b: B; }\nstruct S0<T> { v: T; }\n");
    for k in 1..=20 {
        doubling.push_str(&format!("struct S{k}<T> {{ f: S{}<P<T, T>>; }}\n", k - 1));
    }
    let doubled = table(&doubling);
    let growth = Growth::default();
    assert_eq!(growth.field_past_bounds(&doubled, "S20"), Some(0));
    assert_eq!(growth.field_past_bounds(&doubled, "S2"), None);
    let mut branching = String::from("struct A<T> { v: T; }\nstruct B<T> { v: T; }\nstruct X0<T> { v: T; }\n");
    for k in 1..=24 {
        branching.push_str(&format!("struct X{k}<T> {{ a: X{p}<A<T>>; b: X{p}<B<T>>; }}\n", p = k - 1));
    }
    let branched = table(&branching);
    let growth = Growth::default();
    assert_eq!(growth.field_past_bounds(&branched, "X24"), None, "the instance budget stops it without a report");
}

#[test]
fn a_witness_follows_the_old_walk_order() {
    let table = self::table("struct L { s: String; }\nstruct Q { b: Box<i32>; }\nstruct P { a: i32; q: Q; l: L; }\nstruct W<T> { v: T; }\n");
    assert_eq!(witness(&table, FactId::OwnsMoveOnly, &named("P")), Some(Ty::boxed(Ty::i32_ty())));
    assert_eq!(witness(&table, FactId::OwnsMoveOnly, &named("L")), Some(Ty::handle("String")));
    assert_eq!(
        witness(&table, FactId::OwnsMoveOnly, &wrapped(70, Ty::handle("Tok"))),
        Some(Ty::handle("Tok")),
        "a deep argument is reached through the substituted fields"
    );
    assert_eq!(witness(&table, FactId::OwnsMoveOnly, &instance("W", vec![Ty::i32_ty()])), None);
}

#[test]
fn a_witness_past_the_instance_bounds_is_left_to_the_instance_collector() {
    // Every level wraps its argument once more. Within the bounds the search
    // reaches the leaf; past them it stops, as a use of such an instance is
    // reported by the instance collector, and no search follows an instance
    // whose terms keep growing.
    let mut source = String::from("struct W<T> { v: T; }\nstruct S0<T> { v: T; }\n");
    for k in 1..=100 {
        source.push_str(&format!("struct S{k}<T> {{ f: S{}<W<T>>; }}\n", k - 1));
    }
    let table = table(&source);
    let within = instance("S50", vec![Ty::handle("String")]);
    assert_eq!(witness(&table, FactId::OwnsMoveOnly, &within), Some(Ty::handle("String")));
    let deep = instance("S100", vec![Ty::handle("String")]);
    assert!(!table.duplicable(&deep), "the answer is exact at any depth");
    assert!(table.duplicable(&instance("S100", vec![Ty::i32_ty()])));
    assert_eq!(witness(&table, FactId::OwnsMoveOnly, &deep), None);
}

/// Every struct type and signature type of one program: its declared
/// structs, the struct instances the ownership stage collected, and its
/// function parameter, result, and global types.
fn program_types(profile: Profile, path: String, text: String) -> Vec<(String, Ty)> {
    crate::stack::run_on_compiler_stack(move || {
        let analysis = analyze(profile, vec![SourceFile { path: path.clone(), text }], Mode::Full, true);
        let (sema, own) = analysis.typed.unwrap_or_else(|| panic!("{path} must type-check"));
        let loaded = analysis.loaded.expect("a loaded program");
        let table = &sema.table;
        let mut types: Vec<Ty> = Vec::new();
        for module in loaded.modules.values() {
            for item in &module.items {
                match item {
                    Item::Struct(decl) if decl.type_params.is_empty() => types.push(Ty::struct_(decl.name.clone())),
                    Item::Func(decl) => {
                        if let Some(signature) = table.function(&module.name, &decl.name) {
                            types.extend(signature.params.iter().cloned());
                            types.push(signature.returns.clone());
                        }
                    }
                    Item::GlobalLet(decl) => types.extend(table.global(&module.name, &decl.name).cloned()),
                    Item::GlobalConst(decl) => types.extend(table.global(&module.name, &decl.name).cloned()),
                    _ => {}
                }
            }
        }
        for instance in own.monomorphization.struct_instances() {
            types.push(Ty::struct_with(instance.name.clone(), instance.args.clone()));
        }
        let mut mismatches = Vec::new();
        for ty in types {
            if let Some(old) = reference::duplicable(table, &ty) {
                if old != table.duplicable(&ty) {
                    mismatches.push((format!("{path}: duplicable {} old {old}", ty.display()), ty.clone()));
                }
            }
            if let Some(old) = reference::overlay_reached(table, &ty) {
                if old != table.overlay_reached(&ty) {
                    mismatches.push((format!("{path}: overlay {} old {old:?}", ty.display()), ty.clone()));
                }
            }
            for (walk, new) in owner_answers(table, &ty) {
                if let Some(old) = reference::owner_walk(table, walk, &ty) {
                    if old != new {
                        mismatches.push((format!("{path}: {walk:?} {} old {old}", ty.display()), ty.clone()));
                    }
                }
            }
            for checked in [ty.clone(), Ty::boxed(ty)] {
                if let Some(old) = reference::box_rule_violation(table, &checked) {
                    if old != table.box_rule_violation(&checked) {
                        mismatches.push((format!("{path}: box rule {} old {old:?}", checked.display()), checked));
                    }
                }
            }
        }
        mismatches
    })
}

#[test]
fn every_type_of_the_emission_set_answers_as_the_old_walks_did() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let fixtures = root.join("compiler/tests/fixtures/deep_type_walks");
    let list = std::fs::read_to_string(fixtures.join("emission-set.txt")).expect("the emission set");
    let mut entries: Vec<(String, String)> = list
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(profile, file)| (profile.to_owned(), file.to_owned()))
        .collect();
    for name in ["host", "hosted-amiga"] {
        entries.push((name.to_owned(), "compiler/tests/fixtures/deep_type_walks/heap-zoo.clo".to_owned()));
    }
    let mut mismatches = Vec::new();
    for (name, file) in entries {
        let profile = match name.as_str() {
            "host" => Profile::Host,
            "hosted-amiga" => Profile::HostedAmiga,
            "hosted-amiga-13" => Profile::HostedAmiga13,
            _ => Profile::Freestanding,
        };
        let text = std::fs::read_to_string(root.join(&file)).unwrap_or_else(|err| panic!("{file}: {err}"));
        mismatches.extend(program_types(profile, file, text).into_iter().map(|(message, _)| message));
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn every_shape_the_old_walks_finished_answers_the_same() {
    let shapes = [
        chain(31, "s: String"),
        chain(20, "v: i32"),
        diamond(10, "s: String"),
        diamond(10, "v: u8"),
        tree(2, "s: String"),
        ring(10),
        "struct W<T> { v: T; }\nstruct A { w: W<A>; }\n".to_owned(),
        "struct A { b: B; }\nstruct B { a: A; s: String; }\n".to_owned(),
        "struct C0 { a: C1; s: String; }\nstruct C1 { a: C2; s: String; }\nstruct C2 { a: C0; s: String; }\n".to_owned(),
        "struct P<A, B> { a: A; b: B; }\nstruct S0<T> { v: T; }\nstruct S1<T> { f: S0<P<T, T>>; }\nstruct S2<T> { f: S1<P<T, T>>; }\n".to_owned(),
        (1..=20).fold("struct P<A, B> { a: A; b: B; }\nstruct S0<T> { v: T; }\n".to_owned(), |text, k| {
            text + &format!("struct S{k}<T> {{ f: S{}<P<T, T>>; }}\n", k - 1)
        }),
        // A growing cycle reached from structs outside it: `U` grows through
        // its second field and `V` through `U`.
        "struct P<A, B> { a: A; b: B; }\nstruct D<T> { d: D<P<T, T>>; }\nstruct U<T> { x: i32; d: D<T>; }\nstruct V { u: U<i32>; }\n"
            .to_owned(),
    ];
    let mut growth_sites = 0;
    for declarations in shapes {
        let (loaded, table) = program(&declarations);
        let cycles = Cycles::find(&table, &loaded);
        let growth = Growth::default();
        for module in loaded.modules.values() {
            for item in &module.items {
                let Item::Struct(decl) = item else {
                    continue;
                };
                let ty = Ty::struct_(decl.name.clone());
                if decl.type_params.is_empty() {
                    if let Some(old) = reference::duplicable(&table, &ty) {
                        assert_eq!(old, table.duplicable(&ty), "{}: duplicable", decl.name);
                    }
                }
                // The old check: a field that embeds the struct by value
                // marks a cycle; the first field past the bounds is growth.
                let fields = table.struct_fields(&decl.name).unwrap_or(&[]);
                let old: Option<Vec<reference::Embedding>> = fields
                    .iter()
                    .map(|(_, field)| reference::embeds_by_value(&table, field, &decl.name))
                    .collect();
                let Some(old) = old else {
                    continue;
                };
                let old_cyclic = old.contains(&reference::Embedding::ByValue);
                assert_eq!(old_cyclic, cycles.contains(&decl.name), "{}: by-value cycle", decl.name);
                if !old_cyclic {
                    let old_growth = old.iter().position(|found| *found == reference::Embedding::TooLarge);
                    assert_eq!(old_growth, growth.field_past_bounds(&table, &decl.name), "{}: growth", decl.name);
                    growth_sites += usize::from(old_growth.is_some());
                }
            }
        }
    }
    assert!(growth_sites >= 3, "the comparison must see reported growth sites, saw {growth_sites}");
}

#[test]
fn a_generic_instance_holding_a_struct_owner_by_value_is_move_only_at_any_depth() {
    let table = table(&format!("{}struct W<T> {{ v: T; }}\n", chain(60, "s: String")));
    let deep = wrapped(60, named("S60"));
    assert!(!table.duplicable(&deep));
    let TyKind::Struct(_, args) = &deep.kind else { unreachable!() };
    assert_eq!(args.len(), 1);
}

/// The non-static view type `str`.
fn str_ty() -> Ty {
    Ty {
        kind: TyKind::Str,
        nullable: false,
    }
}

/// A capturing closure type with no parameters that returns `i32`.
fn closure_ty() -> Ty {
    Ty {
        kind: TyKind::Closure(crate::types::ClosureTy {
            id: 0,
            params: Vec::new(),
            returns: Box::new(Ty::i32_ty()),
            instance: None,
        }),
        nullable: false,
    }
}

/// A slice of `element`.
fn slice_of(element: Ty) -> Ty {
    Ty {
        kind: TyKind::Array {
            element: Box::new(element),
            extents: vec![None],
        },
        nullable: false,
    }
}

/// Two overlays and a generic struct that holds its argument before `Ov1`.
const Q_DECLS: &str = "struct Ov1 { r: volatile u16; }\nstruct Ov2 { r: volatile u16; }\nstruct Q<T> { x: T; y: Ov1; }\n";

#[test]
fn the_overlay_witness_names_the_overlay_reached_first() {
    let mut declarations = Q_DECLS.to_owned();
    declarations.push_str("struct S0 { c: volatile u16; }\n");
    for i in 1..=200 {
        declarations.push_str(&format!("struct S{i} {{ a: S{}; }}\n", i - 1));
    }
    declarations.push_str("struct Far { p: raw Ov1; f: func(Ov1): i32; v: i32; }\n");
    let table = table(&declarations);
    let q = |arg: Ty| instance("Q", vec![arg]);
    assert_eq!(table.overlay_reached(&q(named("Ov2"))).as_deref(), Some("Ov2"), "a type argument before a declared field");
    assert_eq!(table.overlay_reached(&q(Ty::i32_ty())).as_deref(), Some("Ov1"));
    assert_eq!(table.overlay_reached(&Ty::boxed(q(Ty::i32_ty()))).as_deref(), Some("Ov1"), "through a Box element");
    assert_eq!(table.overlay_reached(&slice_of(named("Ov2"))).as_deref(), Some("Ov2"), "through a slice element");
    assert_eq!(table.overlay_reached(&named("S200")).as_deref(), Some("S0"), "at any depth");
    assert_eq!(table.overlay_reached(&named("Far")), None, "not through raw or a function type");
    assert_eq!(table.overlay_reached(&Ty::i32_ty()), None);
}

#[test]
fn the_box_rule_reports_in_the_old_order_with_the_old_messages() {
    let table = table(&format!(
        "{Q_DECLS}struct Holder<T> {{ b: Box<T>; }}\nstruct Two {{ a: Box<Ov1>; b: Box<str>; }}\nstruct F {{ f: func(Box<Ov2>): i32; }}\n"
    ));
    let view = Some(("E10227", "view-typed box element is not allowed".to_owned()));
    assert_eq!(table.box_rule_violation(&Ty::boxed(str_ty())), view);
    assert_eq!(table.box_rule_violation(&Ty::boxed(instance("Array", vec![str_ty()]))), view, "a container of views");
    assert_eq!(table.box_rule_violation(&instance("Holder", vec![str_ty()])), view, "a Box born from a type argument");
    assert_eq!(
        table.box_rule_violation(&named("Two")),
        Some(("E10207", "overlay type 'Ov1' cannot be used by value".to_owned())),
        "fields in declaration order"
    );
    assert_eq!(
        table.box_rule_violation(&named("F")),
        Some(("E10207", "overlay type 'Ov2' cannot be used by value".to_owned())),
        "through a function signature"
    );
    assert_eq!(
        table.box_rule_violation(&Ty::boxed(closure_ty())),
        Some(("E10306", format!("'Box<{}>' cannot be instantiated with an ephemeral type argument", closure_ty().display()))),
    );
    // The element's own tests come before a `Box` inside it.
    assert_eq!(table.box_rule_violation(&Ty::boxed(Ty::boxed(str_ty()))), view);
    assert_eq!(table.box_rule_violation(&Ty::boxed(Ty::i32_ty())), None);
    assert_eq!(table.box_rule_violation(&instance("Holder", vec![Ty::i32_ty()])), None);
}

#[test]
fn the_box_rule_on_boxed_trees_does_bounded_work() {
    for arity in [2, 4] {
        let table = table(&tree(arity, "v: i32"));
        let before = table.facts().counters.get().folds;
        assert_eq!(table.box_rule_violation(&named("T")), None);
        assert_eq!(table.box_rule_violation(&Ty::boxed(named("T"))), None);
        assert_eq!(table.overlay_reached(&named("T")), None);
        let folds = table.facts().counters.get().folds - before;
        assert!(folds <= 64, "tree{arity}: {folds} folds");
    }
}

#[test]
fn the_overlay_and_box_rule_answer_as_the_old_walks_on_finished_shapes() {
    let shapes = [
        format!("{Q_DECLS}struct H<T> {{ b: Box<T>?; q: Q<T>; }}\nstruct U {{ h: H<str>; g: H<Ov2>; }}\n"),
        tree(2, "v: i32"),
        chain(20, "c: volatile u16"),
        "struct L<T> { v: T; next: raw L<L<T>>; }\nstruct M { l: L<i32>; }\n".to_owned(),
        "struct W<T> { v: T; }\nstruct B { w: W<Box<W<str>>>; }\n".to_owned(),
    ];
    let mut compared = 0;
    for declarations in shapes {
        let (loaded, table) = program(&declarations);
        for module in loaded.modules.values() {
            for item in &module.items {
                let Item::Struct(decl) = item else {
                    continue;
                };
                if !decl.type_params.is_empty() {
                    continue;
                }
                let ty = named(&decl.name);
                if let Some(old) = reference::overlay_reached(&table, &ty) {
                    assert_eq!(old, table.overlay_reached(&ty), "{}: overlay", decl.name);
                    compared += 1;
                }
                for checked in [ty.clone(), Ty::boxed(ty)] {
                    if let Some(old) = reference::box_rule_violation(&table, &checked) {
                        assert_eq!(old, table.box_rule_violation(&checked), "{}: box rule", checked.display());
                        compared += 1;
                    }
                }
            }
        }
    }
    assert!(compared >= 40, "the comparison must see finished answers, saw {compared}");
}

#[test]
fn the_box_rule_search_stops_at_its_instance_budget() {
    // A chain that holds the next level only behind `raw` and wraps its
    // argument at every level, branching in its last levels before the
    // instance bounds: the boxed overlay at the bottom lies past them on
    // every path, so a search visits every instance within them unless its
    // budget stops it first.
    let mut source = String::from("struct Ov { r: volatile u16; }\nstruct A<T> { v: T; }\nstruct B<T> { v: T; }\nstruct L0<T> { b: Box<T>?; }\n");
    for level in 1..=100 {
        if level <= 8 {
            source.push_str(&format!("struct L{level}<T> {{ a: raw L{p}<A<T>>; b: raw L{p}<B<T>>; }}\n", p = level - 1));
        } else {
            source.push_str(&format!("struct L{level}<T> {{ a: raw L{}<A<T>>; }}\n", level - 1));
        }
    }
    let table = table(&source);
    let ty = Ty::boxed(instance("L100", vec![named("Ov")]));
    assert!(table.holds(FactId::BoxRule, &ty), "the rule holds past the bounds");
    let before = table.facts().counters.get().witness_instances;
    assert_eq!(super::witness::box_rule_search(&table, &ty, 64), None, "nothing within the bounds or the budget");
    let visited = table.facts().counters.get().witness_instances - before;
    assert!(visited <= 65, "the search visited {visited} instances past its budget of 64");
}

/// The engine's answer to each of the ownership stage's old walks for `ty`.
fn owner_answers(table: &TypeTable, ty: &Ty) -> [(reference::OwnerWalk, bool); 7] {
    use reference::OwnerWalk::*;
    [
        (LendCapable, table.is_lend_capable(ty)),
        (CanHoldView, table.can_hold_view(ty)),
        (CanHoldPointer, table.can_hold_pointer(ty)),
        (HoldsRawPointer, table.holds_raw_pointer(ty)),
        (MayCarryView, table.may_carry_view(ty)),
        (OwnedViewableStorage, table.has_owned_viewable_storage(ty)),
        (ViewFromStorage, table.may_view_from_storage(ty)),
    ]
}

#[test]
fn a_lend_capable_type_is_a_view_pointer_or_handle_or_holds_one() {
    let table = table("struct Scalars<T> { a: i32; }\nstruct Holder { h: String; }\n");
    assert!(table.is_lend_capable(&Ty::handle("String")));
    assert!(table.is_lend_capable(&Ty::raw(Ty::i32_ty())));
    assert!(table.is_lend_capable(&Ty::array(Ty::i32_ty(), vec![None])));
    assert!(!table.is_lend_capable(&Ty::array(Ty::i32_ty(), vec![Some(4)])));
    assert!(table.is_lend_capable(&Ty::array(Ty::handle("Tok"), vec![Some(2)])));
    assert!(!table.is_lend_capable(&instance("Scalars", vec![Ty::i32_ty()])));
    assert!(table.is_lend_capable(&named("Holder")));
    assert!(table.is_lend_capable(&instance("Scalars", vec![Ty::handle("String")])), "through a type argument");
    assert!(table.is_lend_capable(&Ty::unknown()));
    assert!(table.is_lend_capable(&Ty { kind: TyKind::Param("T".to_owned()), nullable: false }));
    assert!(!table.is_lend_capable(&Ty::boolean()));
}

#[test]
fn the_borrow_questions_answer_as_the_old_walks_where_they_finished() {
    let table = table("struct W<T> { v: T; }\nstruct P<A, B> { a: A; b: B; }\n");
    let wrapped = |count: usize, leaf: Ty| (0..count).fold(leaf, |ty, _| instance("W", vec![ty]));
    let leaves = [
        Ty::i32_ty(),
        Ty::handle("String"),
        Ty::raw(Ty::i32_ty()),
        Ty::array(Ty::i32_ty(), vec![None]),
        Ty::array(Ty::i32_ty(), vec![Some(2)]),
        Ty::boxed(Ty::i32_ty()),
        str_ty(),
    ];
    let mut compared = 0;
    for leaf in &leaves {
        for count in [0, 1, 5, 7, 12] {
            for ty in [
                wrapped(count, leaf.clone()),
                instance("P", vec![wrapped(count, leaf.clone()), Ty::i32_ty()]),
                Ty::array(wrapped(count, leaf.clone()), vec![Some(3)]),
            ] {
                for (walk, new) in owner_answers(&table, &ty) {
                    if let Some(old) = reference::owner_walk(&table, walk, &ty) {
                        assert_eq!(old, new, "{walk:?}: {}", ty.display());
                        compared += 1;
                    }
                }
            }
        }
    }
    assert!(compared > 600, "{compared} answers compared");
}

#[test]
fn a_deep_type_that_holds_no_view_or_pointer_answers_exactly() {
    // The old walks answered `true` past 32 levels (8 for the raw search);
    // the facts answer the exact `false`, at any depth and quickly.
    let table = table(&format!("struct W<T> {{ v: T; }}\nstruct Node {{ v: i32; next: Box<Node>?; }}\n{}", chain(64, "v: i32")));
    let deep = (0..63).fold(Ty::i32_ty(), |ty, _| instance("W", vec![ty]));
    for ty in [deep, named("S64"), named("Node")] {
        let lend = table.is_lend_capable(&ty);
        assert!(!table.can_hold_view(&ty), "{}", ty.display());
        assert!(!table.can_hold_pointer(&ty), "{}", ty.display());
        assert!(!table.holds_raw_pointer(&ty), "{}", ty.display());
        assert!(!table.may_carry_view(&ty), "{}", ty.display());
        assert!(!table.has_owned_viewable_storage(&ty), "{}", ty.display());
        assert!(!table.may_view_from_storage(&ty), "{}", ty.display());
        // A `Box` is a lend leaf; a deep scalar chain is not.
        assert_eq!(lend, ty == named("Node"), "{}", ty.display());
    }
    let mut twelve = String::from("struct R0 { p: raw u8; }\n");
    for i in 1..=12 {
        twelve.push_str(&format!("struct R{i} {{ a: R{}; }}\n", i - 1));
    }
    let table = self::table(&twelve);
    assert!(table.holds_raw_pointer(&named("R12")), "a pointer at any depth is still found");
}
