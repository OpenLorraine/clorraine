//! Template copies, intrinsic arguments and call argument preparation.


use clc_front::backend::ast::BinaryOp;
use clc_front::backend::ir::{
    Value, ValueKind, TemplatePart,
};
use clc_front::backend::types::{Ty, TyKind};

use super::super::Emitter;

use super::init_helpers::{init_operand_is_pure, rebuilt};

impl<'a> Emitter<'a> {
    /// True when a module-initializer placeholder is copied into the builder.
    pub(super) fn init_template_is_string_like(ty: &Ty) -> bool {
        ty.is_param()
            || ty.is_unknown()
            || matches!(ty.kind, TyKind::Str | TyKind::StaticStr)
            || matches!(&ty.kind, TyKind::Handle(name) if name == "String")
    }

    /// Stores a template source before the copy.
    ///
    /// The source is not the view's backing, so an owned String source is
    /// released at the end of the init function. The copy gets the part
    /// builder's ownership below.
    pub(super) fn store_init_template_source(&mut self, value: &Value, guard: Option<&str>) -> Value {
        if init_operand_is_pure(value) {
            return value.clone();
        }
        let saved = std::mem::replace(&mut self.init_retain_owners, false);
        let stored = self.store_impure_init_operand(value, guard);
        self.init_retain_owners = saved;
        stored
    }

    /// Builds the internal text-conversion call a module copy uses.
    pub(super) fn init_template_text_copy(&self, value: Value) -> Value {
        let form = clc_front::backend::ir::TextForm::for_type(&value.ty);
        Value::new(
            Ty::handle("String"),
            ValueKind::Text {
                value: Box::new(value),
                form,
            },
        )
    }

    /// Binds a module copy into a retained init local.
    pub(super) fn materialize_init_template_copy(
        &mut self,
        value: &Value,
        guard: Option<&str>,
    ) -> Value {
        let zero = self.empty_state(&value.ty);
        let saved = std::mem::replace(&mut self.init_retain_owners, true);
        let (_, local) = self.materialize_init_local(value, guard, &zero);
        self.init_retain_owners = saved;
        local
    }

    /// Stores one impure intrinsic operand into an init local.
    ///
    /// The view builder reads an offset operand twice, so an operand with
    /// effects must run once before the construction; a pure operand and a
    /// fixed-array operand keep their form, because C cannot assign an array
    /// to a temporary and the renderer uses the array's pointer decay.
    pub(super) fn store_impure_intrinsic_arg(&mut self, value: &Value, guard: Option<&str>) -> Value {
        if init_operand_is_pure(value) || value.ty.is_fixed_array() {
            return value.clone();
        }
        let zero = self.empty_state(&value.ty);
        let (_, local) = self.materialize_init_local(value, guard, &zero);
        local
    }

