//! Unit tests for the scan that decides whether a speculative type-argument
//! reading would be kept, which the parser runs only when the written-type
//! limit is crossed inside such an attempt.

use super::*;

/// Lexes `text` and runs the scan from its first `<`.
fn kept(text: &str) -> bool {
    let mut sources = SourceMap::new();
    let id = sources.add_file("scan.clo".to_owned(), text.to_owned());
    let mut diagnostics = Diagnostics::new(false, None);
    let (tokens, _) = Lexer::new(&sources, id, &mut diagnostics).lex_bounded();
    let start = tokens
        .iter()
        .position(|token| token.kind == TokenKind::Punct(Punct::Lt))
        .expect("the text has a `<`");
    type_args_reading_kept(&tokens, start)
}

#[test]
fn a_list_closing_before_a_call_or_a_literal_is_kept() {
    assert!(kept("f<W<i32>>(2);"));
    assert!(kept("f<i32>(2);"));
    assert!(kept("S<i32> { v: 1 };"));
    assert!(kept("f<func(W<i32>): i32>(g);"));
}

#[test]
fn a_list_that_does_not_close_before_a_call_is_not_kept() {
    // `a < f<W<i32>>(2)`: the attempt at `a <` never closes its own list.
    assert!(!kept("a < f<W<i32>>(2);"));
    assert!(!kept("a < b > c;"));
    assert!(!kept("a < a < a;"));
    assert!(!kept("let r = a < b = c"));
    assert!(!kept("a < b }"));
}

#[test]
fn a_split_close_past_the_list_is_not_kept() {
    assert!(!kept("a < b >> c (d);"));
    assert!(!kept("a < b >= c;"));
    assert!(!kept("a < b >>= c;"));
}

#[test]
fn an_unmatched_bracket_ends_the_scan() {
    // `(a < g<i32>(2)) > (y)`: the `)` closes a group the attempt never
    // opened, so the later `> (` is not this list's close.
    assert!(!kept("a < g<i32>(2)) > (y);"));
    assert!(!kept("[a < b, a < b] > (c);"));
}

#[test]
fn a_comparison_inside_an_extent_is_not_an_angle() {
    assert!(kept("f<u8[a < b]>(x);"));
    assert!(kept("f<u8[n >> 1]>(x);"));
}

#[test]
fn a_call_after_a_nested_close_is_not_kept() {
    // `h(a < f<W<i32>>(2), b > (c))`: a type list never calls, so the `(2)`
    // ends the attempt at `a <` before the later `> (` can close it.
    assert!(!kept("a < f<W<i32>>(2), b > (c));"));
    assert!(!kept("a < f<i32>(2), b > (c));"));
    assert!(kept("f<G<i32>, func(G<i32>): i32>(g);"));
}
