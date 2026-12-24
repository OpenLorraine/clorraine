//! Tests of the source scanner the boundary checks share.

use super::audit::*;

#[test]
fn the_scanner_ignores_comments_strings_and_test_items() {
    let source = "use crate::codegen::X; // crate::sema
let s = \"crate::own\";
let r = r#\"crate::ir \"quoted\" \"#;
let c = '{'; let q = '\\''; let u = '\\u{7B}';
fn f<'a>(x: &'a u8) { /* outer /* inner crate::load */ still */ }
#[cfg(test)]
mod tests { use crate::analysis; }
#[cfg(test)]
use crate::stack;
struct S { #[cfg(test)] probe: crate::types::Ty, kept: u8 }
fn g() { super::super::x(); }";
    let code = without_test_items(&strip(source));
    let (roots, supers, bare) = crate_roots(&code);
    assert_eq!(roots.into_iter().collect::<Vec<_>>(), vec!["codegen".to_owned()]);
    assert_eq!(supers, vec![2]);
    assert!(!bare);
    assert!(code.contains("kept"), "{code}");
}

#[test]
fn paths_and_use_trees_read_as_written() {
    assert_eq!(
        type_paths("&'a BTreeMap<usize, sema::ClosureSite>, crate :: types::Ty"),
        vec![
            (String::new(), "BTreeMap".to_owned()),
            (String::new(), "usize".to_owned()),
            ("sema".to_owned(), "ClosureSite".to_owned()),
            ("crate::types".to_owned(), "Ty".to_owned()),
        ]
    );
    let flat = flatten_use("crate::{ast::{self, Expr as E}, ir::*};");
    assert_eq!(
        flat,
        vec![
            (vec!["crate".to_owned(), "ast".to_owned()], "ast".to_owned()),
            (vec!["crate".to_owned(), "ast".to_owned(), "Expr".to_owned()], "E".to_owned()),
            (vec!["crate".to_owned(), "ir".to_owned(), "*".to_owned()], "*".to_owned()),
        ]
    );
}

#[test]
fn only_a_lt_after_a_name_opens_generics() {
    let at = |text: &str| text.find('<').expect("a `<`");
    assert!(opens_generics("Vec<u8>", at("Vec<u8>")));
    assert!(opens_generics("f::<u8>()", at("f::<u8>()")));
    assert!(!opens_generics("1 << 2", at("1 << 2")));
    assert!(!opens_generics("x<<2", at("x<<2")));
    assert!(!opens_generics("a <= b", at("a <= b")));
    assert!(!opens_generics("a < b", at("a < b")));
    assert!(!opens_generics("[u8; 4<5]", at("[u8; 4<5]")));
}

#[test]
fn text_under_cfg_test_the_scanner_cannot_delimit_stays_visible() {
    let arm = without_test_items(&strip("fn f(x: u8) { match x { #[cfg(test)] 0 => {} _ => { crate::sema::g(); } } }"));
    assert!(arm.contains("crate::sema::g"), "{arm}");
    let call = without_test_items(&strip("fn f() { #[cfg(test)] std::println!{\"x\"} crate::sema::g(); }"));
    assert!(call.contains("crate::sema::g"), "{call}");
}

#[test]
fn a_raw_c_string_does_not_hide_code() {
    let code = strip("fn pad() -> &'static CStr { cr\"\\\" }\nuse crate::types::TypeTable;\nfn pad2() -> &'static str { r#\"\"\"# }");
    assert!(code.contains("crate::types::TypeTable"), "{code}");
}
