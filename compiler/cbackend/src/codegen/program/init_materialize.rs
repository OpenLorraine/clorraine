//! Materialization of one initializer value before its store.


use clc_front::backend::ast::BinaryOp;
use clc_front::backend::ir::{
    Place, PlaceBase, Value, ValueKind, TemplatePart,
};
use clc_front::backend::own::OperandClass;
use clc_front::backend::types::Ty;

use super::super::types::declarator;
use super::super::Emitter;

use super::{ViewSelect};
use super::init_helpers::{init_operand_is_pure, rebuilt, stored_init_read_name};

impl<'a> Emitter<'a> {
    /// Materializes one module-initializer value for emission.
    ///
    /// The walk visits each sub-expression in source evaluation order and
    /// prepares it where it stands:
    ///
    /// - a fixed-array-returning call has no C expression form — the callee
    ///   writes through a hidden destination — so it binds into a fresh init
    ///   local and the local reads where the call stood;
    /// - an impure index, index base, dividend, divisor, or cast operand
    ///   stores once into an init local, and the guard that checks it is
    ///   emitted right there, so the guard and the read share one evaluation
    ///   and a later operand's effects cannot run before an earlier operand's
    ///   trap;
    /// - a conditional whose part binds or stores keeps the lazily evaluated
    ///   position lazy: the condition stores once and each part runs under its
    ///   branch guard;
    /// - a short-circuit operand whose right side binds or stores restructures
    ///   so the right side runs under the left operand's decision, with the
    ///   operator's left-decided result (`false` for `&&`, `true` for `||`)
    ///   when the left side already decides;
    /// - array-literal elements, struct-literal fields, template placeholders,
    ///   call arguments, and intrinsic arguments are walked too, because a
    ///   destination-less call or a double-evaluated operand can hide in any
    ///   of them.
    ///
    /// A part that needs nothing keeps its spelling, so a program the batch
    /// does not affect re-emits byte-identically.
    pub(super) fn materialize_init_value(&mut self, value: &Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                // The parameter modes decide which arguments move into the
                // callee before the arguments are prepared: nothing in a
                // consumed argument's subtree records an owner, because the
                // callee frees the value. The parameter types let an owned
                // argument at a view parameter bind first: its widening tests
                // the value, so the guard has to read a place.
                // The plan records each formal's mode; an argument a `take`
                // formal consumes is the callee's, so its subtree registers
                // no owner.
                let modes = self.init_call_modes(&value);
                let expected = self.call_expected_types(callee, receiver.as_deref());
                // A declared callee's formals under the call's own type
                // arguments decide whether a `take` argument widens to a view.
                let formals = if self.callee_func_type(callee, receiver.as_deref()).is_some() {
                    expected.clone()
                } else {
                    self.instance_param_types(callee, type_args)
                };
                // Strict left-to-right order: the callable value, when the
                // call goes through one, and then each argument is pinned
                // where a later operand could observe or change it.
                let operands: Vec<&Value> = receiver.as_deref().into_iter().chain(args).collect();
                let classes = self.init_operand_classes(&operands);
                let receiver = receiver.as_deref().map(|inner| {
                    let walked = self.materialize_init_value(inner, guard);
                    Box::new(self.pin_init_operand(walked, &classes[1..], guard))
                });
                let first_arg = usize::from(receiver.is_some());
                let mut written: Vec<Value> = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    // A String passed to a `take` view parameter is only lent:
                    // the callee receives a view, so the initializer keeps and
                    // releases the String like any other lent temporary.
                    let widened = formals
                        .as_ref()
                        .and_then(|types| types.get(index))
                        .is_some_and(|formal| self.widens_owned_text(arg, formal));
                    let consumed = !widened
                        && modes.as_ref().and_then(|modes| modes.get(index))
                            == Some(&clc_front::backend::ast::Mode::Take);
                    let restore = self.init_skip_owner_binding;
                    if consumed {
                        self.init_skip_owner_binding = true;
                    }
                    let walked = self.materialize_init_value(arg, guard);
                    let walked = if self.init_retain_owners && !consumed {
                        let (retained, moves) = self.retain_view_member_root(&walked, true, guard);
                        self.init_pending_move_outs.extend(moves);
                        retained
                    } else {
                        walked
                    };
                    let prepared = match expected.as_ref().and_then(|types| types.get(index)) {
                        Some(expected)
                            if self.nullable_view_argument_needs_binding(&walked, expected) =>
                        {
                            self.bind_nullable_view_argument(&walked, guard)
                        }
                        _ => walked,
                    };
                    let later = &classes[first_arg + index + 1..];
                    written.push(self.pin_init_operand(prepared, later, guard));
                    self.init_skip_owner_binding = restore;
                }
                let args = written;
                let rewritten = rebuilt(
                    value,
                    ValueKind::Call {
                        callee: callee.clone(),
                        type_args: type_args.clone(),
                        args,
                        receiver,
                    },
                );
                if self.substitute(&value.ty).is_fixed_array() {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                // An owned result used by a larger expression binds into an
                // init local too, so the release pass frees it; a view
                // destination retains it instead.
                if self.init_result_needs_binding(&value) {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                rewritten
            }
            ValueKind::Text { value: inner, form } => {
                let inner = self.materialize_init_value(inner, guard);
                let inner = if self.init_retain_owners {
                    let (retained, moves) = self.retain_view_member_root(&inner, true, guard);
                    self.init_pending_move_outs.extend(moves);
                    retained
                } else {
                    inner
                };
                let operands = [&inner];
                let classes = self.init_operand_classes(&operands);
                let inner = self.pin_init_operand(inner, &classes[1..], guard);
                let rewritten = rebuilt(
                    value,
                    ValueKind::Text {
                        value: Box::new(inner),
                        form: form.clone(),
                    },
                );
                if self.init_result_needs_binding(&value) {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                rewritten
            }
            ValueKind::ClosureCall { callable, args } => {
                // A closure value carries its own parameter modes, exactly as
                // a func-typed global or field does.
                // The plan records each formal's mode; an argument a `take`
                // formal consumes is the callee's, so its subtree registers
                // no owner.
                let modes = self.init_call_modes(&value);
                let operands: Vec<&Value> = std::iter::once(&**callable).chain(args).collect();
                let classes = self.init_operand_classes(&operands);
                let walked = self.materialize_init_value(callable, guard);
                let callable = Box::new(self.pin_init_operand(walked, &classes[1..], guard));
                let mut written: Vec<Value> = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    let consumed = modes.as_ref().and_then(|modes| modes.get(index))
                        == Some(&clc_front::backend::ast::Mode::Take);
                    let restore = self.init_skip_owner_binding;
                    if consumed {
                        self.init_skip_owner_binding = true;
                    }
                    let walked = self.materialize_init_value(arg, guard);
                    let walked = if self.init_retain_owners && !consumed {
                        let (retained, moves) = self.retain_view_member_root(&walked, true, guard);
                        self.init_pending_move_outs.extend(moves);
                        retained
                    } else {
                        walked
                    };
                    written.push(self.pin_init_operand(walked, &classes[index + 2..], guard));
                    self.init_skip_owner_binding = restore;
                }
                let rewritten = rebuilt(
                    value,
                    ValueKind::ClosureCall {
                        callable,
                        args: written,
                    },
                );
                if self.substitute(&value.ty).is_fixed_array() {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                if self.init_result_needs_binding(&value) {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                rewritten
            }
            ValueKind::SliceView {
                source,
                lo,
                hi,
                element,
                form,
            } => {
                let mut args = vec![
                    source.as_ref().clone(),
                    lo.as_ref().clone(),
                    hi.as_ref().clone(),
                ];
                let operands: Vec<&Value> = args.iter().collect();
                let classes = self.init_operand_classes(&operands);
                let mut walked_args: Vec<Value> = Vec::with_capacity(args.len());
                for (index, arg) in args.iter().enumerate() {
                    let walked = self.materialize_init_value(arg, guard);
                    let walked = if self.init_retain_owners {
                        let (retained, moves) = self.retain_view_member_root(&walked, true, guard);
                        self.init_pending_move_outs.extend(moves);
                        retained
                    } else {
                        walked
                    };
                    walked_args.push(self.pin_init_operand(walked, &classes[index + 1..], guard));
                }
                args = walked_args;
                if guard.is_none() {
                    self.emit_slice_guard_condition(&args);
                }
                let mut args = args.into_iter();
                let source = args.next().unwrap_or_else(|| Value::new(Ty::unknown(), ValueKind::Aggregate));
                let lo = args.next().unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
                let hi = args.next().unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
                rebuilt(
                    value,
                    ValueKind::SliceView {
                        source: Box::new(source),
                        lo: Box::new(lo),
                        hi: Box::new(hi),
                        element: element.clone(),
                        form: *form,
                    },
                )
            }
            ValueKind::RawView {
                kind,
                element,
                pointer,
                length,
            } => {
                let operands = [pointer.as_ref(), length.as_ref()];
                let classes = self.init_operand_classes(&operands);
                let pointer = self.materialize_init_value(pointer, guard);
                let pointer = if self.init_retain_owners {
                    let (retained, moves) = self.retain_view_member_root(&pointer, true, guard);
                    self.init_pending_move_outs.extend(moves);
                    retained
                } else {
                    pointer
                };
                let pointer = self.pin_init_operand(pointer, &classes[1..], guard);
                let length = self.materialize_init_value(length, guard);
                let length = self.pin_init_operand(length, &[], guard);
                rebuilt(
                    value,
                    ValueKind::RawView {
                        kind: *kind,
                        element: element.clone(),
                        pointer: Box::new(pointer),
                        length: Box::new(length),
                    },
                )
            }
            ValueKind::Len { value: inner, form } => {
                let operands = [inner.as_ref()];
                let classes = self.init_operand_classes(&operands);
                let walked = self.materialize_init_value(inner, guard);
                let walked = if self.init_retain_owners {
                    let (retained, moves) = self.retain_view_member_root(&walked, true, guard);
                    self.init_pending_move_outs.extend(moves);
                    retained
                } else {
                    walked
                };
                let inner = self.pin_init_operand(walked, &classes[1..], guard);
                rebuilt(
                    value,
                    ValueKind::Len {
                        value: Box::new(inner),
                        form: *form,
                    },
                )
            }
            ValueKind::Intrinsic {
                name,
                args,
                type_arg,
            } => {
                let operands: Vec<&Value> = args.iter().collect();
                let classes = self.init_operand_classes(&operands);
                let mut walked_args: Vec<Value> = Vec::with_capacity(args.len());
                for (index, arg) in args.iter().enumerate() {
                    let walked = self.materialize_init_value(arg, guard);
                    let walked = if self.init_retain_owners {
                        let (retained, moves) = self.retain_view_member_root(&walked, true, guard);
                        self.init_pending_move_outs.extend(moves);
                        retained
                    } else {
                        walked
                    };
                    walked_args.push(self.pin_init_operand(walked, &classes[index + 1..], guard));
                }
                let mut args = walked_args;
                if name == "slice" {
                    // The rendered view builder reads its offset operands
                    // twice, so an operand with effects stores once, on the
                    // path that reaches the construction; a fixed-array
                    // operand keeps its form (the renderer uses its decay).
                    for arg in args.iter_mut() {
                        *arg = self.store_impure_intrinsic_arg(arg, guard);
                    }
                    // The view builder's slice guard checks the offsets
                    // against the source extent; it runs where the
                    // construction is evaluated, exactly as the function path
                    // emits it, and a lazily evaluated construction embeds it
                    // through the guarded renderer instead.
                    if guard.is_none() {
                        self.emit_slice_guard_condition(&args);
                    }
                }
                rebuilt(
                    value,
                    ValueKind::Intrinsic {
                        name: name.clone(),
                        args,
                        type_arg: type_arg.clone(),
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let index_class = [self.classify_value(index)];
                let base = self.materialize_init_value(base, guard);
                // The bounds guard and the access both render the base, so an
                // impure base (a call returning a view) stores once here and
                // both read the stored value. A fixed-array base keeps its
                // spelling: C cannot assign an array to a temporary, and the
                // element access reads it through the array's decay. A view
                // base that an effectful index could change is read here, at
                // its own position.
                let base = if base.ty.is_fixed_array() {
                    base
                } else {
                    let base = self.store_impure_init_operand(&base, guard);
                    self.pin_init_operand(base, &index_class, guard)
                };
                let index = self.materialize_init_value(index, guard);
                let index = self.store_impure_init_operand(&index, guard);
                if guard.is_none() {
                    self.emit_bounds_guard(&base, &index);
                }
                rebuilt(
                    value,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => rebuilt(
                value,
                ValueKind::Member {
                    base: Box::new(self.materialize_init_value(base, guard)),
                    name: name.clone(),
                },
            ),
            ValueKind::Unary { op, operand } => {
                let walked = rebuilt(
                    value,
                    ValueKind::Unary {
                        op: *op,
                        operand: Box::new(self.materialize_init_value(operand, guard)),
                    },
                );
                // An integer update whose result is read stores through the
                // update fill, so the place is read and written once and the
                // arithmetic wraps in the unsigned type of the same width.
                if self.integer_update(&walked).is_some() {
                    return self.store_init_update(&walked, guard);
                }
                walked
            }
            ValueKind::Binary { op, left, right } => {
                if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                    && self.init_value_needs_materialization(right)
                {
                    // The right operand runs only when the left side decides,
                    // so its binds and stores live inside that decision and the
                    // operator's result reads a local. The left side always
                    // evaluates — under the enclosing guard when there is one
                    // — and the left-decided value stands when the right side
                    // is skipped.
                    let left = self.materialize_init_value(left, guard);
                    let left_c = self.guarded_value(&left);
                    // The enclosing guard stays a real conjunct, so a skipped
                    // enclosing choice never reaches the right side: `&&`
                    // decides on the left operand, `||` on its negation.
                    let (zero, decision) = match op {
                        BinaryOp::LogicalAnd => {
                            let decision = match guard {
                                Some(enclosing) => format!("{enclosing} && {left_c}"),
                                None => left_c,
                            };
                            ("0", decision)
                        }
                        _ => {
                            let decision = match guard {
                                Some(enclosing) => format!("{enclosing} && !({left_c})"),
                                None => format!("!({left_c})"),
                            };
                            ("1", decision)
                        }
                    };
                    let name = self.next_init_local();
                    self.push(&format!(
                        "    {} = {zero};",
                        declarator(&value.ty, &name, self.types)
                    ));
                    // The decision stores once, unless it reads only stable
                    // parts, so the right side's statements cannot change it.
                    // The right side then walks under it like a conditional's
                    // arm: its binds are declared where the initializer's
                    // other owners are, so they release with them, after the
                    // initializer's own store, and an untaken path leaves them
                    // empty.
                    let decision = if self.classify_value(&left) == OperandClass::Stable {
                        decision
                    } else {
                        let decided = self.next_init_local();
                        self.push(&format!(
                            "    {} = {decision};",
                            declarator(&Ty::boolean(), &decided, self.types)
                        ));
                        decided
                    };
                    let right = self.materialize_init_value(right, Some(&decision));
                    let rendered = self.guarded_value(&right);
                    self.push(&format!("    if ({decision}) {{ {name} = {rendered}; }}"));
                    return rebuilt(
                        value,
                        ValueKind::Place(Place {
                            base: PlaceBase::Local(name),
                            projections: Vec::new(),
                            ty: value.ty.clone(),
                        }),
                    );
                }
                let lazy = matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr);
                let right_class = [self.classify_value(right)];
                let left = self.materialize_init_value(left, guard);
                // The division guard renders the dividend too, so an impure
                // dividend stores once before the guard and the operation
                // read the same value.
                let left = if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                    self.store_impure_init_operand(&left, guard)
                } else {
                    left
                };
                // C leaves the order of a binary operator's operands
                // unspecified, so a left operand that the right one could
                // observe or change is read at its own position. A
                // short-circuit operator already orders its operands.
                let left = if lazy {
                    left
                } else {
                    self.pin_init_operand(left, &right_class, guard)
                };
                let right = if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
                    // Nothing in the right side needs preparing, so the lazy
                    // form keeps its spelling and its guards stay embedded.
                    (**right).clone()
                } else {
                    let right = self.materialize_init_value(right, guard);
                    let right = if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                        self.store_impure_init_operand(&right, guard)
                    } else {
                        right
                    };
                    if guard.is_none() && matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                        self.emit_division_guard(&left, &right);
                    }
                    right
                };
                rebuilt(
                    value,
                    ValueKind::Binary {
                        op: *op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            ValueKind::Cast { to, value: inner } => {
                let inner = self.materialize_init_value(inner, guard);
                let inner = self.store_impure_init_operand(&inner, guard);
                if guard.is_none() {
                    let target = self.substitute(&value.ty);
                    let source = self.substitute(&inner.ty);
                    if target.is_integer() && source.is_numeric() && !source.is_integer() {
                        self.emit_float_guard(&inner, &target);
                    }
                }
                rebuilt(
                    value,
                    ValueKind::Cast {
                        to: to.clone(),
                        value: Box::new(inner),
                    },
                )
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                // A conditional has no single constant path, but each arm is
                // read independently and may name its own stored position.
                // Carry the arm's selection into the arm walk; otherwise a
                // selected arm's unselected sibling fields are treated as if
                // they were stored too, and their move-outs leak the backing.
                let outer_select = std::mem::replace(&mut self.init_select, ViewSelect::Whole);
                let condition = self.materialize_init_value(condition, guard);
                let arms_need = self.init_value_needs_materialization(then_value)
                    || self.init_value_needs_materialization(else_value);
                if !arms_need {
                    return rebuilt(
                        value,
                        ValueKind::Conditional {
                            condition: Box::new(condition),
                            then_value: then_value.clone(),
                            else_value: else_value.clone(),
                        },
                    );
                }
                // A part binds or stores, so the condition stores once and
                // each part runs under its branch guard: the binds and stores
                // reach the parts only on the chosen path.
                // The guarded store starts from the type's empty state: the
                // freestanding profile declares no `false`.
                let zero = self.empty_state(&condition.ty);
                let (local_name, local) = self.materialize_init_local(&condition, guard, &zero);
                let (then_guard, else_guard) = match guard {
                    Some(enclosing) => (
                        format!("{enclosing} && {local_name}"),
                        format!("{enclosing} && !{local_name}"),
                    ),
                    None => (local_name.clone(), format!("!{local_name}")),
                };
                let then_select = match &outer_select {
                    ViewSelect::Whole => Self::view_select(then_value),
                    _ => outer_select.clone(),
                };
                let else_select = match &outer_select {
                    ViewSelect::Whole => Self::view_select(else_value),
                    _ => outer_select.clone(),
                };
                self.init_select = then_select;
                let then_value = self.materialize_init_value(then_value, Some(&then_guard));
                self.init_select = else_select;
                let else_value = self.materialize_init_value(else_value, Some(&else_guard));
                self.init_select = ViewSelect::Whole;
                rebuilt(
                    value,
                    ValueKind::Conditional {
                        condition: Box::new(local),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            ValueKind::ArrayLit { .. } if self.is_fixed_literal(value) => {
                self.materialize_init_fixed_literal(value, guard)
            }
            ValueKind::ArrayLit { elements, fill } => rebuilt(
                value,
                ValueKind::ArrayLit {
                    elements: elements
                        .iter()
                        .map(|element| self.materialize_init_value(element, guard))
                        .collect(),
                    fill: fill
                        .as_deref()
                        .map(|fill| Box::new(self.materialize_init_value(fill, guard))),
                },
            ),
            ValueKind::StructLit { name, fields } => {
                // The first literal on the constant projection chain consumes
                // the global initializer's selection. A nested field literal
                // receives its own field selection just below; every other
                // literal sees Whole and keeps the previous retention rule.
                let select = std::mem::replace(&mut self.init_select, ViewSelect::Whole);
                // A literal left as one C compound literal evaluates its
                // fields in an order C leaves unspecified, so a field that a
                // later field could observe or change is read at its own
                // position; a literal stored field by field already runs its
                // fields in order.
                let compound = self.init_literal_stays_compound(name, fields);
                let operands: Vec<&Value> = fields.iter().map(|(_, field)| field).collect();
                let classes = self.init_operand_classes(&operands);
                let mut walked_fields: Vec<(String, Value)> = Vec::with_capacity(fields.len());
                for (index, (field_name, field_value)) in fields.iter().enumerate() {
                    let field_select = select.field(field_name);
                    // A conditional field's arms are the field's value, so the
                    // field path applies to each arm exactly as a nested
                    // literal's path does. Without it the arms walk as Whole
                    // and an unselected element is moved out and leaked.
                    self.init_select = if matches!(
                        &field_value.kind,
                        ValueKind::StructLit { .. } | ValueKind::Conditional { .. }
                    ) {
                        field_select.clone()
                    } else {
                        ViewSelect::Whole
                    };
                    let walked = self.materialize_init_value(field_value, guard);
                    self.init_select = ViewSelect::Whole;
                    // An impure field evaluates at its own source position. A
                    // later field's statement fill must not hoist above that
                    // effect, so an earlier effectful field stores once into
                    // an init local here. Only a value whose copy carries no
                    // ownership is stored; an owned result was already bound
                    // by its own walk.
                    let later_effect = fields[index + 1..].iter().any(|(_, later)| {
                        !init_operand_is_pure(later)
                            || self.init_value_needs_materialization(later)
                    });
                    // An eager later field's runtime check is a statement its
                    // walk emits, so an earlier effect stores before it and a
                    // failing check cannot run first.
                    let later_check = guard.is_none()
                        && fields[index + 1..]
                            .iter()
                            .any(|(_, later)| self.init_value_emits_check(later));
                    let later_effect = later_effect
                        || (later_check && self.classify_value(&walked) == OperandClass::Effect);
                    let already_stored = stored_init_read_name(&walked).is_some();
                    let constant = matches!(
                        walked.kind,
                        ValueKind::Int(_)
                            | ValueKind::Float(_)
                            | ValueKind::Char(_)
                            | ValueKind::Str(_)
                            | ValueKind::Bool(_)
                            | ValueKind::Null
                            | ValueKind::Aggregate
                    );
                    // A later field's fill can mutate a place the earlier
                    // field reads, so every non-constant earlier value stores
                    // at its source position, not only an impure one. An owned
                    // value was already bound by its own walk.
                    let walked = if later_effect
                        && !already_stored
                        && !constant
                        && !self.init_carries_owner(&walked)
                    {
                        // A view-array field stored before a later effect can
                        // read fresh members (`names: [mk().v]`). Retain each
                        // element's root and empty the read member after the
                        // array local is filled, so the root's other owning
                        // fields release while the view keeps its backing.
                        let (walked, move_outs) = if self.init_retain_owners {
                            self.retain_view_array_field_elements(
                                &walked,
                                &walked.ty,
                                field_select.clone(),
                                guard,
                            )
                        } else {
                            (walked, Vec::new())
                        };
                        let zero = self.empty_state(&walked.ty);
                        let (_, local) = self.materialize_init_local(&walked, guard, &zero);
                        for move_out in move_outs {
                            self.push_init_move_out(&move_out);
                        }
                        local
                    } else {
                        walked
                    };
                    let walked = if compound {
                        self.pin_init_operand(walked, &classes[index + 1..], guard)
                    } else {
                        walked
                    };
                    walked_fields.push((field_name.clone(), walked));
                }
                let walked = rebuilt(
                    value,
                    ValueKind::StructLit {
                        name: name.clone(),
                        fields: walked_fields,
                    },
                );
                // A literal whose fields need statements (a fixed-array field,
                // a deferred fill, a nested literal) has no C expression form:
                // a compound literal cannot carry an array member initialized
                // from an expression. Bind it into an init local and store the
                // fields per statement, as the body's assignment path does.
                match &walked.kind {
                    ValueKind::StructLit { name, fields }
                        if self.struct_literal_needs_stores(name, fields) =>
                    {
                        self.materialize_init_literal(&walked, guard, select)
                    }
                    _ => walked,
                }
            }
            ValueKind::TemplateBuild(pieces) => {
                // The source-order walk must decide later effects before it
                // stores an earlier value, so the flags come from the raw
                // lowered pieces. A String/str placeholder is copied at its own
                // position; a scalar is stored only when a later piece can
                // reorder it.
                let effectful: Vec<bool> = pieces
                    .iter()
                    .map(|piece| match piece {
                        TemplatePart::Placeholder { value, .. } => !init_operand_is_pure(value),
                        TemplatePart::Literal(_) => false,
                    })
                    .collect();
                let last_effect = effectful.iter().rposition(|&effect| effect);
                let walked_pieces: Vec<TemplatePart> = pieces
                    .iter()
                    .enumerate()
                    .map(|(index, piece)| match piece {
                        TemplatePart::Literal(text) => TemplatePart::Literal(text.clone()),
                        TemplatePart::Placeholder { value: inner, .. } => {
                            let walked = self.materialize_init_value(inner, guard);
                            let ty = self.substitute(&walked.ty);
                            let form = clc_front::backend::ir::TextForm::for_type(&ty);
                            if Self::init_template_is_string_like(&ty) {
                                let source = self.store_init_template_source(&walked, guard);
                                let copy = self.init_template_text_copy(source);
                                let copy = self.materialize_init_template_copy(&copy, guard);
                                TemplatePart::Placeholder {
                                    value: copy,
                                    owned: true,
                                    form: form.clone(),
                                }
                            } else if effectful[index]
                                || last_effect.is_some_and(|last| index < last)
                            {
                                let value = if init_operand_is_pure(&walked) {
                                    let zero = self.empty_state(&walked.ty);
                                    let (_, local) =
                                        self.materialize_init_local(&walked, guard, &zero);
                                    local
                                } else {
                                    self.store_impure_init_operand(&walked, guard)
                                };
                                TemplatePart::Placeholder {
                                    value,
                                    owned: false,
                                    form: form.clone(),
                                }
                            } else {
                                TemplatePart::Placeholder {
                                    value: walked,
                                    owned: false,
                                    form,
                                }
                            }
                        }
                    })
                    .collect();
                let walked = rebuilt(
                    value,
                    ValueKind::TemplateBuild(walked_pieces),
                );
                // A formatted value owns its buffer; bind it so the release
                // pass frees it, unless a view destination retains it.
                if !self.init_retain_owners && self.init_carries_owner(value) {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&walked, guard, &zero);
                    return local;
                }
                walked
            }
            _ => value.clone(),
        }
    }

}
