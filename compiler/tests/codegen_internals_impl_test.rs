//! Implementation tests of emitter internals that need the front-end
//! pipeline, a type table, or hand-built IR.
//!
//! The C backend reads the front end only through its facade, so these tests
//! live in the crate that joins both and reach the emitter through
//! `clc::codegen::test_support`.

use std::collections::HashMap;

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ast::ScalarType;
use clc::backend::{Lowered, Reports, Types};
use clc::codegen::test_support;
use clc::diag::Diagnostics;
use clc::ir::Builder;
use clc::profile::Profile;
use clc::types::{Ty, TyKind, TypeTable};

/// Runs `check` over one analyzed program on the compiler thread.
fn with_program<R: Send + 'static>(
    profile: Profile,
    path: &str,
    text: String,
    check: impl FnOnce(Lowered<'_>, Reports<'_>) -> R + Send + 'static,
) -> R {
    let path = path.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(profile, vec![SourceFile { path: path.clone(), text }], Mode::Full, true);
        let (sema, ownership) = analysis.typed.as_ref().unwrap_or_else(|| panic!("{path} must type-check"));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        clc::ir::concrete::prepare(loaded, sema, ownership)
            .unwrap_or_else(|error| panic!("{path}: concrete preparation failed: {error}"));
        let mut diagnostics = Diagnostics::new(false, None);
        check(Lowered::new(loaded, sema, ownership, &analysis.sources), Reports::new(&mut diagnostics))
    })
}

// The body index.

#[test]
fn the_body_index_keys_by_module_and_keeps_the_first_record() {
    // A speculative loop pass can lower one body twice; the index must
    // keep the first record, exactly like the linear scan it replaced.
    let mut first = Builder::new("same", Vec::new(), Ty::void()).finish();
    first.module = "a".to_owned();
    let mut duplicate = Builder::new("same", Vec::new(), Ty::void()).finish();
    duplicate.module = "a".to_owned();
    let mut other_module = Builder::new("same", Vec::new(), Ty::void()).finish();
    other_module.module = "b".to_owned();
    let functions = vec![first, duplicate, other_module];

    let index = test_support::body_index(&functions);

    assert_eq!(
        index,
        vec![("a".to_owned(), "same".to_owned(), 0), ("b".to_owned(), "same".to_owned(), 2)],
        "a duplicate record must not win"
    );
}

#[test]
fn a_lifted_lambda_body_never_shadows_a_declared_body() {
    // Lifted lambdas carry the IR name `cl_lambda_<site>` and are emitted
    // through their own path, so they must not claim a declaration slot.
    let mut lifted = Builder::new("cl_lambda_0", Vec::new(), Ty::void()).finish();
    lifted.module = "a".to_owned();
    lifted.lambda_site = Some(0);
    let mut declared = Builder::new("cl_lambda_0", Vec::new(), Ty::void()).finish();
    declared.module = "a".to_owned();
    let functions = vec![lifted, declared];

    let index = test_support::body_index(&functions);

    assert_eq!(
        index,
        vec![("a".to_owned(), "cl_lambda_0".to_owned(), 1)],
        "the declared body must win even when the lifted body is first"
    );
}

// The drop plan.

#[test]
fn the_expression_form_is_absent_in_both_modes_where_the_inline_form_has_none() {
    let source = "module m;\nimport { Array } from std.mem;\n\
                  struct Node { kids: Array<Node>; v: i32; }\n\
                  struct H { xs: Array<String>; n: i32; }\n\
                  struct S0 { s: String; n: i32; }\n\
                  struct P { a: S0; h: H; }\n\
                  func main(): i32 { return 0; }\n";
    for forced in [false, true] {
        let texts = with_program(Profile::Host, "main.clo", source.to_owned(), move |program, reports| {
            let types = ["Node", "H", "P", "S0"].map(Ty::struct_);
            test_support::drop_expr_texts(program, Profile::Host, reports, forced, "x", &types)
        });
        for (name, text) in ["Node", "H", "P"].iter().zip(&texts) {
            assert_eq!(*text, None, "{name}, forced {forced}");
        }
        let s0 = texts[3].as_deref().expect("S0 has an expression form");
        let expected = if forced { "cl_drop__S0(&(x))" } else { "(x.s ? (FreeString(x.s), x.s = NULL) : 0)" };
        assert_eq!(s0, expected, "forced {forced}");
    }
}

#[test]
fn a_struct_that_reaches_itself_through_a_growable_array_always_has_a_helper() {
    let source = "module m;\nimport { Array } from std.mem;\n\
                  struct Node { kids: Array<Node>; v: i32; }\n\
                  func main(): i32 { return 0; }\n";
    let (structs, arrays) = with_program(Profile::Host, "main.clo", source.to_owned(), |program, reports| {
        test_support::planned_drop_helpers(program, Profile::Host, reports, false)
    });
    assert_eq!(structs, ["Node"]);
    assert!(arrays.is_empty());
}

