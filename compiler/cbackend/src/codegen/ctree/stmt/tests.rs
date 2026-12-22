use super::*;
use crate::codegen::ctree::expr::{ListForm, PostfixToken};
use crate::codegen::ctree::ident::CTypeName;
use crate::codegen::ctree::print;
use crate::codegen::ctree::ty::CType;

/// What the statements of these cases belong to; only a depth error
/// would name it.
const OWNER: &str = "f";

/// A name expression for a local `name`.
fn name(text: &str) -> CExpr {
    CExpr::name(CIdent::source_local(text, |_| false))
}

/// The printed text of one statement.
fn text(statement: CStmt) -> String {
    print::statements(&[statement], OWNER)
}

/// The fixed-width type `i32`.
fn i32_ty() -> CType {
    CType::name(CTypeName::builtin("i32"))
}

/// A declarator for `x` with type `ty`.
fn declared_x(ty: CType) -> CDeclarator {
    CDeclarator::named(ty, CIdent::source_local("x", |_| false))
}

/// The panic message of a caught panic.
fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .expect("the panic carries a message")
}

#[test]
fn should_print_expression_declaration_and_constant_statements() {
    assert_eq!(text(CStmt::expression(4, name("x"))), "    x;\n");
    assert_eq!(text(CStmt::declaration(4, declared_x(i32_ty()), None)), "    i32 x;\n");
    assert_eq!(
        text(CStmt::declaration(4, declared_x(i32_ty()), Some(CExpr::integer(0)))),
        "    i32 x = 0;\n"
    );
    let array = CType::array(i32_ty(), vec![9]);
    let declarator = CDeclarator::named(array, CIdent::source_local("t", |_| false));
    let value = CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]);
    assert_eq!(
        text(CStmt::constant(4, declarator, value)),
        "    static const i32 t[9] = {0};\n"
    );
}

#[test]
fn should_print_blocks_and_both_branch_forms() {
    let block = CStmt::block(4, vec![CStmt::expression(8, name("a"))]);
    assert_eq!(text(block), "    {\n        a;\n    }\n");
    let empty_block = CStmt::block(4, Vec::new());
    assert_eq!(text(empty_block), "    {\n    }\n");

    let then_body = vec![CStmt::expression(8, name("a"))];
    let branch = CStmt::branch(4, name("c"), then_body.clone(), None);
    assert_eq!(text(branch), "    if (c) {\n        a;\n    }\n");
    let branch_else = CStmt::branch(
        4,
        name("c"),
        then_body,
        Some(vec![CStmt::expression(8, name("b"))]),
    );
    assert_eq!(
        text(branch_else),
        "    if (c) {\n        a;\n    } else {\n        b;\n    }\n"
    );
    let empty_branch = CStmt::branch(4, name("c"), Vec::new(), None);
    assert_eq!(text(empty_branch), "    if (c) {\n    }\n");
}

#[test]
fn should_print_inline_and_short_branches_without_child_indentation() {
    let free = CExpr::call(
        CExpr::name(CIdent::runtime("FreeString")),
        vec![name("s")],
    );
    let inline = CStmt::inline_branch(4, name("s"), vec![CStmt::expression(8, free)]);
    assert_eq!(text(inline), "    if (s) { FreeString(s); }\n");
    let empty_inline = CStmt::inline_branch(4, name("s"), Vec::new());
    assert_eq!(text(empty_inline), "    if (s) { }\n");
    let two_inline = CStmt::inline_branch(
        4,
        name("c"),
        vec![CStmt::expression(8, name("a")), CStmt::expression(8, name("b"))],
    );
    assert_eq!(text(two_inline), "    if (c) { a; b; }\n");

    let fail = CStmt::short_branch(4, name("c"), CStmt::break_loop(8), None);
    assert_eq!(text(fail), "    if (c) break;\n");
    let jump = CStmt::short_branch(
        4,
        name("c"),
        CStmt::goto(8, CIdent::source_local("a", |_| false)),
        Some(CStmt::goto(8, CIdent::source_local("b", |_| false))),
    );
    assert_eq!(text(jump), "    if (c) goto a; else goto b;\n");
}

