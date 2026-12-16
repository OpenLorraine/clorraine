//! Coverage of release recipes against the concrete type declarations.
//!
//! A release is only as complete as its recipe. The owned children a value
//! of a type holds are derived here from the struct declarations, element
//! types and box contents, independently of how the plan built its recipes:
//! a handle recipe must call the deleter the handle's declaration names, a
//! struct recipe must release exactly the fields whose types own something,
//! in declaration order, a fixed or growable array its owning element, a
//! growable array also its buffer field, and a box its owning content, each
//! by a recipe of that child's own type. A
//! recipe reached again (a recursive type through a box or a growable array)
//! is checked once, and the rest of its siblings are still checked.

use std::collections::BTreeMap;

use crate::ir::actions::{Deleter, Recipe, RecipeId, RecipeKind};
use crate::own::program::DeleterRef;
use crate::types::{self, Ty, TyKind, TypeTable};

/// True when a value of the concrete type owns something a release frees.
/// A capturing closure is move-only but owns nothing: its environment lives
/// in the frame that made it.
pub(super) fn owns(types: &TypeTable, ty: &Ty) -> bool {
    !matches!(ty.kind, TyKind::Closure(_))
        && !ty.is_unknown()
        && !ty.is_param()
        && !ty.is_void()
        && !crate::borrow::is_view(ty)
        && !types.duplicable(ty)
}

/// True when two concrete types name the same storage, nullability aside: a
/// nullable value is released by the same recipe as its non-null form.
pub(super) fn same_type(one: &Ty, two: &Ty) -> bool {
    let strip = |ty: &Ty| Ty { kind: ty.kind.clone(), nullable: false };
    strip(one) == strip(two)
}

/// The memoized coverage verdict of every recipe of one plan.
pub(super) struct Coverage<'a> {
    recipes: &'a [Recipe],
    types: &'a TypeTable,
    /// The deleter each handle declaration names (`freedBy`), resolved.
    deleters: &'a BTreeMap<String, DeleterRef>,
    verdicts: Vec<Option<bool>>,
}

impl<'a> Coverage<'a> {
    /// Starts with no recipe checked.
    pub(super) fn new(recipes: &'a [Recipe], types: &'a TypeTable, deleters: &'a BTreeMap<String, DeleterRef>) -> Self {
        Self {
            recipes,
            types,
            deleters,
            verdicts: vec![None; recipes.len()],
        }
    }

    /// True when a handle recipe calls the deleter the handle's declaration
    /// names: `FreeString` for `String`, otherwise the resolved `freedBy`.
    fn declared_deleter(&self, handle: &str, deleter: &Deleter) -> bool {
        if handle == "String" {
            return *deleter == Deleter::Builtin("FreeString".to_owned());
        }
        match (self.deleters.get(handle), deleter) {
            (Some(declared), Deleter::Ffi { name }) => declared.ffi && declared.name == *name,
            (Some(declared), Deleter::Native { module, name }) => {
                !declared.ffi && declared.module == *module && declared.name == *name
            }
            _ => false,
        }
    }

    /// The recipe with this id, when the plan has one.
    pub(super) fn recipe(&self, id: RecipeId) -> Option<&'a Recipe> {
        self.recipes.get(id.index() as usize)
    }

    /// True when the recipe releases every owned child of its type, and so
    /// does every recipe it reaches. The walk is iterative, so a chain of
    /// nested types of any length needs no stack of its own; a recipe reached
    /// again (a recursive type through a box or a growable array) is checked
    /// once.
    pub(super) fn covers(&mut self, id: RecipeId) -> bool {
        if let Some(verdict) = self.verdicts.get(id.index() as usize).copied().flatten() {
            return verdict;
        }
        let mut seen = std::collections::BTreeSet::from([id]);
        let mut pending = vec![id];
        let mut covered = true;
        while let Some(next) = pending.pop() {
            match self.verdicts.get(next.index() as usize).copied().flatten() {
                Some(true) => continue,
                Some(false) => {
                    covered = false;
                    break;
                }
                None => {}
            }
            match self.local(next) {
                Some(children) => {
                    for child in children {
                        if seen.insert(child) {
                            pending.push(child);
                        }
                    }
                }
                None => {
                    covered = false;
                    break;
                }
            }
        }
        if covered {
            // Everything the walk reached is covered as well.
            for reached in seen {
                if let Some(slot) = self.verdicts.get_mut(reached.index() as usize) {
                    *slot = Some(true);
                }
            }
        } else if let Some(slot) = self.verdicts.get_mut(id.index() as usize) {
            *slot = Some(false);
        }
        covered
    }

    /// The child recipes of one recipe when its own work releases exactly
    /// the owned children of its type, each by a recipe of that child's
    /// type; `None` otherwise.
    fn local(&self, id: RecipeId) -> Option<Vec<RecipeId>> {
        let recipe = self.recipes.get(id.index() as usize)?;
        let ty = &recipe.ty;
        if !owns(self.types, ty) {
            return None;
        }
        let mut children = Vec::new();
        let mut child = |ty: &Ty, recipe: Option<RecipeId>| -> bool {
            match recipe {
                None => !owns(self.types, ty),
                Some(found) => {
                    let ok = owns(self.types, ty)
                        && self.recipes.get(found.index() as usize).is_some_and(|child| same_type(&child.ty, ty));
                    children.push(found);
                    ok
                }
            }
        };
        let ok = match &recipe.kind {
            RecipeKind::Handle { deleter } => {
                matches!(&ty.kind, TyKind::Handle(handle) if self.declared_deleter(handle, deleter))
            }
            RecipeKind::Box { element } => match &ty.kind {
                TyKind::Box(inner) => child(inner, *element),
                _ => false,
            },
            // The elements, then the buffer field that holds them.
            RecipeKind::Growable { element, buffer, .. } => match &ty.kind {
                TyKind::Struct(name, args) if name == "Array" && args.len() == 1 => {
                    let data = self
                        .types
                        .struct_fields(name)
                        .and_then(|fields| fields.iter().find(|(field, _)| field == "data"))
                        .map(|(_, declared)| declared.clone());
                    child(&args[0], *element) && data.is_some_and(|data| child(&data, Some(*buffer)))
                }
                _ => false,
            },
            RecipeKind::FixedArray { extents, element, .. } => match &ty.kind {
                TyKind::Array { element: inner, extents: declared } => {
                    declared.len() == extents.len()
                        && declared.iter().zip(extents).all(|(declared, extent)| *declared == Some(*extent))
                        && child(inner, Some(*element))
                }
                _ => false,
            },
            RecipeKind::Struct { fields, .. } => {
                let TyKind::Struct(name, args) = &ty.kind else {
                    return None;
                };
                let params = self.types.struct_type_params(name).unwrap_or(&[]);
                let declared: Vec<(&String, Ty)> = self
                    .types
                    .struct_fields(name)
                    .unwrap_or(&[])
                    .iter()
                    .map(|(field, declared)| (field, types::substitute_instance(declared, params, args)))
                    .filter(|(_, field_ty)| owns(self.types, field_ty))
                    .collect();
                declared.len() == fields.len()
                    && declared
                        .iter()
                        .zip(fields)
                        .all(|((want, field_ty), (got, id))| *want == got && child(field_ty, Some(*id)))
            }
        };
        ok.then_some(children)
    }
}
