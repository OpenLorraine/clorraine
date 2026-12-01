//! Loans, conflicts, and view provenance for the ownership checker.
//!
//! A loan is a permission to access a place, created by a lend: a view-like
//! parameter, an implicit `String` to `str` widening, or a standard-library
//! helper that returns a view over storage the caller still owns. Loans come
//! only from lends; there is no borrow expression in the language.
//!
//! A loan is live from its creation until its last use on any path; the
//! checker records loan events during the ownership walk and the liveness pass
//! decides the conflicts against the computed regions.

use std::collections::HashMap;

use crate::types::{Ty, TyKind};

/// The permission a loan grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LoanKind {
    /// Many readers, no writer.
    Shared,
    /// A single writer, no other access.
    Exclusive,
}

/// Where a view value came from.
///
/// Provenance decides lifetime elision, escape analysis, and whether a writable
/// view may derive from a read-only loan. It is attached to a view value when
/// it is produced and carried through bindings so a later use can reason about
/// the storage behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// The value carries no view storage (a scalar, an owner, a literal).
    None,
    /// The value points into static storage, such as a string literal.
    Static,
    /// The value is derived from the parameter with this index.
    Param(usize),
    /// The value is derived from the local binding with this index.
    Local(usize),
    /// The value is derived from the module-level binding with this name.
    Global(String),
    /// The value is derived from the compiler temporary with this id.
    ///
    /// A temporary the compiler materialized for a statement owns its storage
    /// until the statement ends, so a view that reads through it may not be
    /// used later.
    Temp(crate::ir::TempId),
    /// The value may point into any of several storages.
    ///
    /// A conditional picks one component at run time and a view array stores
    /// every element, so each component must be safe at a destination on its
    /// own. The list never holds a plain local: a local-backed component
    /// selects that local directly, because the chosen frame relation is what
    /// the escape and loan rules judge.
    Composite(Vec<Provenance>),
}

/// True for a type that is a view over other storage.
///
/// A view is a cheap pointer-and-length value, so binding or copying it does
/// not move the storage it points into. A slice is a view; a fixed array is not
/// — it is inline storage the value owns.
pub fn is_view(ty: &Ty) -> bool {
    match ty.kind {
        TyKind::Str | TyKind::CString | TyKind::StaticStr => true,
        TyKind::Array { .. } => ty.is_slice(),
        _ => false,
    }
}

/// True for a view type whose lifetime participates in return elision.
///
/// `static str` is excluded: it points at static storage and needs no input
/// parameter (EL-4). A slice participates. A fixed array participates when
/// its element is itself an elided view: a `str[N]` repeats the borrows of
/// the single `str` it names, so return elision and the view-call loan and
/// provenance rules treat the two spellings alike.
pub fn is_elided_view(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Str | TyKind::CString => true,
        TyKind::Array { element, .. } => ty.is_slice() || is_elided_view(element),
        _ => false,
    }
}

/// True for a view type, or a fixed array whose element is a view.
///
/// [`is_view`] plus the view-element array spelling: the return's escape
/// checks treat a `str[N]` like the single `str` it repeats, while an array of
/// owned handles (`String[N]`) owns its elements and stays outside.
pub fn is_view_like(ty: &Ty) -> bool {
    if is_view(ty) {
        return true;
    }
    match &ty.kind {
        TyKind::Array { element, .. } => is_view_like(element),
        _ => false,
    }
}

/// True for a type the whole-out-slot store rule treats as a view source.
///
/// This is [`is_view_like`] plus the raw-pointer spellings that the source
/// matrix lists in the view-slot column.
pub fn is_whole_slot_view(ty: &Ty) -> bool {
    is_view_like(ty) || matches!(ty.kind, TyKind::Raw(_))
}

/// True for a type that may be a lifetime-elision candidate.
///
/// Views, handles, raw pointers, and `cstring` all borrow or reach storage, so
/// each carries its own elided lifetime (EL-1). The growable `Array` is a
/// compiler-known container that owns storage a returned view may borrow, so it
/// is a candidate too.
pub fn is_lend_candidate(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Str
        | TyKind::CString
        | TyKind::StaticStr
        | TyKind::Array { .. }
        | TyKind::Raw(_)
        | TyKind::Handle(_)
        | TyKind::Box(_) => true,
        TyKind::Struct(name, _) => name == "Array",
        _ => false,
    }
}

