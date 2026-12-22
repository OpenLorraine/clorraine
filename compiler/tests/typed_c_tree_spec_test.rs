//! Specification tests for the typed C tree and its one printer.
//!
//! The C backend builds every declaration, statement and expression as a tree
//! of nodes and prints it in one place. These cases build small trees by hand
//! and check the exact text, because the text is the contract: names are
//! escaped the way the emitted unit needs, grouping is printed where the tree
//! holds it and nowhere else, literals and paths are escaped, a repeated
//! source line is named once, and a tree nested past the fixed bound stops the
//! compiler instead of exhausting its stack.

use std::panic::{catch_unwind, AssertUnwindSafe};

use clc_cbackend::codegen::ctree::expr::{same_c, same_object, BinaryToken, CExpr, ListForm, PrefixToken};
use clc_cbackend::codegen::ctree::ident::{CIdent, CTypeName};
use clc_cbackend::codegen::ctree::item::CItem;
use clc_cbackend::codegen::ctree::print;
use clc_cbackend::codegen::ctree::stmt::{CStmt, Line, LineNode};
use clc_cbackend::codegen::ctree::ty::{CDeclarator, CType};

/// What the trees of these cases belong to; only the depth error names it.
const OWNER: &str = "f";

/// The deepest tree the printer accepts, in nodes from the root to a leaf.
const NESTING_BOUND: usize = 65_536;

/// A local of the source program that no other name has taken.
fn local(name: &str) -> CIdent {
    CIdent::source_local(name, |_| false)
}

/// An expression that names a local.
fn name(text: &str) -> CExpr {
    CExpr::name(local(text))
}

/// `left - right`, without grouping either side.
fn minus(left: CExpr, right: CExpr) -> CExpr {
    CExpr::binary(BinaryToken::Subtract, left, right)
}

/// The text of an expression.
fn text(expression: &CExpr) -> String {
    print::expr(expression, OWNER)
}

/// The fixed-width type `i32`.
fn i32_ty() -> CType {
    CType::name(CTypeName::builtin("i32"))
}

/// The fixed-width type `u8`.
fn u8_ty() -> CType {
    CType::name(CTypeName::builtin("u8"))
}

/// A function from `i32` to `i32`.
fn unary_function() -> CType {
    CType::function(i32_ty(), vec![CDeclarator::unnamed(i32_ty())])
}

/// The declaration of `x` with type `ty`.
fn declared(ty: CType) -> String {
    print::declarator(&CDeclarator::named(ty, local("x")), OWNER)
}

/// The integers `1` to `last` as list elements.
fn one_to(last: i128) -> Vec<CExpr> {
    (1..=last).map(CExpr::integer).collect()
}

// ---------------------------------------------------------------------------
// Identifiers
// ---------------------------------------------------------------------------

/// A source name that is a C keyword, a name the unit's headers define, or a
/// name C reserves gets the `_0` suffix, and every other name is kept.
#[test]
fn should_escape_a_source_name_that_c_would_read_differently() {
    for (source, spelled) in [("int", "int_0"), ("count", "count"), ("EOF_2", "EOF_2_0"), ("__LINE__", "__LINE___0")] {
        assert_eq!(local(source).as_str(), spelled, "the local `{source}`");
    }
}

/// A user function's symbol holds its module path with underscores.
#[test]
fn should_spell_a_user_symbol_from_its_module_and_name() {
    let symbol = CIdent::user_symbol("Demo.Copy", "run", |_| false, |_| false);
    assert_eq!(symbol.as_str(), "cl_Demo_Copy_run");
}

// ---------------------------------------------------------------------------
// Grouping
// ---------------------------------------------------------------------------

/// The printer writes parentheses for a group node and for nothing else.
#[test]
fn should_print_parentheses_exactly_where_the_tree_holds_a_group() {
    let difference = minus(name("a"), CExpr::group(minus(name("b"), name("c"))));
    assert_eq!(text(&difference), "a - (b - c)");
    assert_eq!(text(&CExpr::group(name("a"))), "(a)");
    let pointee = CExpr::group(CExpr::prefix(PrefixToken::Dereference, name("p")));
    assert_eq!(text(&CExpr::member(pointee, CIdent::member("x"))), "(*p).x");
}

// ---------------------------------------------------------------------------
// Literals and paths
// ---------------------------------------------------------------------------

