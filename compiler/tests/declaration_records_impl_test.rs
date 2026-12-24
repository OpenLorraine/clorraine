//! Implementation tests for the records the C backend reads a program from.
//!
//! The collector copies the order in which the backend once searched modules
//! and imports, and that order is part of the emitted C: a name two
//! declarations could answer must keep the answer it has. Each test builds a
//! small program of a few modules and reads the records it gets.

use clc::analysis::{analyze, Mode, SourceFile};
use clc::diag::Diagnostics;
use clc::ir::decls::{Callee, Declarations, FfiId, FunctionId, ValueName};
use clc::ir::GlobalId;
use clc::profile::Profile;
use clc::types::{Ty, TyKind};

/// Checks and plans `modules`, collects their records, lets `change` edit
/// them, and returns the records with the C they produce.
fn emitted(modules: &[(&str, &str)], change: impl FnOnce(&mut Declarations) + Send + 'static) -> (Declarations, String) {
    let sources: Vec<SourceFile> = modules
        .iter()
        .map(|(path, text)| SourceFile { path: (*path).to_owned(), text: (*text).to_owned() })
        .collect();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(Profile::Host, sources, Mode::Full, true);
        assert_eq!(analysis.diagnostics.exit_code(), 0, "{}", analysis.diagnostics.render(&analysis.sources));
        let (sema, ownership) = analysis.typed.as_ref().expect("the program type-checks");
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let program = clc::ir::concrete::prepare(loaded, sema, ownership).expect("prepared");
        let plan = clc::ir::actions::plan(loaded, sema, ownership, &program, false).expect("planned");
        let mut declarations = clc::ir::declarations::collect(loaded, sema, ownership, &program, &plan);
        change(&mut declarations);
        let mut diagnostics = Diagnostics::new(false, None);
        let input = clc::ir::declarations::program(ownership, &declarations, &program, &plan, &analysis.sources);
        let c = clc::codegen::emit(input, Profile::Host, &mut diagnostics, clc::codegen::ctree::print::MAX_NESTING);
        (declarations, c)
    })
}

/// The records of `modules`.
fn records(modules: &[(&str, &str)]) -> Declarations {
    emitted(modules, |_| {}).0
}

fn function(module: &str, name: &str) -> FunctionId {
    FunctionId { module: module.to_owned(), name: name.to_owned() }
}

fn ffi(module: &str, name: &str) -> FfiId {
    FfiId { module: module.to_owned(), name: name.to_owned() }
}

fn callee<'a>(records: &'a Declarations, module: &str, name: &str) -> &'a Callee {
    records.resolutions[module].callees.get(name).unwrap_or_else(|| panic!("no callee '{name}' in '{module}'"))
}

fn value<'a>(records: &'a Declarations, module: &str, name: &str) -> &'a ValueName {
    records.resolutions[module].values.get(name).unwrap_or_else(|| panic!("no value name '{name}' in '{module}'"))
}

// The records and their orders.

