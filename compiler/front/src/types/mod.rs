//! The semantic type universe.
//!
//! A [`Ty`] is the checked counterpart of an [`crate::ast::Type`]: the same
//! surface forms (scalars, views, raw pointers, handles, structs, enums,
//! arrays, function pointers, generic parameters) with an explicit nullability
//! flag. The [`ty`] submodule holds the types and every question a type answers
//! by its shape alone; the typing rules of the language are in [`rules`]; the
//! type table, which collects a whole program's
//! declarations, lives in the [`table`] submodule, and this module keeps the
//! helpers that read the table or a written expression.
//!
//! The implicit conversions are the ones the specification calls the "T1a"
//! widenings: same-signedness integer growth and `f32` to `f64`. Every other
//! conversion needs an explicit cast, and a cast the language does not allow is
//! reported by the checking stage.

use crate::ast::{Expr, ExprKind};

pub(crate) mod facts;
pub(crate) mod graph;
mod keys;
mod layout;
mod rules;
mod table;
pub(crate) mod ty;

pub(crate) use keys::{closure_key, type_component, type_key, view_element, view_type};
pub use layout::AbiLayout;
pub use table::{resolve_ty, resolve_ty_folded, resolve_ty_with, resolve_ty_with_alias, FuncSig, TypeParamSig, TypeTable, MAX_TYPE_BYTES};
pub(crate) use ty::contains_param;
pub use rules::{
    NullArmSettlement, accepts_bare_null, conditional_result, converts_view_pointer_member, implicit_conversion,
    int_fits, integer_scalar, len_operand_capable, null_arm_needs_report, nullable_value_needs_narrowing,
    scalar_cast_allowed, settle_null_arm, unify_numeric,
};
pub use ty::{
    ClosureTy, FuncParam, FuncTy, Ty, TyKind, contains_closure, element_param, index_element, instance_bindings,
    is_float_scalar, is_integer_scalar, is_null_shaped, is_signed_scalar, is_view, is_view_like, scalar_bits,
    scalar_name, substitute, substitute_instance, view_member_ty,
};

/// How a lambda captures one enclosing binding.
///
/// The capture decision follows the captured binding's type: a duplicable value
/// is copied into the environment, while a non-duplicable value is captured as
/// a read-only borrow so the owner is not moved. A written `[borrow x]` capture
/// is a writable borrow that the lambda may assign through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    /// A duplicable value is copied into the environment.
    Copy,
    /// A non-duplicable value is borrowed read-only.
    ReadOnlyBorrow,
    /// A `[borrow x]` capture the lambda may write through.
    WriteBorrow,
}

/// One binding a lambda captures, with the type and mode chosen for it.
///
/// The semantic stage records this list per lambda site so the ownership and
/// emission stages do not re-derive the capture decision from the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureInfo {
    /// The captured binding's name.
    pub name: String,
    /// The captured binding's checked type.
    pub ty: Ty,
    /// How the binding is captured.
    pub mode: CaptureMode,
}

/// The captured bindings of one lambda site.
///
/// The site id matches the [`ClosureTy`] of the same lambda, so a closure value
/// can be connected to its environment layout and lifted function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureSite {
    /// Stable lambda-site index.
    pub id: usize,
    /// Parameter types in order.
    pub params: Vec<Ty>,
    /// Return type.
    pub returns: Ty,
    /// The bindings captured by the lambda, in the order they are stored.
    pub captures: Vec<CaptureInfo>,
}

/// One step of a place's projection path from a binding root.
///
/// The ownership rules judge a moved place, not only its root: moving a
/// duplicable field out of a struct copies it, while moving an owning field is
/// a real move. A capture duty records the moved path so the per-instance
/// audit can substitute the root's type and project the same steps.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlacePathStep {
    /// A named struct field.
    Field(String),
    /// An array or slice element.
    Element,
}

/// The type of a place reached by following a projection path from `ty`.
///
/// A step that cannot be resolved — a member of a type this stage does not
/// model, or a field a struct does not declare — yields `Unknown`, matching
/// the checker's opaque-type convention: the caller leaves the judgment to the
/// per-instance audit or accepts the place rather than reporting on a guess.
pub fn project_place_path(ty: &Ty, steps: &[PlacePathStep], table: &TypeTable) -> Ty {
    let mut current = ty.clone();
    for step in steps {
        current = match step {
            PlacePathStep::Field(name) => project_field(&current, name, table),
            PlacePathStep::Element => project_element(&current),
        };
        if current.is_unknown() {
            break;
        }
    }
    current
}

