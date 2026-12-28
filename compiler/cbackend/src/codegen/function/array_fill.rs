//! Array assignment, fills, zero moves and the array target spelling.


use clc_ir::graph;
use clc_ir::graph::{Place, PlaceBase, Value, ValueKind};
use clc_ir::ops::UnaryOp;
use clc_ir::types::{Ty, TyKind};

use super::super::render::element_type;
use super::super::ctree::expr::{same_c, BinaryToken, CExpr, PostfixToken, PrefixToken};
use super::super::ctree::ident::CTypeName;
use super::super::ctree::stmt::CStmt;
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::render::address_of;
use super::super::Emitter;
use super::{FILL_COMPACT_THRESHOLD, FILL_LOOP_THRESHOLD};
use super::zero_fill::nested_zero_fill;
use super::ArrayTarget;

impl<'a> Emitter<'a> {
    /// Emits an array literal as element-by-element assignments to a place.
    pub(in crate::codegen) fn emit_array_assign(
        &mut self,
        target: &Place,
        ty: &Ty,
        elements: &[graph::Value],
        fill: &Option<Box<graph::Value>>,
    ) {
        let compact = self.fill_target_compactable(target);
        let target_c = self.place(target);
        let target = self.array_target(target, &target_c);
        self.emit_array_assign_to(&target, ty, elements, fill, compact);
    }

    /// Copies a fixed array one leaf at a time through the destination lvalues.
    ///
    /// A `volatile` destination cannot be passed to `memcpy`: the call discards
    /// the qualifier. Writing every deepest element keeps each store a volatile
    /// access, in row-major order, and copies the same typed values for a
    /// scalar or struct leaf; struct padding after an assignment is
    /// unspecified, as it is for any C assignment. Only arrays recurse; a
    /// struct is one assignable value.
    pub(in crate::codegen) fn emit_volatile_array_copy(&mut self, target: &ArrayTarget, ty: &Ty, source: &CExpr) {
        let TyKind::Array { element, extents } = &ty.kind else {
            return;
        };
        let extent = extents.first().and_then(|size| *size).unwrap_or(0);
        if extents.len() <= 1 {
            for index in 0..extent {
                let at = |array: &CExpr| CExpr::index(array.clone(), CExpr::integer(index as i128));
                self.assign(4, at(&target.text), at(source));
            }
            return;
        }
        let inner = Ty::array((**element).clone(), extents[1..].to_vec());
        for index in 0..extent {
            let sub = target.element(index);
            self.emit_volatile_array_copy(&sub, &inner, &CExpr::index(source.clone(), CExpr::integer(index as i128)));
        }
    }

    /// Stores one explicit prefix row of a nested fill.
    ///
    /// A volatile row destination copies leaf by leaf; every other value and
    /// target keeps the shared fixed-array store core. A value that names
    /// existing storage is copied leaf by leaf directly. A value that could
    /// re-run a call or conditional is evaluated once into a row temporary
    /// first, because appending an element index to a call expression would
    /// evaluate the call once per leaf. An owning row falls back to the core;
    /// its volatile-copy class is a separate limitation.
    pub(in crate::codegen) fn emit_prefix_row_assign_to(&mut self, target: &ArrayTarget, ty: &Ty, value: &Value) {
        if target.is_volatile && !self.planned_only(self.store_owned()) {
            if self.move_is_stable_storage(value) {
                let value_c = self.store_value(value, ty);
                if same_c(&value_c, &target.text) {
                    return;
                }
                self.emit_volatile_array_copy(target, ty, &value_c);
                return;
            }
            let row = self.unique_local("__cl_fillrow");
            self.declare(4, ty, &row, self.empty_value(ty));
            let row_target = ArrayTarget::object(CExpr::named(&row));
            self.emit_fixed_array_assign_to(&row_target, ty, value, false, false);
            self.emit_volatile_array_copy(target, ty, &CExpr::named(&row));
            return;
        }
        self.emit_fixed_array_assign_to(target, ty, value, false, false);
    }

    /// True when a fill target can use the compact form.
    ///
    /// A field projection may name a `volatile` member, and a `volatile`
    /// module array cannot be passed to `memset`. Both keep the per-element
    /// spelling; a plain local, adjusted parameter, or return slot is compact.
    pub(in crate::codegen) fn fill_target_compactable(&self, place: &Place) -> bool {
        if place
            .projections
            .iter()
            .any(|projection| matches!(projection, graph::Projection::Field(_)))
        {
            return false;
        }
        if matches!(place.base, PlaceBase::DerefTemp { .. }) {
            return false;
        }
        if let PlaceBase::Local(name) = &place.base {
            if self.function.is_some_and(|function| {
                function
                    .locals
                    .iter()
                    .any(|local| local.generated && local.name == *name)
            }) {
                return false;
            }
        }
        if let PlaceBase::Global(id) = &place.base {
            if self.declarations.globals.get(id).is_some_and(|global| global.volatile) {
                return false;
            }
        }
        true
    }

