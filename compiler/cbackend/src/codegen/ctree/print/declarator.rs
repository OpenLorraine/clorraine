//! Type and declarator printing for the tree printer.
//!
//! A declarator nests pointers, arrays and parameter lists around an optional
//! name the way C reads them. The pointer constructors keep their spacing
//! form: plain pointers separate their star from a following name, attached
//! pointers keep it touching, and a pointer chain ending in an array or
//! function parenthesizes its stars around the name. A `volatile` pointer has
//! the word behind its star.

use super::super::ty::{CDeclarator, CType, TypeKind};
use super::push_usize;

/// Prints a type with an empty name text: `i32 *`, `i32 (*)[3]`.
pub(super) fn write_type_to(out: &mut String, ty: &CType) {
    write_type_with(out, ty, String::new(), false);
}

/// Prints a declarator into `out`.
pub(super) fn write_declarator_to(out: &mut String, declarator: &CDeclarator) {
    let inner = match declarator.name() {
        Some(name) => name.as_str().to_owned(),
        None => String::new(),
    };
    write_type_with(out, declarator.ctype(), inner, false);
}

/// Writes the star of one pointer, with the word that qualifies the pointer.
fn push_star(out: &mut String, volatile: bool) {
    out.push_str(if volatile { "*volatile" } else { "*" });
}

/// Writes the declarator text of `ty` around the text `inner` built so far.
///
/// `inner` is the name and every construct already placed around it. A pointer
/// adds its star before that text; an array or function adds its brackets or
/// parameter list after it. `attached` is true only when the extents of an
/// unnamed array must touch what stands before them (`ClStrPart[]`, `i32[3]`,
/// `void *[3]`).
fn write_type_with(out: &mut String, ty: &CType, inner: String, attached: bool) {
    match ty.kind() {
        TypeKind::Name(name) => {
            out.push_str(name.as_str());
            if !inner.is_empty() {
                if !attached {
                    out.push(' ');
                }
                out.push_str(&inner);
            }
        }
        TypeKind::Pointer { .. } => {
            let mut chain = Vec::new();
            let mut current = ty;
            while let TypeKind::Pointer { target, attached, volatile } = current.kind() {
                chain.push((*attached, *volatile));
                current = target;
            }
            match current.kind() {
                TypeKind::Name(_) => {
                    let mut text = inner;
                    for (position, (star_attached, volatile)) in chain.into_iter().enumerate() {
                        let touches = star_attached || (attached && position == 0);
                        let mut starred = String::with_capacity(text.len() + 2);
                        push_star(&mut starred, volatile);
                        if (!touches || volatile) && !text.is_empty() {
                            starred.push(' ');
                        }
                        starred.push_str(&text);
                        text = starred;
                    }
                    write_type_with(out, current, text, false);
                }
                _ => {
                    let mut text = String::with_capacity(inner.len() + chain.len() + 2);
                    text.push('(');
                    for (_, volatile) in chain.into_iter().rev() {
                        push_star(&mut text, volatile);
                        if volatile && !inner.is_empty() {
                            text.push(' ');
                        }
                    }
                    text.push_str(&inner);
                    text.push(')');
                    write_type_with(out, current, text, false);
                }
            }
        }
        TypeKind::Array { element, extents, attached } => {
            let attach_to_base = *attached && inner.is_empty();
            let mut text = inner;
            for extent in extents {
                text.push('[');
                push_usize(&mut text, *extent);
                text.push(']');
            }
            write_type_with(out, element, text, attach_to_base);
        }
        TypeKind::OpenArray { element } => {
            let attach_to_base = inner.is_empty();
            let mut text = inner;
            text.push_str("[]");
            write_type_with(out, element, text, attach_to_base);
        }
        TypeKind::Function { returns, params } => {
            let mut text = inner;
            text.push('(');
            if params.is_empty() {
                text.push_str("void");
            } else {
                for (index, param) in params.iter().enumerate() {
                    if index > 0 {
                        text.push_str(", ");
                    }
                    write_declarator_to(&mut text, param);
                }
            }
            text.push(')');
            write_type_with(out, returns, text, false);
        }
    }
}