// The struct definition order.

#[test]
fn every_struct_of_the_emission_set_follows_the_structs_it_holds() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let list = std::fs::read_to_string(root.join("compiler/tests/fixtures/deep_type_walks/emission-set.txt"))
        .expect("the emission set");
    let mut checked = 0usize;
    for (name, file) in list.lines().filter_map(|line| line.split_once(' ')) {
        let profile = Profile::parse(name).unwrap_or_else(|| panic!("unknown profile {name}"));
        let text = std::fs::read_to_string(root.join(file)).unwrap_or_else(|err| panic!("{file}: {err}"));
        let order = with_program(profile, file, text, move |program, reports| {
            test_support::ordered_struct_units(program, profile, reports)
        });
        // In the order the unit emits them, every struct comes after each
        // other struct it depends on.
        let position: HashMap<&str, usize> = order.iter().enumerate().map(|(at, (symbol, _))| (symbol.as_str(), at)).collect();
        for (symbol, deps) in &order {
            for dep in deps {
                if let Some(&at) = position.get(dep.as_str()).filter(|_| dep != symbol) {
                    assert!(at < position[symbol.as_str()], "{file}: {dep} must be defined before {symbol}");
                }
            }
        }
        checked += order.len();
    }
    assert!(checked > 100, "the emission set has struct units to check ({checked})");
}

// The C type spelling.

#[test]
fn view_and_handle_types_use_their_emitted_names() {
    let table = TypeTable::default();
    let table = Types::new(&table);
    let c_type = |ty: &Ty| test_support::c_type(ty, table);
    assert_eq!(c_type(&Ty { kind: TyKind::Str, nullable: false }), "ClStr");
    assert_eq!(c_type(&Ty::handle("String")), "ClString");
    assert_eq!(c_type(&Ty::handle("File")), "BPTR");
    assert_eq!(c_type(&Ty::handle("Buffer")), "ClBuffer");
    assert_eq!(c_type(&Ty::struct_("Point")), "ClPoint");
}

#[test]
fn a_type_parameter_uses_the_p_prefixed_spelling() {
    let table = TypeTable::default();
    let table = Types::new(&table);
    let param = Ty { kind: TyKind::Param("T".to_owned()), nullable: false };
    assert_eq!(clc::backend::types::type_key(&param), "p1_T");
    assert_eq!(test_support::c_type(&param, table), "Clp1_T");
}

#[test]
fn arrays_and_pointers_get_a_declarator_suffix() {
    let table = TypeTable::default();
    let table = Types::new(&table);
    let array = Ty::array(Ty::scalar(ScalarType::U32), vec![Some(2)]);
    assert_eq!(test_support::declarator(&array, "xs", table), "u32 xs[2]");
    let slice = Ty::array(Ty::scalar(ScalarType::U8), vec![None]);
    assert_eq!(test_support::c_type(&slice, table), "ClSlice_u8");
    assert_eq!(test_support::declarator(&slice, "bytes", table), "ClSlice_u8 bytes");
    let raw = Ty { kind: TyKind::Raw(Box::new(Ty::scalar(ScalarType::U32))), nullable: false };
    assert_eq!(test_support::declarator(&raw, "p", table), "u32 *p");
}

#[test]
fn instantiated_struct_keys_compose_over_nested_arguments() {
    let table = TypeTable::default();
    let table = Types::new(&table);
    let type_key = clc::backend::types::type_key;
    let pair_i32 = Ty::struct_with("Pair", vec![Ty::i32_ty()]);
    assert_eq!(type_key(&pair_i32), "Pair__i32");
    assert_eq!(test_support::c_type(&pair_i32, table), "ClPair__i32");

    let nested = Ty::struct_with("Pair", vec![pair_i32]);
    assert_eq!(type_key(&nested), "Pair__Pair__i32");
    assert_eq!(test_support::c_type(&nested, table), "ClPair__Pair__i32");

    assert_eq!(type_key(&Ty::struct_("Point")), "Point");
    assert_eq!(test_support::c_type(&Ty::struct_("Point"), table), "ClPoint");
}

#[test]
fn slice_keys_share_the_row_element() {
    let table = TypeTable::default();
    let table = Types::new(&table);
    let type_key = clc::backend::types::type_key;
    let flat = Ty::array(Ty::i32_ty(), vec![None, Some(3)]);
    let nested = Ty::array(Ty::array(Ty::i32_ty(), vec![Some(3)]), vec![None]);
    assert_eq!(type_key(&flat), "slice_arr3_i32");
    assert_eq!(type_key(&nested), "slice_arr3_i32");
    assert_eq!(test_support::c_type(&flat, table), "ClSlice_arr3_i32");
    assert_eq!(test_support::c_type(&nested, table), "ClSlice_arr3_i32");
}
