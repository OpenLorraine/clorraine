//! The facts the engine answers and the leaf rules of each.
//!
//! A fact is a monotone reachability question: "can some path from this type
//! reach a node of kind X?". Each fact keeps the exact rules of the type walk
//! it replaces: which nodes satisfy it on their own, which parts of a node it
//! follows, and what a type parameter answers when a concrete query meets
//! one. Two walks with different rules stay two facts.

use super::super::{Ty, TyKind};

/// A fact the engine answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum FactId {
    /// A value of the type owns something that cannot be copied: a handle, a
    /// `Box`, or a capturing closure, held directly, in a struct field after
    /// the instance's arguments are substituted, or in a fixed array. A
    /// slice is a view and owns nothing; a type parameter is treated as
    /// copyable. The type is duplicable exactly when this fact is false.
    OwnsMoveOnly,
    /// A value of the type holds an overlay struct (one declared with a
    /// `volatile` field): the struct itself, a struct field after
    /// substitution, an array element (fixed or slice), or a `Box` element.
    /// A `raw` pointer and a function type stop the walk.
    ReachesOverlay,
    /// The type contains a view whose origin is not static storage: `str`,
    /// `cstring`, or a slice, directly, through fixed arrays and `Box`
    /// elements, or as an element of the standard `Array`. Other structs are
    /// not entered: a struct with a view field is rejected at its
    /// declaration.
    NonStaticView,
    /// The type contains a capturing closure anywhere in its written term:
    /// array elements, `raw` pointees, `Box` elements, struct type
    /// arguments, and function signatures. Struct fields are not entered.
    ContainsClosure,
    /// Some `Box` reachable from the type has an element that is a
    /// non-static view, reaches an overlay, or contains a closure. The walk
    /// follows struct fields after substitution, array elements, `raw`
    /// pointees, function signatures, and `Box` elements.
    BoxRule,
}

/// Answers whether a struct name is an overlay type.
pub(crate) type IsOverlay<'a> = &'a dyn Fn(&str) -> bool;

impl FactId {
    /// Every fact, in the order their summaries are laid out.
    pub(crate) const ALL: [FactId; 5] = [
        FactId::OwnsMoveOnly,
        FactId::ReachesOverlay,
        FactId::NonStaticView,
        FactId::ContainsClosure,
        FactId::BoxRule,
    ];

    /// The number of facts.
    pub(crate) const COUNT: usize = Self::ALL.len();

    /// The fact's position in [`FactId::ALL`].
    pub(crate) fn index(self) -> usize {
        self as usize
    }

    /// What the fact answers for a type parameter or an unresolved type met
    /// by a concrete query: every walk the facts replace answered no there.
    pub(crate) fn opaque(self) -> bool {
        false
    }
}

/// How one node of a type term relates to a fact.
pub(crate) enum Step<'t> {
    /// The node satisfies the fact on its own.
    Holds,
    /// The node does not satisfy the fact, and nothing below it is followed.
    Stop,
    /// The node satisfies the fact when one of these parts satisfies the
    /// paired fact, in this order.
    Follow(Vec<(FactId, &'t Ty)>),
    /// A struct instance: it satisfies the fact through its declaration's
    /// fields with `args` substituted, or when one of `also` does.
    Struct {
        /// The declared name.
        name: &'t str,
        /// The instance's type arguments.
        args: &'t [Ty],
        /// Further parts the fact follows besides the fields, in order.
        also: Vec<(FactId, &'t Ty)>,
    },
    /// A type parameter, answered by the declaration's dependencies in a
    /// summary and by [`FactId::opaque`] in a concrete query.
    Param(&'t str),
}

/// The step of `fact` at the top node of `ty`.
///
/// The rules of each fact are the walk they replace, node for node; the
/// order of the parts is the order the walk visited them, which a witness
/// search follows. `is_overlay` names the overlay structs.
pub(crate) fn step<'t>(fact: FactId, ty: &'t Ty, is_overlay: IsOverlay<'_>) -> Step<'t> {
    match fact {
        FactId::OwnsMoveOnly => match &ty.kind {
            TyKind::Handle(_) | TyKind::Box(_) | TyKind::Closure(_) => Step::Holds,
            TyKind::Struct(name, args) => Step::Struct {
                name,
                args,
                also: Vec::new(),
            },
            // A slice copies a pointer and a length; a fixed array is owned
            // storage and owns what its element owns.
            TyKind::Array { element, .. } if !ty.is_slice() => Step::Follow(vec![(fact, element)]),
            TyKind::Param(name) => Step::Param(name),
            _ => Step::Stop,
        },
        FactId::ReachesOverlay => match &ty.kind {
            TyKind::Struct(name, _) if is_overlay(name) => Step::Holds,
            TyKind::Struct(name, args) => Step::Struct {
                name,
                args,
                also: Vec::new(),
            },
            TyKind::Array { element, .. } | TyKind::Box(element) => Step::Follow(vec![(fact, element)]),
            TyKind::Param(name) => Step::Param(name),
            _ => Step::Stop,
        },
        FactId::NonStaticView => {
            if ty.is_slice() {
                return Step::Holds;
            }
            match &ty.kind {
                TyKind::Str | TyKind::CString => Step::Holds,
                TyKind::Array { element, .. } | TyKind::Box(element) => Step::Follow(vec![(fact, element)]),
                TyKind::Struct(name, args) if name == "Array" => {
                    Step::Follow(args.iter().map(|arg| (fact, arg)).collect())
                }
                TyKind::Param(name) => Step::Param(name),
                _ => Step::Stop,
            }
        }
        FactId::ContainsClosure => match &ty.kind {
            TyKind::Closure(_) => Step::Holds,
            TyKind::Array { element, .. } | TyKind::Raw(element) | TyKind::Box(element) => {
                Step::Follow(vec![(fact, element)])
            }
            TyKind::Struct(_, args) => Step::Follow(args.iter().map(|arg| (fact, arg)).collect()),
            TyKind::Func(signature) => Step::Follow(
                signature
                    .params
                    .iter()
                    .map(|param| (fact, &param.ty))
                    .chain(std::iter::once((fact, signature.returns.as_ref())))
                    .collect(),
            ),
            TyKind::Param(name) => Step::Param(name),
            _ => Step::Stop,
        },
        FactId::BoxRule => match &ty.kind {
            // The element's own tests come before the `Box` rule inside it,
            // in the order the messages are chosen.
            TyKind::Box(element) => Step::Follow(vec![
                (FactId::NonStaticView, element),
                (FactId::ReachesOverlay, element),
                (FactId::ContainsClosure, element),
                (fact, element),
            ]),
            TyKind::Struct(name, args) => Step::Struct {
                name,
                args,
                also: Vec::new(),
            },
            TyKind::Array { element, .. } | TyKind::Raw(element) => Step::Follow(vec![(fact, element)]),
            TyKind::Func(signature) => Step::Follow(
                signature
                    .params
                    .iter()
                    .map(|param| (fact, &param.ty))
                    .chain(std::iter::once((fact, signature.returns.as_ref())))
                    .collect(),
            ),
            TyKind::Param(name) => Step::Param(name),
            _ => Step::Stop,
        },
    }
}
