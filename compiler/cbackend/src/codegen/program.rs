//! Program-level emission: typedefs, aggregates, prototypes, globals,
//! module initializers, function bodies, and the entry stub.
//!
//! These phases walk the whole program rather than one function body, so they
//! are split from the per-function statement emitter. Each method is a method
//! on [`super::Emitter`] and reads the same collected tables.


use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ir::{
    RecipeId, RecipeKind, Value,
};
use clc_front::backend::types::{Ty, TyKind};

use super::types::{
    c_type, declarator, type_key,
};
use super::Emitter;
use struct_units::decayed_array_parameter;



mod bodies;
mod constant_arrays;
mod declarations;
mod global_init;
mod global_intrinsics;
mod global_lower;
mod init_functions;
mod init_helpers;
mod init_pins;
mod init_templates;
mod init_literal;
mod init_materialize;
mod init_views;
mod operand_classes;
pub(in crate::codegen) mod struct_units;
mod typedefs;

/// One constant step from a global initializer's literal root to the stored
/// view. A run-time index or a non-literal root produces no path at all.
#[derive(Clone, Debug)]
pub(super) enum InitStep {
    Field(String),
    Index(usize),
}

/// How much of a literal's view backing the current initializer stores.
///
/// `Whole` preserves the previous retention behavior: every backing stays
/// inline and is reachable through the destination. `Path` names the one
/// constant position the destination stores, so sibling positions can release
/// their backing. `Unselected` means nothing in the subtree is stored, so every
/// fresh fill root may be registered for release.
#[derive(Clone, Debug)]
pub(super) enum ViewSelect {
    Whole,
    Path(Vec<InitStep>),
    Unselected,
}

impl ViewSelect {
    /// The selection for a named field below the current position.
    fn field(&self, name: &str) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.split_first() {
                Some((InitStep::Field(field), rest)) if field.as_str() == name => {
                    Self::from_rest(rest)
                }
                _ => Self::Unselected,
            },
        }
    }

    /// The selection for one constant index below the current position.
    fn index(&self, index: usize) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.split_first() {
                Some((InitStep::Index(position), rest)) if *position == index => {
                    Self::from_rest(rest)
                }
                _ => Self::Unselected,
            },
        }
    }

    /// The selection for a fill value that covers every index at or above
    /// `prefix`.
    ///
    /// A fill repeats one value across the omitted tail, so a path that points
    /// into that tail stores the fill's backing; any other path does not.
    fn fill(&self, prefix: usize) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.first() {
                None => Self::Whole,
                Some(InitStep::Index(position)) if *position >= prefix => Self::Whole,
                _ => Self::Unselected,
            },
        }
    }

    /// The selection represented by the remaining path.
    fn from_rest(steps: &[InitStep]) -> Self {
        if steps.is_empty() {
            Self::Whole
        } else {
            Self::Path(steps.to_vec())
        }
    }
}

/// One step in a fresh projection chain.
///
/// A member read keeps its field name. An index keeps the exact IR value the
/// source evaluated, so a run-time index is shared by the read and the
/// post-store move-out instead of being evaluated twice.
#[derive(Clone, Debug)]
enum ProjectionAccessor {
    Member(String),
    Index(Value),
}


pub(in crate::codegen) use struct_units::StructUnit;
pub(in crate::codegen) use init_helpers::{init_operand_is_pure, init_source_position};

