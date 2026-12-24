//! Wrappers over emitter internals for the `clc` crate's tests.
//!
//! Tests that drive the front-end pipeline, or build the IR by hand, live in
//! the `clc` crate. They reach the emitter only through these functions, which
//! take the emitter's input and return plain data, so no emitter type or method
//! crosses the crate.

use clc_ir::decls::Program;
use clc_ir::diag::Diagnostics;
use clc_ir::plan::{ParameterForms, RecipeId, RecipeKind};
use clc_ir::profile::Profile;
use clc_ir::types::Ty;

use super::ctree::expr::CExpr;
use super::ctree::ident::CIdent;
use super::ctree::print;
use super::ctree::ty::CDeclarator;
use super::Emitter;

/// The C type of `ty`.
pub fn c_type(ty: &Ty) -> String {
    print::ty(&super::types::value_type(ty, UNPLANNED), "a type")
}

/// The C declaration of `name` with type `ty`; an empty name gives the
/// unnamed type.
pub fn declarator(ty: &Ty, name: &str) -> String {
    let ctype = super::types::declared_type(ty, UNPLANNED);
    let declared = match name {
        "" => CDeclarator::unnamed(ctype),
        name => CDeclarator::named(ctype, CIdent::generated(name, |_| false)),
    };
    print::declarator(&declared, "a type")
}

/// The forms of a program that lends no struct in place: these helpers spell
/// types outside a planned program.
static NO_FORMS: ParameterForms = ParameterForms::new();

/// The spelling context outside a planned program.
const UNPLANNED: super::types::Spelling<'static> = super::types::Spelling { forms: &NO_FORMS };

/// The expression form of the planned release `recipe` for a value held in
/// `place`, for each queried recipe; `None` where the recipe has none or no
/// recipe is given.
pub fn drop_expr_texts(
    program: Program<'_>,
    profile: Profile,
    diagnostics: &mut Diagnostics,
    place: &str,
    recipes: &[Option<RecipeId>],
) -> Vec<Option<String>> {
    let emitter = Emitter::new(program, profile, diagnostics);
    let target = CExpr::name(CIdent::generated(place, |_| false));
    recipes.iter().map(|recipe| emitter.release_expr(&target, (*recipe)?).map(|release| print::expr(&release, place))).collect()
}

/// The keys of the struct and fixed-array release helpers the plan names.
pub fn planned_drop_helpers(program: Program<'_>, profile: Profile, diagnostics: &mut Diagnostics) -> (Vec<String>, Vec<String>) {
    let emitter = Emitter::new(program, profile, diagnostics);
    let (structs, arrays) = emitter.planned_drop_helpers();
    (structs.into_iter().map(|(key, _)| key).collect(), arrays.into_iter().map(|(key, _)| key).collect())
}

/// The struct definitions the unit emits, in the order it emits them, each
/// with the structs it must follow.
pub fn ordered_struct_units(program: Program<'_>, profile: Profile, diagnostics: &mut Diagnostics) -> Vec<(String, Vec<String>)> {
    let emitter = Emitter::new(program, profile, diagnostics);
    super::program::struct_units::order_struct_units(emitter.unordered_struct_units())
        .into_iter()
        .map(|unit| (unit.name.as_str().to_owned(), unit.deps.iter().map(|dep| dep.as_str().to_owned()).collect()))
        .collect()
}

impl Emitter<'_> {
    /// The null-safe release `id` of `target` as an expression.
    ///
    /// A release that must embed inside an expression — a conditional arm
    /// evaluated on its selected path — cannot be a statement. A handle
    /// becomes `(x ? (deleter(x), x = NULL) : 0)`; a fixed array joins its
    /// element releases with commas; a struct joins its owned fields. Returns
    /// `None` when the recipe has no expression form (a growable array's
    /// element loop), so the caller leaves the value as it is.
    fn release_expr(&self, target: &CExpr, id: RecipeId) -> Option<CExpr> {
        let recipe = self.recipe(id);
        if !recipe.expression() {
            return None;
        }
        if let Some(call) = super::drop::helper_call(target, recipe) {
            return Some(call);
        }
        match recipe.kind() {
            RecipeKind::Handle { deleter } => Some(self.released_and_emptied(target, self.deleter_symbol(deleter), None)),
            RecipeKind::Box { .. } => Some(self.released_and_emptied(target, super::drop::box_helper(recipe), None)),
            RecipeKind::FixedArray { extents, element, .. } => self.fixed_array_release_expr(target, *element, extents),
            RecipeKind::Growable { element: Some(_), .. } => None,
            RecipeKind::Growable { element: None, buffer, .. } => {
                let RecipeKind::Handle { deleter } = self.recipe(*buffer).kind() else {
                    return None;
                };
                let field = |name| CExpr::member(target.clone(), CIdent::runtime(name));
                let emptied = CExpr::assign(field("count"), CExpr::integer(0));
                Some(self.released_and_emptied(&field("data"), self.deleter_symbol(deleter), Some(emptied)))
            }
            RecipeKind::Struct { fields, .. } => {
                let parts: Option<Vec<CExpr>> =
                    fields.iter().map(|(field, recipe)| self.release_expr(&super::drop::select(target, field), *recipe)).collect();
                Some(parts?.into_iter().reduce(CExpr::comma).unwrap_or_else(|| CExpr::integer(0)))
            }
        }
    }

    /// `(target ? (release(target), target = null, then) : 0)`.
    fn released_and_emptied(&self, target: &CExpr, release: CIdent, then: Option<CExpr>) -> CExpr {
        let call = CExpr::call(CExpr::name(release), vec![target.clone()]);
        let emptied = CExpr::comma(call, CExpr::assign(target.clone(), self.null_constant()));
        let work = then.into_iter().fold(emptied, CExpr::comma);
        CExpr::group(CExpr::conditional(target.clone(), CExpr::group(work), CExpr::integer(0)))
    }

    /// The element releases of a fixed array as one comma expression.
    fn fixed_array_release_expr(&self, target: &CExpr, element: RecipeId, extents: &[usize]) -> Option<CExpr> {
        match extents.split_first() {
            None => self.release_expr(target, element),
            Some((head, tail)) => {
                let parts: Option<Vec<CExpr>> = (0..*head)
                    .map(|index| self.fixed_array_release_expr(&super::drop::element_of(target, index), element, tail))
                    .collect();
                parts?.into_iter().reduce(CExpr::comma)
            }
        }
    }
}
