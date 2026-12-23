use super::*;
use crate::codegen::ctree::ident::{CIdent, CTypeName};

/// What the expressions of these cases belong to; only a depth error
/// would name it.
const OWNER: &str = "f";

/// An expression that names a local `name`.
fn name(text: &str) -> CExpr {
    CExpr::name(CIdent::source_local(text, |_| false))
}

/// The printed text of an expression.
fn text(expression: &CExpr) -> String {
    print::expr(expression, OWNER)
}

/// A variable reference `a`.
fn a() -> CExpr {
    name("a")
}

/// A variable reference `b`.
fn b() -> CExpr {
    name("b")
}

/// A variable reference `c`.
fn c() -> CExpr {
    name("c")
}

/// The integers 1 to `last` as list elements.
fn one_to(last: i128) -> Vec<CExpr> {
    (1..=last).map(CExpr::integer).collect()
}

#[test]
fn should_print_names_integers_floats_and_strings() {
    assert_eq!(text(&name("count")), "count");
    assert_eq!(text(&CExpr::integer(41)), "41");
    assert_eq!(text(&CExpr::integer(-5)), "-5");
    assert_eq!(text(&CExpr::unsigned_integer(41)), "41u");
    assert_eq!(text(&CExpr::float(2.0)), "2.0");
    assert_eq!(text(&CExpr::float(1.5)), "1.5");
    assert_eq!(text(&CExpr::float(1.0e10)), "10000000000.0");
    assert_eq!(text(&CExpr::string(b"plain")), "\"plain\"");
    assert_eq!(text(&CExpr::string(b"a\r\0\x7f")), "\"a\\r\\000\\177\"");
}

#[test]
fn should_print_every_prefix_and_postfix_token() {
    let prefix = [
        (PrefixToken::Not, "!x"),
        (PrefixToken::Negate, "-x"),
        (PrefixToken::Complement, "~x"),
        (PrefixToken::AddressOf, "&x"),
        (PrefixToken::Dereference, "*x"),
        (PrefixToken::Increment, "++x"),
        (PrefixToken::Decrement, "--x"),
    ];
    for (token, expected) in prefix {
        assert_eq!(text(&CExpr::prefix(token, name("x"))), expected);
    }
    assert_eq!(
        text(&CExpr::postfix(PostfixToken::Increment, name("x"))),
        "x++"
    );
    assert_eq!(
        text(&CExpr::postfix(PostfixToken::Decrement, name("x"))),
        "x--"
    );
}

#[test]
fn should_print_every_binary_token_with_spaces_around_it() {
    let binary = [
        (BinaryToken::LogicalOr, "||"),
        (BinaryToken::LogicalAnd, "&&"),
        (BinaryToken::BitOr, "|"),
        (BinaryToken::BitXor, "^"),
        (BinaryToken::BitAnd, "&"),
        (BinaryToken::Equal, "=="),
        (BinaryToken::NotEqual, "!="),
        (BinaryToken::Less, "<"),
        (BinaryToken::LessEqual, "<="),
        (BinaryToken::Greater, ">"),
        (BinaryToken::GreaterEqual, ">="),
        (BinaryToken::ShiftLeft, "<<"),
        (BinaryToken::ShiftRight, ">>"),
        (BinaryToken::Add, "+"),
        (BinaryToken::Subtract, "-"),
        (BinaryToken::Multiply, "*"),
        (BinaryToken::Divide, "/"),
        (BinaryToken::Remainder, "%"),
    ];
    for (token, symbol) in binary {
        assert_eq!(text(&CExpr::binary(token, a(), b())), ["a ", symbol, " b"].concat());
    }
}

#[test]
fn should_print_assignment_conditional_comma_call_index_and_member_forms() {
    let point = CType::name(CTypeName::nominal("Point"));
    assert_eq!(text(&CExpr::assign(a(), b())), "a = b");
    assert_eq!(text(&CExpr::conditional(c(), a(), b())), "c ? a : b");
    assert_eq!(text(&CExpr::comma(a(), b())), "a, b");
    assert_eq!(text(&CExpr::call(name("f"), Vec::new())), "f()");
    assert_eq!(text(&CExpr::call(name("f"), vec![a(), b()])), "f(a, b)");
    assert_eq!(text(&CExpr::index(a(), b())), "a[b]");
    assert_eq!(text(&CExpr::member(a(), CIdent::member("x"))), "a.x");
    assert_eq!(text(&CExpr::arrow(a(), CIdent::member("x"))), "a->x");
    assert_eq!(text(&CExpr::cast(point, a())), "(ClPoint)a");
    assert_eq!(text(&CExpr::size_of(a())), "sizeof(a)");
    assert_eq!(
        text(&CExpr::size_of_type(CType::name(CTypeName::builtin("i32")))),
        "sizeof(i32)"
    );
    let structure = CType::name(CTypeName::tagged(&CIdent::source_local("S", |_| false)));
    assert_eq!(text(&CExpr::offset_of(structure, CIdent::member("a"))), "offsetof(struct S, a)");
}