impl<'a> Emitter<'a> {
    /// Writes the allocation and recursive drop helpers for `Box<T>`.
    ///
    /// One pair per concrete element type, sorted by the element key so the
    /// output is deterministic. The prototypes precede every definition, so
    /// two helpers that drop each other (an `A`/`B` boxed pair) are valid C99.
    /// `static inline` keeps an unused pair warning-free. The drop helper's
    /// parameter has the reserved spelling `__cl_box`, so a user or `ffi`
    /// function named `box` (a handle's deleter) stays callable in its body.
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
            self.push(&format!("static inline void *cl_box_alloc__{key}(void);"));
            self.push(&format!("static inline void cl_box_drop__{key}(void *__cl_box);"));
        }
        for (key, recipe) in &struct_helpers {
            let ty = self.recipe_type(*recipe);
            self.push(&format!("static inline int cl_drop__{key}({} *__cl_p);", c_type(ty, self.types)));
        }
        for (key, recipe) in &array_helpers {
            let parameter = decayed_array_parameter(self.recipe_type(*recipe), "__cl_p", self.types);
            self.push(&format!("static inline int cl_drop_arr__{key}({parameter});"));
        }
        self.push("");
        for (key, (element, element_recipe)) in &elements {
            let pointer = c_type(&Ty::raw(element.clone()), self.types);
            let element_c = declarator(element, "", self.types).trim().to_owned();
            self.push(&format!("static inline void *cl_box_alloc__{key}(void)"));
            self.push("{");
            self.push(&format!("    return cl_box_alloc(sizeof({element_c}));"));
            self.push("}");
            self.push(&format!("static inline void cl_box_drop__{key}(void *__cl_box)"));
            self.push("{");
            self.push("    if (!__cl_box) { return; }");
            let place = format!("(*({pointer})__cl_box)");
            if let Some(recipe) = element_recipe {
                self.emit_release(&place, *recipe);
            }
            self.push("    cl_box_free(__cl_box);");
            self.push("}");
            self.push("");
        }
        for (key, recipe) in &struct_helpers {
            let ty = self.recipe_type(*recipe);
            self.push(&format!("static inline int cl_drop__{key}({} *__cl_p)", c_type(ty, self.types)));
            self.push("{");
            let outer = std::mem::replace(&mut self.used_names, BTreeSet::from(["__cl_p".to_owned()]));
            self.emit_struct_helper_body("(*__cl_p)", *recipe);
            self.used_names = outer;
            self.push("    return 0;");
            self.push("}");
            self.push("");
        }
        for (key, recipe) in &array_helpers {
            let Some((element, extents)) = self.array_helper_parts(*recipe) else {
                continue;
            };
            let parameter = decayed_array_parameter(self.recipe_type(*recipe), "__cl_p", self.types);
            self.push(&format!("static inline int cl_drop_arr__{key}({parameter})"));
            self.push("{");
            let outer = std::mem::replace(&mut self.used_names, BTreeSet::from(["__cl_p".to_owned()]));
            let indices: Vec<String> = extents.iter().map(|_| self.unique_local("__cl_i")).collect();
            for (level, (index, extent)) in indices.iter().zip(extents).enumerate() {
                let indent = "    ".repeat(level + 1);
                self.push(&format!("{indent}usize {index} = 0;"));
                self.push(&format!("{indent}while ({index} < {extent}) {{"));
            }
            let place: String = std::iter::once("__cl_p".to_owned()).chain(indices.iter().map(|index| format!("[{index}]"))).collect();
            self.emit_release(&place, element);
            for (level, index) in indices.iter().enumerate().rev() {
                let indent = "    ".repeat(level + 1);
                self.push(&format!("{indent}    {index} = {index} + 1;"));
                self.push(&format!("{indent}}}"));
            }
            self.used_names = outer;
            self.push("    return 0;");
            self.push("}");
            self.push("");
        }
    }

    /// Every helper symbol this program's unit will define, computed before
    /// emission from the same sources the emission phases read: the Box helper
    /// pair of each boxed element key, the zero helper of every struct unit
    /// and slice element, every lifted lambda and specialization, and, when
    /// any hook wrapper exists, the environment-stack support, each
    /// trampoline, and each wrapper.
    pub(super) fn generated_helper_symbols(&self) -> BTreeSet<String> {
        let mut symbols: BTreeSet<String> = BTreeSet::new();
        for element in self.ownership.boxes() {
            let key = type_key(element);
            symbols.insert(format!("cl_box_alloc__{key}"));
            symbols.insert(format!("cl_box_drop__{key}"));
        }
        for unit in self.struct_units() {
            symbols.insert(format!("cl_zero_{}", unit.symbol));
        }
        let (struct_helpers, array_helpers) = self.planned_drop_helpers();
        for (key, _) in struct_helpers {
            symbols.insert(format!("cl_drop__{key}"));
        }
        for (key, _) in array_helpers {
            symbols.insert(format!("cl_drop_arr__{key}"));
        }
        for (key, _) in self.slice_element_types() {
            symbols.insert(format!("cl_zero_ClSlice_{key}"));
        }
        for emission in self.lifted_emissions() {
            symbols.insert(emission.symbol());
        }
        let wrappers = self.ownership.hook_wrappers();
        if !wrappers.is_empty() {
            for name in ["cl_hook_env_top", "cl_hook_env_push", "cl_hook_env_pop", "cl_hook_env_find"] {
                symbols.insert(name.to_owned());
            }
            for wrapper in wrappers {
                symbols.insert(wrapper.name.clone());
                for callback in &wrapper.callbacks {
                    symbols.insert(self.hook_trampoline_symbol(callback));
                }
            }
        }
        symbols
    }
}
