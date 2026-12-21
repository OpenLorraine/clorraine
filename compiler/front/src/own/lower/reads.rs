//! Value and place queries, read materialization, owning derefs and pointer capture.

use super::*;
use super::stability::is_pure_value;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// The place a value reads, when it is a field reached through a place.
    ///
    /// A `Member` value keeps a run-time base for a call result, but when its
    /// base is itself a place (`(b).value`) the whole path is a place and can be
    /// moved. The field projection is appended so the resolved place matches the
    /// ownership walk's `place_target`.
    pub(in crate::own) fn value_place(&self, value: &Value) -> Option<Place> {
        match &value.kind {
            ValueKind::Place(place) => Some(place.clone()),
            // A compiler temporary is storage the current statement owns, so a
            // projected read of it names the same object a move-out empties.
            ValueKind::Temp(id) => Some(Place {
                base: ir::PlaceBase::Temp(*id),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
            ValueKind::Materialize {
                destination: Some(place),
                ..
            } => Some(place.clone()),
            ValueKind::Materialize {
                temp: Some(temp),
                ..
            } => Some(Place {
                base: ir::PlaceBase::Temp(*temp),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
            ValueKind::Member { base, name } => {
                // A fixed array's `.len` is its structural extent: it names no
                // storage, so it never becomes a place projection and its
                // base does not evaluate.
                if name == "len" && base.ty.is_fixed_array() {
                    return None;
                }
                let mut place = self.value_place(base)?;
                place.projections.push(ir::Projection::Field(name.clone()));
                place.ty = value.ty.clone();
                Some(place)
            }
            ValueKind::Index { base, index } => {
                let mut place = self.value_place(base)?;
                let projection = match &index.kind {
                    ValueKind::Int(value) => {
                        ir::Projection::Element(usize::try_from(*value).ok())
                    }
                    // A materialized run-time index survives on the place, so a
                    // move-out through it empties the slot the read selected.
                    ValueKind::Temp(id) => ir::Projection::ElementTemp(*id),
                    ValueKind::Materialize {
                        temp: Some(temp),
                        ..
                    } => ir::Projection::ElementTemp(*temp),
                    _ => ir::Projection::Element(None),
                };
                place.projections.push(projection);
                place.ty = value.ty.clone();
                Some(place)
            }
            _ => None,
        }
    }

    /// True when a value has no C form at a position that needs a place.
    ///
    /// A fixed-array value must live in storage before it is passed or
    /// returned: C cannot copy an array from a `?:` expression or a brace
    /// list, and a by-value fixed-array call writes through a hidden
    /// out-parameter instead of returning a value. A struct literal needs a
    /// place when a field is a fixed array (a C aggregate initializer cannot
    /// name one) or when a nested literal needs stores. A value that already
    /// names storage — a place, a compiler temporary, or a deferred
    /// materialization — needs nothing.
    pub(super) fn value_needs_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } => false,
            ValueKind::ArrayLit { .. }
            | ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. } => value.ty.is_fixed_array(),
            // A fixed-array conditional has no C value form. A struct
            // conditional does not either when an arm stores its fields,
            // because a C `?:` copies bytes and cannot name a fixed-array
            // field; the value is stored per arm instead.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                if value.ty.is_fixed_array() {
                    return true;
                }
                matches!(&value.ty.kind, TyKind::Struct(..))
                    && (self.value_needs_place(then_value) || self.value_needs_place(else_value))
            }
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| {
                field.ty.is_fixed_array() || self.value_needs_place(field)
            }),
            _ => false,
        }
    }

    /// True when a projection chain roots at statement-owned compiler storage.
    ///
    /// A store that reads an owning element or field out of such a temporary
    /// must move it out before the temporary's release, exactly as a `take`
    /// does: the temporary owns the value until the end of the statement, so a
    /// copy would leave the stored value aliasing storage the release frees. A
    /// chain that roots at a caller place is not covered — the caller's
    /// container keeps ownership and the store stays a copy.
    pub(in crate::own) fn projection_roots_at_temp(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Temp(_) | ValueKind::Materialize { .. } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.projection_roots_at_temp(base)
            }
            _ => false,
        }
    }

    /// True when a projection chain roots at a compiler-generated owner.
    ///
    /// A generated owner is compiler storage, not a caller binding: a consumed
    /// projection of it must move the selected value and empty the slot, or
    /// the owner's scope cleanup frees the value the destination now holds.
    /// The walk follows the same member and element chain as
    /// [`Self::projection_roots_at_temp`].
    pub(in crate::own) fn projection_roots_at_generated_owner(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => match &place.base {
                ir::PlaceBase::Local(name) => self
                    .bindings
                    .iter()
                    .any(|binding| binding.generated && binding.ir_name == *name),
                _ => false,
            },
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.projection_roots_at_generated_owner(base)
            }
            _ => false,
        }
    }

    /// True when the value reads storage an owned container is responsible for.
    ///
    /// A place, or a field or element projection of one at any index, names
    /// storage something else owns: the container's cleanup releases it, so
    /// binding a scope temporary for such a value would create a second owner
    /// and the two drops would free the same storage twice. A
    /// `for (borrow e in xs)` element is covered because its binding is a place
    /// rooted at the element address, and so is any projection over a local, a
    /// parameter, or a call-returned array stored in a place.
    ///
    /// A destination materialization is covered too: a statement temporary is
    /// released at the end of the statement that created it, and a named
    /// destination lives in the function body scope. In both forms the compiler
    /// owns the storage a projection reads. The same holds for a conditional
    /// whose arms both point into such storage, because the chosen arm is a
    /// projection of it. An ownerless temporary that is not a destination (a
    /// transfer temporary) is not covered: its value travels to a binding that
    /// owns it, so a projection still needs that binding.
    pub(in crate::own) fn projects_from_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) => true,
            ValueKind::Materialize { .. } => true,
            ValueKind::Temp(id) => self.is_destination_temp(*id),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.projects_from_place(base)
            }
            // A dereference names the storage its operand points at. The
            // operand can itself be a fresh call (`(*mk()).f`), so the walk
            // recurse rather than assume a place.
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => self.projects_from_place(operand),
            // A conditional whose arms both point into existing storage is a
            // forwarding value: whichever arm the condition chooses lends
            // storage the caller already owns, so binding an owning copy for
            // it would create a second owner and double-free.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.projects_from_place(then_value) && self.projects_from_place(else_value)
            }
            _ => false,
        }
    }

    /// The provenance of a view whose storage a lowered value reads.
    ///
    /// A projection over a statement-materialized value reads storage the
    /// compiler owns through a temporary, so the view must carry a loan of that
    /// temporary: releasing it at the statement's end would otherwise leave the
    /// view pointing into freed storage. A named destination is owned by its
    /// body-scope binding, and a view never projects out of that carrier. A
    /// projection over a place keeps the place's own provenance, which the
    /// source expression already reports.

    /// Materializes a fixed-array read source that needs a place.
    ///
    /// An index base must name storage: a conditional base carries the chosen
    /// arm's ownership decisions, and a brace list has no C place at all, so
    /// neither can be indexed directly. Both are stored through the ordinary
    /// assignment into a fresh temporary and the read goes through that
    /// temporary. A value that already names storage, a non-array type, or a
    /// type that still mentions a generic parameter is returned unchanged.
    pub(in crate::own) fn materialize_read_place(&mut self, mut value: Value) -> Value {
        let needs_place = value.ty.is_fixed_array()
            && matches!(
                value.kind,
                ValueKind::Conditional { .. } | ValueKind::ArrayLit { .. }
            );
        if !needs_place {
            return value;
        }
        let ty = self.materialized_ty(&value);
        // A conditional whose arms project through a deeper conditional has no
        // C lvalue to copy from: the projection distributes into the arms
        // (`c ? (d ? b1.ys : b2.ys) : b3.ys`), so the element reads name the
        // selected arm's own storage instead of a member of a struct
        // conditional's temporary.
        if self.arms_project_through_conditional(&value) {
            value = self.bind_fixed_array_root(value);
        }
        // An array literal inside a conditionally evaluated operand must not be
        // filled while the enclosing expression is lowered: the guard emitter
        // stores it where the operand is actually evaluated, so a short circuit
        // leaves its elements unread and unevaluated.
        if self.defer_move_outs > 0 && matches!(value.kind, ValueKind::ArrayLit { .. }) {
            let temp = self.new_temp(ty.clone());
            self.mark_destination_temp(temp);
            self.register_pending_release(temp, &ty);
            return Value::new(
                ty,
                ValueKind::Materialize {
                    temp: Some(temp),
                    destination: None,
                    value: Box::new(value),
                    move_outs: Vec::new(),
                    value_move_outs: Vec::new(),
                    adopting: false,
                },
            );
        }
        // The eager store fills the temporary through a statement, but an owned
        // call trapped inside the stored value still needs its own temporary:
        // its guarded store drops the previous value before a re-store and its
        // release runs after the enclosing loop.
        self.materialize_owned_calls(&mut value);
        self.materialize_value_type(value, ty)
    }

    /// Binds a literal that only a store form can build before its projection.
    ///
    /// A projection reads a literal's field directly (`Inner { row: n1() }.row`)
    /// without storing the literal anywhere, and a C compound literal cannot
    /// name a fixed-array field that a call writes through the hidden
    /// destination or that a conditional fills per arm. The literal is
    /// therefore stored first and the projection reads that storage. A literal
    /// that owns storage binds to a body-scope local, so a view derived from
    /// its field outlives the statement that created it; a duplicable literal
    /// uses a statement temporary. Under a conditionally evaluated operand the
    /// fill is deferred to the path that evaluates the operand, so a skipped
    /// guard never runs the field's call.
    pub(super) fn materialize_literal_read_base(&mut self, value: Value) -> Value {
        // A compound literal member read is accepted by GCC but rejected by
        // vbcc even when its fields have an initializer form, so a direct
        // struct literal read is always stored first. A conditional keeps the
        // narrower store-form predicate: its arms may name caller storage that
        // must stay in place.
        let literal = matches!(value.kind, ValueKind::StructLit { .. })
            && (self.literal_read_needs_stores(&value)
                || (self.sema.table.duplicable(&value.ty)
                    && !self.sema.table.can_hold_view(&value.ty)));
        let conditional = matches!(value.kind, ValueKind::Conditional { .. });
        if !literal && !(conditional && self.literal_read_needs_stores(&value)) {
            return value;
        }
        // A projection of a conditional is a read. Materializing an owning
        // conditional that has a caller-storage arm would move that arm out of
        // its owner; key the skip on the arm's storage root, not on ownership:
        // an all-fresh owning conditional (a literal or call in every arm) may
        // be materialized, and a duplicable conditional copies its arms. An
        // owning mixed base stays a projection (a filed residual).
        if matches!(value.kind, ValueKind::Conditional { .. })
            && !self.sema.table.duplicable(&value.ty)
            && self.conditional_has_storage_arm(&value)
        {
            return value;
        }
        if self.defer_move_outs > 0 {
            return self.materialize_guard_literal(value);
        }
        let ty = value.ty.clone();
        if !(self.owns_drop(&ty) || self.maybe_owns(&ty)) {
            return self.materialize_value_type(value, ty);
        }
        let name = format!("__cl_owned{}", self.next_owned_temp);
        self.next_owned_temp += 1;
        let id = self.declare_generated_local(&name, ty.clone(), self.current_span);
        self.move_binding_to_body_scope(id);
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        self.bindings[id].used = true;
        let place = self.binding_place(id);
        self.emit_value_into_target(place.clone(), value, false);
        Value::new(place.ty.clone(), ValueKind::Place(place))
    }

    /// True when one arm of a conditional names caller storage.
    ///
    /// A place-rooted arm (a local, parameter, global, raw-deref read, or a
    /// projection of one) is caller storage: a read base must not move it. A
    /// fresh call, a temporary, or a literal whose fields are fresh owns no
    /// caller storage and may be materialized. The walk enters literals so a
    /// place-valued field counts.
    pub(super) fn conditional_has_storage_arm(&self, value: &Value) -> bool {
        let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        else {
            return false;
        };
        self.arm_roots_in_storage(then_value) || self.arm_roots_in_storage(else_value)
    }

    /// True when a value or one of its aggregate fields names caller storage.
    pub(super) fn arm_roots_in_storage(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                if self.arm_roots_in_storage(base) {
                    return true;
                }
                // A projection of a fresh aggregate that owns (or is opaque)
                // would materialize only the selected part and lose the
                // root's unselected fields. Keep the projection form for that
                // shape (a filed residual) rather than leak the root.
                !self.sema.table.duplicable(&base.ty)
                    || self.maybe_owns(&base.ty)
                    || base.ty.is_unknown()
            }
            ValueKind::Unary {
                op: UnaryOp::Deref,
                ..
            } => true,
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.arm_roots_in_storage(then_value) || self.arm_roots_in_storage(else_value)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.arm_roots_in_storage(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.arm_roots_in_storage(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.arm_roots_in_storage(fill))
            }
            ValueKind::TemplateBuild(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePart::Placeholder { value: inner, .. } => self.arm_roots_in_storage(inner),
                _ => false,
            }),
            _ => false,
        }
    }

    /// Stores a value into a fresh temporary and returns the temporary value.
    ///
    /// The assignment is emitted eagerly into the current block, so it runs
    /// where the lowered expression is evaluated. When the temporary's type
    /// owns storage it joins the statement's pending release list.
    pub(in crate::own) fn materialize_value_type(&mut self, value: Value, ty: Ty) -> Value {
        let carried = self.carried_view_owners(&value, false);
        let temp = self.new_temp(ty.clone());
        if !carried.is_empty() {
            self.temp_carried_owners.insert(temp, carried);
        }
        self.mark_destination_temp(temp);
        self.register_pending_release(temp, &ty);
        let place = Place {
            base: ir::PlaceBase::Temp(temp),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        self.emit_value_into_target(place, value, false);
        Value::new(ty, ValueKind::Temp(temp))
    }

    /// Stores an impure operand in a compiler temporary before it is used twice.
    ///
    /// Unlike [`Self::materialize_guard_operand`], which defers the assignment
    /// to the guarded construct, this emits the assignment immediately. Use it
    /// for an operand that appears in two places of one statement (the element
    /// read and the element address of a compound store): each appearance is
    /// guarded separately, so an operand left inline would run its side effect
    /// twice.
    pub(in crate::own) fn materialize_operand(&mut self, value: Value) -> Value {
        if is_pure_value(&value) || value.ty.is_closure() {
            return value;
        }
        // A fixed-array call is let through for the same reason as in
        // `materialize_guard_operand`: the call writes into the temporary
        // through its hidden out-parameter, so no array assignment is emitted.
        if matches!(
            &value.ty.kind,
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some)
        ) && !matches!(
            value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        )
        {
            return value;
        }
        self.materialize_value(value)
    }

    /// True when a raw-deref read of `ty` moves its pointee at some instance.
    ///
    /// A concrete owning type owns its storage, a type that mentions a generic
    /// parameter may own once substituted, and an unresolved type is not known
    /// yet, so all three positions move the pointee. A concrete duplicable
    /// pointee copies instead and keeps its storage.
    pub(in crate::own) fn owning_deref_read(&self, ty: &Ty) -> bool {
        self.owns_drop(ty) || self.maybe_owns(ty) || ty.is_unknown()
    }

    /// Pins an owning raw-deref read's pointer and moves its pointee once.
    ///
    /// The same pointer address is read by the store and then used to empty
    /// the pointee, so an impure pointer expression must be evaluated exactly
    /// once: a second evaluation could select a different pointee and leave
    /// the first one owned twice. An eagerly evaluated position pins the
    /// pointer with a statement; a conditionally evaluated position defers the
    /// fill to the guard, so a skipped path never runs the pointer. A value
    /// that is not a raw-deref read, or whose pointee duplicates, is returned
    /// unchanged: it copies and needs no move.
    pub(in crate::own) fn materialize_owning_deref(&mut self, value: Value) -> Value {
        let defer = self.defer_move_outs > 0;
        self.materialize_owning_deref_at(value, defer)
    }

    /// Defers an owning raw-deref read's pointer fill to its consuming store.
    ///
    /// A struct-literal field and an array-literal element evaluate in source
    /// order, so a statement emitted while the literal is lowered would run a
    /// later sibling's pointer before an earlier sibling's read. The fill
    /// travels on the value and the field or element store emits it at its own
    /// turn. A value that is not an owning raw-deref read is returned
    /// unchanged.
    pub(in crate::own) fn defer_owning_deref(&mut self, value: Value) -> Value {
        self.materialize_owning_deref_at(value, true)
    }

    /// Pins an owning raw-deref read's pointer, optionally at the consuming
    /// store's turn.
    ///
    /// An eagerly evaluated statement position may emit the pin as a
    /// statement. A conditionally evaluated or literal position defers the
    /// fill to the guard or store that consumes it, so a skipped path never
    /// runs the pointer and a later sibling's fill cannot move ahead of an
    /// earlier sibling's read.
    pub(super) fn materialize_owning_deref_at(&mut self, value: Value, defer: bool) -> Value {
        if !self.owning_deref_read(&value.ty) {
            return value;
        }
        self.pin_deref_projection(value, defer)
    }

    /// Pins the pointer at the root of a `Deref`-rooted projection chain.
    ///
    /// A `(*p).field` or `(*p).items[i].field` read consumes the member, not
    /// only the bare dereference, so the pointer is pinned once and the
    /// projection is kept: the consuming store empties the selected member
    /// through the same address it read. A chain that does not root at a raw
    /// dereference, or one whose projected value does not own, is returned
    /// unchanged.
    pub(in crate::own) fn pin_deref_projection(&mut self, value: Value, defer: bool) -> Value {
        match value.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand = if defer {
                    self.defer_operand_fill((*operand).clone())
                } else {
                    self.capture_pointer_operand((*operand).clone())
                };
                Value::new(
                    value.ty,
                    ValueKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Member { base, name } => {
                let base = self.pin_deref_projection(*base, defer);
                Value::new(
                    value.ty,
                    ValueKind::Member {
                        base: Box::new(base),
                        name,
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.pin_deref_projection(*base, defer);
                Value::new(
                    value.ty,
                    ValueKind::Index {
                        base: Box::new(base),
                        index,
                    },
                )
            }
            _ => value,
        }
    }

/// True when a raw-deref take's pointer operand can change across the call.
///
/// A bare place, an address-of, and a literal are stable values the callee
/// cannot redirect without naming the same binding; an index, a member, a
/// call, a cast, or a compound expression can select a different pointee after
/// a callee mutates an index, a field, or a pointer. The capture binds that
/// expression before the call so the move-out and alias test read one value.
pub(super) fn pointer_capture_needed(&self, value: &Value) -> bool {
    match &value.kind {
        ValueKind::Index { .. }
        | ValueKind::Member { .. }
        | ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Text { .. }
        | ValueKind::Binary { .. }
        | ValueKind::Cast { .. }
        | ValueKind::Conditional { .. } => true,
        ValueKind::Unary { op, operand } => {
            op.is_update()
                || matches!(op, UnaryOp::Deref)
                || (matches!(op, UnaryOp::AddressOf) && self.pointer_capture_needed(operand))
        }
        // A direct member lowers to a place with projections; a module global,
        // a writable parameter, or an aliased element can be redirected by the
        // callee. A bare by-value parameter and a local are stable copies.
        ValueKind::Place(place) => {
            !place.projections.is_empty()
                || matches!(
                    place.base,
                    ir::PlaceBase::Global(_)
                        | ir::PlaceBase::EnvField { .. }
                        | ir::PlaceBase::DerefTemp { .. }
                )
                || match &place.base {
                    ir::PlaceBase::Param(name) => self
                        .bindings
                        .iter()
                        .find(|binding| binding.ir_name == *name)
                        .is_some_and(|binding| binding.mode == Mode::Borrow),
                    _ => false,
                }
        }
        _ => false,
    }
}

    /// Captures a take argument's raw-deref pointer before the call runs.
    ///
    /// A pointer expression that can change across a call is not stable: the
    /// callee can mutate a global index, a pointee field, a module binding, or
    /// a writable parameter, so the move-out and alias test must read the same
    /// pointer value the call read. A bare by-value parameter, a bare local,
    /// and an existing compiler temporary are stable and stay direct.
    pub(super) fn capture_pointer_operand(&mut self, value: Value) -> Value {
        if !self.pointer_capture_needed(&value) {
            return value;
        }
        self.materialize_value(value)
    }

    /// Defers an operand's evaluation to the path that reaches it.
    ///
    /// A bare local, by-value parameter, or existing temporary names a stable
    /// value; every other operand fills a temporary in the guard's expression,
    /// and the construct that reads it names the temporary. The pointer fill of
    /// a guarded raw-deref take travels here, so the skipped path of
    /// `&&`/`||`/`?:` never evaluates the pointer.
    pub(super) fn defer_operand_fill(&mut self, value: Value) -> Value {
        if !self.pointer_capture_needed(&value) {
            return value;
        }
        let ty = self.materialized_ty(&value);
        let temp = self.new_temp(ty.clone());
        Value::new(
            ty,
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: false,
            },
        )
    }
}
