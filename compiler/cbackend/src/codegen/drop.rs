//! Release emission for owned values.
//!
//! A release spells the recipe the plan built for the released value's type:
//! a handle through the deleter the recipe names, then emptied; a box through
//! its generated box helper; a struct through the owned fields its recipe
//! lists, in declaration order; a fixed array element by element, one extent
//! per level; a growable array through its elements and then its buffer. A
//! type the plan releases through a generated helper is released by a call
//! of that helper, and the helper's body spells the same recipe inline. A
//! release always leaves its place empty, so a place released twice does not
//! release its value twice.
//!
//! The plan decides where a release runs and which types have helpers; this
//! module only spells what it planned.

use clc_front::backend::ir::{Deleter, HelperFamily, Place, RecipeId, RecipeKind, RecipeView};
use clc_front::backend::types::{type_key, Ty, TyKind};

use super::ctree::expr::{BinaryToken, CExpr};
use super::ctree::ident::{CIdent, CTypeName, Helper};
use super::ctree::stmt::CStmt;
use super::ctree::ty::{CDeclarator, CType};
use super::render::{address_of, runtime_call};
use super::types::value_type;
use super::Emitter;

impl<'a> Emitter<'a> {
    /// Emits a null-safe release of a place with the recipe its planned
    /// operation names.
    ///
    /// The release empties the place it releases, so a place that is released
    /// twice does not release its value twice. That invariant matters most for
    /// a local in a loop body, whose per-iteration cleanup runs on each pass.
    pub(super) fn emit_place_release(&mut self, place: &Place, recipe: RecipeId) {
        let target = self.place(place);
        let ty = self.resolved_place_ty(place);
        self.emit_typed_release(&target, recipe, &ty);
    }

    /// Emits the release `recipe` of `target`, which holds a value of `ty`:
    /// the outermost release of a value, whose recipe a planned operation or
    /// record names.
    pub(super) fn emit_typed_release(&mut self, target: &CExpr, recipe: RecipeId, ty: &Ty) {
        debug_assert!(self.releases_type(recipe, ty), "the release of {target} names the recipe of its value's type");
        self.emit_release(target, recipe);
    }

    /// Emits the release of `target` with the recipe a planned operation of
    /// the store or statement being written names. The stores the shared
    /// store core writes for a module initializer have no operations of their
    /// own; there the release takes a recipe the initializer's plan records
    /// for the value being stored.
    pub(super) fn emit_planned_release(&mut self, target: &CExpr, recipe: Option<RecipeId>, ty: &Ty) {
        match recipe {
            Some(recipe) => self.emit_typed_release(target, recipe, ty),
            None => {
                debug_assert!(self.body_plan.is_none(), "a release in a body names its planned recipe");
            }
        }
    }

    /// Emits the release of a place where the statement being written plans
    /// one, with the recipe that release names.
    pub(super) fn emit_planned_place_release(&mut self, place: &Place) {
        let ty = self.resolved_place_ty(place);
        if let Some(recipe) = self.planned_release_recipe(|target| matches!(target, clc_front::backend::ir::Target::Place(released) if released == place), &ty) {
            self.emit_place_release(place, recipe);
        }
    }

    /// The recipe a planned release of the store or statement being written
    /// names for the storage `target` holding a value of `ty`: a site that
    /// releases several values names one recipe for each.
    pub(super) fn planned_release_recipe(&self, target: impl Fn(&clc_front::backend::ir::Target) -> bool, ty: &Ty) -> Option<RecipeId> {
        let ops = self.store_ops.or_else(|| self.statement_plan())?;
        ops.iter().find_map(|op| match op {
            clc_front::backend::ir::Operation::Release { target: released, recipe } if target(released) && self.releases_type(*recipe, ty) => Some(*recipe),
            _ => None,
        })
    }

    /// The recipe the planned release of the old value of a fixed-array
    /// store's target names: a release of the target, or, for a row of an
    /// array staged before its store, a release of the staging slot that no
    /// save of the same operations filled.
    pub(super) fn planned_array_release_recipe(&self, ty: &Ty) -> Option<RecipeId> {
        use clc_front::backend::ir::{Operation, Target};
        self.planned_release_recipe(|target| matches!(target, Target::Place(_) | Target::Pointee(_) | Target::Saved(_)), ty).or_else(|| {
            let ops = self.store_ops.or_else(|| self.statement_plan())?;
            ops.iter().find_map(|op| match op {
                Operation::ReleaseSaved { slot, recipe }
                    if !ops.iter().any(|other| matches!(other, Operation::SaveOld { slot: saved, .. } if saved == slot))
                        && self.releases_type(*recipe, ty) =>
                {
                    Some(*recipe)
                }
                _ => None,
            })
        })
    }