/// The declared type of one field, with the struct's arguments substituted.
fn project_field(ty: &Ty, name: &str, table: &TypeTable) -> Ty {
    let TyKind::Struct(struct_name, args) = &ty.kind else {
        return Ty::unknown();
    };
    let Some(fields) = table.struct_fields(struct_name) else {
        return Ty::unknown();
    };
    let Some((_, field_ty)) = fields.iter().find(|(field, _)| field == name) else {
        return Ty::unknown();
    };
    let params = table.struct_type_params(struct_name).unwrap_or(&[]);
    substitute_instance(field_ty, params, args)
}

/// The element type of an array or slice, or `Unknown` for any other type.
fn project_element(ty: &Ty) -> Ty {
    ty.iterated_element()
}

/// The deepest type arguments an instance may have, in type levels.
///
/// Every type a program may write (64 levels, the parser's written-type
/// limit) can be instantiated, and generic recursion that wraps its argument
/// still gets 32 levels of growth before it is reported as recursive.
pub const MAX_INSTANCE_DEPTH: usize = crate::parse::MAX_TYPE_NESTING as usize + 32;

/// The most type nodes an instance's type arguments may hold together.
///
/// Types are trees, so recursion through `P<T, T>` doubles the arguments on
/// each round; this cap stops it long before memory runs out. The value is
/// far above anything the corpus, the examples, the benchmarks, or the
/// standard library instantiate.
pub const MAX_INSTANCE_TYPE_SIZE: usize = 1024;

/// The most function and struct instances one program may have.
pub const MAX_INSTANCES: usize = 4096;

/// Which instantiation bound a set of type arguments passes, if any:
/// `"depth"` when they are deeper than [`MAX_INSTANCE_DEPTH`], `"size"` when
/// they hold more than [`MAX_INSTANCE_TYPE_SIZE`] nodes together.
///
/// The walk stops as soon as a bound is passed, so testing a very large type
/// costs no more than the bounds themselves.
///
/// # Example
///
/// ```
/// use clc_front::types::{instance_over_cap, Ty};
/// assert_eq!(instance_over_cap(&[Ty::struct_with("W".to_owned(), vec![Ty::i32_ty()])]), None);
/// ```
pub fn instance_over_cap<'a>(args: impl IntoIterator<Item = &'a Ty>) -> Option<&'static str> {
    let mut nodes = 0usize;
    for arg in args {
        if let Err(bound) = bounded_measure(arg, 1, &mut nodes) {
            return Some(bound);
        }
    }
    None
}

/// Counts the nodes of `ty` into `nodes`, failing with the bound that is
/// passed; `level` is the type level `ty` sits at.
fn bounded_measure(ty: &Ty, level: usize, nodes: &mut usize) -> Result<(), &'static str> {
    if level > MAX_INSTANCE_DEPTH {
        return Err("depth");
    }
    *nodes += 1;
    if *nodes > MAX_INSTANCE_TYPE_SIZE {
        return Err("size");
    }
    let next = level + 1;
    match &ty.kind {
        TyKind::Struct(_, args) => args.iter().try_for_each(|arg| bounded_measure(arg, next, nodes)),
        TyKind::Array { element, .. } => bounded_measure(element, next, nodes),
        TyKind::Raw(inner) | TyKind::Box(inner) => bounded_measure(inner, next, nodes),
        TyKind::Func(signature) => {
            signature
                .params
                .iter()
                .try_for_each(|param| bounded_measure(&param.ty, next, nodes))?;
            bounded_measure(&signature.returns, next, nodes)
        }
        TyKind::Closure(closure) => {
            closure
                .params
                .iter()
                .try_for_each(|param| bounded_measure(param, next, nodes))?;
            bounded_measure(&closure.returns, next, nodes)
        }
        _ => Ok(()),
    }
}

/// The first rule a `Box<T>` node violates, if any.
///
/// The check follows the element through nested boxes, arrays, raw pointers,
/// function signatures, and struct fields after instance substitution. The
/// declaration-time check sees a written `Box<str>`; this checker also sees a
/// concrete `Box<str>` born from `Holder<str>` where `Holder<T>` stores a
/// `Box<T>`. Returns the registered code and its first line.
pub fn box_rule_violation(table: &TypeTable, ty: &Ty) -> Option<(&'static str, String)> {
    table.box_rule_violation(ty)
}

/// Reads the integer value of a decimal literal, including a negated one.
pub fn int_literal_value(expr: &Expr) -> Option<i128> {
    match &expr.kind {
        ExprKind::Int(value, _) => Some(*value as i128),
        ExprKind::Unary {
            op: crate::ops::UnaryOp::Neg,
            operand,
        } => match &operand.kind {
            ExprKind::Int(value, _) => Some(-(*value as i128)),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests;
