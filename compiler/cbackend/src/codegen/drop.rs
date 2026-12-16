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

use clc_front::backend::ir::{Deleter, HelperFamily, Place, Recipe, RecipeId, RecipeKind};
use clc_front::backend::types::{type_key, Ty, TyKind};

use super::Emitter;

impl<'a> Emitter<'a> {
    /// Emits a null-safe release of a place.
    ///
    /// The release empties the place it releases, so a place that is released
    /// twice does not release its value twice. That invariant matters most for
    /// a local in a loop body, whose per-iteration cleanup runs on each pass.
    pub(super) fn emit_drop(&mut self, place: &Place) {
        let c_name = self.place(place);
        let ty = self.resolved_place_ty(place);
        self.emit_drop_expr(&c_name, &ty);
    }

    /// Emits a null-safe release of the C expression `c_name` of type `ty`,
    /// spelled from the recipe the plan built for the type. A type the plan
    /// built no recipe for has no value the program releases.
    pub(super) fn emit_drop_expr(&mut self, c_name: &str, ty: &Ty) {
        if let Some(recipe) = self.release_recipe(ty) {
            self.emit_release(c_name, ty, recipe);
        }
    }

    /// The recipe the plan built for a value of `ty`.
    pub(super) fn release_recipe(&self, ty: &Ty) -> Option<RecipeId> {
        self.action?.recipe_of(&self.substitute(ty))
    }