/// A program literal escapes a quote, a backslash and control bytes, and
/// writes every other byte outside ASCII as three octal digits, so a digit
/// that follows cannot extend the escape.
#[test]
fn should_escape_the_bytes_of_a_program_literal() {
    let literal = CExpr::string(&[b'"', b'\\', b'\n', b'\t', 0xE9, b'7']);
    assert_eq!(text(&literal), r#""\"\\\n\t\3517""#);
}

/// A `#line` path escapes a backslash, a quote and a control byte, and breaks
/// a pair of question marks so that it cannot start a trigraph.
#[test]
fn should_escape_the_path_of_a_line_directive() {
    for (path, spelled) in [
        ("C:\\a\"b.clo", r#"#line 3 "C:\\a\"b.clo""#),
        ("a??=b.clo", r#"#line 3 "a?\?=b.clo""#),
        ("a\tb.clo", r#"#line 3 "a\011b.clo""#),
    ] {
        let item = CItem::line(LineNode::Item(Line::new(path, 3)));
        assert_eq!(print::item(&item, OWNER), format!("{spelled}\n"), "the path {path:?}");
    }
}

// ---------------------------------------------------------------------------
// Nesting
// ---------------------------------------------------------------------------

/// `return ((…(a)…));` with `levels` nodes from the statement to the name.
fn nested_return(levels: usize) -> CStmt {
    let groups = levels - 2;
    let value = (0..groups).fold(name("a"), |inner, _| CExpr::group(inner));
    CStmt::ret(4, Some(value))
}

/// A tree at the bound prints and is dropped on the compiler's stack; one more
/// level stops with the fixed internal error, which names the function.
#[test]
fn should_stop_a_tree_that_is_nested_past_the_bound() {
    let (printed, message) = clc::stack::run_on_compiler_stack(|| {
        let printed = print::statements(&[nested_return(NESTING_BOUND)], OWNER);
        let payload = catch_unwind(AssertUnwindSafe(|| print::statements(&[nested_return(NESTING_BOUND + 1)], OWNER)))
            .expect_err("a tree past the bound must not print");
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .expect("the panic carries a message");
        (printed, message)
    });
    let groups = NESTING_BOUND - 2;
    assert_eq!(printed.len(), "    return a;\n".len() + 2 * groups, "the length of the printed statement");
    assert!(printed.starts_with("    return ((("), "the start of the printed statement");
    assert!(printed.ends_with(")));\n"), "the end of the printed statement");
    assert_eq!(message, "internal compiler error: C printer: nesting deeper than 65536 levels in f");
}

// ---------------------------------------------------------------------------
// Line directives
// ---------------------------------------------------------------------------

/// Inside a body a statement line that was just named is not named again, and
/// the line of a closing brace always is. An item's line is written
/// every time, even beside an equal one.
#[test]
fn should_name_a_repeated_statement_line_once_and_every_other_line_always() {
    let line = |number| Line::new("m.clo", number);
    let body = [
        CStmt::line(LineNode::Statement(line(4))),
        CStmt::line(LineNode::Statement(line(4))),
        CStmt::line(LineNode::Statement(line(5))),
        CStmt::line(LineNode::Close(line(5))),
    ];
    assert_eq!(
        print::statements(&body, OWNER),
        "#line 4 \"m.clo\"\n#line 5 \"m.clo\"\n#line 5 \"m.clo\"\n",
        "inside a body"
    );
    let items = [CStmt::line(LineNode::Item(line(7))), CStmt::line(LineNode::Item(line(7)))];
    assert_eq!(print::statements(&items, OWNER), "#line 7 \"m.clo\"\n#line 7 \"m.clo\"\n", "outside a body");
}

// ---------------------------------------------------------------------------
// Declarators and initializer lists
// ---------------------------------------------------------------------------

/// A declarator nests its pointers, extents and parameters around the name the
/// way C reads them.
#[test]
fn should_nest_a_declarator_around_its_name() {
    let cases = [
        (CType::array(i32_ty(), vec![2, 3]), "i32 x[2][3]"),
        (CType::array(CType::pointer(i32_ty()), vec![3]), "i32 * x[3]"),
        (CType::pointer(CType::array(i32_ty(), vec![3])), "i32 (*x)[3]"),
        (CType::function(CType::pointer(u8_ty()), Vec::new()), "u8 * x(void)"),
        (CType::function(CType::pointer(unary_function()), Vec::new()), "i32 (*x(void))(i32)"),
        (CType::array(CType::pointer(unary_function()), vec![2]), "i32 (*x[2])(i32)"),
        (CType::pointer(CType::name(CTypeName::builtin("void"))), "void * x"),
    ];
    for (ty, expected) in cases {
        assert_eq!(declared(ty), expected);
    }
}

/// An initializer list prints in the form its node carries: tight, spaced, or
/// in rows of eight that each end in a comma.
#[test]
fn should_print_an_initializer_list_in_its_own_form() {
    let zero = CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]);
    assert_eq!(text(&zero), "{0}");
    assert_eq!(text(&CExpr::list(ListForm::Spaced, one_to(2))), "{ 1, 2 }");
    let rows = text(&CExpr::list(ListForm::Rows { indent: 4 }, one_to(9)));
    assert_eq!(rows, "{\n        1, 2, 3, 4, 5, 6, 7, 8,\n        9,\n    }");
}

// ---------------------------------------------------------------------------
// Equality
// ---------------------------------------------------------------------------

/// Two trees are the same C when they print the same text, whatever their
/// structure, and the same object when they still do after the address and
/// grouping spellings around the object are peeled.
#[test]
fn should_compare_trees_by_the_text_they_print() {
    let element = || CExpr::index(name("a"), name("i"));
    let through_address = CExpr::prefix(
        PrefixToken::Dereference,
        CExpr::group(CExpr::prefix(PrefixToken::AddressOf, CExpr::group(element()))),
    );
    let cases = [
        ("equal trees", element(), element(), true, true),
        ("an element and the pointee of its address", element(), through_address, false, true),
        ("a grouped name and the name", CExpr::group(name("a")), name("a"), false, true),
        (
            "a negative integer and a negated integer",
            CExpr::integer(-5),
            CExpr::prefix(PrefixToken::Negate, CExpr::integer(5)),
            true,
            true,
        ),
        (
            "a difference nested left and right",
            minus(minus(name("a"), name("b")), name("c")),
            minus(name("a"), minus(name("b"), name("c"))),
            true,
            true,
        ),
        ("two names", name("a"), name("b"), false, false),
    ];
    for (what, left, right, text_equal, object_equal) in cases {
        assert_eq!(same_c(&left, &right), text_equal, "the same C: {what}");
        assert_eq!(same_object(&left, &right), object_equal, "the same object: {what}");
        assert_eq!(same_c(&right, &left), text_equal, "the same C, swapped: {what}");
        assert_eq!(same_object(&right, &left), object_equal, "the same object, swapped: {what}");
    }
}
