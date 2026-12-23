//! Program-level emission: typedefs, aggregates, prototypes, globals,
//! module initializers, function bodies, and the entry stub.
//!
//! These phases walk the whole program rather than one function body, so they
//! are split from the per-function statement emitter. Each method is a method
//! on [`super::Emitter`] and reads the same collected tables.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ir::{RecipeId, RecipeKind};
use clc_front::backend::types::{Ty, TyKind};

use super::ctree::expr::{BinaryToken, CExpr, PrefixToken};
use super::ctree::ident::{CIdent, CTypeName, Helper};
use super::ctree::item::{CItem, Storage};
use super::ctree::stmt::CStmt;
use super::ctree::ty::{CDeclarator, CType};
use super::render::runtime_call;
use super::types::{declared_type, type_key, value_type};
use super::Emitter;
use struct_units::decayed_array_parameter;

mod bodies;
mod constant_arrays;
mod declarations;
mod hooks;
mod init_functions;
mod init_helpers;
mod prelude;
pub(in crate::codegen) mod struct_units;
mod typedefs;

pub(in crate::codegen) use struct_units::StructUnit;
pub(in crate::codegen) use init_helpers::init_operand_is_pure;

impl<'a> Emitter<'a> {
    /// Writes the allocation and recursive drop helpers for `Box<T>`.
    ///
    /// One pair per concrete element type, sorted by the element key so the
    /// output is deterministic. The prototypes precede every definition, so
    /// two helpers that drop each other (an `A`/`B` boxed pair) are valid C99.
    /// `static inline` keeps an unused pair warning-free.
    pub(super) fn emit_box_helpers(&mut self) {
        // Each boxed element's box recipe names how its helper releases the
        // element.
        let mut elements: BTreeMap<String, (Ty, Option<RecipeId>)> = BTreeMap::new();
        for recipe in self.action.map(|plan| plan.box_helpers()).unwrap_or_default() {
            let RecipeKind::Box { element: element_recipe } = self.recipe(*recipe).kind() else {
                continue;
            };
            let TyKind::Box(element) = &self.recipe_type(*recipe).kind else {
                continue;
            };
            elements
                .entry(type_key(element))
                .or_insert_with(|| ((**element).clone(), *element_recipe));
        }
        let (struct_helpers, array_helpers) = self.planned_drop_helpers();
        if elements.is_empty() && struct_helpers.is_empty() && array_helpers.is_empty() {
            return;
        }
        // Every prototype comes first, so helpers that call each other (a
        // box helper, the struct helper of its element, and the box helper
        // that struct holds) are valid in any order.
        for key in elements.keys() {
            self.item(&CItem::prototype(Storage::StaticInline, box_allocation(key)));
            self.item(&CItem::prototype(Storage::StaticInline, box_release(key)));
        }
        for (key, recipe) in &struct_helpers {
            let signature = self.struct_release(key, self.recipe_type(*recipe));
            self.item(&CItem::prototype(Storage::StaticInline, signature));
        }
        for (key, recipe) in &array_helpers {
            let signature = self.array_release(key, self.recipe_type(*recipe));
            self.item(&CItem::prototype(Storage::StaticInline, signature));
        }
        self.item(&CItem::blank());
        for (key, (element, element_recipe)) in &elements {
            let size = CExpr::size_of_type(declared_type(element, self.types));
            let allocated = CStmt::ret(4, Some(runtime_call("cl_box_alloc", vec![size])));
            self.item(&CItem::function(Storage::StaticInline, box_allocation(key), vec![allocated]));
            self.define(Storage::StaticInline, box_release(key), |emitter| {
                let boxed = || CExpr::name(CIdent::runtime(BOXED));
                let absent = CExpr::prefix(PrefixToken::Not, boxed());
                emitter.statement(CStmt::inline_branch(4, absent, vec![CStmt::ret(4, None)]));
                if let Some(recipe) = element_recipe {
                    let pointer = CExpr::cast(value_type(&Ty::raw(element.clone()), emitter.types), boxed());
                    emitter.emit_release(&CExpr::group(CExpr::prefix(PrefixToken::Dereference, pointer)), *recipe);
                }
                emitter.call_runtime(4, "cl_box_free", vec![boxed()]);
            });
        }
        for (key, recipe) in &struct_helpers {
            let signature = self.struct_release(key, self.recipe_type(*recipe));
            self.define_release(signature, |emitter| {
                let value = CExpr::prefix(PrefixToken::Dereference, CExpr::name(CIdent::runtime(RELEASED)));
                emitter.emit_struct_helper_body(&CExpr::group(value), *recipe);
            });
        }
        for (key, recipe) in &array_helpers {
            let Some((element, extents)) = self.array_helper_parts(*recipe) else {
                continue;
            };
            let signature = self.array_release(key, self.recipe_type(*recipe));
            self.define_release(signature, |emitter| {
                let indices: Vec<CIdent> = extents.iter().map(|_| emitter.unique_local("__cl_i")).collect();
                let levels: Vec<(&CIdent, usize)> = indices.iter().zip(extents.iter().copied()).collect();
                emitter.emit_release_loops(CExpr::name(CIdent::runtime(RELEASED)), element, &levels, 4);
            });
        }
    }