#[test]
fn should_print_while_do_and_every_for_header_form() {
    let body = vec![CStmt::expression(8, name("a"))];
    assert_eq!(
        text(CStmt::while_loop(4, name("c"), body.clone())),
        "    while (c) {\n        a;\n    }\n"
    );
    assert_eq!(
        text(CStmt::do_loop(4, body.clone(), name("c"))),
        "    do {\n        a;\n    } while (c);\n"
    );

    let start = || {
        Some(CExpr::assign(
            name("i"),
            CExpr::integer(0),
        ))
    };
    let condition = || Some(name("c"));
    let step = || Some(CExpr::postfix(PostfixToken::Increment, name("i")));
    let cases = [
        (None, None, None, "    for (; ; ) {\n        a;\n    }\n"),
        (None, None, step(), "    for (; ; i++) {\n        a;\n    }\n"),
        (None, condition(), step(), "    for (; c; i++) {\n        a;\n    }\n"),
        (
            start(),
            condition(),
            step(),
            "    for (i = 0; c; i++) {\n        a;\n    }\n",
        ),
        (None, condition(), None, "    for (; c; ) {\n        a;\n    }\n"),
        (start(), None, None, "    for (i = 0; ; ) {\n        a;\n    }\n"),
        (
            start(),
            None,
            step(),
            "    for (i = 0; ; i++) {\n        a;\n    }\n",
        ),
        (
            start(),
            condition(),
            None,
            "    for (i = 0; c; ) {\n        a;\n    }\n",
        ),
    ];
    for (start, condition, step, expected) in cases {
        let loop_statement = CStmt::for_loop(4, start, condition, step, body.clone());
        assert_eq!(text(loop_statement), expected);
    }
    assert_eq!(
        text(CStmt::endless_loop(4, body)),
        "    for (;;) {\n        a;\n    }\n"
    );
}

#[test]
fn should_print_switch_clauses_with_fallthrough_and_labels() {
    let clauses = vec![
        CClause::new(
            4,
            Some(CExpr::integer(1)),
            vec![CStmt::expression(8, name("a"))],
            true,
        ),
        CClause::new(
            4,
            None,
            vec![CStmt::expression(8, name("b"))],
            false,
        ),
    ];
    let switch = CStmt::switch(4, name("v"), clauses);
    assert_eq!(
        text(switch),
        "    switch (v)\n    {\n    case 1: {\n        a;\n    }\n    /* fallthrough */\n    default: {\n        b;\n    }\n    }\n"
    );
    assert_eq!(
        text(CStmt::label(CIdent::cleanup_label(2))),
        "__cl_c2:\n"
    );
    assert_eq!(
        text(CStmt::goto(4, CIdent::cleanup_label(2))),
        "    goto __cl_c2;\n"
    );
}

#[test]
fn should_print_return_break_continue_and_line_statements() {
    assert_eq!(text(CStmt::ret(4, Some(CExpr::integer(0)))), "    return 0;\n");
    assert_eq!(text(CStmt::ret(4, None)), "    return;\n");
    assert_eq!(text(CStmt::break_loop(4)), "    break;\n");
    assert_eq!(text(CStmt::continue_loop(4)), "    continue;\n");
    assert_eq!(
        text(CStmt::line(LineNode::Statement(Line::new("m.clo", 4)))),
        "#line 4 \"m.clo\"\n"
    );
}

