//! The typing rules of the language: which values convert, widen, compare and
//! meet in a conditional, and where a null needs its type.
//!
//! The checker and the ownership stage apply these rules to the types of an
//! expression. No later stage does: the IR carries the types they settled on.

use super::keys::view_element;
use super::ty::{contains_param, is_integer_scalar, is_null_shaped, Ty, TyKind};
use crate::ops::ScalarType;

/// The integer scalar a type denotes, when it is an integer scalar.
///
/// A constant folder uses this to learn the width an expression wraps at; a
/// non-integer context, such as `bool` or a float, yields `None` so the folder
/// keeps its context-free behavior.
pub fn integer_scalar(ty: &Ty) -> Option<ScalarType> {
    match ty.kind {
        TyKind::Scalar(scalar) if is_integer_scalar(scalar) => Some(scalar),
        _ => None,
    }
}

/// True when `from` widens to `to` implicitly (the T1a set).
fn scalar_widens(from: ScalarType, to: ScalarType) -> bool {
    matches!(
        (from, to),
        (ScalarType::U8, ScalarType::U16)
            | (ScalarType::U8, ScalarType::U32)
            | (ScalarType::U16, ScalarType::U32)
            | (ScalarType::I8, ScalarType::I16)
            | (ScalarType::I8, ScalarType::I32)
            | (ScalarType::I16, ScalarType::I32)
            | (ScalarType::F32, ScalarType::F64)
    )
}

/// True when a value of `from` may be used where `to` is expected without a
/// cast. Nullability is ignored here; the possibly-null rules are separate.
pub fn implicit_conversion(from: &Ty, to: &Ty) -> bool {
    if from.kind == to.kind {
        return true;
    }
    if from.is_unknown()
        || to.is_unknown()
        || from.is_param()
        || to.is_param()
        || contains_param(from)
        || contains_param(to)
    {
        return true;
    }
    match (&from.kind, &to.kind) {
        (TyKind::StaticStr, TyKind::Str) => true,
        (TyKind::Handle(name), TyKind::Str) if name == "String" => true,
        (TyKind::Scalar(a), TyKind::Scalar(b)) => scalar_widens(*a, *b),
        // Two views describe the same view when their elements are the same
        // type: the written `T[][M]` and the inferred `T[]` whose element is
        // `T[M]` are one view of `T[M]` rows, so they convert to each other.
        // The comparison is identity, not the conversion relation, so an
        // element that merely widens (`u8[]` to `u16[]`, `String[]` to
        // `str[]`) is still rejected: its view has a different C type.
        _ if from.is_slice() && to.is_slice() => {
            view_element(from).kind == view_element(to).kind
        }
        _ => false,
    }
}

/// True when a view pointer member read reaches a `cstring` destination.
///
/// The frozen conversion table has no raw-pointer-to-`cstring` widening, so
/// only the view's own pointer member — whose ABI type is that byte pointer —
/// takes the sanctioned conversion (`toCString`'s body); every other raw
/// pointer keeps the explicit-cast rule.
pub fn converts_view_pointer_member(base: &Ty, member: &str, expected: &Ty) -> bool {
    member == "ptr"
        && matches!(expected.kind, TyKind::CString)
        && (matches!(base.kind, TyKind::Str | TyKind::StaticStr) || base.is_slice())
}

/// Unifies two numeric operands to the type a binary operator results in.
///
/// Returns `None` for a mixed-sign integer pair or a pair that is not a T1a
/// widening in either direction; the caller turns that into `E10200`.
pub fn unify_numeric(left: &Ty, right: &Ty) -> Option<Ty> {
    // An unresolved side carries no type of its own: a `null` arm must take
    // the sibling's type, not replace it, or the conditional's result becomes
    // the null shape and every later use reports the null again. The
    // unknown check therefore precedes the type-parameter check.
    if left.is_unknown() {
        return Some(right.clone());
    }
    if right.is_unknown() {
        return Some(left.clone());
    }
    if left.is_param() {
        return Some(right.clone());
    }
    if right.is_param() {
        return Some(left.clone());
    }
    if left.kind == right.kind {
        return Some(left.clone());
    }
    if let (TyKind::Scalar(a), TyKind::Scalar(b)) = (&left.kind, &right.kind) {
        if scalar_widens(*a, *b) {
            return Some(right.clone());
        }
        if scalar_widens(*b, *a) {
            return Some(left.clone());
        }
    }
    None
}