#[test]
fn should_print_a_compound_literal_with_its_list_form() {
    let point = CType::name(CTypeName::nominal("Point"));
    let tight = CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]);
    assert_eq!(text(&CExpr::compound(point.clone(), tight)), "(ClPoint){0}");
    let spaced = CExpr::list(ListForm::Spaced, one_to(2));
    assert_eq!(
        text(&CExpr::compound(point, spaced.clone())),
        "(ClPoint){ 1, 2 }"
    );
    assert_eq!(
        text(&CExpr::compound(CType::name(CTypeName::builtin("i32")), spaced)),
        "(i32){ 1, 2 }"
    );
}

#[test]
fn should_panic_when_a_compound_literal_does_not_hold_a_list() {
    let caught = std::panic::catch_unwind(|| {
        CExpr::compound(
            CType::name(CTypeName::builtin("i32")),
            CExpr::integer(1),
        )
    });
    let payload = caught.expect_err("a non-list compound literal is rejected");
    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .expect("the panic carries a message");
    assert!(message.starts_with("internal compiler error: "), "{message}");
}

#[test]
fn should_print_every_initializer_list_form() {
    let tight = [
        (CExpr::list(ListForm::Tight, Vec::new()), "{}"),
        (CExpr::list(ListForm::Tight, one_to(1)), "{1}"),
        (CExpr::list(ListForm::Tight, one_to(2)), "{1, 2}"),
    ];
    for (list, expected) in tight {
        assert_eq!(text(&list), expected);
    }
    let nested = CExpr::list(
        ListForm::Tight,
        vec![CExpr::list(ListForm::Tight, vec![CExpr::integer(0)])],
    );
    assert_eq!(text(&nested), "{{0}}");

    let spaced = [
        (CExpr::list(ListForm::Spaced, one_to(1)), "{ 1 }"),
        (CExpr::list(ListForm::Spaced, one_to(2)), "{ 1, 2 }"),
    ];
    for (list, expected) in spaced {
        assert_eq!(text(&list), expected);
    }
    let spaced_nested = CExpr::list(
        ListForm::Spaced,
        vec![
            CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]),
            CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]),
        ],
    );
    assert_eq!(text(&spaced_nested), "{ {0}, {0} }");

    let eight = CExpr::list(ListForm::Rows { indent: 4 }, one_to(8));
    assert_eq!(text(&eight), "{\n        1, 2, 3, 4, 5, 6, 7, 8,\n    }");
    let nine = CExpr::list(ListForm::Rows { indent: 4 }, one_to(9));
    assert_eq!(
        text(&nine),
        "{\n        1, 2, 3, 4, 5, 6, 7, 8,\n        9,\n    }"
    );
    let sixteen = CExpr::list(ListForm::Rows { indent: 2 }, one_to(16));
    assert_eq!(
        text(&sixteen),
        "{\n      1, 2, 3, 4, 5, 6, 7, 8,\n      9, 10, 11, 12, 13, 14, 15, 16,\n  }"
    );
    let empty = CExpr::list(ListForm::Rows { indent: 4 }, Vec::new());
    assert_eq!(text(&empty), "{\n    }");
}