#[test]
fn should_order_each_record_the_way_its_reader_writes_it() {
    let records = records(&[
        ("m.clo", "module m;\nimport { late } from z;\nhandle Zeta freedBy freeZeta;\nhandle Alpha freedBy freeAlpha;\n\
                   ffi lib { func freeZeta(take z: Zeta): void; func freeAlpha(take a: Alpha): void; func first(): i32; }\n\
                   struct Beta { b: i32; }\nstruct Able { a: i32; }\nlet total: i32 = late() + 1;\n\
                   func zed(): i32 { return total; }\nexport func able(): i32 { return zed(); }\n\
                   func main(): i32 { return able() - able(); }\n"),
        ("z.clo", "module z;\nffi lib { func first(): i32; }\nexport func late(): i32 { return 2; }\n"),
        ("a.clo", "module a;\nlet lone: i32 = 1;\nfunc read(): i32 { return lone; }\n"),
    ]);
    let modules: Vec<&str> = records.modules.iter().map(|module| module.name.as_str()).collect();
    assert_eq!(modules, ["a", "m", "z"], "modules by name");
    assert!(records.modules.iter().all(|module| !module.embedded), "no standard-library module is loaded");
    let functions: Vec<String> = records.functions.keys().map(|id| format!("{}.{}", id.module, id.name)).collect();
    assert_eq!(functions, ["a.read", "m.able", "m.main", "m.zed", "z.late"], "functions by module and name");
    assert!(records.functions[&function("m", "able")].exported && !records.functions[&function("m", "zed")].exported);
    assert_eq!(records.structs.keys().collect::<Vec<_>>(), ["Able", "Beta"], "structs by name");
    assert_eq!(records.handles, ["Alpha", "Zeta"], "handles by name");
    let ffi_order: Vec<String> = records.ffi.iter().map(|decl| format!("{}.{}", decl.id.module, decl.id.name)).collect();
    assert_eq!(ffi_order, ["m.freeZeta", "m.freeAlpha", "m.first", "z.first"], "ffi declarations in module and written order");
    assert_eq!(records.ffi_function(&ffi("z", "first")).expect("declared").id, ffi("z", "first"));
    assert!(records.ffi_function(&ffi("a", "first")).is_none());
    // `m` reads `z`, so it comes after it; `a` depends on nothing.
    assert_eq!(records.init_order, ["a", "z", "m"], "initializers after what they read, then by name");
    assert_eq!(records.module("z").map(|module| module.name.as_str()), Some("z"));
    assert!(records.module("y").is_none());
}

#[test]
fn should_fold_a_constant_extent_in_a_signature_but_not_in_an_ffi_type() {
    let records = records(&[(
        "m.clo",
        "module m;\nconst N: usize = 3;\nffi lib { func take_row(borrow row: i32[N]): void; }\n\
         func sum(borrow row: i32[N]): i32 { return row[0]; }\nlet table: i32[N] = [1, 2, 3];\n\
         func main(): i32 { let row: i32[N] = [1, 2, 3]; return sum(borrow row) - table[0]; }\n",
    )]);
    let extents = |ty: &Ty| match &ty.kind {
        TyKind::Array { extents, .. } => extents.clone(),
        other => panic!("an array, not {other:?}"),
    };
    assert_eq!(extents(&records.functions[&function("m", "sum")].params[0].ty), [Some(3)]);
    assert_eq!(extents(&records.globals[&GlobalId::new("m", "table")].ty), [Some(3)]);
    let written = &records.ffi_function(&ffi("m", "take_row")).expect("declared").params[0].ty;
    assert_ne!(*written, records.functions[&function("m", "sum")].params[0].ty, "an ffi type is read as written");
}

#[test]
fn should_take_an_enum_name_from_its_first_module_and_its_ffi_type_from_the_last() {
    let records = records(&[
        ("a.clo", "module a;\nexport enum Level: u8 { Low = 4, Mid, High = 9 }\nexport func low(): i32 { return i32(Level.Low); }\n"),
        ("b.clo", "module b;\nexport enum Level: i32 { Low = 7, Mid, High, Only = 20 }\nexport func only(): i32 { return i32(Level.Only); }\n"),
        ("m.clo", "module m;\nimport { low } from a;\nimport { only } from b;\nfunc main(): i32 { return low() + only() - 24; }\n"),
    ]);
    let level = &records.enums["Level"];
    assert_eq!(level.typedef_backing, Ty::scalar(clc::ast::ScalarType::U8));
    assert_eq!(level.abi_backing, Some(Ty::i32_ty()));
    let members: Vec<(&str, i128)> = level.members.iter().map(|(name, value)| (name.as_str(), *value)).collect();
    assert_eq!(members, [("Low", 4), ("Mid", 5), ("High", 9)]);
    assert_eq!(*value(&records, "a", "Level.Low"), ValueName::Enum { name: "Level".to_owned(), value: Some(4) });
    // The program keeps one enum of the name, which has no `Only`.
    assert_eq!(*value(&records, "b", "Level.Only"), ValueName::Enum { name: "Level".to_owned(), value: None });
}