/// How deep [`is_lend_capable`] looks through nested types before it gives up
/// and answers `true`.
///
/// A struct cannot contain itself by value, so a real type never reaches this
/// depth; the bound only keeps a malformed type from recursing without end,
/// and the cautious answer keeps such a type safe.
const LEND_CAPABLE_DEPTH: usize = 32;

/// True when a value of this type can hold a view, a pointer, or a handle,
/// that is, when it can keep a lend of other storage alive after the
/// statement that produced it.
///
/// The leaves are `str`, `static str`, `cstring`, slices `T[]`, `raw T`, every
/// handle (the built-in `String` included), and `Box<T>`. The test looks
/// through fixed-array elements, the substituted fields of a struct, `T?`, and
/// every type argument of a generic instance, so a struct with a handle field
/// is lend-capable, and so is every growable `Array<T>` through its buffer
/// handle. A type that mentions a type parameter, or one the checker could not
/// resolve, counts as lend-capable because its instance may be. Scalars,
/// enums, function pointers, and closures are not; neither is a fixed array
/// or a struct built only from them.
///
/// `fields` returns a struct type's fields with its type arguments
/// substituted, or an empty list for an unknown struct; the caller supplies it
/// because the struct table lives outside this module.
///
/// # Example
///
/// ```ignore
/// let no_fields = |_: &Ty, _: &str| Vec::new();
/// assert!(is_lend_capable(&Ty::handle("String"), &no_fields));
/// assert!(!is_lend_capable(&Ty::array(Ty::i32_ty(), vec![Some(4)]), &no_fields));
/// ```
pub fn is_lend_capable(ty: &Ty, fields: &dyn Fn(&Ty, &str) -> Vec<(String, Ty)>) -> bool {
    lend_capable_within(ty, fields, 0, &mut Memo::new())
}

/// The answers one query has already computed for a struct type at a depth.
///
/// A generic struct's type arguments reappear in its substituted fields, so a
/// walk that looks through both visits the same type once from each side;
/// for a value of `W<W<…>>` that doubles the work per level. With the memo
/// each (type, depth) pair is computed once, which keeps a query polynomial
/// and gives the same answers, since the depth cutoff is part of the key.
type Memo = HashMap<(Ty, usize), bool>;

/// True when storage of type `ty` can hold a view: a string or array view,
/// or a field, element, boxed value, or type argument that is one.
///
/// An owned handle, a scalar, and a `raw` pointer cannot; a type parameter or
/// an unknown type may. `fields` returns a struct instance's fields.
pub fn can_hold_view(ty: &Ty, fields: &dyn Fn(&Ty, &str) -> Vec<(String, Ty)>) -> bool {
    can_hold_view_within(ty, fields, 0, &mut Memo::new())
}

/// [`can_hold_view`] at a given nesting depth.
fn can_hold_view_within(
    ty: &Ty,
    fields: &dyn Fn(&Ty, &str) -> Vec<(String, Ty)>,
    depth: usize,
    memo: &mut Memo,
) -> bool {
    if depth > LEND_CAPABLE_DEPTH || is_view_like(ty) {
        return true;
    }
    match &ty.kind {
        TyKind::Param(_) | TyKind::Unknown => true,
        TyKind::Array { element, .. } => can_hold_view_within(element, fields, depth + 1, memo),
        TyKind::Box(inner) => can_hold_view_within(inner, fields, depth + 1, memo),
        TyKind::Struct(name, args) => remembered(memo, ty, depth, |memo| {
            args.iter()
                .any(|arg| can_hold_view_within(arg, fields, depth + 1, memo))
                || fields(ty, name)
                    .iter()
                    .any(|(_, field)| can_hold_view_within(field, fields, depth + 1, memo))
        }),
        _ => false,
    }
}

/// The memoized answer for a struct type at a depth, computing it with
/// `compute` the first time.
fn remembered(memo: &mut Memo, ty: &Ty, depth: usize, compute: impl FnOnce(&mut Memo) -> bool) -> bool {
    let key = (ty.clone(), depth);
    if let Some(&answer) = memo.get(&key) {
        return answer;
    }
    let answer = compute(memo);
    memo.insert(key, answer);
    answer
}

/// True when storage of type `ty` can hold a `raw` pointer, directly or in a
/// field, element, boxed value, or type argument. Such a pointer can point
/// into a view's bytes. `fields` returns a struct instance's fields.
pub fn can_hold_pointer(ty: &Ty, fields: &dyn Fn(&Ty, &str) -> Vec<(String, Ty)>) -> bool {
    can_hold_pointer_within(ty, fields, 0, &mut Memo::new())
}

