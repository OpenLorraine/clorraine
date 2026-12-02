//! The type walks the engine replaced, kept for tests that compare the old
//! answers with the new ones.
//!
//! Each walk is the old code, made a free function over the table. Where the
//! old walk stopped at its depth cutoff, where it runs out of a step budget,
//! or where it meets an instance past the instance bounds, it answers `None`,
//! so a comparison only looks at answers the old walk finished. The bounds
//! check matters for memory, not time: substituting a doubling argument
//! (`D<P<T, T>>`) builds a term twice as large at every level, and the old
//! walk would build terms of 2^32 nodes before its cutoff. The walks are not
//! used by the compiler.

use std::collections::HashMap;

use super::super::{instance_over_cap, substitute_instance, Ty, TyKind, TypeTable};

/// How many steps one reference query may take before it gives up.
const STEP_BUDGET: usize = 100_000;

/// The old depth cutoff of the struct walks.
const CUTOFF: usize = 32;

/// The old duplicability walk: `None` past its cutoff or its step budget.
pub(crate) fn duplicable(table: &TypeTable, ty: &Ty) -> Option<bool> {
    let mut steps = 0usize;
    duplicable_at(table, ty, 0, &mut steps)
}

/// Worker for [`duplicable`].
fn duplicable_at(table: &TypeTable, ty: &Ty, depth: usize, steps: &mut usize) -> Option<bool> {
    *steps += 1;
    if depth > CUTOFF || *steps > STEP_BUDGET {
        return None;
    }
    match &ty.kind {
        TyKind::Handle(_) | TyKind::Box(_) | TyKind::Closure(_) => Some(false),
        TyKind::Struct(name, args) => {
            if instance_over_cap(args).is_some() {
                return None;
            }
            let Some(fields) = table.struct_fields(name) else {
                return Some(true);
            };
            let params = table.struct_type_params(name).unwrap_or(&[]);
            for (_, field) in fields {
                if !duplicable_at(table, &substitute_instance(field, params, args), depth + 1, steps)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        TyKind::Array { element, .. } => {
            if ty.is_slice() {
                Some(true)
            } else {
                duplicable_at(table, element, depth + 1, steps)
            }
        }
        _ => Some(true),
    }
}

/// What the old by-value walk found about a field's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Embedding {
    /// The type does not embed the struct by value.
    None,
    /// The type embeds the struct by value.
    ByValue,
    /// Substituting the fields built an instance past the instance bounds.
    TooLarge,
}

/// The old by-value walk from a field type toward `target`: `None` past its
/// cutoff or its step budget (the old walk answered "not embedded" there).
pub(crate) fn embeds_by_value(table: &TypeTable, ty: &Ty, target: &str) -> Option<Embedding> {
    let mut steps = 0usize;
    embeds_at(table, ty, target, 0, &mut HashMap::new(), &mut steps)
}

/// Worker for [`embeds_by_value`], with the old per-field memo.
fn embeds_at(
    table: &TypeTable,
    ty: &Ty,
    target: &str,
    depth: usize,
    memo: &mut HashMap<(Ty, usize), Option<Embedding>>,
    steps: &mut usize,
) -> Option<Embedding> {
    *steps += 1;
    if depth > CUTOFF || *steps > STEP_BUDGET {
        return None;
    }
    match &ty.kind {
        TyKind::Struct(name, args) => {
            if name == target {
                return Some(Embedding::ByValue);
            }
            if instance_over_cap(args).is_some() {
                return Some(Embedding::TooLarge);
            }
            let key = (ty.clone(), depth);
            if let Some(&answer) = memo.get(&key) {
                return answer;
            }
            let Some(fields) = table.struct_fields(name) else {
                return Some(Embedding::None);
            };
            let params = table.struct_type_params(name).unwrap_or(&[]);
            let mut answer = Some(Embedding::None);
            for (_, field) in fields {
                match embeds_at(table, &substitute_instance(field, params, args), target, depth + 1, memo, steps) {
                    Some(Embedding::None) => {}
                    found => {
                        answer = found;
                        break;
                    }
                }
            }
            memo.insert(key, answer);
            answer
        }
        TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
            embeds_at(table, element, target, depth + 1, memo, steps)
        }
        _ => Some(Embedding::None),
    }
}

/// The old overlay walk: the first overlay struct a value of `ty` holds, or
/// `Some(None)` for none; `None` past its cutoff, its step budget, or the
/// instance bounds.
pub(crate) fn overlay_reached(table: &TypeTable, ty: &Ty) -> Option<Option<String>> {
    let mut steps = 0usize;
    overlay_at(table, ty, 0, &mut steps)
}