/// A member written with its module or through an alias has the value of its
/// enum. When two modules declare an enum of the name, the program's types
/// mix them, so the member has no value and the C build fails.
#[test]
fn should_give_a_qualified_or_aliased_member_a_value_only_when_its_enum_is_the_only_one() {
    let one = ("one.clo", "module one;\nexport enum Level: u8 { Low = 2 }\nexport enum Tint: u8 { Red = 6 }\n");
    let main = ("m.clo", "module m;\nimport { Level as L, Tint as T } from one;\n\
                          func main(): i32 { return i32(L.Low) + i32(one.Level.Low) + i32(T.Red) + i32(one.Tint.Red); }\n");
    let member = |name: &str, value| ValueName::Enum { name: name.to_owned(), value: Some(value) };
    let (alone, _) = emitted(&[main, one], |_| {});
    for name in ["L.Low", "one.Level.Low"] {
        assert_eq!(*value(&alone, "m", name), member("Level", 2), "{name}");
    }
    let (mixed, c) = emitted(&[main, one, ("two.clo", "module two;\nenum Level: u8 { Low = 5 }\n")], |_| {});
    for name in ["L.Low", "one.Level.Low"] {
        assert_eq!(*value(&mixed, "m", name), ValueName::Unresolved, "{name}");
        assert!(c.contains(&format!("({name})")), "{name} stays a name the C build rejects");
    }
    for name in ["T.Red", "one.Tint.Red"] {
        assert_eq!(*value(&mixed, "m", name), member("Tint", 6), "{name}");
    }
    // Nothing else of the program answers for a mixed member: not an enum and
    // not a binding of another module with the alias's name.
    for other in ["enum L: u8 { Low = 9 }\n", "struct P { Low: i32; }\nlet L: P = P { Low: 9 };\n"] {
        let third = format!("module three;\n{other}");
        let (records, _) = emitted(&[main, one, ("two.clo", "module two;\nenum Level: u8 { Low = 5 }\n"), ("three.clo", &third)], |_| {});
        assert_eq!(*value(&records, "m", "L.Low"), ValueName::Unresolved, "beside {other}");
    }
}

#[test]
fn should_resolve_a_field_through_its_alias_and_its_instance() {
    let records = records(&[
        ("n.clo", "module n;\nexport struct Inner { v: i32; }\n"),
        ("m.clo", "module m;\nimport { Inner as Core } from n;\nstruct Pair<T> { first: T; second: i32; }\n\
                   struct Port { status: volatile u8; core: Core; }\n\
                   func main(): i32 { let p: Pair<u8> = Pair<u8> { first: 1, second: 0 }; return p.second; }\n"),
    ]);
    let port = &records.structs["Port"];
    let fields: Vec<(&str, bool)> = port.fields.iter().map(|field| (field.name.as_str(), field.volatile)).collect();
    assert_eq!(fields, [("status", true), ("core", false)]);
    assert_eq!(port.fields[1].ty, Ty::struct_("Inner"), "an imported alias names the declared struct");
    let byte = Ty::scalar(clc::ast::ScalarType::U8);
    assert_eq!(records.instance_field(&Ty::struct_with("Pair", vec![byte.clone()]), "first"), Some(byte));
    assert_eq!(records.instance_field(&Ty::i32_ty(), "first"), None, "a type that is no struct has no field");
    assert_eq!(records.instance_field(&Ty::struct_("Nowhere"), "first"), None, "nor has a struct nothing declares");
}

#[test]
#[should_panic(expected = "struct 'Port' has no field 'missing'")]
fn should_stop_at_a_field_its_struct_does_not_declare() {
    let records = records(&[("m.clo", "module m;\nstruct Port { status: u8; }\nfunc main(): i32 { return 0; }\n")]);
    records.instance_field(&Ty::struct_("Port"), "missing");
}

// The order in which a name is searched.