#[test]
fn should_store_the_depth_of_every_statement_kind() {
    let leaf = || CStmt::ret(4, None);
    assert_eq!(leaf().depth(), 1);
    assert_eq!(CStmt::goto(4, CIdent::cleanup_label(0)).depth(), 1);
    assert_eq!(CStmt::label(CIdent::cleanup_label(0)).depth(), 1);
    assert_eq!(CStmt::break_loop(4).depth(), 1);
    assert_eq!(CStmt::continue_loop(4).depth(), 1);
    assert_eq!(CStmt::line(LineNode::Statement(Line::new("m.clo", 1))).depth(), 1);

    assert_eq!(CStmt::expression(4, name("a")).depth(), 2);
    assert_eq!(CStmt::expression(4, CExpr::group(name("a"))).depth(), 3);
    assert_eq!(CStmt::declaration(4, declared_x(i32_ty()), None).depth(), 1);
    assert_eq!(
        CStmt::declaration(4, declared_x(i32_ty()), Some(CExpr::group(name("a")))).depth(),
        3
    );
    assert_eq!(
        CStmt::constant(4, declared_x(i32_ty()), CExpr::group(name("a"))).depth(),
        3
    );
    assert_eq!(CStmt::ret(4, Some(name("a"))).depth(), 2);

    assert_eq!(CStmt::block(4, Vec::new()).depth(), 1);
    let nested_expression = CStmt::expression(8, CExpr::group(name("a")));
    assert_eq!(CStmt::block(4, vec![nested_expression]).depth(), 4);

    let branch = CStmt::branch(
        4,
        name("c"),
        vec![CStmt::expression(8, name("a"))],
        Some(vec![CStmt::ret(8, Some(CExpr::group(name("b"))))]),
    );
    // The body statement depths are 2 and 3, and the condition is 1.
    assert_eq!(branch.depth(), 4);
    let inline = CStmt::inline_branch(4, name("c"), vec![CStmt::expression(8, name("a"))]);
    assert_eq!(inline.depth(), 3);
    let short = CStmt::short_branch(
        4,
        name("c"),
        CStmt::break_loop(8),
        Some(CStmt::ret(8, Some(CExpr::group(name("b"))))),
    );
    assert_eq!(short.depth(), 4);

    assert_eq!(CStmt::while_loop(4, name("c"), vec![CStmt::expression(8, name("a"))]).depth(), 3);
    assert_eq!(CStmt::do_loop(4, vec![CStmt::expression(8, CExpr::group(name("a")))], name("c")).depth(), 4);

    assert_eq!(CStmt::for_loop(4, None, None, None, Vec::new()).depth(), 1);
    assert_eq!(CStmt::endless_loop(4, vec![CStmt::break_loop(8)]).depth(), 2);
    assert_eq!(
        CStmt::for_loop(4, Some(CExpr::group(name("i"))), None, None, Vec::new()).depth(),
        3
    );
    assert_eq!(
        CStmt::for_loop(
            4,
            None,
            None,
            Some(CExpr::group(name("i"))),
            vec![CStmt::expression(8, name("a"))],
        )
        .depth(),
        3
    );

    let deep_label = CExpr::group(CExpr::group(CExpr::group(name("l"))));
    let switch_ignoring_label = CStmt::switch(
        4,
        name("v"),
        vec![CClause::new(4, Some(deep_label), Vec::new(), false)],
    );
    assert_eq!(switch_ignoring_label.depth(), 2);
    let switch_with_body = CStmt::switch(
        4,
        name("v"),
        vec![CClause::new(
            4,
            None,
            vec![CStmt::expression(8, CExpr::group(name("a")))],
            false,
        )],
    );
    assert_eq!(switch_with_body.depth(), 4);
}

#[test]
fn should_panic_when_an_inline_form_holds_a_line_or_block_statement() {
    let line = || CStmt::line(LineNode::Statement(Line::new("m.clo", 1)));
    let block = || CStmt::block(8, vec![]);
    let cases = [
        CStmt::inline_branch(4, name("c"), vec![line()]),
        CStmt::inline_branch(4, name("c"), vec![block()]),
        CStmt::short_branch(4, name("c"), line(), None),
        CStmt::short_branch(4, name("c"), CStmt::break_loop(8), Some(block())),
    ];
    for statement in cases {
        let payload = std::panic::catch_unwind(|| print::statements(&[statement], OWNER))
            .expect_err("an inline form rejects a line or block statement");
        let message = panic_message(payload);
        assert!(message.starts_with("internal compiler error: "), "{message}");
    }
}

#[test]
fn should_expose_clause_fields_to_the_printer_and_tests() {
    let clause = CClause::new(
        6,
        Some(CExpr::integer(7)),
        vec![CStmt::break_loop(8)],
        true,
    );
    assert_eq!(clause.indent(), 6);
    assert_eq!(clause.label().map(|label| print::expr(label, OWNER)).as_deref(), Some("7"));
    assert_eq!(clause.body().len(), 1);
    assert!(clause.falls_through());
}