    /// Writes one release helper: the statements `write` adds, then
    /// `return 0;`, so a call of the helper is an expression.
    fn define_release(&mut self, signature: CDeclarator, write: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.used_names, BTreeSet::from([RELEASED.to_owned()]));
        self.define(Storage::StaticInline, signature, |emitter| {
            write(emitter);
            emitter.statement(CStmt::ret(4, Some(CExpr::integer(0))));
        });
        self.used_names = outer;
    }

    /// Adds one loop per level of `levels`, an index with its extent, around
    /// the release `element` of the element of `row` the indices name.
    fn emit_release_loops(&mut self, row: CExpr, element: RecipeId, levels: &[(&CIdent, usize)], indent: usize) {
        let Some(((index, extent), inner)) = levels.split_first() else {
            self.emit_release(&row, element);
            return;
        };
        let at = || CExpr::named(index);
        let counter = CDeclarator::named(CType::name(CTypeName::builtin("usize")), (*index).clone());
        self.statement(CStmt::declaration(indent, counter, Some(CExpr::integer(0))));
        let body = self.nested(|emitter| {
            emitter.emit_release_loops(CExpr::index(row, at()), element, inner, indent + 4);
            emitter.assign(indent + 4, at(), CExpr::binary(BinaryToken::Add, at(), CExpr::integer(1)));
        });
        let more = CExpr::binary(BinaryToken::Less, at(), CExpr::integer(*extent as i128));
        self.statement(CStmt::while_loop(indent, more, body));
    }

    /// The signature of the release helper of the struct type `ty`.
    fn struct_release(&self, key: &str, ty: &Ty) -> CDeclarator {
        let pointer = CType::attached_pointer(value_type(ty, self.types));
        release_signature(Helper::DropStruct(key), CDeclarator::named(pointer, CIdent::runtime(RELEASED)))
    }

    /// The signature of the release helper of the fixed-array type `ty`.
    fn array_release(&self, key: &str, ty: &Ty) -> CDeclarator {
        let parameter = decayed_array_parameter(ty, CIdent::runtime(RELEASED), self.types);
        release_signature(Helper::DropArray(key), parameter)
    }

    /// Every helper symbol this program's unit will define, computed before
    /// emission from the same sources the emission phases read: the Box helper
    /// pair of each boxed element key, the zero helper of every struct unit
    /// and slice element, every lifted lambda and specialization, and, when
    /// any hook wrapper exists, the environment-stack support, each
    /// trampoline, and each wrapper.
    pub(super) fn generated_helper_symbols(&self) -> BTreeSet<String> {
        let helper = |helper: Helper<'_>| CIdent::helper(helper);
        let mut symbols: Vec<CIdent> = Vec::new();
        for element in self.ownership.boxes() {
            let key = type_key(element);
            symbols.extend([helper(Helper::BoxAlloc(&key)), helper(Helper::BoxDrop(&key))]);
        }
        symbols.extend(self.struct_units().iter().map(|unit| helper(Helper::ZeroStruct(unit.name.as_str()))));
        let (struct_helpers, array_helpers) = self.planned_drop_helpers();
        symbols.extend(struct_helpers.iter().map(|(key, _)| helper(Helper::DropStruct(key))));
        symbols.extend(array_helpers.iter().map(|(key, _)| helper(Helper::DropArray(key))));
        symbols.extend(self.slice_element_types().iter().map(|(key, _)| helper(Helper::ZeroSlice(key))));
        symbols.extend(self.lifted_emissions().iter().map(|emission| emission.symbol()));
        let wrappers = self.hooks();
        if !wrappers.is_empty() {
            symbols.extend(hooks::SUPPORT.iter().map(|name| CIdent::runtime(name)));
        }
        for wrapper in wrappers {
            symbols.push(CIdent::hook_wrapper(wrapper.id));
            symbols.extend(wrapper.callbacks.iter().map(|callback| self.hook_trampoline_symbol(callback)));
        }
        symbols.iter().map(|symbol| symbol.as_str().to_owned()).collect()
    }
}

/// The parameter of a box's release helper. The spelling is reserved, so a
/// user or `ffi` function named `box` (a handle's deleter) stays callable in
/// the helper's body.
const BOXED: &str = "__cl_box";

/// The parameter of a struct's or an array's release helper.
const RELEASED: &str = "__cl_p";

/// The signature of a box's allocation helper.
fn box_allocation(key: &str) -> CDeclarator {
    let untyped = CType::attached_pointer(CType::name(CTypeName::builtin("void")));
    CDeclarator::named(CType::function(untyped, Vec::new()), CIdent::helper(Helper::BoxAlloc(key)))
}

/// The signature of a box's release helper.
fn box_release(key: &str) -> CDeclarator {
    let void = || CType::name(CTypeName::builtin("void"));
    let parameter = CDeclarator::named(CType::attached_pointer(void()), CIdent::runtime(BOXED));
    CDeclarator::named(CType::function(void(), vec![parameter]), CIdent::helper(Helper::BoxDrop(key)))
}

/// The signature of a struct's or an array's release helper.
fn release_signature(helper: Helper<'_>, parameter: CDeclarator) -> CDeclarator {
    let ty = CType::function(CType::name(CTypeName::builtin("int")), vec![parameter]);
    CDeclarator::named(ty, CIdent::helper(helper))
}