#[test]
fn should_search_a_called_name_in_its_module_then_its_imports_then_everywhere() {
    let records = records(&[
        ("a.clo", "module a;\nexport func pick(): i32 { return 1; }\nexport func shared(): i32 { return 2; }\n\
                   func call(): i32 { return pick(); }\n"),
        ("b.clo", "module b;\nexport func pick(): i32 { return 3; }\nfunc shared(): i32 { return 4; }\n\
                   func call(): i32 { return shared(); }\n"),
        ("m.clo", "module m;\nimport { pick as choose, shared } from a;\n\
                   func call(): i32 { return choose() + shared() + b.pick(); }\n\
                   func main(): i32 { return call() - 6; }\n"),
    ]);
    let named = |module: &str, name: &str| callee(&records, module, name).function.clone();
    assert_eq!(named("a", "pick"), Some(function("a", "pick")), "the caller's own function");
    assert_eq!(named("b", "shared"), Some(function("b", "shared")), "the caller's own function");
    // The lowering writes an aliased call with its declaration's full name.
    assert_eq!(named("m", "a.pick"), Some(function("a", "pick")), "an import under another name");
    assert_eq!(named("m", "shared"), Some(function("a", "shared")), "an import among several of the name");
    assert_eq!(named("m", "b.pick"), Some(function("b", "pick")), "a qualified name");
    assert_eq!(callee(&records, "m", "a.pick").ffi, None);
    assert_eq!(callee(&records, "m", "a.pick").global, None);
}

#[test]
fn should_stop_at_the_ffi_function_a_module_declares_or_imports() {
    let library = ("lib.clo", "module lib;\nffi c { func ping(n: i32): i32; }\nexport func call(): i32 { return ping(1); }\n");
    let main = ("m.clo", "module m;\nimport { call } from lib;\nfunc ping(n: i32): i32 { return n; }\n\
                          func main(): i32 { return call() - ping(1); }\n");
    let other = ("o.clo", "module o;\nfunc ping(n: i32): i32 { return n + 1; }\n");
    // A function of that name elsewhere is no answer, whether it is the only
    // one or not.
    for modules in [vec![library, main], vec![library, main, other]] {
        let records = records(&modules);
        let called = callee(&records, "lib", "ping");
        assert_eq!(called.ffi, Some(ffi("lib", "ping")), "the module's own ffi function");
        assert_eq!((&called.function, &called.global), (&None, &None), "and nothing beside it");
        let own = callee(&records, "m", "ping");
        assert_eq!((&own.function, &own.ffi), (&Some(function("m", "ping")), &None), "the module's own function");
    }
}

#[test]
fn should_call_a_function_value_only_where_no_function_is_in_scope() {
    let records = records(&[
        ("a.clo", "module a;\nfunc twice(n: i32): i32 { return n * 2; }\nexport let act: func(i32): i32 = twice;\n\
                   export func run(): i32 { return act(2); }\n"),
        ("m.clo", "module m;\nimport { run } from a;\nfunc act(n: i32): i32 { return n; }\n\
                   func main(): i32 { return run() + act(1) + a.act(3) - 11; }\n"),
    ]);
    let act = Some(GlobalId::new("a", "act"));
    // The lowering qualifies a binding with its module, also in that module.
    assert_eq!(callee(&records, "a", "a.act").global, act, "the caller's own binding");
    assert_eq!(callee(&records, "m", "a.act").global, act, "another module's binding");
    assert_eq!(callee(&records, "m", "act").global, None, "a function in scope is the callee");
}

#[test]
fn should_read_a_value_name_as_an_enum_then_a_function_then_a_binding() {
    let records = records(&[
        ("a.clo", "module a;\nexport struct Pair { left: i32; right: i32; }\n\
                   export let pair: Pair = Pair { left: 1, right: 2 };\nexport func one(): i32 { return 1; }\n"),
        ("m.clo", "module m;\nenum Mode: u8 { On = 3 }\nfunc two(): i32 { return 2; }\nlet count: i32 = 5;\n\
                   func apply(borrow f: func(): i32): i32 { return f(); }\n\
                   func main(): i32 {\n    let mode: Mode = Mode.On;\n\
                   \x20   return apply(two) + apply(a.one) + a.pair.right + count + i32(mode) - 13;\n}\n"),
    ]);
    assert_eq!(*value(&records, "m", "Mode.On"), ValueName::Enum { name: "Mode".to_owned(), value: Some(3) });
    assert_eq!(*value(&records, "m", "two"), ValueName::Function(function("m", "two")));
    assert_eq!(*value(&records, "m", "a.one"), ValueName::Function(function("a", "one")));
}

