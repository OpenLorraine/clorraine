//! Array assignment, fills, zero moves and the array target spelling.


use clc_front::backend::ir::{self, Place, PlaceBase, Value, ValueKind};
use clc_front::backend::ast::UnaryOp;
use clc_front::backend::types::{Ty, TyKind};

use super::super::render::element_type;
use super::super::types::declarator;
use super::super::Emitter;
use super::{FILL_COMPACT_THRESHOLD, FILL_LOOP_THRESHOLD};
use super::queries::stable_storage_value;
use super::zero_fill::nested_zero_fill;
use super::ArrayTarget;

impl<'a> Emitter<'a> {
    /// Emits an array literal as element-by-element assignments to a place.
    pub(in crate::codegen) fn emit_array_assign(
        &mut self,
        target: &Place,
        ty: &Ty,
        elements: &[ir::Value],
        fill: &Option<Box<ir::Value>>,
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
    pub(in crate::codegen) fn emit_volatile_array_copy(&mut self, target: &ArrayTarget, ty: &Ty, source: &str) {
        let TyKind::Array { element, extents } = &ty.kind else {
            return;
        };
        let extent = extents.first().and_then(|size| *size).unwrap_or(0);
        if extents.len() <= 1 {
            for index in 0..extent {
                self.push(&format!(
                    "    {}[{index}] = {source}[{index}];",
                    target.text
                ));
            }
            return;
        }
        let inner = Ty::array((**element).clone(), extents[1..].to_vec());
        for index in 0..extent {
            let sub = target.element(index);
            self.emit_volatile_array_copy(&sub, &inner, &format!("{source}[{index}]"));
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
        if target.is_volatile && !self.planned_or(self.store_owned(), || self.init_carries_owner(value)) {
            if stable_storage_value(value) {
                self.emit_guards(value);
                let value_c = self.store_text(value, ty);
                if value_c == target.text {
                    return;
                }
                self.emit_volatile_array_copy(target, ty, &value_c);
                return;
            }
            let row = self.unique_local("__cl_fillrow");
            self.push(&format!(
                "    {} = {};",
                declarator(ty, &row, self.types),
                self.empty_state(ty)
            ));
            let row_target = ArrayTarget::object(&row);
            self.emit_fixed_array_assign_to(&row_target, ty, value, false, false);
            self.emit_volatile_array_copy(target, ty, &row);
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
            .any(|projection| matches!(projection, ir::Projection::Field(_)))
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
            if self.globals.get(id).is_some_and(|global| global.volatile) {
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
            if self.globals.get(id).is_some_and(|global| global.volatile) {
                return true;
            }
        }
        let mut ty = self.substitute(&self.place_base_type(&place.base));
        for projection in &place.projections {
            match projection {
                ir::Projection::Field(field) => {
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
                    // A volatile field is emitted as a C `volatile` member.
                    // A `volatile raw T` field spells `volatile T *`, so a
                    // member behind it is volatile too; the conservative
                    // walk matches the emitted C.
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
        self.structs.get(name).is_some_and(|decl| {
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
    /// any element or member of one. A plain raw dereference does not add the
    /// qualifier. A `volatile raw T` field is different: the emitter spells it
    /// `volatile T *`, so the field predicate already marks the pointee.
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
            ValueKind::Materialize { value, .. } => self.value_storage_volatile(value),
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
                TyKind::Scalar(clc_front::backend::ast::ScalarType::U8 | clc_front::backend::ast::ScalarType::I8)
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
        elements: &[ir::Value],
        fill: &Option<Box<ir::Value>>,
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
        elements: &[ir::Value],
        fill: &Option<Box<ir::Value>>,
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
            let element_owned = self.planned_or(self.part_owned(value), || self.init_saves(value) || self.init_moves_sources(value));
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
                    self.emit_conditional_move_assign(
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
            // guards where it evaluated the operand; the store core must not
            // emit the same division or bounds check a second time.
            self.emit_guards(value);
            let lowered = self.store_text(value, element);
            self.push(&format!("    {} = {lowered};", sub.text));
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
                self.push(&format!(
                    "    memset({}, 0, {} * {});",
                    first.address,
                    extent - prefix,
                    first.bytes
                ));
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
            self.push(&format!(
                "    {} = {};",
                declarator(element_ty, &row, self.types),
                self.empty_state(element_ty)
            ));
            let row_target = ArrayTarget::object(&row);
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
                    self.emit_volatile_array_copy(&sub, element_ty, &row);
                } else {
                    self.push(&format!(
                        "    memcpy({}, &({row}), {});",
                        sub.address, sub.bytes
                    ));
                }
            }
            if prefix >= extent {
                self.push(&format!("    if (sizeof({row})) {{ }}"));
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
                self.push(&format!(
                    "    {} = {};",
                    declarator(element, &local, self.types),
                    self.empty_state(element)
                ));
                self.emit_struct_conditional_assign(
                    &local,
                    element,
                    condition,
                    then_value,
                    else_value,
                );
                if prefix >= extent {
                    self.push(&format!("    if (sizeof({local})) {{ }}"));
                }
                for index in prefix..extent {
                    self.push(&format!("    {}[{index}] = {local};", target.text));
                }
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
                self.push(&format!(
                    "    {} = {};",
                    declarator(element, &local, self.types),
                    self.empty_state(element)
                ));
                self.emit_struct_literal_fields(&local, element, fields);
                // A fill that covers no slot still evaluates once; the marker
                // keeps the filled local read under the strict C build.
                if prefix >= extent {
                    self.push(&format!("    if (sizeof({local})) {{ }}"));
                }
                for index in prefix..extent {
                    self.push(&format!("    {}[{index}] = {local};", target.text));
                }
                return;
            }
        }
        // A pure fill has no effect to repeat, so its expression keeps the
        // direct per-element spelling and the existing emission pins. Its
        // operand guards still run once, before the first store: the pure
        // branch used to return before the guard step and dropped bounds,
        // division, and float-to-integer checks.
        if super::super::program::init_operand_is_pure(fill) {
            self.emit_guards(fill);
            let lowered = self.store_text(fill, element);
            let constant = super::super::expr::constant_fill_integer(fill);
            if compact && self.should_compact_fill(element, extent.saturating_sub(prefix), constant) {
                self.emit_compact_scalar_fill(target, element, &lowered, prefix, extent, constant);
            } else {
                for index in prefix..extent {
                    self.push(&format!("    {}[{index}] = {lowered};", target.text));
                }
            }
            return;
        }
        // An impure fill evaluates once into a temporary and the temporary is
        // copied to each covered element. Rendering the expression per element
        // would re-run a call or conditional; the literal check already rejects
        // a non-duplicable fill value, so the copy is safe. The preparation
        // may have guarded this operand already on the module path.
        self.emit_guards(fill);
        let local = self.unique_local("__cl_fill");
        self.push(&format!(
            "    {} = {};",
            declarator(element, &local, self.types),
            self.empty_state(element)
        ));
        let lowered = self.store_text(fill, element);
        self.push(&format!("    {local} = {lowered};"));
        if prefix >= extent {
            self.push(&format!("    if (sizeof({local})) {{ }}"));
        } else if compact
            && self.should_compact_fill(element, extent.saturating_sub(prefix), None)
        {
            self.emit_compact_scalar_fill(target, element, &local, prefix, extent, None);
        } else {
            for index in prefix..extent {
                self.push(&format!("    {}[{index}] = {local};", target.text));
            }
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
        value: &str,
        prefix: usize,
        extent: usize,
        constant: Option<i128>,
    ) {
        let covered = extent - prefix;
        if let Some(constant) = constant {
            if matches!(
                element.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::U8 | clc_front::backend::ast::ScalarType::I8)
            ) {
                self.push(&format!(
                    "    memset(&({}[{prefix}]), {constant}, {covered});",
                    target.text
                ));
                return;
            }
        }
        let index = self.unique_local("__cl_fill");
        self.push("    {");
        self.push(&format!("        usize {index};"));
        self.push(&format!(
            "        for ({index} = {prefix}; {index} < {extent}; {index}++) {{"
        ));
        self.push(&format!("            {}[{index}] = {value};", target.text));
        self.push("        }");
        self.push("    }");
    }

    /// Zeroes a moved-out source: the null literal for a handle, `cl_zero`
    /// otherwise.
    pub(in crate::codegen) fn emit_move_zero(&mut self, source: &str, ty: &Ty) {
        match &ty.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString => {
                let null = self.null_literal();
                self.push(&format!("    {source} = {null};"));
            }
            _ => self.push(&format!("    cl_zero(&{source});")),
        }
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
            && matches!(place.base, ir::PlaceBase::Param(_))
            && self.substitute(&place.ty).is_fixed_array()
    }

    /// The store target of a fixed-array place.
    ///
    /// A true array object is addressed with `&(name)` and measured with
    /// `sizeof(name)`. A fixed-array parameter is C-adjusted, so its name
    /// already is the array's address and the byte count comes from the
    /// element type instead.
    pub(in crate::codegen) fn array_target(&self, place: &Place, c_name: &str) -> ArrayTarget {
        let is_volatile = self.fill_target_volatile(place);
        if self.is_array_param_place(place) {
            let ty = self.substitute(&place.ty);
            return ArrayTarget {
                text: c_name.to_owned(),
                address: c_name.to_owned(),
                bytes: self.array_param_bytes(c_name, &ty),
                is_volatile,
            };
        }
        ArrayTarget {
            is_volatile,
            ..ArrayTarget::object(c_name)
        }
    }

    /// The address of a fixed-array copy source.
    ///
    /// A place that roots at an adjusted array parameter already names the
    /// array's address; every other source needs the address-of operator.
    pub(in crate::codegen) fn array_source_address(&self, value: &Value, c_name: &str) -> String {
        if let ValueKind::Place(place) = &value.kind {
            if self.is_array_param_place(place) {
                return c_name.to_owned();
            }
        }
        format!("&({c_name})")
    }

    /// The original adjusted address of a fixed-array store source.
    ///
    /// A transfer materialization wraps the place it copied into a temporary;
    /// the place's address is the caller's array, while the temporary is a
    /// different object. A source with no place root has no original address.
    pub(in crate::codegen) fn array_alias_address(&self, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::Place(_) => Some(self.array_source_address(value, &self.value(value))),
            ValueKind::Materialize { value: inner, .. } => self.array_alias_address(inner),
            _ => None,
        }
    }

    /// The byte count of a fixed array through its C-adjusted parameter name.
    ///
    /// `name[0]` has every extent but the first, so `sizeof(name[0])` times the
    /// first extent is the whole array's size without a `sizeof` on the
    /// adjusted pointer itself.
    pub(in crate::codegen) fn array_param_bytes(&self, c_name: &str, ty: &Ty) -> String {
        let TyKind::Array { extents, .. } = &ty.kind else {
            return format!("sizeof({c_name}[0])");
        };
        let first = extents.first().and_then(|extent| *extent).unwrap_or(1);
        format!("(sizeof({c_name}[0]) * {first})")
    }

    /// Zeroes a moved-out place, walking a parameter's elements when the place
    /// is a C-adjusted fixed-array parameter.
    ///
    /// A parameter name cannot be passed to `cl_zero`: the macro would take
    /// `sizeof` of the adjusted pointer. The element walk zeroes each deepest
    /// element instead, which empties every handle the move transferred.
    pub(in crate::codegen) fn emit_move_zero_place(&mut self, place: &Place, source: &str, ty: &Ty) {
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
    pub(in crate::codegen) fn emit_array_param_zero(&mut self, c_name: &str, element: &Ty, extents: &[usize]) {
        match extents.split_first() {
            None => self.push(&format!("    cl_zero(&{c_name});")),
            Some((head, tail)) => {
                for index in 0..*head {
                    self.emit_array_param_zero(
                        &format!("{c_name}[{index}]"),
                        element,
                        tail,
                    );
                }
            }
        }
    }
}