    /// True when a fill target's storage is `volatile`-qualified in C.
    ///
    /// Volatility is declared on a module-level `let` or on a struct field.
    /// A `memcpy` into either discards the qualifier, so a nested fill copies
    /// such a target one leaf at a time. A field reached through a raw pointer
    /// is tested through the pointee struct. `.len` is the structural length
    /// only on a fixed array; on a struct it is an ordinary field.
    pub(in crate::codegen) fn fill_target_volatile(&self, place: &Place) -> bool {
        if let PlaceBase::Global(id) = &place.base {
            if self.declarations.globals.get(id).is_some_and(|global| global.volatile) {
                return true;
            }
        }
        let mut ty = self.substitute(&self.place_base_type(&place.base));
        for projection in &place.projections {
            match projection {
                graph::Projection::Field(field) => {
                    if field == "len"
                        && matches!(
                            &ty.kind,
                            TyKind::Array { extents, .. }
                                if extents.iter().all(Option::is_some)
                        )
                    {
                        ty = Ty::usize_ty();
                        continue;
                    }
                    // A volatile field is emitted as a C `volatile` member. What
                    // a volatile pointer points at is ordinary storage, but the
                    // walk stops here: storing it leaf by leaf is right too.
                    if self.struct_field_volatile(&ty, field) {
                        return true;
                    }
                    ty = self.field_type(&ty, field);
                }
                _ => ty = element_type(&ty),
            }
        }
        false
    }

    /// True when `field` is declared `volatile` on the struct behind `ty`.
    ///
    /// Raw pointer layers are stripped first: a field reached through a raw
    /// pointer is still the declared field. A non-struct type has no field
    /// declaration and is not volatile by this test.
    pub(in crate::codegen) fn struct_field_volatile(&self, ty: &Ty, field: &str) -> bool {
        let mut pointee = ty;
        while let TyKind::Raw(inner) = &pointee.kind {
            pointee = inner.as_ref();
        }
        let TyKind::Struct(name, _) = &pointee.kind else {
            return false;
        };
        self.declarations.structs.get(name).is_some_and(|decl| {
            decl.fields
                .iter()
                .any(|declared| declared.name == field && declared.volatile)
        })
    }