    /// Rebuilds a call whose parts the walk already prepared.
    ///
    /// The walk visited the receiver and every argument in source order, so
    /// this pass only re-applies the fill discipline the arguments need; it
    /// never re-runs the walk, which would emit their guards a second time.
    pub(super) fn prepare_call_arguments(&mut self, value: &Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                let receiver = receiver
                    .as_deref()
                    .map(|inner| Box::new(self.prepare_walked_fill_value(inner, guard)));
                let args = args
                    .iter()
                    .map(|arg| self.prepare_walked_fill_value(arg, guard))
                    .collect();
                rebuilt(
                    value,
                    ValueKind::Call {
                        callee: callee.clone(),
                        type_args: type_args.clone(),
                        args,
                        receiver,
                    },
                )
            }
            ValueKind::ClosureCall { callable, args } => {
                let callable = Box::new(self.prepare_walked_fill_value(callable, guard));
                let args = args
                    .iter()
                    .map(|arg| self.prepare_walked_fill_value(arg, guard))
                    .collect();
                rebuilt(value, ValueKind::ClosureCall { callable, args })
            }
            ValueKind::Text { value: inner, form } => rebuilt(
                value,
                ValueKind::Text {
                    value: Box::new(self.prepare_walked_fill_value(inner, guard)),
                    form: form.clone(),
                },
            ),
            _ => value.clone(),
        }
    }

    /// True when the materializing walk would bind or store inside a value.
    ///
    /// The walk uses the answer to decide whether a lazily evaluated position
    /// — a conditional's arms or a short-circuit right operand — needs its
    /// guard structured, without emitting anything. The predicate mirrors the
    /// walk's own triggers: a fixed-array call result, an impure index, index
    /// base, dividend, divisor, or cast operand, an operand the order rule
    /// pins, an integer update whose result is read, and the same
    /// recursively. A part the walk would leave alone answers `false`, so its
    /// lazy form keeps its spelling.
    pub(super) fn init_value_needs_materialization(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Call { args, receiver, .. } => {
                let operands: Vec<&Value> = receiver.as_deref().into_iter().chain(args).collect();
                self.substitute(&value.ty).is_fixed_array()
                    || self.init_result_needs_binding(&value)
                    || receiver
                        .as_deref()
                        .is_some_and(|receiver| self.init_value_needs_materialization(receiver))
                    || args.iter().any(|arg| self.init_value_needs_materialization(arg))
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::ClosureCall { callable, args } => {
                let operands: Vec<&Value> = std::iter::once(&**callable).chain(args).collect();
                self.substitute(&value.ty).is_fixed_array()
                    || self.init_result_needs_binding(&value)
                    || self.init_value_needs_materialization(callable)
                    || args.iter().any(|arg| self.init_value_needs_materialization(arg))
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::Text { value: inner, .. } => {
                self.init_result_needs_binding(&value)
                    || self.init_value_needs_materialization(inner)
                    || self.init_operands_need_pins(&[inner])
            }
            ValueKind::Intrinsic { name, args, .. } => {
                // The walk stores an impure slice operand at the construction
                // site, so a lazily evaluated view whose offset is impure
                // needs the same structured guard as any other store.
                let operands: Vec<&Value> = args.iter().collect();
                args.iter().any(|arg| self.init_value_needs_materialization(arg))
                    || (name == "slice"
                        && args
                            .iter()
                            .any(|arg| !init_operand_is_pure(arg) && !arg.ty.is_fixed_array()))
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::Len { value: inner, .. } => {
                self.init_value_needs_materialization(inner)
                    || self.init_operands_need_pins(&[inner])
            }
            ValueKind::RawView { pointer, length, .. } => {
                let operands = [pointer.as_ref(), length.as_ref()];
                self.init_value_needs_materialization(pointer)
                    || self.init_value_needs_materialization(length)
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                let operands = [source.as_ref(), lo.as_ref(), hi.as_ref()];
                operands
                    .iter()
                    .any(|arg| self.init_value_needs_materialization(arg))
                    || operands
                        .iter()
                        .any(|arg| !init_operand_is_pure(arg) && !arg.ty.is_fixed_array())
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::Index { base, index } => {
                self.init_value_needs_materialization(base)
                    || self.init_value_needs_materialization(index)
                    || !init_operand_is_pure(base) && !base.ty.is_fixed_array()
                    || !init_operand_is_pure(index)
                    || (!base.ty.is_fixed_array() && self.init_operands_need_pins(&[&**base, &**index]))
            }
            ValueKind::Member { base, .. } => self.init_value_needs_materialization(base),
            ValueKind::Unary { operand, .. } => {
                self.integer_update(value).is_some() || self.init_value_needs_materialization(operand)
            }
            ValueKind::Binary { op, left, right } => {
                self.init_value_needs_materialization(left)
                    || self.init_value_needs_materialization(right)
                    || (matches!(op, BinaryOp::Div | BinaryOp::Rem)
                        && (!init_operand_is_pure(left) || !init_operand_is_pure(right)))
                    || (!matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                        && self.init_operands_need_pins(&[&**left, &**right]))
            }
            ValueKind::Cast { value: inner, .. } => {
                self.init_value_needs_materialization(inner) || !init_operand_is_pure(inner)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.init_value_needs_materialization(condition)
                    || self.init_value_needs_materialization(then_value)
                    || self.init_value_needs_materialization(else_value)
            }
            ValueKind::StructLit { name, fields } => {
                // A literal whose fields need statements is bound into an init
                // local wherever it stands, so a lazily evaluated position
                // prepares it like a call that writes through a destination.
                let operands: Vec<&Value> = fields.iter().map(|(_, field)| field).collect();
                self.struct_literal_needs_stores(name, fields)
                    || fields
                        .iter()
                        .any(|(_, field)| self.init_value_needs_materialization(field))
                    || (self.init_literal_stays_compound(name, fields)
                        && self.init_operands_need_pins(&operands))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.init_value_needs_materialization(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.init_value_needs_materialization(fill))
                    || self.fixed_literal_needs_pins(value)
            }
            ValueKind::TemplateBuild(pieces) => {
                self.init_result_needs_binding(&value)
                    || pieces.iter().any(|piece| match piece {
                        TemplatePart::Literal(_) => false,
                        TemplatePart::Placeholder { value: inner, .. } => {
                            self.init_value_needs_materialization(inner)
                        }
                    })
            }
            _ => false,
        }
    }

    /// True when an owned call result must bind into an init local.
    ///
    /// The walk binds a result whose owner the plan takes over, so the
    /// release pass frees it, except when the destination retains the
    /// storage (a view destination) or the value moves into a consuming
    /// callee; a lazily evaluated position prepares the same way, so this
    /// predicate gates the structured conditional and logical paths too.
    pub(super) fn init_result_needs_binding(&self, value: &Value) -> bool {
        !self.init_retain_owners && !self.init_skip_owner_binding && self.init_takes_over(value)
    }

    /// The C name of the next init-function local.
    pub(super) fn next_init_local(&mut self) -> String {
        // A user `ffi` declaration is a literal C symbol, and a block-scope
        // init local with the same spelling would shadow it. Advance the
        // counter until the reserved prefix is free, exactly as the
        // `__cl_ctmpl` template name does.
        let mut name = format!("__cl_itmp{}", self.init_locals);
        while self.is_taken_symbol(&name) {
            self.init_locals += 1;
            name = format!("__cl_itmp{}", self.init_locals);
        }
        self.init_locals += 1;
        name
    }

}