/// True when an explicit scalar cast from `from` to `to` is allowed.
///
/// Explicit casts cover every scalar-to-scalar pair (including `bool`), an
/// enum to its integer form, and a raw pointer to an integer address.
pub fn scalar_cast_allowed(from: &Ty, to: &Ty) -> bool {
    if from.is_unknown() || to.is_unknown() || from.is_param() || to.is_param() {
        return true;
    }
    matches!(
        (&from.kind, &to.kind),
        (TyKind::Scalar(_), TyKind::Scalar(_))
            | (TyKind::Enum(_), TyKind::Scalar(_))
            | (TyKind::Raw(_), TyKind::Scalar(_))
    )
}

/// The type a conditional's two settled arms produce, when they agree.
///
/// This is the one rule both the declaration and the per-instance judgment
/// use: identical kinds agree, a numeric widening joins a scalar pair, and an
/// implicit widening picks its target. `None` means the pair needs the
/// else-arm conversion report. An arm that is still open takes the sibling
/// through [`unify_numeric`], exactly as the declaration accepts it.
pub fn conditional_result(then_ty: &Ty, else_ty: &Ty) -> Option<Ty> {
    if then_ty.kind == else_ty.kind {
        return Some(settle_conditional(then_ty, else_ty, then_ty.clone()));
    }
    if let Some(unified) = unify_numeric(then_ty, else_ty) {
        return Some(settle_conditional(then_ty, else_ty, unified));
    }
    if implicit_conversion(else_ty, then_ty) {
        return Some(settle_conditional(then_ty, else_ty, then_ty.clone()));
    }
    if implicit_conversion(then_ty, else_ty) {
        return Some(settle_conditional(then_ty, else_ty, else_ty.clone()));
    }
    None
}

/// Carries the nullable flag of a non-null-shaped arm into a settled result.
///
/// A null-shaped arm sets the flag only when the settled result is a handle
/// or `Box`: such a result has the concrete nullable type `T?`, and the
/// ordinary possible-null rule then judges the use. With a
/// view/raw/cstring/slice result the null is the empty state and the result
/// stays non-nullable. A scalar is left to the existing null-arm rule.
fn settle_conditional(then_ty: &Ty, else_ty: &Ty, mut result: Ty) -> Ty {
    let null_arm = is_null_shaped(then_ty) || is_null_shaped(else_ty);
    let then_nullable = then_ty.nullable && !is_null_shaped(then_ty);
    let else_nullable = else_ty.nullable && !is_null_shaped(else_ty);
    let handle_result = matches!(result.kind, TyKind::Handle(_) | TyKind::Box(_));
    result.nullable =
        result.nullable || then_nullable || else_nullable || (null_arm && handle_result);
    result
}

/// How a null-shaped conditional arm settles against its sibling.
///
/// A conditional evaluates exactly one arm, so a null arm's legality depends
/// on the type the sibling supplies: a view-like result carries the empty
/// state directly, a handle/`Box` result becomes nullable, and any other
/// concrete result cannot hold the null.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NullArmSettlement {
    /// The settled result is a bare-null view/`raw`/`cstring`/slice.
    EmptyState,
    /// The settled result is a nullable handle or `Box`.
    Nullable,
    /// The settled result is concrete, non-nullable, and cannot hold null.
    NotAllowed,
    /// The sibling still names a parameter or is unknown.
    Deferred,
}

