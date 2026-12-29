//! Expression emission.
//!
//! The emitter translates an [`graph::Value`] to a C expression node. Runtime checks
//! are separate planned `Statement::Check` statements emitted before the
//! statements that need them, and abort without running the cleanup ladder, so
//! a fault never reaches generated cleanup. Because the values come from the
//! typed IR, every type is read from the value rather than inferred again
//! from the source tree.

use clc_ir::ops::{BinaryOp, UnaryOp};
use clc_ir::graph::{LenForm, Place, PlaceBase, Projection, RawViewKind, SliceForm, TextForm, Value, ValueKind};
use clc_ir::types::{Ty, TyKind};

use super::ctree::expr::{BinaryToken, CExpr, ListForm, PrefixToken};
use super::ctree::ident::{CIdent, CTypeName, Helper};
use super::ctree::ty::CType;
use super::render::{binary_token, builtin_cast, element_type, indexed, pointee, runtime_call, view_length, view_pointer};
use super::types::{type_key, value_type};
use super::Emitter;

mod calls;
mod constants;
mod operators;
mod resolve;

pub(in crate::codegen) use constants::{constant_fill_integer, constant_integer};

impl<'a> Emitter<'a> {
    // -- values --------------------------------------------------------------

    /// The C expression of a value whose evaluation is conditional.
    ///
    /// The right operand of `&&`/`||` and the arms of `?:` are evaluated only
    /// when the controlling test selects them, so the conditional form keeps
    /// that ordering explicit in the emitted expression.
    pub(in crate::codegen) fn conditional_value(&self, value: &Value) -> CExpr {
        match &value.kind {
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd,
                left,
                right,
            } => CExpr::group(CExpr::conditional(
                self.conditional_value(left),
                self.conditional_value(right),
                CExpr::integer(0),
            )),
            ValueKind::Binary {
                op: BinaryOp::LogicalOr,
                left,
                right,
            } => CExpr::group(CExpr::conditional(
                self.conditional_value(left),
                CExpr::integer(1),
                self.conditional_value(right),
            )),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let result = self.substitute(&value.ty);
                CExpr::group(CExpr::conditional(
                    self.conditional_value(condition),
                    self.conditional_arm(then_value, &result),
                    self.conditional_arm(else_value, &result),
                ))
            }
            _ => self.value(value),
        }
    }

    /// The C expression of a typed IR value.
    pub(super) fn value(&self, value: &Value) -> CExpr {
        match &value.kind {
            ValueKind::Place(place) => self.place(place),
            ValueKind::Int(number) => {
                if *number < 0 {
                    CExpr::integer(*number)
                } else {
                    self.int_literal(*number as u64, &self.substitute(&value.ty))
                }
            }
            ValueKind::Float(number) => CExpr::float(*number),
            ValueKind::Char(byte) => CExpr::integer(i128::from(*byte)),
            ValueKind::Bool(flag) => CExpr::integer(i128::from(*flag)),
            ValueKind::Null => self.null_value(&value.ty),
            ValueKind::Str(text) => text_literal(text),
            ValueKind::Path(segments) => self.path(segments),
            ValueKind::Member { base, name } => {
                // A fixed array's `.len` is its structural extent, exactly as
                // the `len` intrinsic folds it: there is no member to read and
                // the base evaluates nothing. A base recorded opaquely in a
                // generic body resolves through its instance first, so the
                // view member or structural extent is the one the instance
                // selected.
                let base_ty = self.resolved_value_ty(base);
                if let Some(extent) = folded_length(&base_ty, name) {
                    return extent;
                }
                select_member(&base_ty, self.selection_base(base), name)
            }
            ValueKind::Index { base, index } => {
                indexed(&self.resolved_value_ty(base), self.selection_base(base), self.value(index))
            }
            ValueKind::Unary { op, operand } => self.unary(*op, operand, value),
            // A short-circuit operator evaluates its right operand only when
            // the left decides to, so the right operand uses the conditional
            // form.
            ValueKind::Binary {
                op: op @ (BinaryOp::LogicalAnd | BinaryOp::LogicalOr),
                left,
                right,
            } => CExpr::group(CExpr::binary(binary_token(*op), self.value(left), self.conditional_value(right))),
            ValueKind::Binary { op, left, right } => self.binary(*op, left, right, value),
            ValueKind::Cast { value: inner, .. } => {
                let target = self.substitute(&value.ty);
                let operand = CExpr::group(self.value(inner));
                match &target.kind {
                    TyKind::Void => builtin_cast("void", operand),
                    _ if target.is_integer()
                        && matches!(self.resolved_value_ty(inner).kind, TyKind::Raw(_)) =>
                    {
                        // A direct pointer-to-integer cast warns under the
                        // host's -Werror=pointer-to-int-cast. Route through
                        // uintptr_t, the standard pointer-sized integer, so
                        // the sanctioned explicit cast stays host-clean.
                        CExpr::cast(value_type(&target, self.types), builtin_cast("uintptr_t", operand))
                    }
                    _ => CExpr::cast(value_type(&target, self.types), operand),
                }
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let result = self.substitute(&value.ty);
                CExpr::group(CExpr::conditional(
                    self.value(condition),
                    self.conditional_arm(then_value, &result),
                    self.conditional_arm(else_value, &result),
                ))
            }
            ValueKind::StructLit { name, fields } => match self.type_parameter_zero(value) {
                Some(ty) => self.zero_literal(&ty, name),
                None => self.struct_literal(&self.substitute(&value.ty), name, fields),
            },
            ValueKind::ArrayLit { elements, fill } => {
                self.array_literal(&self.substitute(&value.ty), elements, fill.as_deref())
            }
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
                let view = match kind {
                    RawViewKind::Str => CTypeName::builtin("ClStr"),
                    RawViewKind::Slice => CTypeName::slice(&type_key(&self.substitute(element))),
                };
                view_literal(view, self.value(pointer), self.value(length))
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
            // C counts in `size_t`, which is wider than `usize` on the host.
            ValueKind::SizeOf(ty) => builtin_cast("usize", CExpr::size_of_type(self.measured_type(ty))),
            ValueKind::OffsetOf { ty, field } => self.offset_of_field(ty, field),
            ValueKind::IsNaN(inner) => {
                let operand = builtin_cast("double", CExpr::group(self.value(inner)));
                CExpr::group(runtime_call("cl_isnan", vec![operand]))
            }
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
                    return match args.split_first() {
                        Some((callable, call_args)) => {
                            self.call_closure(self.call_form(value), callable, call_args, None)
                        }
                        None => CExpr::integer(0),
                    };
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
                // The allocation of a box is a helper of its own, not a name the
                // program's functions could answer to.
                if let Some(element) = self.body_plan.and_then(|plan| plan.box_element(self.sites.site(value)?)) {
                    let arguments = args.iter().map(|arg| self.value(arg)).collect();
                    return CExpr::call(CExpr::name(CIdent::helper(Helper::BoxAlloc(&type_key(element)))), arguments);
                }
                self.call(
                    self.call_form(value),
                    callee,
                    &self.value_call_type_args(value, type_args),
                    args,
                    receiver.as_deref(),
                    None,
                )
            }
            // A staged-out form never reaches a valid compile; the fallback
            // keeps the emitter total.
            ValueKind::Aggregate => CExpr::integer(0),
            ValueKind::Temp(id) if self.holds_address(*id) => pointee(CExpr::name(CIdent::temp(*id as usize))),
            ValueKind::Temp(id) => CExpr::name(CIdent::temp(*id as usize)),
        }
    }

    /// The planned `text` conversion call for `arg`.
    pub(super) fn text_form_value(&self, arg: &Value, form: &TextForm) -> CExpr {
        let value = self.value(arg);
        let converted = |name, scalar, value| runtime_call(name, vec![builtin_cast(scalar, CExpr::group(value))]);
        match form {
            TextForm::Str => text_copy(value),
            TextForm::StringCopy => runtime_call("cl_string_copy", vec![value]),
            TextForm::I32 => converted("cl_text_i32", "i32", value),
            TextForm::U32 => converted("cl_text_u32", "u32", value),
            TextForm::Bool => converted("cl_text_bool", "int", value),
            TextForm::F64 => converted("cl_text_f64", "double", value),
            TextForm::Other(key) => CExpr::call(CExpr::name(CIdent::helper(Helper::Text(key))), vec![value]),
            TextForm::Unresolved => CExpr::integer(0),
        }
    }

    /// A slice view from its source, bounds and concrete source form.
    fn slice_view(
        &self,
        source: &Value,
        lo: &Value,
        hi: &Value,
        element: &Ty,
        form: SliceForm,
    ) -> CExpr {
        let source = self.value(source);
        let storage = match form {
            SliceForm::FixedArray => source,
            SliceForm::View | SliceForm::Unresolved => view_pointer(source),
        };
        let lo = CExpr::group(self.value(lo));
        let hi = CExpr::group(self.value(hi));
        let start = CExpr::binary(BinaryToken::Add, CExpr::group(storage), lo.clone());
        let view = CTypeName::slice(&type_key(&self.substitute(element)));
        view_literal(view, start, CExpr::binary(BinaryToken::Subtract, hi, lo))
    }

    /// A `len` value in the form chosen by lowering or the concrete body
    /// plan.
    fn len_value(&self, inner: &Value, form: LenForm) -> CExpr {
        let inner = self.value(inner);
        match form {
            LenForm::ViewLen => view_length(inner),
            LenForm::StringLen => view_length(runtime_call("cl_string_view", vec![inner])),
            LenForm::CStringLen => runtime_call("cl_cstring_len", vec![inner]),
            LenForm::ArrayCount => CExpr::member(CExpr::group(inner), CIdent::runtime("count")),
            LenForm::Extent(extent) => CExpr::integer(extent as i128),
            LenForm::Zero | LenForm::Unresolved => CExpr::integer(0),
        }
    }

    /// The C type whose `sizeof` measures a concrete type.
    ///
    /// A fixed array measures the whole type. A value of it stands for its
    /// element elsewhere, which would measure one element instead.
    fn measured_type(&self, ty: &Ty) -> CType {
        let ty = self.substitute(ty);
        match &ty.kind {
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                CType::attached_array(value_type(element, self.types), extents.iter().flatten().copied().collect())
            }
            _ => value_type(&ty, self.types),
        }
    }

    /// The `offsetof` of a concrete struct field.
    fn offset_of_field(&self, ty: &Ty, field: &str) -> CExpr {
        let ty = self.substitute(ty);
        if !matches!(ty.kind, TyKind::Struct(..)) {
            return CExpr::integer(0);
        }
        builtin_cast("usize", CExpr::offset_of(value_type(&ty, self.types), CIdent::member(field)))
    }

    /// The base of a member or element selection, grouping a dereference.
    ///
    /// C binds `*` below a member or element selection, so `*(p).f` reads a
    /// member of the pointer and `*(p)[i]` indexes the pointer. The selection
    /// belongs to the pointee, so the dereference is grouped first.
    fn selection_base(&self, base: &Value) -> CExpr {
        let whole = self.value(base);
        match base.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                ..
            } => CExpr::group(whole),
            _ => whole,
        }
    }

    /// A place as a C lvalue or rvalue.
    pub(super) fn place(&self, place: &Place) -> CExpr {
        let mut whole = self.place_base(&place.base);
        let mut ty = self.substitute(&self.place_base_type(&place.base));
        for projection in &place.projections {
            let index = match projection {
                Projection::Field(field) => {
                    // A fixed array has no members: `.len` is its structural
                    // extent, exactly as the `len` intrinsic and the member
                    // value fold it. The base evaluates nothing, so the
                    // spelling is the constant.
                    if let Some(extent) = folded_length(&ty, field) {
                        whole = extent;
                        ty = Ty::usize_ty();
                    } else {
                        whole = select_member(&ty, whole, field);
                        ty = self.field_type(&ty, field);
                    }
                    continue;
                }
                Projection::Element(Some(index)) => CExpr::integer(*index as i128),
                Projection::ElementTemp(temp) => CExpr::name(CIdent::temp(*temp as usize)),
                // A run-time index does not survive on a projected place;
                // the value forms carry it instead. A projected place only
                // reaches here as an assignment target the checker bounded,
                // so element zero keeps the C total.
                Projection::Element(None) => CExpr::integer(0),
            };
            whole = indexed(&ty, whole, index);
            ty = element_type(&ty);
        }
        whole
    }

    /// The C expression of a place's root.
    fn place_base(&self, base: &PlaceBase) -> CExpr {
        let pointee = |pointer: CExpr| CExpr::group(CExpr::prefix(PrefixToken::Dereference, pointer));
        match base {
            PlaceBase::Local(name) => CExpr::name(self.local_ident(name)),
            PlaceBase::Param(name) => {
                let param = CExpr::name(self.local_ident(name));
                if self.pointer_params.contains(name) {
                    // A writable lend of a non-duplicable struct is a C
                    // pointer, so a member access dereferences first.
                    pointee(param)
                } else {
                    param
                }
            }
            PlaceBase::Global(id) => CExpr::name(self.global_symbol(id)),
            PlaceBase::Temp(id) => CExpr::name(CIdent::temp(*id as usize)),
            // A capture is reached through the lifted function's environment
            // parameter, which is always named `__env`. A pointer field is
            // dereferenced so a read or write reaches the capturing frame.
            PlaceBase::EnvField {
                field, by_pointer, ..
            } => {
                let capture = captured(field);
                if *by_pointer {
                    pointee(capture)
                } else {
                    CExpr::group(capture)
                }
            }
            // The temporary holds the address of the aliased element, so the
            // place is the dereferenced pointer.
            PlaceBase::DerefTemp { temp, .. } => pointee(CExpr::name(CIdent::temp(*temp as usize))),
        }
    }
}

