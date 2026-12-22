//! Expression emission.
//!
//! The emitter translates an [`ir::Value`] to a C expression. Runtime checks
//! are separate planned `Statement::Check` statements emitted before the
//! statements that need them, and abort without running the cleanup ladder, so
//! a fault never reaches generated cleanup. Because the values come from the
//! typed IR, every type is read from the value rather than inferred again
//! from the source tree.

use clc_front::backend::ast::{BinaryOp, UnaryOp};
use clc_front::backend::ir::{LenForm, Place, PlaceBase, Projection, RawViewKind, SliceForm, TextForm, Value, ValueKind};
use clc_front::backend::types::{Ty, TyKind};

use super::render::{element_type, escape_c_string, float_literal, index_text};
use super::types::{c_type, declarator, points_to_row_or_function, type_key};
use super::drop::box_alloc_symbol;
use super::Emitter;

mod calls;
mod constants;
mod operators;

pub(in crate::codegen) use constants::{constant_fill_integer, constant_integer};

impl<'a> Emitter<'a> {
    // -- values --------------------------------------------------------------

    /// Renders a value whose evaluation is conditional.
    ///
    /// The right operand of `&&`/`||` and the arms of `?:` are evaluated only
    /// when the controlling test selects them, so the conditional spelling
    /// keeps that ordering explicit in the emitted expression.
    pub(in crate::codegen) fn conditional_value(&self, value: &Value) -> String {
        match &value.kind {
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd,
                left,
                right,
            } => format!(
                "({} ? {} : 0)",
                self.conditional_value(left),
                self.conditional_value(right)
            ),
            ValueKind::Binary {
                op: BinaryOp::LogicalOr,
                left,
                right,
            } => format!(
                "({} ? 1 : {})",
                self.conditional_value(left),
                self.conditional_value(right)
            ),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let result = self.substitute(&value.ty);
                format!(
                    "({} ? {} : {})",
                    self.conditional_value(condition),
                    self.conditional_arm(then_value, &result),
                    self.conditional_arm(else_value, &result)
                )
            }
            _ => self.value(value),
        }
    }

    /// Renders a typed IR value as a C expression.
    pub(super) fn value(&self, value: &Value) -> String {
        match &value.kind {
            ValueKind::Place(place) => self.place(place),
            ValueKind::Int(number) => {
                if *number < 0 {
                    format!("{number}")
                } else {
                    self.int_literal(*number as u64, &self.substitute(&value.ty))
                }
            }
            ValueKind::Float(number) => float_literal(*number),
            ValueKind::Char(byte) => format!("{byte}"),
            ValueKind::Bool(flag) => if *flag { "1" } else { "0" }.to_owned(),
            ValueKind::Null => self.null_value(&value.ty),
            ValueKind::Str(text) => format!("cl_str({})", escape_c_string(text.as_bytes())),
            ValueKind::Path(segments) => self.path(segments),
            ValueKind::Member { base, name } => {
                // A fixed array's `.len` is its structural extent, exactly as
                // the `len` intrinsic folds it: there is no member to read and
                // the base evaluates nothing. A base recorded opaquely in a
                // generic body resolves through its instance first, so the
                // view member or structural extent is the one the instance
                // selected.
                let base_ty = self.resolved_value_ty(base);
                if name == "len" {
                    if let TyKind::Array { extents, .. } = &base_ty.kind {
                        if extents.iter().all(Option::is_some) {
                            let extent = extents.first().and_then(|size| *size).unwrap_or(0);
                            return format!("{extent}");
                        }
                    }
                }
                let base_c = self.deref_base(base, self.value(base));
                let member = super::member_c_name(name);
                if matches!(base_ty.kind, TyKind::Raw(_)) {
                    format!("{base_c}->{member}")
                } else {
                    format!("{base_c}.{member}")
                }
            }
            ValueKind::Index { base, index } => {
                let base_c = self.deref_base(base, self.value(base));
                let index_c = self.value(index);
                index_text(&self.resolved_value_ty(base), &base_c, &index_c)
            }
            ValueKind::Unary { op, operand } => self.unary(*op, operand, value),
            // A short-circuit operator evaluates its right operand only when
            // the left decides to, so the right operand uses the conditional
            // spelling.
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd,
                left,
                right,
            } => format!("({} && {})", self.value(left), self.conditional_value(right)),
            ValueKind::Binary {
                op: BinaryOp::LogicalOr,
                left,
                right,
            } => format!("({} || {})", self.value(left), self.conditional_value(right)),
            ValueKind::Binary { op, left, right } => self.binary(*op, left, right, value),
            ValueKind::Cast { value: inner, .. } => {
                let target = self.substitute(&value.ty);
                match &target.kind {
                    TyKind::Void => format!("(void)({})", self.value(inner)),
                    _ if target.is_integer()
                        && matches!(self.resolved_value_ty(inner).kind, TyKind::Raw(_)) =>
                    {
                        // A direct pointer-to-integer cast warns under the
                        // host's -Werror=pointer-to-int-cast. Route through
                        // uintptr_t, the standard pointer-sized integer, so
                        // the sanctioned explicit cast stays host-clean.
                        format!(
                            "({})(uintptr_t)({})",
                            c_type(&target, self.types),
                            self.value(inner)
                        )
                    }
                    _ => format!("({})({})", c_type(&target, self.types), self.value(inner)),
                }
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let result = self.substitute(&value.ty);
                format!(
                    "({} ? {} : {})",
                    self.value(condition),
                    self.conditional_arm(then_value, &result),
                    self.conditional_arm(else_value, &result)
                )
            }
            ValueKind::StructLit { name, fields } => {
                self.struct_literal(&self.substitute(&value.ty), name, fields)
            }
            ValueKind::ArrayLit { elements, fill } => self.array_literal(&self.substitute(&value.ty), elements, fill),
            ValueKind::SliceView {
                source,
                lo,
                hi,
                element,
                form,
            } => {
                let form = if *form == SliceForm::Unresolved {
                    self.body_plan
                        .and_then(|plan| self.sites.site(value).and_then(|site| plan.slice_form(site)))
                        .unwrap_or(SliceForm::View)
                } else {
                    *form
                };
                self.slice_view(source, lo, hi, element, form)
            }
            ValueKind::RawView {
                kind,
                element,
                pointer,
                length,
            } => {
                let pointer = self.value(pointer);
                let length = self.value(length);
                match kind {
                    RawViewKind::Str => {
                        format!("((ClStr){{ {pointer}, (usize)({length}) }})")
                    }
                    RawViewKind::Slice => format!(
                        "((ClSlice_{}){{ {pointer}, (usize)({length}) }})",
                        type_key(&self.substitute(element))
                    ),
                }
            }
            ValueKind::Len { value: inner, form } => {
                let form = if *form == LenForm::Unresolved {
                    self.body_plan
                        .and_then(|plan| self.sites.site(value).and_then(|site| plan.len_form(site)))
                        .unwrap_or(LenForm::Zero)
                } else {
                    *form
                };
                self.len_value(inner, form)
            }
            ValueKind::SizeOf(ty) => self.size_of_type(ty),
            ValueKind::OffsetOf { ty, field } => self.offset_of_field(ty, field),
            ValueKind::IsNaN(inner) => format!("(cl_isnan((double)({})))", self.value(inner)),
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                if callee.starts_with("$cl_closure__") {
                    return self.closure_value(value, args);
                }
                if callee == "$cl_closure_call__" {
                    if let Some((callable, call_args)) = args.split_first() {
                        return self.closure_call_with_destination(
                            self.call_form(value),
                            callable,
                            call_args,
                            None,
                        );
                    }
                    return "0".to_owned();
                }
                if callee == "$cl_template__" {
                    return self.template_call(args);
                }
                if callee == "$cl_text__" {
                    let plan = self.body_plan;
                    let form = self
                        .sites
                        .site(value)
                        .and_then(|site| plan?.text_form(site))
                        .cloned()
                        .unwrap_or(TextForm::Unresolved);
                    let missing;
                    let inner = match args.first() {
                        Some(arg) => arg,
                        None => {
                            missing = Value::new(Ty::unknown(), ValueKind::Aggregate);
                            &missing
                        }
                    };
                    return self.text_form_value(inner, &form);
                }
                let box_callee = self
                    .body_plan
                    .and_then(|plan| self.sites.site(value).and_then(|site| plan.box_element(site)))
                    .map(|element| box_alloc_symbol(&type_key(element)));
                let callee = box_callee.as_deref().unwrap_or(callee);
                self.call_with_form(
                    self.call_form(value),
                    callee,
                    &self.value_call_type_args(value, type_args),
                    args,
                    receiver.as_deref(),
                )
            }
            // A staged-out form never reaches a valid compile; the fallback
            // keeps the renderer total.
            ValueKind::Aggregate => "0".to_owned(),
            ValueKind::Temp(id) => format!("__cl_tmp{id}"),
        }
    }

    /// Renders a planned `text` conversion call for `arg`.
    pub(super) fn text_form_value(&self, arg: &Value, form: &TextForm) -> String {
        let value = self.value(arg);
        match form {
            TextForm::Str => format!("cl_text_str(({value}).ptr, ({value}).len)"),
            TextForm::StringCopy => format!("cl_string_copy({value})"),
            TextForm::I32 => format!("cl_text_i32((i32)({value}))"),
            TextForm::U32 => format!("cl_text_u32((u32)({value}))"),
            TextForm::Bool => format!("cl_text_bool((int)({value}))"),
            TextForm::F64 => format!("cl_text_f64((double)({value}))"),
            TextForm::Other(key) => format!("cl_text_{key}({value})"),
            TextForm::Unresolved => "0".to_owned(),
        }
    }

    /// Renders a slice view from its source, bounds and concrete source form.
    fn slice_view(
        &self,
        source: &Value,
        lo: &Value,
        hi: &Value,
        element: &Ty,
        form: SliceForm,
    ) -> String {
        let source_c = self.value(source);
        let pointer = match form {
            SliceForm::FixedArray => source_c,
            SliceForm::View | SliceForm::Unresolved => format!("({source_c}).ptr"),
        };
        let lo_c = self.value(lo);
        let hi_c = self.value(hi);
        let offset = format!("({pointer}) + ({lo_c})");
        format!(
            "((ClSlice_{}){{ {offset}, (usize)(({hi_c}) - ({lo_c})) }})",
            type_key(&self.substitute(element))
        )
    }

    /// Renders a `len` value in the form chosen by lowering or the concrete
    /// body plan.
    fn len_value(&self, inner: &Value, form: LenForm) -> String {
        let inner_c = self.value(inner);
        match form {
            LenForm::ViewLen => format!("({inner_c}).len"),
            LenForm::StringLen => format!("(cl_string_view({inner_c})).len"),
            LenForm::CStringLen => format!("cl_cstring_len({inner_c})"),
            LenForm::ArrayCount => format!("({inner_c}).count"),
            LenForm::Extent(extent) => format!("{extent}"),
            LenForm::Zero | LenForm::Unresolved => "0".to_owned(),
        }
    }

    /// Renders a `sizeof` of a concrete type.
    ///
    /// A fixed array measures the whole type, spelled through the declarator
    /// so a function-pointer element, or a pointer to a row or a function,
    /// keeps the array's extents inside the pointer's parentheses: after them
    /// they would extend the row and measure one pointer. The declarator folds a fixed array to its element for a
    /// variable declaration, which would measure one element instead.
    fn size_of_type(&self, ty: &Ty) -> String {
        let ty = self.substitute(ty);
        match &ty.kind {
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                if matches!(element.kind, TyKind::Func(_)) || points_to_row_or_function(element) {
                    format!("sizeof({})", declarator(&ty, "", self.types))
                } else {
                    let mut text = c_type(element, self.types);
                    for extent in extents.iter().flatten() {
                        text.push_str(&format!("[{extent}]"));
                    }
                    format!("sizeof({text})")
                }
            }
            _ => format!("sizeof({})", c_type(&ty, self.types)),
        }
    }

    /// Renders an `offsetof` of a concrete struct field.
    fn offset_of_field(&self, ty: &Ty, field: &str) -> String {
        let ty = self.substitute(ty);
        if !matches!(ty.kind, TyKind::Struct(..)) {
            return "0".to_owned();
        }
        format!(
            "offsetof({}, {})",
            c_type(&ty, self.types),
            super::member_c_name(field)
        )
    }

    /// Renders a base expression, parenthesizing a dereference.
    ///
    /// C binds `*` below a member or element selection, so `*(p).f` reads a
    /// member of the pointer and `*(p)[i]` indexes the pointer. The selection
    /// belongs to the pointee, so the dereference text is grouped first.
    fn deref_base(&self, base: &Value, base_c: String) -> String {
        if matches!(
            base.kind,
            ValueKind::Unary {
                op: UnaryOp::Deref,
                ..
            }
        ) {
            format!("({base_c})")
        } else {
            base_c
        }
    }

    /// Renders a place as a C lvalue or rvalue.
    pub(super) fn place(&self, place: &Place) -> String {
        let mut text = self.place_base(&place.base);
        let mut ty = self.substitute(&self.place_base_type(&place.base));
        for projection in &place.projections {
            match projection {
                Projection::Field(field) => {
                    // A fixed array has no members: `.len` is its structural
                    // extent, exactly as the `len` intrinsic and the member
                    // value fold it. The base evaluates nothing, so the
                    // spelling is the constant.
                    if field == "len" {
                        if let TyKind::Array { extents, .. } = &ty.kind {
                            if extents.iter().all(Option::is_some) {
                                let extent = extents.first().and_then(|size| *size).unwrap_or(0);
                                text = format!("{extent}");
                                ty = Ty::usize_ty();
                                continue;
                            }
                        }
                    }
                    let through_raw = matches!(ty.kind, TyKind::Raw(_));
                    let member = super::member_c_name(field);
                    text = if through_raw {
                        format!("{text}->{member}")
                    } else {
                        format!("{text}.{member}")
                    };
                    ty = self.field_type(&ty, field);
                }
                Projection::Element(Some(index)) => {
                    text = index_text(&ty, &text, &index.to_string());
                    ty = element_type(&ty);
                }
                Projection::ElementTemp(temp) => {
                    text = index_text(&ty, &text, &format!("__cl_tmp{temp}"));
                    ty = element_type(&ty);
                }
                Projection::Element(None) => {
                    // A run-time index does not survive on a projected place;
                    // the value forms carry it instead. A projected place only
                    // reaches here as an assignment target the checker bounded,
                    // so element zero keeps the C total.
                    text = index_text(&ty, &text, "0");
                    ty = element_type(&ty);
                }
            }
        }
        text
    }

    /// The C spelling of a place's root.
    fn place_base(&self, base: &PlaceBase) -> String {
        match base {
            PlaceBase::Local(name) => self
                .local_names
                .get(name)
                .cloned()
                .unwrap_or_else(|| super::sanitize_identifier(name)),
            PlaceBase::Param(name) => {
                let c_name = self
                    .local_names
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| super::sanitize_identifier(name));
                if self.pointer_params.contains(name) {
                    // A writable lend of a non-duplicable struct is a C
                    // pointer, so a member access dereferences first.
                    format!("(*{c_name})")
                } else {
                    c_name
                }
            }
            PlaceBase::Global(id) => self.global_symbol(id),
            PlaceBase::Temp(id) => format!("__cl_tmp{id}"),
            // A capture is reached through the lifted function's environment
            // parameter, which is always named `__env`. A pointer field is
            // dereferenced so a read or write reaches the capturing frame.
            PlaceBase::EnvField {
                field, by_pointer, ..
            } => {
                let member = super::member_c_name(field);
                if *by_pointer {
                    format!("(*__env->{member})")
                } else {
                    format!("(__env->{member})")
                }
            }
            // The temporary holds the address of the aliased element, so the
            // place is the dereferenced pointer.
            PlaceBase::DerefTemp { temp, .. } => format!("(*__cl_tmp{temp})"),
        }
    }

    /// The declared type of a place's root.
    ///
    /// A compiler temporary whose recorded type is still opaque resolves
    /// through the value that fills it, so a projected place rooted at such a
    /// temporary reads the instance's concrete type.
    pub(super) fn place_base_type(&self, base: &PlaceBase) -> Ty {
        match base {
            PlaceBase::Local(name) => self
                .function
                .and_then(|function| {
                    function.locals.iter().find(|local| &local.name == name)
                })
                .map(|local| local.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Param(name) => self
                .function
                .and_then(|function| {
                    function.params.iter().find(|param| &param.name == name)
                })
                .map(|param| param.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Global(id) => self
                .declarations
                .globals
                .get(id)
                .map(|global| global.ty.clone())
                .unwrap_or_else(Ty::unknown),
            PlaceBase::Temp(id) => {
                let recorded = self
                    .function
                    .and_then(|function| function.temps.get(*id as usize).cloned())
                    .unwrap_or_else(Ty::unknown);
                self.temp_type(*id, &recorded)
            }
            // The environment field carries its own captured type, so the
            // emitter spells a projected field without a site lookup.
            PlaceBase::EnvField { ty, .. } => ty.clone(),
            // The alias carries the type of the value the address points at.
            PlaceBase::DerefTemp { ty, .. } => ty.clone(),
        }
    }

    /// The type of a field selected from `base`, following a raw pointer.
    ///
    /// A generic struct declares its fields in terms of its type parameters, so
    /// the instance's type arguments are substituted into the declaration, and
    /// the enclosing generic context's substitution is applied on top. This
    /// keeps a projected field concrete (`Pair<i32>.first` is `i32`) so a later
    /// projection or index picks the right C type.
    pub(super) fn field_type(&self, base: &Ty, field: &str) -> Ty {
        match &base.kind {
            TyKind::Struct(..) => self
                .declarations
                .instance_field(base, field)
                .map(|declared| self.substitute(&declared))
                .unwrap_or_else(Ty::unknown),
            TyKind::Raw(inner) => self.field_type(inner, field),
            // A view's ABI members resolve through the shared rule, so a
            // substituted member read types for the store's conversion.
            _ => clc_front::backend::types::view_member_ty(base, field).unwrap_or_else(Ty::unknown),
        }
    }

    /// The type of a place after the active instance substitution.
    ///
    /// A place recorded in a generic body can still be opaque at the emission
    /// — a member of the element placeholder, for example — so the recorded
    /// type is resolved through the base and its projections exactly as the
    /// value resolver walks them. A store's drop decision must see the
    /// resolved type, or the owner it overwrites is never released.
    pub(super) fn resolved_place_ty(&self, place: &Place) -> Ty {
        let ty = self.substitute(&place.ty);
        if !ty.is_unknown() {
            return ty;
        }
        let mut current = self.substitute(&self.place_base_type(&place.base));
        for projection in &place.projections {
            if current.is_unknown() {
                return ty;
            }
            current = match projection {
                Projection::Field(field) => self.field_type(&current, field),
                Projection::Element(_) | Projection::ElementTemp(_) => element_type(&current),
            };
        }
        if current.is_unknown() {
            ty
        } else {
            current
        }
    }

    /// True when a text view's pointer member read reaches a raw destination.
    ///
    /// The member's C field is a `const u8 *` while its checked type is the
    /// plain `raw u8` such a destination holds, so C rejects the store as a
    /// discarded qualifier; the store spells the sanctioned cast instead. A
    /// slice's pointer member is already a mutable pointer, and a `cstring`
    /// destination keeps its own member conversion.
    pub(super) fn raw_text_view_pointer(&self, value: &Value, destination: &Ty) -> bool {
        if !matches!(self.substitute(destination).kind, TyKind::Raw(_)) {
            return false;
        }
        match &value.kind {
            ValueKind::Member { base, name } => {
                name == "ptr"
                    && matches!(
                        self.resolved_value_ty(base).kind,
                        TyKind::Str | TyKind::StaticStr
                    )
            }
            // The dotted spelling lowers to a place whose final projection is
            // the member read, so the type the projection selects from
            // decides the base, exactly as the place renderer walks it.
            ValueKind::Place(place) => {
                let Some((Projection::Field(name), rest)) = place.projections.split_last() else {
                    return false;
                };
                if name != "ptr" {
                    return false;
                }
                let mut current = self.substitute(&self.place_base_type(&place.base));
                for projection in rest {
                    if current.is_unknown() {
                        return false;
                    }
                    current = match projection {
                        Projection::Field(field) => self.field_type(&current, field),
                        Projection::Element(_) | Projection::ElementTemp(_) => {
                            element_type(&current)
                        }
                    };
                }
                matches!(current.kind, TyKind::Str | TyKind::StaticStr)
            }
            _ => false,
        }
    }

    /// The type of a value after instance substitution, following projections.
    ///
    /// A projection recorded in a generic body carries the opaque type: the
    /// field cannot be resolved until the instance's type arguments are known.
    /// The substituted base makes it concrete, so the projection resolves
    /// through the same field lookup the place renderer walks and the `len`
    /// fold sees the real type.
    pub(super) fn resolved_value_ty(&self, value: &Value) -> Ty {
        let ty = self.substitute(&value.ty);
        if !ty.is_unknown() {
            return ty;
        }
        match &value.kind {
            ValueKind::Member { base, name } => {
                let base_ty = self.resolved_value_ty(base);
                let field = self.field_type(&base_ty, name);
                if field.is_unknown() {
                    ty
                } else {
                    field
                }
            }
            // A store target's pointer records the pointee type, which the
            // operand's projection chain carries. A generic declaration records
            // that type opaquely, so the address resolves through the element
            // or member the instance substitutes.
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => self.resolved_value_ty(operand),
            // A raw-deref read names its pointee, so a chain such as
            // `(*h.p).n` resolves the field type the division and index checks
            // need. A non-raw deref keeps the opaque type.
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand_ty = self.resolved_value_ty(operand);
                match operand_ty.kind {
                    TyKind::Raw(inner) => (*inner).clone(),
                    _ => ty,
                }
            }
            ValueKind::Index { base, .. } => {
                let base_ty = self.resolved_value_ty(base);
                let element = element_type(&base_ty);
                if element.is_unknown() {
                    ty
                } else {
                    element
                }
            }
            // A conditional selects one arm at run time, so the projection
            // resolves only when both arms name the same substituted type; a
            // mixed pair stays opaque and keeps the existing behavior.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                // A `null` arm carries the other arm's nullable type. The type
                // stage leaves the conditional opaque when the owning arm is
                // still a generic projection, so resolving the non-null arm
                // here gives the temporary the instance's concrete shape.
                if matches!(then_value.kind, ValueKind::Null)
                    || matches!(else_value.kind, ValueKind::Null)
                {
                    let other = if matches!(then_value.kind, ValueKind::Null) {
                        else_value
                    } else {
                        then_value
                    };
                    let mut other_ty = self.resolved_value_ty(other);
                    if !other_ty.is_unknown() {
                        other_ty.nullable = true;
                        return other_ty;
                    }
                    return ty;
                }
                let then_ty = self.resolved_value_ty(then_value);
                let else_ty = self.resolved_value_ty(else_value);
                if then_ty.is_unknown() || else_ty.is_unknown() {
                    ty
                } else if then_ty == else_ty {
                    then_ty
                } else if then_ty.kind == else_ty.kind {
                    // One arm may be the nullable spelling of the other's
                    // concrete type (`String` versus `String?`). The selected
                    // arm's value is exactly that type widened by the empty
                    // value, so the conditional takes the nullable spelling.
                    let mut merged = then_ty;
                    merged.nullable = merged.nullable || else_ty.nullable;
                    merged
                } else {
                    ty
                }
            }
            // A projected read carries the same opacity: the place's root
            // type is substituted and its projections walk like the place
            // renderer's, so `(*b).s` resolves through the instance.
            ValueKind::Place(place) => {
                let mut resolved = self.substitute(&self.place_base_type(&place.base));
                for projection in &place.projections {
                    resolved = match projection {
                        Projection::Field(field) => self.field_type(&resolved, field),
                        Projection::Element(_) | Projection::ElementTemp(_) => {
                            element_type(&resolved)
                        }
                    };
                }
                if resolved.is_unknown() {
                    ty
                } else {
                    resolved
                }
            }
            // A compiler temporary's recorded type can still be opaque when a
            // generic body created it for an unresolved value; the fill
            // resolves it, exactly as the place resolver resolves a projected
            // place.
            ValueKind::Temp(id) => self.temp_type(*id, &ty),
            _ => ty,
        }
    }

    /// True when a value carries the null literal's nullable-unknown shape.
    ///
    /// A compiler temporary records the opaque type its generic body wrote; the
    /// instance's fill resolves it, exactly as the declaration does. Judging
    /// the resolved type keeps a materialized `take` carrier from being rendered
    /// as the parameter's empty value just because the generic spelling was
    /// opaque and nullable.
    pub(super) fn is_null_shaped(&self, value: &Value) -> bool {
        clc_front::backend::types::is_null_shaped(&self.resolved_value_ty(value))
    }
}