#[test]
fn should_store_the_depth_of_every_expression_kind() {
    assert_eq!(a().depth(), 1);
    assert_eq!(CExpr::integer(1).depth(), 1);
    assert_eq!(CExpr::unsigned_integer(1).depth(), 1);
    assert_eq!(CExpr::float(1.0).depth(), 1);
    assert_eq!(CExpr::string(b"x").depth(), 1);
    assert_eq!(CExpr::size_of_type(CType::name(CTypeName::builtin("i32"))).depth(), 1);
    assert_eq!(
        CExpr::offset_of(CType::name(CTypeName::builtin("i32")), CIdent::member("x")).depth(),
        1
    );

    assert_eq!(CExpr::group(a()).depth(), 2);
    assert_eq!(CExpr::group(CExpr::group(a())).depth(), 3);
    assert_eq!(CExpr::prefix(PrefixToken::Negate, a()).depth(), 2);
    assert_eq!(CExpr::postfix(PostfixToken::Increment, a()).depth(), 2);
    assert_eq!(CExpr::binary(BinaryToken::Add, a(), CExpr::group(b())).depth(), 3);
    assert_eq!(CExpr::assign(a(), CExpr::group(b())).depth(), 3);
    assert_eq!(
        CExpr::conditional(a(), CExpr::group(b()), CExpr::group(CExpr::group(c()))).depth(),
        4
    );
    assert_eq!(CExpr::comma(a(), CExpr::group(b())).depth(), 3);
    assert_eq!(CExpr::call(a(), vec![CExpr::group(b())]).depth(), 3);
    assert_eq!(CExpr::call(a(), Vec::new()).depth(), 2);
    assert_eq!(CExpr::index(a(), CExpr::group(b())).depth(), 3);
    assert_eq!(CExpr::member(a(), CIdent::member("x")).depth(), 2);
    assert_eq!(CExpr::arrow(a(), CIdent::member("x")).depth(), 2);
    assert_eq!(
        CExpr::cast(CType::name(CTypeName::builtin("i32")), CExpr::group(a())).depth(),
        3
    );
    assert_eq!(CExpr::size_of(CExpr::group(a())).depth(), 3);

    assert_eq!(CExpr::list(ListForm::Tight, Vec::new()).depth(), 1);
    assert_eq!(CExpr::list(ListForm::Tight, vec![a()]).depth(), 2);
    assert_eq!(
        CExpr::list(ListForm::Tight, vec![a(), CExpr::group(b())]).depth(),
        3
    );
    let compound = CExpr::compound(
        CType::name(CTypeName::builtin("i32")),
        CExpr::list(ListForm::Tight, vec![CExpr::group(a())]),
    );
    assert_eq!(compound.depth(), 4);
}

#[test]
fn should_compare_text_and_objects_as_documented() {
    let element = CExpr::index(a(), name("i"));
    let through_address = CExpr::prefix(
        PrefixToken::Dereference,
        CExpr::group(CExpr::prefix(
            PrefixToken::AddressOf,
            CExpr::group(element.clone()),
        )),
    );
    assert!(same_c(&element, &element));
    assert!(!same_c(&element, &through_address));
    assert!(same_object(&element, &through_address));
    assert!(same_object(&through_address, &element));
    assert!(names_object(&element, &through_address));
    assert!(!names_object(&through_address, &element));

    let grouped = CExpr::group(a());
    assert!(!same_c(&grouped, &a()));
    assert!(same_object(&grouped, &a()));
    assert!(names_object(&a(), &grouped));
    assert!(!names_object(&grouped, &a()));

    let negative = CExpr::integer(-5);
    let negated = CExpr::prefix(PrefixToken::Negate, CExpr::integer(5));
    assert!(same_c(&negative, &negated));
    assert!(same_object(&negative, &negated));

    let left_nested = CExpr::binary(BinaryToken::Subtract, CExpr::binary(BinaryToken::Subtract, a(), b()), c());
    let right_nested = CExpr::binary(BinaryToken::Subtract, a(), CExpr::binary(BinaryToken::Subtract, b(), c()));
    assert!(same_c(&left_nested, &right_nested));
    assert!(same_object(&left_nested, &right_nested));
    assert!(!same_c(&a(), &b()));
    assert!(!same_object(&a(), &b()));
    assert!(!names_object(&a(), &b()));
}

#[test]
fn should_group_only_a_prefixed_base_of_a_selection() {
    let name = || CExpr::name(CIdent::runtime("p"));
    let selected = |base: CExpr| text(&CExpr::member(base.suffixable(), CIdent::member("x")));
    assert_eq!(selected(CExpr::prefix(PrefixToken::Dereference, name())), "(*p).x");
    assert_eq!(selected(CExpr::prefix(PrefixToken::AddressOf, CExpr::group(name()))), "(&(p)).x");
    assert_eq!(selected(name()), "p.x");
    assert_eq!(selected(CExpr::index(name(), CExpr::integer(0))), "p[0].x");
    assert_eq!(selected(CExpr::group(CExpr::prefix(PrefixToken::Dereference, name()))), "(*p).x");
}