    /// The recipe the planned release of a save of the store or statement
    /// being written names for a saved value of `ty`.
    pub(super) fn planned_save_recipe(&self, ty: &Ty) -> Option<RecipeId> {
        let ops = self.store_ops.or_else(|| self.statement_plan())?;
        ops.iter().find_map(|op| match op {
            clc_front::backend::ir::Operation::ReleaseSaved { recipe, .. } if self.releases_type(*recipe, ty) => Some(*recipe),
            _ => None,
        })
    }

    /// The recipe the planned release of the save of an owned conditional
    /// store names, found at the conditional's own site from its arm
    /// `then_value`.
    pub(super) fn conditional_save_recipe(&self, then_value: &clc_front::backend::ir::Value, ty: &Ty) -> Option<RecipeId> {
        let plan = self.body_plan?;
        let mut site = self.sites.site(then_value)?.clone();
        site.path.pop()?;
        plan.part(&site).into_iter().chain(plan.operations(&site)).flatten().find_map(|op| match op {
            clc_front::backend::ir::Operation::ReleaseSaved { recipe, .. } if self.releases_type(*recipe, ty) => Some(*recipe),
            _ => None,
        })
    }

    /// True when the planned recipe `recipe` releases a value of `ty`.
    pub(super) fn releases_type(&self, recipe: RecipeId, ty: &Ty) -> bool {
        let plain = |ty: &Ty| Ty { kind: ty.kind.clone(), nullable: false };
        plain(self.recipe(recipe).ty()) == plain(&self.substitute(ty))
    }

    /// The recipe `id` of the plan.
    pub(super) fn recipe(&self, id: RecipeId) -> RecipeView<'a> {
        self.action.expect("a release spells a planned recipe").recipe(id)
    }

    /// Emits the release `id` of `target`.
    pub(super) fn emit_release(&mut self, target: &CExpr, id: RecipeId) {
        let recipe = self.recipe(id);
        if let Some(call) = helper_call(target, recipe) {
            self.statement(CStmt::expression(4, call));
            return;
        }
        match recipe.kind() {
            RecipeKind::Handle { deleter } => {
                let deleter = self.deleter_symbol(deleter);
                self.emit_released_and_emptied(target, deleter);
            }
            // A box releases its pointee recursively through the generated
            // helper, then frees the block and empties the place.
            RecipeKind::Box { .. } => self.emit_released_and_emptied(target, box_helper(recipe)),
            RecipeKind::FixedArray { extents, element, .. } => self.emit_fixed_array_release(target, *element, extents),
            RecipeKind::Growable { element: Some(element), buffer, .. } => {
                self.emit_growable_array_release(target, *element, *buffer);
            }
            // A growable array whose elements need no release frees its
            // buffer field like any owned field.
            RecipeKind::Growable { element: None, buffer, .. } => {
                self.emit_release(&select(target, "data"), *buffer);
            }
            RecipeKind::Struct { fields, .. } => self.emit_struct_fields_release(target, fields),
        }
    }

    /// Emits `if (target) { release(target); }` and empties the target.
    fn emit_released_and_emptied(&mut self, target: &CExpr, release: CIdent) {
        let call = CExpr::call(CExpr::name(release), vec![target.clone()]);
        self.statement(CStmt::inline_branch(4, target.clone(), vec![CStmt::expression(0, call)]));
        self.assign(4, target.clone(), self.null_constant());
    }

    /// Emits the release of each owned field a struct recipe lists, in
    /// declaration order.
    fn emit_struct_fields_release(&mut self, target: &CExpr, fields: &[(String, RecipeId)]) {
        for (field, recipe) in fields {
            self.emit_release(&select(target, field), *recipe);
        }
    }

    /// Emits the release of a fixed array one extent per level.
    ///
    /// The C declaration keeps every extent (`ClString grid[2][2]`), so each
    /// level indexes one dimension; a flattened index would name a row, not an
    /// element. The element is released at the deepest level.
    fn emit_fixed_array_release(&mut self, target: &CExpr, element: RecipeId, extents: &[usize]) {
        match extents.split_first() {
            None => self.emit_release(target, element),
            Some((head, tail)) => {
                for index in 0..*head {
                    self.emit_fixed_array_release(&element_of(target, index), element, tail);
                }
            }
        }
    }

    /// Emits the release of a growable `Array<T>`: its elements through the
    /// buffer, then the buffer itself.
    ///
    /// The buffer pointer is read once and the `data` guard makes an already
    /// released array a no-op, so a second release never reads a freed
    /// buffer. The loop locals are unique, so a user local of the same name is
    /// not shadowed.
    fn emit_growable_array_release(&mut self, target: &CExpr, element: RecipeId, buffer: RecipeId) {
        let field = |name| CExpr::member(target.clone(), CIdent::runtime(name));
        let elements_ty = CType::attached_pointer(value_type(self.recipe(element).ty(), self.types));
        let elements = self.unique_local("__cl_elems");
        let index = self.unique_local("__cl_i");
        let body = self.nested(|emitter| {
            let first = CExpr::cast(elements_ty.clone(), runtime_call("cl_buffer_ptr", vec![field("data")]));
            emitter.statement(CStmt::declaration(8, CDeclarator::named(elements_ty, elements.clone()), Some(first)));
            let usize_ty = CType::name(CTypeName::builtin("usize"));
            emitter.statement(CStmt::declaration(8, CDeclarator::named(usize_ty, index.clone()), Some(CExpr::integer(0))));
            let each = emitter.nested(|emitter| {
                emitter.emit_release(&CExpr::index(CExpr::named(&elements), CExpr::named(&index)), element);
                let next = CExpr::binary(BinaryToken::Add, CExpr::named(&index), CExpr::integer(1));
                emitter.assign(12, CExpr::named(&index), next);
            });
            let more = CExpr::binary(BinaryToken::Less, CExpr::named(&index), field("count"));
            emitter.statement(CStmt::while_loop(8, more, each));
            emitter.emit_release(&field("data"), buffer);
            emitter.assign(8, field("count"), CExpr::integer(0));
        });
        self.statement(CStmt::branch(4, field("data"), body, None));
    }

    /// The struct and fixed-array types the plan releases through a helper,
    /// each with its type key and the recipe its helper body spells.
    pub(super) fn planned_drop_helpers(&self) -> (Vec<(String, RecipeId)>, Vec<(String, RecipeId)>) {
        let Some(plan) = self.action else {
            return (Vec::new(), Vec::new());
        };
        let mut structs = Vec::new();
        let mut arrays = Vec::new();
        for helper in plan.helpers() {
            let entry = (helper.key().to_owned(), helper.recipe());
            match helper.family() {
                HelperFamily::Struct => structs.push(entry),
                HelperFamily::Array => arrays.push(entry),
            }
        }
        (structs, arrays)
    }

    /// The type a planned recipe releases.
    pub(super) fn recipe_type(&self, recipe: RecipeId) -> &'a Ty {
        self.recipe(recipe).ty()
    }

    /// Writes the body of a struct helper: its owned fields, released inline
    /// from `target`.
    pub(super) fn emit_struct_helper_body(&mut self, target: &CExpr, recipe: RecipeId) {
        if let RecipeKind::Struct { fields, .. } = self.recipe(recipe).kind() {
            self.emit_struct_fields_release(target, fields);
        }
    }

    /// The element recipe and the extents of a fixed-array helper's recipe.
    pub(super) fn array_helper_parts(&self, recipe: RecipeId) -> Option<(RecipeId, &'a [usize])> {
        match self.recipe(recipe).kind() {
            RecipeKind::FixedArray { extents, element, .. } => Some((*element, extents.as_slice())),
            _ => None,
        }
    }

    /// The C symbol of a deleter.
    ///
    /// The identity was resolved once in the handle's declaring module, so an
    /// ordinary function mangles its own module and an `ffi` function keeps
    /// its C name. A dotted written name is never passed to either spelling.
    pub(super) fn deleter_symbol(&self, deleter: &Deleter) -> CIdent {
        match deleter {
            Deleter::Builtin(name) | Deleter::Ffi { name } => CIdent::ffi(name),
            Deleter::Native { module, name } => self.user_symbol(module, name),
        }
    }
}