    /// True when a value names storage that is `volatile`-qualified in C.
    ///
    /// The pointer form of a run-time element target carries the element
    /// expression, not a `Place`, so the nested fill derives volatility from
    /// the value tree: a volatile global place, a declared volatile field, or
    /// any element or member of one. A raw dereference does not add the
    /// qualifier, not even that of a `volatile raw T`: there the pointer is the
    /// register, and what it points at is ordinary storage.
    pub(in crate::codegen) fn value_storage_volatile(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => self.fill_target_volatile(place),
            ValueKind::Member { base, name } => {
                self.struct_field_volatile(&base.ty, name)
                    || self.value_storage_volatile(base)
            }
            ValueKind::Index { base, .. } => self.value_storage_volatile(base),
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => self.value_storage_volatile(operand),
            _ => false,
        }
    }

    /// True when a covered scalar fill should use the compact form.
    pub(in crate::codegen) fn should_compact_fill(
        &self,
        element: &Ty,
        covered: usize,
        constant: Option<i128>,
    ) -> bool {
        if !matches!(element.kind, TyKind::Scalar(_)) {
            return false;
        }
        // A byte constant is a memset and is cheap at 16 slots. A byte fill
        // that is not constant falls to the loop form, which is slower than
        // the unrolled stores until the loop threshold, so use 64 for it.
        let threshold = if constant.is_some()
            && matches!(
                element.kind,
                TyKind::Scalar(clc_ir::ops::ScalarType::U8 | clc_ir::ops::ScalarType::I8)
            )
        {
            FILL_COMPACT_THRESHOLD
        } else {
            FILL_LOOP_THRESHOLD
        };
        covered >= threshold
    }

    /// Emits an array literal as element-by-element assignments to a target.
    ///
    /// The target carries the C spelling of the array, so the same lowering
    /// can write a hoisted local, an adjusted array parameter, or the hidden
    /// out-parameter that carries a by-value fixed-array return. C cannot
    /// assign an array in one statement, so a multi-extent type is filled one
    /// dimension deeper: an element that is itself an array literal recurses
    /// against the indexed sub-target instead of writing a rejected brace
    /// list. `compact` selects the loop or `memset` form for a covered scalar
    /// fill; a field, volatile, alias, or materialized target passes `false`.
    pub(in crate::codegen) fn emit_array_assign_to(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        elements: &[graph::Value],
        fill: &Option<Box<graph::Value>>,
        compact: bool,
    ) {
        let outer = self.store_ops.take();
        self.emit_array_assign_to_at(target, ty, elements, fill, compact);
        self.store_ops = outer;
    }

    /// The element stores of [`Self::emit_array_assign_to`].
    pub(in crate::codegen) fn emit_array_assign_to_at(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        elements: &[graph::Value],
        fill: &Option<Box<graph::Value>>,
        compact: bool,
    ) {
        let TyKind::Array { element, extents } = &ty.kind else {
            return;
        };
        let extent = extents.first().and_then(|size| *size).unwrap_or(0);
        // A multi-extent type keeps its base element and every extent, so the
        // element type of the outer dimension is the array of the remaining
        // extents. A one-extent array has a scalar element.
        let nested_ty = (extents.len() > 1)
            .then(|| Ty::array((**element).clone(), extents[1..].to_vec()));
        for (index, value) in elements.iter().enumerate() {
            let sub = target.element(index);
            if let Some(element_ty) = &nested_ty {
                match &value.kind {
                    ValueKind::ArrayLit { elements, fill } => {
                        self.emit_array_assign_to(&sub, element_ty, elements, fill, compact);
                    }
                    // A whole row that is not a literal has no scalar form; it
                    // travels through the fixed-array store wrapper, one
                    // dimension in.
                    _ => {
                        let part = self.part_plan(value);
                        let outer = std::mem::replace(&mut self.store_ops, part);
                        self.emit_prefix_row_assign_to(&sub, element_ty, value);
                        self.store_ops = outer;
                    }
                }
                continue;
            }
            // A struct-literal element whose fields need stores has no C
            // initializer form; it is stored per field into the element.
            if let ValueKind::StructLit { name, fields } = &value.kind {
                if self.struct_literal_needs_stores(name, fields) {
                    self.emit_struct_literal_fields(&sub.text, element, fields);
                    continue;
                }
            }
            let element_owned = self.planned_only(self.part_owned(value));
            // An owned conditional element moves the chosen arm into the
            // element per path; a plain copy would leave the chosen arm owning
            // the same storage, so the element and the arm would both release
            // it. The fill form cannot reach this: a non-duplicable fill value
            // is rejected when the literal is checked.
            if let ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } = &value.kind
            {
                if element_owned {
                    self.emit_planned_conditional_assign(
                        &sub.text,
                        element,
                        condition,
                        then_value,
                        else_value,
                    );
                    continue;
                }
                // A duplicable element conditional whose arm is a literal that
                // needs stores takes the per-arm store form too: the C `?:`
                // would carry the literal whose fixed-array field has no
                // initializer form, so each arm stores on its own path.
                if self.conditional_struct_needs_stores(element, then_value, else_value) {
                    self.emit_struct_conditional_assign(
                        &sub.text,
                        element,
                        condition,
                        then_value,
                        else_value,
                    );
                    continue;
                }
            }
            // The module-initializer walk already emitted this operand's
            // planned checks where it evaluated the operand; the store core
            // must not emit the same division or bounds check a second time.
            let stored = self.store_value(value, element);
            self.assign(4, sub.text, stored);
            if element_owned {
                self.emit_arm_source_moves(value, element);
            }
        }
        let prefix = elements.len();
        let Some(fill) = fill else {
            return;
        };
        // A fill covers every index the prefix did not: `[a, b; fill]` fills
        // from the prefix length to the extent, and `[; fill]` fills them all.
        if let Some(element_ty) = &nested_ty {
            // A uniform constant-zero row writes the same zero bytes to every
            // covered slot, so one memset replaces the row temporary and its
            // per-row copies. A full prefix emits nothing: the constant fill
            // has no evaluation to preserve, even in a materialized caller
            // that cannot use the compact form for its stores.
            let nested_zero = nested_zero_fill(
                fill,
                element,
                extents,
                extent.saturating_sub(prefix),
            );
            if prefix >= extent && nested_zero {
                return;
            }
            if compact && !target.is_volatile && nested_zero {
                let first = target.element(prefix);
                let bytes = CExpr::binary(BinaryToken::Multiply, CExpr::integer((extent - prefix) as i128), first.bytes);
                self.call_runtime(4, "memset", vec![first.address, CExpr::integer(0), bytes]);
                return;
            }
            // A module initializer keeps a constant-zero nested fill as direct
            // leaf stores when the target cannot use the compact form (for
            // example a volatile global): the zero has no evaluation to keep
            // and no row temporary is needed.
            if self.module_initializer && nested_zero {
                if let ValueKind::ArrayLit { elements, fill } = &fill.kind {
                    for index in prefix..extent {
                        let sub = target.element(index);
                        self.emit_array_assign_to(&sub, element_ty, elements, fill, compact);
                    }
                    return;
                }
            }
            // The fill expression evaluates once; the row value is then copied
            // to every covered row. A row has no C assignment form, so it
            // fills a row temporary once and memcpy copies it.
            let row = self.unique_local("__cl_fillrow");
            self.declare(4, element_ty, &row, self.empty_value(element_ty));
            let row_target = ArrayTarget::object(CExpr::named(&row));
            match &fill.kind {
                ValueKind::ArrayLit { elements, fill } => {
                    self.emit_array_assign_to(&row_target, element_ty, elements, fill, compact);
                }
                _ => {
                    self.emit_fixed_array_assign_to(
                        &row_target,
                        element_ty,
                        fill,
                        false,
                        false,
                    );
                }
            }
            for index in prefix..extent {
                let sub = target.element(index);
                if target.is_volatile {
                    self.emit_volatile_array_copy(&sub, element_ty, &CExpr::named(&row));
                } else {
                    self.copy_array(4, &sub, row_target.address.clone());
                }
            }
            if prefix >= extent {
                self.mark_used(4, CExpr::named(&row));
            }
            return;
        }
        // A conditional fill whose arms are struct literals that need stores
        // cannot ride a C `?:`; each arm stores into one fill temporary, and
        // the temporary is copied to every covered element.
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &fill.kind
        {
            if self.conditional_struct_needs_stores(element, then_value, else_value)
            {
                let local = self.unique_local("__cl_fill");
                self.declare(4, element, &local, self.empty_value(element));
                self.emit_struct_conditional_assign(
                    &CExpr::named(&local),
                    element,
                    condition,
                    then_value,
                    else_value,
                );
                self.spread(target, &CExpr::named(&local), prefix, extent);
                return;
            }
        }
        // A struct-literal fill whose fields need stores evaluates them once
        // into a temporary and copies the value to every covered element. The
        // direct expression form would render the compound literal once per
        // element and evaluate its fields out of source order.
        if let ValueKind::StructLit { name, fields } = &fill.kind {
            if self.struct_literal_needs_stores(name, fields)
            {
                let local = self.unique_local("__cl_fill");
                self.declare(4, element, &local, self.empty_value(element));
                self.emit_struct_literal_fields(&CExpr::named(&local), element, fields);
                self.spread(target, &CExpr::named(&local), prefix, extent);
                return;
            }
        }
        // A pure fill has no effect to repeat, so its expression keeps the
        // direct per-element spelling and the existing emission pins. Its
        // planned checks already ran once before the store.
        if super::super::program::init_operand_is_pure(fill) {
            let stored = self.store_value(fill, element);
            let constant = super::super::expr::constant_fill_integer(fill);
            if compact && self.should_compact_fill(element, extent.saturating_sub(prefix), constant) {
                self.emit_compact_scalar_fill(target, element, &stored, prefix, extent, constant);
            } else {
                for index in prefix..extent {
                    self.assign(4, target.element(index).text, stored.clone());
                }
            }
            return;
        }
        // An impure fill evaluates once into a temporary and the temporary is
        // copied to each covered element. Rendering the expression per element
        // would re-run a call or conditional; the literal check already rejects
        // a non-duplicable fill value, so the copy is safe. The preparation
        // may have emitted this operand's checks already on the module path.
        let local = self.unique_local("__cl_fill");
        self.declare(4, element, &local, self.empty_value(element));
        let stored = self.store_value(fill, element);
        let local = CExpr::name(local);
        self.assign(4, local.clone(), stored);
        if prefix < extent && compact && self.should_compact_fill(element, extent - prefix, None) {
            self.emit_compact_scalar_fill(target, element, &local, prefix, extent, None);
        } else {
            self.spread(target, &local, prefix, extent);
        }
    }

    /// Stores a literal with a fill that reads the array it replaces: each
    /// written element and the fill are evaluated once into locals of their own,
    /// so nothing the size of the array stands on the stack. Returns false for a
    /// shape it does not cover.
    pub(in crate::codegen) fn emit_reread_fill(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        elements: &[graph::Value],
        fill: &Option<Box<graph::Value>>,
    ) -> bool {
        let (TyKind::Array { element, extents }, Some(fill)) = (&ty.kind, fill) else {
            return false;
        };
        let [Some(extent)] = extents[..] else {
            return false;
        };
        if matches!(element.kind, TyKind::Struct(..) | TyKind::Array { .. }) {
            return false;
        }
        self.block(4, |emitter| {
            let locals: Vec<CExpr> = elements
                .iter()
                .chain(std::iter::once(fill.as_ref()))
                .map(|value| {
                    let local = emitter.unique_local("__cl_item");
                    let stored = emitter.store_value(value, element);
                    emitter.declare(8, element, &local, stored);
                    CExpr::named(&local)
                })
                .collect();
            for (index, local) in locals.iter().take(elements.len()).enumerate() {
                emitter.assign(8, target.element(index).text, local.clone());
            }
            let value = &locals[elements.len()];
            if emitter.should_compact_fill(element, extent.saturating_sub(elements.len()), None) {
                emitter.emit_compact_scalar_fill(target, element, value, elements.len(), extent, None);
            } else {
                emitter.spread(target, value, elements.len(), extent);
            }
        });
        true
    }

    /// Copies the filled local `value` to the elements from `prefix` on.
    ///
    /// A fill that covers no element was still evaluated once; the marker then
    /// keeps the local used under the strict C build.
    fn spread(&mut self, target: &ArrayTarget, value: &CExpr, prefix: usize, extent: usize) {
        if prefix >= extent {
            self.mark_used(4, value.clone());
        }
        for index in prefix..extent {
            self.assign(4, target.element(index).text, value.clone());
        }
    }

    /// Emits the compact form of a one-extent scalar fill.
    ///
    /// A `u8`/`i8` constant fill is one `memset` from the first covered slot.
    /// Every other scalar, including `bool`, uses one `for` loop with a
    /// unique index local. The caller has already evaluated an impure fill
    /// into `value`; a pure fill's `value` is safe to repeat.
    pub(in crate::codegen) fn emit_compact_scalar_fill(
        &mut self,
        target: &ArrayTarget,
        element: &Ty,
        value: &CExpr,
        prefix: usize,
        extent: usize,
        constant: Option<i128>,
    ) {
        let covered = extent - prefix;
        if let Some(constant) = constant {
            if matches!(
                element.kind,
                TyKind::Scalar(clc_ir::ops::ScalarType::U8 | clc_ir::ops::ScalarType::I8)
            ) {
                let bytes = vec![target.element(prefix).address, CExpr::integer(constant), CExpr::integer(covered as i128)];
                self.call_runtime(4, "memset", bytes);
                return;
            }
        }
        let index = self.unique_local("__cl_fill");
        self.block(4, |emitter| {
            let counter = CDeclarator::named(CType::name(CTypeName::builtin("usize")), index.clone());
            emitter.statement(CStmt::declaration(8, counter, None));
            let index = CExpr::name(index);
            let body = emitter.nested(|emitter| {
                emitter.assign(12, CExpr::index(target.text.clone(), index.clone()), value.clone());
            });
            let start = CExpr::assign(index.clone(), CExpr::integer(prefix as i128));
            let more = CExpr::binary(BinaryToken::Less, index.clone(), CExpr::integer(extent as i128));
            let step = CExpr::postfix(PostfixToken::Increment, index);
            emitter.statement(CStmt::for_loop(8, Some(start), Some(more), Some(step), body));
        });
    }

    /// Zeroes a moved-out source: the null literal for a handle, `cl_zero`
    /// otherwise.
    pub(in crate::codegen) fn emit_move_zero(&mut self, source: &CExpr, ty: &Ty) {
        match &ty.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString => {
                self.assign(4, source.clone(), self.null_constant());
            }
            _ => self.emit_zero(source),
        }
    }

    /// Adds `cl_zero(&object);`.
    pub(in crate::codegen) fn emit_zero(&mut self, object: &CExpr) {
        self.call_runtime(4, "cl_zero", vec![CExpr::prefix(PrefixToken::AddressOf, object.clone())]);
    }

    /// True when a place is the root of a fixed-array parameter.
    ///
    /// C adjusts an array parameter to a pointer to its first element, so the
    /// parameter name is the array's address: `&(name)` would address the
    /// pointer slot and `sizeof(name)` would be the pointer's size. A
    /// projection reaches a real element or row object, which needs no
    /// adjustment, so only the bare root counts.
    pub(in crate::codegen) fn is_array_param_place(&self, place: &Place) -> bool {
        place.projections.is_empty()
            && matches!(&place.base, graph::PlaceBase::Param(name) if !self.copied_params.contains_key(name))
            && self.substitute(&place.ty).is_fixed_array()
    }

    /// The store target of a fixed-array place.
    ///
    /// A true array object is addressed with `&(name)` and measured with
    /// `sizeof(name)`. A fixed-array parameter is C-adjusted, so its name
    /// already is the array's address and the byte count comes from the
    /// element type instead.
    pub(in crate::codegen) fn array_target(&self, place: &Place, c_name: &CExpr) -> ArrayTarget {
        let is_volatile = self.fill_target_volatile(place);
        if self.is_array_param_place(place) {
            let ty = self.substitute(&place.ty);
            let bytes = self.array_param_bytes(c_name, &ty);
            return ArrayTarget {
                is_volatile,
                ..ArrayTarget::parameter(c_name.clone(), bytes)
            };
        }
        ArrayTarget {
            is_volatile,
            ..ArrayTarget::object(c_name.clone())
        }
    }

    /// The address of a fixed-array copy source.
    ///
    /// A place that roots at an adjusted array parameter already names the
    /// array's address; every other source needs the address-of operator.
    pub(in crate::codegen) fn array_source_address(&self, value: &Value, c_name: &CExpr) -> CExpr {
        if let ValueKind::Place(place) = &value.kind {
            if self.is_array_param_place(place) {
                return c_name.clone();
            }
        }
        address_of(c_name.clone())
    }

    /// The original adjusted address of a fixed-array store source.
    ///
    /// A transfer materialization wraps the place it copied into a temporary;
    /// the place's address is the caller's array, while the temporary is a
    /// different object. A source with no place root has no original address.
    pub(in crate::codegen) fn array_alias_address(&self, value: &Value) -> Option<CExpr> {
        match &value.kind {
            ValueKind::Place(_) => Some(self.array_source_address(value, &self.value(value))),
            _ => None,
        }
    }

    /// The byte count of a fixed array through its C-adjusted parameter name.
    ///
    /// `name[0]` has every extent but the first, so `sizeof(name[0])` times the
    /// first extent is the whole array's size without a `sizeof` on the
    /// adjusted pointer itself.
    pub(in crate::codegen) fn array_param_bytes(&self, c_name: &CExpr, ty: &Ty) -> CExpr {
        let row = CExpr::size_of(CExpr::index(c_name.clone(), CExpr::integer(0)));
        let TyKind::Array { extents, .. } = &ty.kind else {
            return row;
        };
        let first = extents.first().and_then(|extent| *extent).unwrap_or(1);
        CExpr::group(CExpr::binary(BinaryToken::Multiply, row, CExpr::integer(first as i128)))
    }

    /// Zeroes a moved-out place, walking a parameter's elements when the place
    /// is a C-adjusted fixed-array parameter.
    ///
    /// A parameter name cannot be passed to `cl_zero`: the macro would take
    /// `sizeof` of the adjusted pointer. The element walk zeroes each deepest
    /// element instead, which empties every handle the move transferred.
    pub(in crate::codegen) fn emit_move_zero_place(&mut self, place: &Place, source: &CExpr, ty: &Ty) {
        if self.is_array_param_place(place) {
            let TyKind::Array { element, extents } = &ty.kind else {
                return;
            };
            let dims: Vec<usize> = extents.iter().filter_map(|extent| *extent).collect();
            self.emit_array_param_zero(source, element, &dims);
            return;
        }
        self.emit_move_zero(source, ty);
    }

    /// Emits one `cl_zero` per deepest element of a fixed array.
    pub(in crate::codegen) fn emit_array_param_zero(&mut self, c_name: &CExpr, element: &Ty, extents: &[usize]) {
        match extents.split_first() {
            None => self.emit_zero(c_name),
            Some((head, tail)) => {
                for index in 0..*head {
                    self.emit_array_param_zero(
                        &CExpr::index(c_name.clone(), CExpr::integer(index as i128)),
                        element,
                        tail,
                    );
                }
            }
        }
    }
}