/// [`can_hold_pointer`] at a given nesting depth.
fn can_hold_pointer_within(
    ty: &Ty,
    fields: &dyn Fn(&Ty, &str) -> Vec<(String, Ty)>,
    depth: usize,
    memo: &mut Memo,
) -> bool {
    if depth > LEND_CAPABLE_DEPTH {
        return true;
    }
    match &ty.kind {
        TyKind::Raw(_) | TyKind::Param(_) | TyKind::Unknown => true,
        TyKind::Array { element, .. } => can_hold_pointer_within(element, fields, depth + 1, memo),
        TyKind::Box(inner) => can_hold_pointer_within(inner, fields, depth + 1, memo),
        TyKind::Struct(name, args) => remembered(memo, ty, depth, |memo| {
            args.iter()
                .any(|arg| can_hold_pointer_within(arg, fields, depth + 1, memo))
                || fields(ty, name)
                    .iter()
                    .any(|(_, field)| can_hold_pointer_within(field, fields, depth + 1, memo))
        }),
        _ => false,
    }
}

/// [`is_lend_capable`] at a given nesting depth.
fn lend_capable_within(
    ty: &Ty,
    fields: &dyn Fn(&Ty, &str) -> Vec<(String, Ty)>,
    depth: usize,
    memo: &mut Memo,
) -> bool {
    if depth > LEND_CAPABLE_DEPTH {
        return true;
    }
    match &ty.kind {
        TyKind::Str
        | TyKind::StaticStr
        | TyKind::CString
        | TyKind::Raw(_)
        | TyKind::Handle(_)
        | TyKind::Box(_)
        | TyKind::Param(_)
        | TyKind::Unknown => true,
        TyKind::Array { element, .. } => {
            ty.is_slice() || lend_capable_within(element, fields, depth + 1, memo)
        }
        TyKind::Struct(name, args) => remembered(memo, ty, depth, |memo| {
            args.iter()
                .any(|arg| lend_capable_within(arg, fields, depth + 1, memo))
                || fields(ty, name)
                    .iter()
                    .any(|(_, field)| lend_capable_within(field, fields, depth + 1, memo))
        }),
        TyKind::Void
        | TyKind::Scalar(_)
        | TyKind::Enum(_)
        | TyKind::Func(_)
        | TyKind::Closure(_) => false,
    }
}

/// True for an owning handle type, whose value must be released.
pub fn is_handle(ty: &Ty) -> bool {
    matches!(ty.kind, TyKind::Handle(_) | TyKind::Box(_))
}

/// True for an owned handle or aggregate, the two shapes an uncontracted
/// extern parameter may not receive.
///
/// A fixed array is an owned aggregate; a slice is a view and is allowed.
pub fn is_handle_or_aggregate(ty: &Ty) -> bool {
    match ty.kind {
        TyKind::Handle(_) | TyKind::Box(_) | TyKind::Struct(..) => true,
        TyKind::Array { .. } => ty.is_fixed_array(),
        _ => false,
    }
}