/// Worker for [`overlay_reached`].
fn overlay_at(table: &TypeTable, ty: &Ty, depth: usize, steps: &mut usize) -> Option<Option<String>> {
    *steps += 1;
    if depth > CUTOFF || *steps > STEP_BUDGET {
        return None;
    }
    match &ty.kind {
        TyKind::Raw(_) => Some(None),
        TyKind::Box(inner) => overlay_at(table, inner, depth + 1, steps),
        TyKind::Array { element, .. } => overlay_at(table, element, depth + 1, steps),
        TyKind::Struct(name, args) => {
            if table.is_overlay(name) {
                return Some(Some(name.clone()));
            }
            if instance_over_cap(args).is_some() {
                return None;
            }
            let params = table.struct_type_params(name).unwrap_or(&[]);
            for (_, field) in table.struct_fields(name).unwrap_or(&[]) {
                if let Some(found) = overlay_at(table, &substitute_instance(field, params, args), depth + 1, steps)? {
                    return Some(Some(found));
                }
            }
            Some(None)
        }
        _ => Some(None),
    }
}

/// The old view test of a `Box` element: a slice, `str`, or `cstring`,
/// through fixed arrays, `Box` elements, and the standard `Array`'s
/// argument.
fn non_static_view(ty: &Ty) -> bool {
    if ty.is_slice() {
        return true;
    }
    match &ty.kind {
        TyKind::Str | TyKind::CString => true,
        TyKind::StaticStr => false,
        TyKind::Array { element, .. } | TyKind::Box(element) => non_static_view(element),
        TyKind::Struct(name, args) if name == "Array" => args.iter().any(non_static_view),
        _ => false,
    }
}

/// The old `Box` rule walk: the first violation's code and first line, or
/// `Some(None)` for none; `None` past its cutoff, its step budget, or the
/// instance bounds.
pub(crate) fn box_rule_violation(table: &TypeTable, ty: &Ty) -> Option<Option<(&'static str, String)>> {
    let mut steps = 0usize;
    box_rule_at(table, ty, 0, &mut steps)
}

/// Worker for [`box_rule_violation`].
fn box_rule_at(table: &TypeTable, ty: &Ty, depth: usize, steps: &mut usize) -> Option<Option<(&'static str, String)>> {
    *steps += 1;
    if depth > CUTOFF || *steps > STEP_BUDGET {
        return None;
    }
    match &ty.kind {
        TyKind::Box(inner) => {
            if non_static_view(inner) {
                return Some(Some(("E10227", "view-typed box element is not allowed".to_owned())));
            }
            if let Some(name) = overlay_reached(table, inner)? {
                return Some(Some(("E10207", format!("overlay type '{name}' cannot be used by value"))));
            }
            if inner.contains_closure() {
                return Some(Some((
                    "E10306",
                    format!("'Box<{}>' cannot be instantiated with an ephemeral type argument", inner.display()),
                )));
            }
            box_rule_at(table, inner, depth + 1, steps)
        }
        TyKind::Struct(name, args) => {
            if instance_over_cap(args).is_some() {
                return None;
            }
            let params = table.struct_type_params(name).unwrap_or(&[]);
            for (_, field) in table.struct_fields(name).unwrap_or(&[]) {
                if let Some(found) = box_rule_at(table, &substitute_instance(field, params, args), depth + 1, steps)? {
                    return Some(Some(found));
                }
            }
            Some(None)
        }
        TyKind::Array { element, .. } | TyKind::Raw(element) => box_rule_at(table, element, depth + 1, steps),
        TyKind::Func(signature) => {
            for param in &signature.params {
                if let Some(found) = box_rule_at(table, &param.ty, depth + 1, steps)? {
                    return Some(Some(found));
                }
            }
            box_rule_at(table, &signature.returns, depth + 1, steps)
        }
        _ => Some(None),
    }
}

/// Which of the ownership stage's old walks a reference query runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnerWalk {
    /// `borrow::is_lend_capable`: cutoff 32, cautious `true`.
    LendCapable,
    /// `borrow::can_hold_view`: cutoff 32, cautious `true`.
    CanHoldView,
    /// `borrow::can_hold_pointer`: cutoff 32, cautious `true`.
    CanHoldPointer,
    /// `FunctionChecker::holds_raw_pointer`: cutoff 8, cautious `true`.
    HoldsRawPointer,
    /// `FunctionChecker::may_carry_view`: no cutoff.
    MayCarryView,
    /// `FunctionChecker::has_owned_viewable_storage`: no cutoff.
    OwnedViewableStorage,
    /// `FunctionChecker::may_view_from_storage`: no cutoff.
    ViewFromStorage,
}

/// The old ownership-stage walk `walk` for `ty`: `None` where it stopped at
/// its cutoff (whose cautious answer the facts replace with the exact one),
/// past its step budget, or at an instance past the instance bounds.
pub(crate) fn owner_walk(table: &TypeTable, walk: OwnerWalk, ty: &Ty) -> Option<bool> {
    let mut steps = 0usize;
    owner_walk_at(table, walk, ty, 0, &mut steps)
}