/// The structural extent a `.len` of a fixed array folds to; `None` for every
/// other member and type.
fn folded_length(base: &Ty, member: &str) -> Option<CExpr> {
    match &base.kind {
        TyKind::Array { extents, .. } if member == "len" && extents.iter().all(Option::is_some) => {
            Some(CExpr::integer(extents.first().and_then(|size| *size).unwrap_or(0) as i128))
        }
        _ => None,
    }
}

/// The member `name` of `base`, an object of type `ty` or a pointer to one.
fn select_member(ty: &Ty, base: CExpr, name: &str) -> CExpr {
    let member = CIdent::member(name);
    if matches!(ty.kind, TyKind::Raw(_)) {
        CExpr::arrow(base, member)
    } else {
        CExpr::member(base, member)
    }
}

/// The field of the open lifted function's environment that holds the capture
/// `name`.
fn captured(name: &str) -> CExpr {
    CExpr::arrow(CExpr::name(CIdent::runtime("__env")), CIdent::member(name))
}

/// A view built from its two members: `((T){ pointer, (usize)(length) })`.
fn view_literal(view: CTypeName, pointer: CExpr, length: CExpr) -> CExpr {
    let members = vec![pointer, builtin_cast("usize", CExpr::group(length))];
    CExpr::group(CExpr::compound(CType::name(view), CExpr::list(ListForm::Spaced, members)))
}

/// The view of a string literal. C ends a string at its first zero byte, so a
/// literal that holds one is written with its length.
fn text_literal(bytes: &[u8]) -> CExpr {
    if !bytes.contains(&0) {
        return runtime_call("cl_str", vec![CExpr::string(bytes)]);
    }
    let pointer = CExpr::cast(CType::pointer(CType::name(CTypeName::builtin("const u8"))), CExpr::string(bytes));
    view_literal(CTypeName::builtin("ClStr"), pointer, CExpr::unsigned_integer(bytes.len() as i128))
}

/// An owned copy of the bytes of a text view.
fn text_copy(view: CExpr) -> CExpr {
    runtime_call("cl_text_str", vec![view_pointer(view.clone()), view_length(view)])
}