/// The field `name` of `target`.
pub(super) fn select(target: &CExpr, name: &str) -> CExpr {
    CExpr::member(target.clone().suffixable(), CIdent::member(name))
}

/// The element `index` of the array `target`.
pub(super) fn element_of(target: &CExpr, index: usize) -> CExpr {
    CExpr::index(target.clone().suffixable(), CExpr::integer(index as i128))
}

/// The call that releases the value in `target` through its recipe's helper,
/// when the plan gives it one.
///
/// A struct helper takes the struct's address. An array helper takes the
/// array itself, which converts to a pointer to its first element (or row)
/// whether it is an array object or an array parameter the C declaration has
/// already turned into a pointer. Every helper returns 0, so the call is also
/// a complete operand of a comma expression.
pub(super) fn helper_call(target: &CExpr, recipe: RecipeView<'_>) -> Option<CExpr> {
    let helper = recipe.helper()?;
    let (symbol, argument) = match helper.family() {
        HelperFamily::Array => (Helper::DropArray(helper.key()), target.clone()),
        HelperFamily::Struct => (Helper::DropStruct(helper.key()), address_of(target.clone())),
    };
    Some(CExpr::call(CExpr::name(CIdent::helper(symbol)), vec![argument]))
}

/// The box helper that releases a box recipe's pointee.
pub(super) fn box_helper(recipe: RecipeView<'_>) -> CIdent {
    let key = match &recipe.ty().kind {
        TyKind::Box(inner) => type_key(inner),
        _ => type_key(recipe.ty()),
    };
    CIdent::helper(Helper::BoxDrop(&key))
}