/// True for a type that can carry the `?` empty state.
///
/// Nullability is meaningful for handles, raw pointers, `cstring`, and views; a
/// fixed array is inline storage with no empty state. On any other type the
/// suffix is rejected.
pub fn is_nullable_capable(ty: &Ty) -> bool {
    match ty.kind {
        TyKind::Handle(_)
        | TyKind::Box(_)
        | TyKind::Raw(_)
        | TyKind::CString
        | TyKind::Str
        | TyKind::StaticStr
        | TyKind::Unknown => true,
        TyKind::Array { .. } => ty.is_slice(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::test_support::{error_codes, reports};

    #[test]
    fn a_move_while_a_view_is_live_is_rejected() {
        let source = "module t;\n\
            func viewOf(s: str): str { return s; }\n\
            func consume(take s: String): void {}\n\
            func demo(): void {\n\
                let s: String = $\"x{1}\";\n\
                let v: str = viewOf(s);\n\
                consume(s);\n\
                observe(v);\n\
            }\n\
            func observe(s: str): void {}\n\
            func main(): i32 { return 0; }\n";
        assert!(reports(source, "E10022"), "{:?}", error_codes(source));
    }

    #[test]
    fn a_write_while_a_view_is_live_is_rejected() {
        let source = "module t;\n\
            func viewOf(s: str): str { return s; }\n\
            func demo(): void {\n\
                let s: String = $\"x{1}\";\n\
                let v: str = viewOf(s);\n\
                s = $\"y{2}\";\n\
                observe(v);\n\
            }\n\
            func observe(s: str): void {}\n\
            func main(): i32 { return 0; }\n";
        assert!(reports(source, "E10031"), "{:?}", error_codes(source));
    }

    #[test]
    fn a_shared_reborrow_of_a_borrow_parameter_is_accepted() {
        let source = "module t;\n\
            import { slice } from std.mem;\n\
            func observe(buf: u8[]): void {}\n\
            func demo(borrow b: u8[]): void {\n\
                observe(slice(b, 0, 1));\n\
            }\n\
            func main(): i32 { return 0; }\n";
        assert!(error_codes(source).is_empty(), "{:?}", error_codes(source));
    }

    #[test]
    fn a_field_view_borrows_the_whole_struct_conservatively() {
        let source = "module t;\n\
            import { String, stringOf, bytes } from std.text;\n\
            struct Holder { name: String; }\n\
            func demo(): void {\n\
                let h: Holder = Holder { name: stringOf(\"x\") };\n\
                let v: u8[] = bytes(h.name);\n\
                h.name = stringOf(\"y\");\n\
                observe(v);\n\
            }\n\
            func observe(v: u8[]): void {}\n\
            func main(): i32 { return 0; }\n";
        assert!(reports(source, "E10031"), "{:?}", error_codes(source));
    }

    #[test]
    fn two_shared_views_of_one_owner_are_accepted() {
        let source = "module t;\n\
            import { String, stringOf, bytes } from std.text;\n\
            func demo(): void {\n\
                let s: String = stringOf(\"x\");\n\
                let v: u8[] = bytes(s);\n\
                let w: u8[] = bytes(s);\n\
                observe(v);\n\
                observe(w);\n\
            }\n\
            func observe(v: u8[]): void {}\n\
            func main(): i32 { return 0; }\n";
        assert!(error_codes(source).is_empty(), "{:?}", error_codes(source));
    }

    #[test]
    fn a_fixed_array_is_an_aggregate_but_a_slice_is_a_view() {
        let fixed = Ty::array(Ty::i32_ty(), vec![Some(4)]);
        let slice = Ty::array(Ty::i32_ty(), vec![None]);
        assert!(is_handle_or_aggregate(&fixed));
        assert!(!is_handle_or_aggregate(&slice));
        assert!(!is_view(&fixed));
        assert!(is_view(&slice));
        assert!(!is_nullable_capable(&fixed));
        assert!(is_nullable_capable(&slice));
    }

    #[test]
    fn a_lend_capable_type_is_a_view_pointer_or_handle_or_holds_one() {
        let no_fields = |_: &Ty, _: &str| Vec::new();
        let pair_fields = |_: &Ty, name: &str| match name {
            "Scalars" => vec![("a".to_owned(), Ty::i32_ty())],
            "Holder" => vec![("h".to_owned(), Ty::handle("Buffer"))],
            _ => Vec::new(),
        };
        assert!(is_lend_capable(&Ty::handle("String"), &no_fields));
        assert!(is_lend_capable(&Ty::raw(Ty::i32_ty()), &no_fields));
        assert!(is_lend_capable(&Ty::array(Ty::i32_ty(), vec![None]), &no_fields));
        assert!(!is_lend_capable(&Ty::array(Ty::i32_ty(), vec![Some(4)]), &no_fields));
        assert!(is_lend_capable(&Ty::array(Ty::handle("Tok"), vec![Some(2)]), &no_fields));
        assert!(!is_lend_capable(&Ty::struct_("Scalars"), &pair_fields));
        assert!(is_lend_capable(&Ty::struct_("Holder"), &pair_fields));
        assert!(is_lend_capable(
            &Ty::struct_with("Scalars", vec![Ty::handle("String")]),
            &pair_fields
        ));
        assert!(is_lend_capable(&Ty::unknown(), &no_fields));
        assert!(!is_lend_capable(&Ty::boolean(), &no_fields));
    }

    #[test]
    fn a_fixed_array_stays_a_lend_candidate() {
        let fixed = Ty::array(Ty::i32_ty(), vec![Some(2)]);
        let slice = Ty::array(Ty::i32_ty(), vec![None]);
        assert!(is_lend_candidate(&fixed));
        assert!(is_lend_candidate(&slice));
    }
}

#[cfg(test)]
mod memo_tests {
    use super::*;

    /// Fields of the test structs: `W<T> { v: T }` and `P<A, B> { a: A; b: B }`.
    fn fields(ty: &Ty, name: &str) -> Vec<(String, Ty)> {
        let TyKind::Struct(_, args) = &ty.kind else {
            return Vec::new();
        };
        match name {
            "W" => vec![("v".to_owned(), args[0].clone())],
            "P" => vec![("a".to_owned(), args[0].clone()), ("b".to_owned(), args[1].clone())],
            _ => Vec::new(),
        }
    }

    /// The lend-capable walk without a memo: the definition the memoized
    /// walk must agree with.
    fn lend_reference(ty: &Ty, depth: usize) -> bool {
        if depth > LEND_CAPABLE_DEPTH {
            return true;
        }
        match &ty.kind {
            TyKind::Str
            | TyKind::StaticStr
            | TyKind::CString
            | TyKind::Raw(_)
            | TyKind::Handle(_)
            | TyKind::Box(_)
            | TyKind::Param(_)
            | TyKind::Unknown => true,
            TyKind::Array { element, .. } => ty.is_slice() || lend_reference(element, depth + 1),
            TyKind::Struct(name, args) => {
                args.iter().any(|arg| lend_reference(arg, depth + 1))
                    || fields(ty, name).iter().any(|(_, field)| lend_reference(field, depth + 1))
            }
            _ => false,
        }
    }

    /// The view walk without a memo.
    fn view_reference(ty: &Ty, depth: usize) -> bool {
        if depth > LEND_CAPABLE_DEPTH || is_view_like(ty) {
            return true;
        }
        match &ty.kind {
            TyKind::Param(_) | TyKind::Unknown => true,
            TyKind::Array { element, .. } | TyKind::Box(element) => view_reference(element, depth + 1),
            TyKind::Struct(name, args) => {
                args.iter().any(|arg| view_reference(arg, depth + 1))
                    || fields(ty, name).iter().any(|(_, field)| view_reference(field, depth + 1))
            }
            _ => false,
        }
    }

    /// The pointer walk without a memo.
    fn pointer_reference(ty: &Ty, depth: usize) -> bool {
        if depth > LEND_CAPABLE_DEPTH {
            return true;
        }
        match &ty.kind {
            TyKind::Raw(_) | TyKind::Param(_) | TyKind::Unknown => true,
            TyKind::Array { element, .. } | TyKind::Box(element) => {
                pointer_reference(element, depth + 1)
            }
            TyKind::Struct(name, args) => {
                args.iter().any(|arg| pointer_reference(arg, depth + 1))
                    || fields(ty, name).iter().any(|(_, field)| pointer_reference(field, depth + 1))
            }
            _ => false,
        }
    }

    fn wrapped(count: usize, leaf: Ty) -> Ty {
        let mut ty = leaf;
        for _ in 0..count {
            ty = Ty::struct_with("W", vec![ty]);
        }
        ty
    }

    #[test]
    fn should_give_the_same_answers_as_the_walk_without_a_memo() {
        let leaves = [
            Ty::i32_ty(),
            Ty::handle("String"),
            Ty::raw(Ty::i32_ty()),
            Ty::array(Ty::i32_ty(), vec![None]),
            Ty::array(Ty::i32_ty(), vec![Some(2)]),
            Ty::boxed(Ty::i32_ty()),
        ];
        let mut types = Vec::new();
        for leaf in &leaves {
            for count in [0, 1, 5, 12] {
                types.push(wrapped(count, leaf.clone()));
                types.push(Ty::struct_with("P", vec![wrapped(count, leaf.clone()), Ty::i32_ty()]));
                types.push(Ty::array(wrapped(count, leaf.clone()), vec![Some(3)]));
            }
        }
        for ty in &types {
            let name = ty.display();
            assert_eq!(is_lend_capable(ty, &fields), lend_reference(ty, 0), "lend: {name}");
            assert_eq!(can_hold_view(ty, &fields), view_reference(ty, 0), "view: {name}");
            assert_eq!(can_hold_pointer(ty, &fields), pointer_reference(ty, 0), "pointer: {name}");
        }
    }

    #[test]
    fn should_answer_a_deep_type_conservatively_and_quickly() {
        // Without the memo this walk doubles per level (2^64 steps); a type
        // deeper than the cutoff is answered `true`, as before.
        let deep = wrapped(63, Ty::i32_ty());
        assert!(is_lend_capable(&deep, &fields));
        assert!(can_hold_view(&deep, &fields));
        assert!(can_hold_pointer(&deep, &fields));
        let shallow = wrapped(20, Ty::i32_ty());
        assert!(!is_lend_capable(&shallow, &fields));
        assert!(!can_hold_view(&shallow, &fields));
        assert!(!can_hold_pointer(&shallow, &fields));
    }
}