/// The substituted fields of a struct instance, as the old walks' `fields`
/// closures gave them.
fn instance_fields(table: &TypeTable, ty: &Ty) -> Vec<Ty> {
    let TyKind::Struct(name, args) = &ty.kind else {
        return Vec::new();
    };
    let params = table.struct_type_params(name).unwrap_or(&[]);
    table
        .struct_fields(name)
        .unwrap_or(&[])
        .iter()
        .map(|(_, field)| substitute_instance(field, params, args))
        .collect()
}

/// Worker for [`owner_walk`].
fn owner_walk_at(table: &TypeTable, walk: OwnerWalk, ty: &Ty, depth: usize, steps: &mut usize) -> Option<bool> {
    *steps += 1;
    let cutoff = match walk {
        OwnerWalk::LendCapable | OwnerWalk::CanHoldView | OwnerWalk::CanHoldPointer => Some(CUTOFF),
        OwnerWalk::HoldsRawPointer => Some(8),
        _ => None,
    };
    if cutoff.is_some_and(|cutoff| depth > cutoff) || *steps > STEP_BUDGET {
        return None;
    }
    if let TyKind::Struct(_, args) = &ty.kind {
        if instance_over_cap(args).is_some() {
            return None;
        }
    }
    let any = |parts: &mut dyn Iterator<Item = Ty>, steps: &mut usize| -> Option<bool> {
        let mut answer = false;
        for part in parts {
            if owner_walk_at(table, walk, &part, depth + 1, steps)? {
                answer = true;
                break;
            }
        }
        Some(answer)
    };
    let args_then_fields = |steps: &mut usize| -> Option<bool> {
        let TyKind::Struct(_, args) = &ty.kind else {
            return Some(false);
        };
        let mut parts = args.iter().cloned().chain(instance_fields(table, ty));
        any(&mut parts, steps)
    };
    let fields = |steps: &mut usize| -> Option<bool> { any(&mut instance_fields(table, ty).into_iter(), steps) };
    match walk {
        OwnerWalk::LendCapable => match &ty.kind {
            TyKind::Str
            | TyKind::StaticStr
            | TyKind::CString
            | TyKind::Raw(_)
            | TyKind::Handle(_)
            | TyKind::Box(_)
            | TyKind::Param(_)
            | TyKind::Unknown => Some(true),
            TyKind::Array { element, .. } => {
                if ty.is_slice() {
                    Some(true)
                } else {
                    owner_walk_at(table, walk, element, depth + 1, steps)
                }
            }
            TyKind::Struct(..) => args_then_fields(steps),
            _ => Some(false),
        },
        OwnerWalk::CanHoldView => {
            if crate::borrow::is_view_like(ty) {
                return Some(true);
            }
            match &ty.kind {
                TyKind::Param(_) | TyKind::Unknown => Some(true),
                TyKind::Array { element, .. } | TyKind::Box(element) => owner_walk_at(table, walk, element, depth + 1, steps),
                TyKind::Struct(..) => args_then_fields(steps),
                _ => Some(false),
            }
        }
        OwnerWalk::CanHoldPointer | OwnerWalk::HoldsRawPointer => match &ty.kind {
            TyKind::Raw(_) | TyKind::Param(_) | TyKind::Unknown => Some(true),
            TyKind::Array { element, .. } | TyKind::Box(element) => owner_walk_at(table, walk, element, depth + 1, steps),
            TyKind::Struct(..) => args_then_fields(steps),
            _ => Some(false),
        },
        OwnerWalk::MayCarryView => {
            if crate::borrow::is_view_like(ty) {
                return Some(true);
            }
            match &ty.kind {
                TyKind::Struct(..) => fields(steps),
                TyKind::Array { element, .. } => owner_walk_at(table, walk, element, depth + 1, steps),
                _ => Some(false),
            }
        }
        OwnerWalk::OwnedViewableStorage => match &ty.kind {
            TyKind::Handle(_) | TyKind::Raw(_) => Some(true),
            TyKind::Struct(..) => fields(steps),
            TyKind::Array { element, .. } => owner_walk_at(table, walk, element, depth + 1, steps),
            _ => Some(false),
        },
        OwnerWalk::ViewFromStorage => match &ty.kind {
            TyKind::Str | TyKind::CString | TyKind::StaticStr | TyKind::Handle(_) | TyKind::Raw(_) => Some(true),
            TyKind::Struct(..) => fields(steps),
            TyKind::Array { element, .. } => owner_walk_at(table, walk, element, depth + 1, steps),
            _ => Some(false),
        },
    }
}