/// Classifies a null-shaped arm against its sibling.
///
/// Returns `None` when `arm` is not null-shaped. The settlement uses the same
/// [`conditional_result`] the declaration and the instance audit use, so an
/// unknown sibling joins exactly as it does at the conditional itself. A
/// still-open result defers to the instance duty.
///
/// Two null-shaped arms settle to [`NullArmSettlement::Deferred`] because
/// there is no sibling type to classify. A no-destination conditional of that
/// pair is not recorded as an opaque duty (the opaque flag needs an open
/// destination or a parameter), so the value is accepted exactly like a bare
/// `null` binding; a concrete destination still reports each arm through
/// [`null_arm_needs_report`].
pub fn settle_null_arm(arm: &Ty, sibling: &Ty) -> Option<NullArmSettlement> {
    if !is_null_shaped(arm) {
        return None;
    }
    let Some(result) = conditional_result(arm, sibling) else {
        return Some(NullArmSettlement::Deferred);
    };
    if result.is_unknown() || contains_param(&result) {
        return Some(NullArmSettlement::Deferred);
    }
    if result.nullable {
        return Some(NullArmSettlement::Nullable);
    }
    if accepts_bare_null(&result) {
        return Some(NullArmSettlement::EmptyState);
    }
    Some(NullArmSettlement::NotAllowed)
}

/// True when a type accepts the all-zero empty state without a `?` suffix.
///
/// A view, `raw`, `cstring`, and slice carry the empty state directly. A
/// handle or `Box` needs its nullable form, so it is not a bare-null
/// destination. The own stage's destination rule delegates to this predicate.
pub fn accepts_bare_null(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Raw(_) | TyKind::CString | TyKind::Str | TyKind::StaticStr => true,
        TyKind::Array { .. } => ty.is_slice(),
        _ => false,
    }
}

/// True when a conditional's null arm must report at its context.
///
/// The arm reports only when it is the null shape and the context — the
/// destination or the sibling arm — is concrete and non-nullable. A nullable
/// or still-open context accepts the null, exactly as the concrete spelling
/// does.
pub fn null_arm_needs_report(arm: &Ty, context: &Ty) -> bool {
    is_null_shaped(arm) && context_requires_concrete(context)
}

/// True when a type carries a length for the `len` intrinsic.
///
/// The frozen surface is an array or slice, a `str`, a `cstring`, the owned
/// `String` handle, and the growable `Array<T>`. A raw pointer keeps the
/// historical empty-length fallback; a scalar, enum, or arbitrary struct does
/// not.
pub fn len_operand_capable(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Array { .. }
        | TyKind::Str
        | TyKind::StaticStr
        | TyKind::CString
        | TyKind::Raw(_) => true,
        TyKind::Handle(name) => name == "String",
        TyKind::Struct(name, _) => name == "Array",
        _ => false,
    }
}

/// True when a nullable value reaches a context that cannot hold null.
///
/// A non-nullable concrete destination keeps the possible-null rule; a
/// nullable or still-open destination defers the judgment to its instance.
pub fn nullable_value_needs_narrowing(value: &Ty, context: &Ty) -> bool {
    value.nullable && context_requires_concrete(context)
}

/// True when a context cannot hold null and is concrete enough to judge.
fn context_requires_concrete(context: &Ty) -> bool {
    !context.nullable && !context.is_unknown() && !contains_param(context)
}

/// True when an integer value fits the scalar type's range.
///
/// `usize` and `isize` are treated as 32-bit, matching the primary m68k
/// target; the exact width only matters for a literal that nearly fills them.
pub fn int_fits(value: i128, scalar: ScalarType) -> bool {
    match scalar {
        ScalarType::I8 => (-128..=127).contains(&value),
        ScalarType::I16 => (-32768..=32767).contains(&value),
        ScalarType::I32 | ScalarType::Isize => (-2147483648..=2147483647).contains(&value),
        ScalarType::U8 => (0..=255).contains(&value),
        ScalarType::U16 => (0..=65535).contains(&value),
        ScalarType::U32 | ScalarType::Usize => (0..=4294967295).contains(&value),
        ScalarType::F32 | ScalarType::F64 | ScalarType::Bool => true,
    }
}