    /// The recipe `id` of the plan.
    fn recipe(&self, id: RecipeId) -> &'a Recipe {
        &self.action.expect("a release spells a planned recipe").recipes()[id.0 as usize]
    }

    /// Emits the release `recipe` of `c_name`, whose type is `ty`.
    fn emit_release(&mut self, c_name: &str, ty: &Ty, recipe: RecipeId) {
        // Only the outermost release of a value is one event; the field and
        // element releases it expands into belong to it.
        let outermost = self.shadow.as_ref().is_some_and(|recorder| recorder.depth == 0);
        let written = self.out.len();
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.depth += 1;
        }
        self.emit_release_inner(c_name, recipe);
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.depth -= 1;
        }
        if outermost && self.out.len() > written {
            self.shadow_release(c_name, ty);
        }
    }

    /// Emits the release of a part of a value: a field, an element or a
    /// buffer, with its own recipe.
    fn emit_part_release(&mut self, c_name: &str, recipe: RecipeId) {
        let ty = self.recipe(recipe).ty.clone();
        self.emit_release(c_name, &ty, recipe);
    }

    /// The release statements [`Self::emit_release`] writes.
    fn emit_release_inner(&mut self, c_name: &str, id: RecipeId) {
        let recipe = self.recipe(id);
        if let Some(call) = helper_call(c_name, recipe) {
            self.push(&format!("    {call};"));
            return;
        }
        match &recipe.kind {
            RecipeKind::Handle { deleter } => {
                let deleter = self.deleter_symbol(deleter);
                let null = self.null_literal();
                self.push(&format!("    if ({c_name}) {{ {deleter}({c_name}); }}"));
                self.push(&format!("    {c_name} = {null};"));
            }
            // A box releases its pointee recursively through the generated
            // helper, then frees the block and empties the place.
            RecipeKind::Box { .. } => {
                let helper = box_helper(recipe);
                let null = self.null_literal();
                self.push(&format!("    if ({c_name}) {{ {helper}({c_name}); }}"));
                self.push(&format!("    {c_name} = {null};"));
            }
            RecipeKind::FixedArray { extents, element, .. } => self.emit_fixed_array_release(c_name, *element, extents),
            RecipeKind::Growable { element: Some(element), buffer, .. } => {
                self.emit_growable_array_release(c_name, *element, *buffer);
            }
            // A growable array whose elements need no release frees its
            // buffer field like any owned field.
            RecipeKind::Growable { element: None, buffer, .. } => {
                let base = suffix_base(c_name);
                self.emit_part_release(&format!("{base}.{}", super::member_c_name("data")), *buffer);
            }
            RecipeKind::Struct { fields, .. } => self.emit_struct_fields_release(c_name, fields),
        }
    }

    /// Emits the release of each owned field a struct recipe lists, in
    /// declaration order.
    fn emit_struct_fields_release(&mut self, c_name: &str, fields: &[(String, RecipeId)]) {
        for (field, recipe) in fields {
            let base = suffix_base(c_name);
            self.emit_part_release(&format!("{base}.{}", super::member_c_name(field)), *recipe);
        }
    }

    /// Emits the release of a fixed array one extent per level.
    ///
    /// The C declaration keeps every extent (`ClString grid[2][2]`), so each
    /// level indexes one dimension; a flattened index would name a row, not an
    /// element. The element is released at the deepest level.
    fn emit_fixed_array_release(&mut self, c_name: &str, element: RecipeId, extents: &[usize]) {
        match extents.split_first() {
            None => self.emit_part_release(c_name, element),
            Some((head, tail)) => {
                for index in 0..*head {
                    let base = suffix_base(c_name);
                    self.emit_fixed_array_release(&format!("{base}[{index}]"), element, tail);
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
    fn emit_growable_array_release(&mut self, c_name: &str, element: RecipeId, buffer: RecipeId) {
        let data = format!("{c_name}.data");
        let element_c = super::types::c_type(&self.recipe(element).ty, self.types);
        let elems = self.unique_local("__cl_elems");
        let index = self.unique_local("__cl_i");
        self.push(&format!("    if ({data}) {{"));
        self.push(&format!(
            "        {element_c} *{elems} = ({element_c} *)cl_buffer_ptr({data});"
        ));
        self.push(&format!("        usize {index} = 0;"));
        self.push(&format!("        while ({index} < {c_name}.count) {{"));
        self.emit_part_release(&format!("{elems}[{index}]"), element);
        self.push(&format!("            {index} = {index} + 1;"));
        self.push("        }");
        self.emit_part_release(&data, buffer);
        self.push(&format!("        {c_name}.count = 0;"));
        self.push("    }");
    }

    /// Renders a null-safe release of a C lvalue as an expression.
    ///
    /// A release that must embed inside an expression — a guarded operand
    /// re-materialized on a conditional path — cannot be a statement. A handle
    /// becomes `(x ? (deleter(x), x = NULL) : 0)`; a fixed array joins its
    /// element releases with commas; a struct joins its owned fields. Returns
    /// `None` when the recipe has no expression form (a growable array's
    /// element loop) or the plan built no recipe for the type, so the caller
    /// leaves the value as it is.
    pub(super) fn drop_expr_text(&self, c_name: &str, ty: &Ty) -> Option<String> {
        let recipe = self.release_recipe(ty)?;
        // Only the outermost rendered release is one event; it counts once
        // its text is written.
        let depth = self.shadow_text_depth.get();
        self.shadow_text_depth.set(depth + 1);
        let text = self.release_expr_text(c_name, recipe);
        self.shadow_text_depth.set(depth);
        if depth == 0 {
            if let Some(text) = &text {
                if text != "0" {
                    self.shadow_pend_release(text, c_name, ty);
                }
            }
        }
        text
    }

    /// The expression form of the release `id` of `c_name`.
    fn release_expr_text(&self, c_name: &str, id: RecipeId) -> Option<String> {
        let recipe = self.recipe(id);
        if !recipe.expression {
            return None;
        }
        if let Some(call) = helper_call(c_name, recipe) {
            return Some(call);
        }
        match &recipe.kind {
            RecipeKind::Handle { deleter } => {
                let deleter = self.deleter_symbol(deleter);
                let null = self.null_literal();
                Some(format!(
                    "({c_name} ? ({deleter}({c_name}), {c_name} = {null}) : 0)"
                ))
            }
            // A box releases its pointee through the generated helper, then
            // frees the block and empties the place.
            RecipeKind::Box { .. } => {
                let helper = box_helper(recipe);
                let null = self.null_literal();
                Some(format!(
                    "({c_name} ? ({helper}({c_name}), {c_name} = {null}) : 0)"
                ))
            }
            RecipeKind::FixedArray { extents, element, .. } => self.fixed_array_release_expr(c_name, *element, extents),
            // A growable container whose elements need no release frees its
            // buffer and resets the count as one expression; the element loop
            // has no expression form.
            RecipeKind::Growable { element: Some(_), .. } => None,
            RecipeKind::Growable { element: None, buffer, .. } => {
                let RecipeKind::Handle { deleter } = &self.recipe(*buffer).kind else {
                    return None;
                };
                let data = format!("{c_name}.data");
                let deleter = self.deleter_symbol(deleter);
                let null = self.null_literal();
                Some(format!(
                    "({data} ? ({deleter}({data}), {data} = {null}, {c_name}.count = 0) : 0)"
                ))
            }
            RecipeKind::Struct { fields, .. } => {
                let mut parts = Vec::new();
                for (field, recipe) in fields {
                    let base = suffix_base(c_name);
                    parts.push(self.part_release_expr(&format!("{base}.{}", super::member_c_name(field)), *recipe)?);
                }
                if parts.is_empty() {
                    Some("0".to_owned())
                } else {
                    Some(parts.join(", "))
                }
            }
        }
    }

    /// The expression form of the release of a part of a value.
    fn part_release_expr(&self, c_name: &str, recipe: RecipeId) -> Option<String> {
        let depth = self.shadow_text_depth.get();
        self.shadow_text_depth.set(depth + 1);
        let text = self.release_expr_text(c_name, recipe);
        self.shadow_text_depth.set(depth);
        text
    }

    /// Renders the element releases of a fixed array as one comma expression.
    fn fixed_array_release_expr(&self, c_name: &str, element: RecipeId, extents: &[usize]) -> Option<String> {
        match extents.split_first() {
            None => self.part_release_expr(c_name, element),
            Some((head, tail)) => {
                let mut parts = Vec::new();
                for index in 0..*head {
                    let base = suffix_base(c_name);
                    parts.push(self.fixed_array_release_expr(&format!("{base}[{index}]"), element, tail)?);
                }
                Some(parts.join(", "))
            }
        }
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
            let Some(at) = plan.recipes().iter().position(|recipe| recipe.helper.as_ref() == Some(helper)) else {
                continue;
            };
            let entry = (helper.key.clone(), RecipeId(at as u32));
            match helper.family {
                HelperFamily::Struct => structs.push(entry),
                HelperFamily::Array => arrays.push(entry),
            }
        }
        (structs, arrays)
    }

    /// The type a planned recipe releases.
    pub(super) fn recipe_type(&self, recipe: RecipeId) -> &'a Ty {
        &self.recipe(recipe).ty
    }

    /// Writes the body of a struct helper: its owned fields, released inline
    /// from the struct at `c_name`.
    pub(super) fn emit_struct_helper_body(&mut self, c_name: &str, recipe: RecipeId) {
        if let RecipeKind::Struct { fields, .. } = &self.recipe(recipe).kind {
            self.emit_struct_fields_release(c_name, fields);
        }
    }

    /// The element recipe and the extents of a fixed-array helper's recipe.
    pub(super) fn array_helper_parts(&self, recipe: RecipeId) -> Option<(RecipeId, &'a [usize])> {
        match &self.recipe(recipe).kind {
            RecipeKind::FixedArray { extents, element, .. } => Some((*element, extents.as_slice())),
            _ => None,
        }
    }

    /// Emits the release of one element of a fixed array with its recipe.
    pub(super) fn emit_element_release(&mut self, c_name: &str, recipe: RecipeId) {
        self.emit_part_release(c_name, recipe);
    }

    /// The C symbol of a deleter.
    ///
    /// The identity was resolved once in the handle's declaring module, so an
    /// ordinary function mangles its own module and an `ffi` function keeps
    /// its C name. A dotted written name is never passed to either spelling.
    fn deleter_symbol(&self, deleter: &Deleter) -> String {
        match deleter {
            Deleter::Builtin(name) | Deleter::Ffi { name } => name.clone(),
            Deleter::Native { module, name } => self.function_symbol(module, name),
        }
    }
}

/// The call that releases the value at `c_name` through its recipe's helper,
/// when the plan gives it one.
///
/// A struct helper takes the struct's address. An array helper takes the
/// array itself, which converts to a pointer to its first element (or row)
/// whether it is an array object or an array parameter the C declaration has
/// already turned into a pointer. Every helper returns 0, so the call is also
/// a complete operand of a comma expression.
fn helper_call(c_name: &str, recipe: &Recipe) -> Option<String> {
    let helper = recipe.helper.as_ref()?;
    Some(match helper.family {
        HelperFamily::Array => format!("cl_drop_arr__{}({c_name})", helper.key),
        HelperFamily::Struct => format!("cl_drop__{}(&({c_name}))", helper.key),
    })
}

/// The box helper that releases a box recipe's pointee.
fn box_helper(recipe: &Recipe) -> String {
    match &recipe.ty.kind {
        TyKind::Box(inner) => format!("cl_box_drop__{}", type_key(inner)),
        _ => format!("cl_box_drop__{}", type_key(&recipe.ty)),
    }
}

/// The base a field or element suffix appends to.
///
/// A suffix binds tighter than a unary operator, so a base that is not a
/// primary or postfix expression — the dereferenced element-store target
/// `*(&(out[i]))` — must be parenthesized before `.field` or `[index]` is
/// appended; the target otherwise parses as `*((&(out[i])).a)`, which the
/// strict C build rejects. Identifier, member, index, and already
/// parenthesized bases keep their existing spelling, so every other emitted
/// release stays byte-identical.
fn suffix_base(c_name: &str) -> String {
    if c_name.starts_with('*') || c_name.starts_with('&') {
        format!("({c_name})")
    } else {
        c_name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::suffix_base;

    #[test]
    fn suffix_bases_are_grouped_only_when_they_are_not_primary() {
        // A dereferenced store target needs grouping before a suffix append.
        assert_eq!(suffix_base("*(&(out[i]))"), "(*(&(out[i])))");
        assert_eq!(suffix_base("&(p.a)"), "(&(p.a))");
        // Identifier, member, index, and parenthesized bases are unchanged.
        assert_eq!(suffix_base("s"), "s");
        assert_eq!(suffix_base("p.a"), "p.a");
        assert_eq!(suffix_base("rows[0]"), "rows[0]");
        assert_eq!(suffix_base("(*__cl_tmp0)"), "(*__cl_tmp0)");
    }
}
