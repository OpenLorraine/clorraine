use super::*;
use crate::codegen::ctree::ident::{CIdent, CTypeName};
use crate::codegen::ctree::item::Storage;

/// Prints an item with the test owner.
fn item_text(item: &CItem) -> String {
    super::item(item, OWNER)
}

/// What the trees of these cases belong to; only a depth error names it.
const OWNER: &str = "f";

/// A name expression for a local `name`.
fn name(text: &str) -> CExpr {
    CExpr::name(CIdent::source_local(text, |_| false))
}

/// `levels` nested groups around a name.
fn nested_groups(levels: u32) -> CExpr {
    let mut value = name("a");
    for _ in 0..levels {
        value = CExpr::group(value);
    }
    value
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
fn should_escape_program_literals_and_line_paths_beyond_the_spec() {
    assert_eq!(escape_c_string(b"a\rb"), "\"a\\rb\"");
    assert_eq!(escape_c_string(b"\0\x7f\x80"), "\"\\000\\177\\200\"");
    assert_eq!(escape_c_string(b"AZaz09 !~"), "\"AZaz09 !~\"");
    assert_eq!(escape_c_string(b"a??=b ???/ ?"), "\"a?\\?=b ?\\?\\?/ ?\"");
    assert_eq!(escape_c_string(b"\"\\"), "\"\\\"\\\\\"");

    assert_eq!(c_string_body("plain.clo"), "plain.clo");
    assert_eq!(c_string_body("a\\b\"c"), "a\\\\b\\\"c");
    assert_eq!(c_string_body("a\r\n\t\0\x7f"), "a\\015\\012\\011\\000\\177");
    assert_eq!(c_string_body("a???=b"), "a?\\?\\?=b");
    assert_eq!(c_string_body("caf\u{e9}"), "caf\u{e9}");
}

#[test]
fn should_share_line_memory_across_nested_bodies_and_clear_it_on_close_lines() {
    let line = |number| Line::new("m.clo", number);
    let body = vec![
        CStmt::line(LineNode::Statement(line(4))),
        CStmt::block(
            4,
            vec![
                CStmt::line(LineNode::Statement(line(4))),
                CStmt::branch(
                    8,
                    name("c"),
                    vec![
                        CStmt::line(LineNode::Statement(line(4))),
                        CStmt::line(LineNode::Statement(line(5))),
                    ],
                    None,
                ),
            ],
        ),
        CStmt::line(LineNode::Item(line(5))),
        CStmt::line(LineNode::Statement(line(5))),
        CStmt::line(LineNode::Close(line(5))),
        CStmt::line(LineNode::Statement(line(5))),
        CStmt::line(LineNode::Statement(Line::new("other.clo", 5))),
    ];
    let printed = statements(&body, OWNER);
    let directives: Vec<&str> = printed.lines().filter(|line| line.starts_with("#line")).collect();
    assert_eq!(
        directives,
        vec![
            "#line 4 \"m.clo\"",
            "#line 5 \"m.clo\"",
            "#line 5 \"m.clo\"",
            "#line 5 \"m.clo\"",
            "#line 5 \"m.clo\"",
            "#line 5 \"other.clo\"",
        ]
    );
}

#[test]
fn should_reset_line_memory_at_each_function_and_statement_call() {
    let declarator = CDeclarator::named(
        CType::function(CType::name(CTypeName::builtin("void")), Vec::new()),
        CIdent::source_local("f", |_| false),
    );
    let body = vec![CStmt::line(LineNode::Statement(Line::new("m.clo", 4)))];
    let first = super::item(
        &CItem::function(Storage::External, declarator.clone(), body.clone()),
        "f",
    );
    let second = super::item(
        &CItem::function(Storage::External, declarator, body),
        "f",
    );
    assert!(first.ends_with("#line 4 \"m.clo\"\n}\n"), "{first}");
    assert!(second.ends_with("#line 4 \"m.clo\"\n}\n"), "{second}");
    let one = CStmt::line(LineNode::Statement(Line::new("m.clo", 4)));
    assert_eq!(statements(std::slice::from_ref(&one), OWNER), "#line 4 \"m.clo\"\n");
    assert_eq!(statements(&[one], OWNER), "#line 4 \"m.clo\"\n");
}

#[test]
fn should_print_runtime_lines_and_escape_their_file_name() {
    let statement = CStmt::line(LineNode::Runtime("shim_host.c"));
    assert_eq!(
        statements(&[statement], OWNER),
        "#line 1 \"compiler/runtime/shim_host.c\"\n"
    );
    let item = CItem::line(LineNode::Runtime("a\"b.c"));
    assert_eq!(
        item_text(&item),
        "#line 1 \"compiler/runtime/a\\\"b.c\"\n"
    );
}

#[test]
fn should_reject_an_expression_past_the_bound_and_accept_the_bound() {
    let worker = std::thread::Builder::new()
        .name("ctree-print-bound".to_owned())
        .stack_size(128 * 1024 * 1024)
        .spawn(|| {
            let at_bound = nested_groups(MAX_NESTING - 1);
            let printed = expr(&at_bound, "e");
            assert_eq!(printed.len(), 1 + 2 * (MAX_NESTING as usize - 1));
            drop(at_bound);

            let over = nested_groups(MAX_NESTING);
            let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| expr(&over, "e")))
                .expect_err("a tree past the bound must not print");
            assert_eq!(
                panic_message(payload),
                "internal compiler error: C printer: nesting deeper than 65536 levels in e"
            );
            drop(over);
        })
        .expect("start the bound test thread");
    worker.join().expect("the bound test thread succeeds");
}

#[test]
fn should_reject_a_statement_past_the_bound_inside_a_function_item() {
    let worker = std::thread::Builder::new()
        .name("ctree-item-bound".to_owned())
        .stack_size(128 * 1024 * 1024)
        .spawn(|| {
            let declarator = CDeclarator::named(
                CType::function(CType::name(CTypeName::builtin("void")), Vec::new()),
                CIdent::source_local("f", |_| false),
            );
            let value = nested_groups(MAX_NESTING);
            let statement = CStmt::ret(4, Some(value));
            let function = CItem::function(Storage::External, declarator, vec![statement]);
            let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                super::item(&function, "my_function")
            }))
            .expect_err("a statement past the bound must not print");
            assert_eq!(
                panic_message(payload),
                "internal compiler error: C printer: nesting deeper than 65536 levels in my_function"
            );
            drop(function);
        })
        .expect("start the item bound thread");
    worker.join().expect("the item bound thread succeeds");
}