// Where the lookups start.

#[test]
fn should_look_for_the_entry_from_the_module_of_the_last_body() {
    let main = ("m.clo", "module m;\nimport { z } from z;\nfunc main(): i32 { return z() - 3; }\n");
    let (plain, plain_c) = emitted(&[main, ("z.clo", "module z;\nexport func z(): i32 { return 3; }\n")], |_| {});
    let entry = plain.entry.expect("an entry");
    assert_eq!(entry.function, function("m", "main"), "the only main of the program");
    assert_eq!(entry.span, plain.functions[&function("m", "main")].span);
    assert!(plain_c.contains("    return cl_m_main();\n"), "{plain_c}");
    // Bodies are written in module order, so `z` holds the last one, and its
    // import answers for the name first.
    let (aliased, aliased_c) = emitted(
        &[
            main,
            ("o.clo", "module o;\nexport func helper(): i32 { return 3; }\n"),
            ("z.clo", "module z;\nimport { helper as main } from o;\nexport func z(): i32 { return main(); }\n"),
        ],
        |_| {},
    );
    assert_eq!(aliased.entry.expect("an entry").function, function("o", "helper"));
    // The stub must not call `helper`: that C builds and runs the wrong
    // function, while an undeclared name stops the build.
    assert!(aliased_c.contains("    return cl_o_main();\n"), "{aliased_c}");
}

#[test]
fn should_read_a_type_an_initializer_writes_from_its_names_alone() {
    let (records, c) = emitted(
        &[("m.clo", "module m;\nconst N: usize = 3;\nlet named: usize = sizeof(i32[][N]);\nlet plain: usize = sizeof(u8[]);\n\
                     func main(): i32 { return i32(named - plain); }\n")],
        |_| {},
    );
    let slices = &records.initializer_slices["m"];
    assert!(slices.contains(&Ty::scalar(clc::ast::ScalarType::U8)), "{slices:?}");
    let row = Ty::array(Ty::i32_ty(), vec![Some(3)]);
    assert!(!slices.contains(&row), "a constant extent is not folded: {slices:?}");
    assert!(c.contains("ClSlice_u8;"), "the initializer's slice type is declared");
}

// Names and types without a record.

#[test]
#[should_panic(expected = "no resolution for 'helper' in module 'm'")]
fn should_stop_at_a_called_name_without_a_record() {
    emitted(
        &[("m.clo", "module m;\nfunc helper(): i32 { return 0; }\nfunc main(): i32 { return helper(); }\n")],
        |records| {
            records.resolutions.get_mut("m").expect("the module's names").callees.remove("helper");
        },
    );
}

#[test]
#[should_panic(expected = "no resolution for 'Mode.On' in module 'm'")]
fn should_stop_at_a_value_name_without_a_record() {
    emitted(
        &[("m.clo", "module m;\nenum Mode: u8 { On = 3 }\nfunc main(): i32 { return i32(Mode.On) - 3; }\n")],
        |records| {
            records.resolutions.get_mut("m").expect("the module's names").values.remove("Mode.On");
        },
    );
}

/// A struct literal written through an import alias keeps its written name
/// and its written field order: the checker accepts the program and leaves
/// the literal's struct unknown, so this is no defect of the records.
#[test]
fn should_write_a_literal_through_an_import_alias_as_it_is_written() {
    let (records, c) = emitted(
        &[
            ("n.clo", "module n;\nexport struct N { v: i32; w: i32; }\n"),
            ("m.clo", "module m;\nimport { N as M } from n;\n\
                       func main(): i32 { let x = M { w: 2, v: 1 }; return x.v - 1; }\n"),
        ],
        |_| {},
    );
    assert!(records.structs.contains_key("N") && !records.structs.contains_key("M"));
    assert!(c.contains("(ClM){ 2, 1 }"), "{c}");
}
