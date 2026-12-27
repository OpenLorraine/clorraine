//! View provenance and lowered owner lookups.

use super::*;
use super::stability::mentions_type_param;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    pub(in crate::own) fn lowered_view_provenance(&self, value: &Value) -> Provenance {
        if let Some(fill) = self.pending_fill_at(value) {
            return match fill.target {
                PendingTarget::Place(_) => Provenance::None,
                PendingTarget::Temp(temp) => Provenance::Temp(temp),
            };
        }
        match &value.kind {
            ValueKind::Temp(temp) => Provenance::Temp(*temp),
            ValueKind::Index { base, .. } | ValueKind::Member { base, .. } => {
                self.lowered_view_provenance(base)
            }
            _ => Provenance::None,
        }
    }

    /// The compiler temporaries a lowered view value reads its storage from.
    ///
    /// A view may derive from a statement temporary directly (a projection of
    /// a materialized value), through a reborrow call whose single lend source
    /// is such a value, or through a conditional whose arms derive from
    /// different temporaries. Every such temporary is an owner: the view
    /// carries a loan of it, so a use after the temporary's statement release
    /// reports `E10030`.
    pub(in crate::own) fn lowered_temp_owners(&self, value: &Value) -> BTreeSet<ir::TempId> {
        let mut owners = BTreeSet::new();
        self.collect_lowered_temp_owners(value, &mut owners);
        owners
    }

    /// Adds the inner temporary owners recorded for a settled view temporary.
    fn collect_temp_loan_owners(&self, temp: ir::TempId, owners: &mut BTreeSet<ir::TempId>) {
        let Some(inner) = self.temp_loan_owners.get(&temp) else {
            return;
        };
        for owner in inner {
            if owners.insert(*owner) {
                self.collect_temp_loan_owners(*owner, owners);
            }
        }
    }

    /// Collects the statement temporaries a lowered value reads through.
    pub(super) fn collect_lowered_temp_owners(&self, value: &Value, owners: &mut BTreeSet<ir::TempId>) {
        if let Some(fill) = self.pending_fill_at(value) {
            if let PendingTarget::Temp(temp) = fill.target {
                owners.insert(temp);
            }
            self.collect_lowered_temp_owners(&fill.value, owners);
            return;
        }
        match &value.kind {
            ValueKind::Temp(temp) => {
                // A transfer temporary's value travels to a binding that owns
                // it, so only a destination temporary is a loan owner.
                if self.is_destination_temp(*temp) {
                    owners.insert(*temp);
                }
                self.collect_temp_loan_owners(*temp, owners);
            }
            ValueKind::Index { base, .. } | ValueKind::Member { base, .. } => {
                self.collect_lowered_temp_owners(base, owners);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.collect_lowered_temp_owners(inner, owners);
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.collect_lowered_temp_owners(then_value, owners);
                self.collect_lowered_temp_owners(else_value, owners);
            }
            ValueKind::Call {
                callee,
                args,
                receiver: None,
                ..
            } => {
                if let Some(source) = self
                    .lowered_lend_source(callee)
                    .and_then(|index| args.get(index))
                {
                    self.collect_lowered_temp_owners(source, owners);
                }
                for source in self.carrier_call_sources(value) {
                    self.collect_lowered_temp_owners(source, owners);
                    owners.extend(self.carried_view_owners(source, true).into_iter().filter_map(|owner| match owner {
                        LoanOwner::Temp(temp) => Some(temp),
                        LoanOwner::Binding(_) => None,
                    }));
                }
            }
            ValueKind::SliceView { source, .. } => {
                self.collect_lowered_temp_owners(source, owners);
            }
            // An array literal's elements and fill value are the value's
            // storage, so a view element of a temporary contributes the
            // temporary like any other projection.
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_lowered_temp_owners(element, owners);
                }
                if let Some(fill) = fill {
                    self.collect_lowered_temp_owners(fill, owners);
                }
            }
            // The same holds for a struct's fields that hold a view.
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    if self.sema.table.can_hold_ending_view(&field.ty) {
                        self.collect_lowered_temp_owners(field, owners);
                    }
                }
            }
            _ => {}
        }
    }

    /// The compiler-generated owner bindings a lowered view reads through.
    ///
    /// A generated owner (`__cl_ownedN`) lives in the checker's scope, so a
    /// view returned through it dies with the function exactly like a view of
    /// a named local: the caller's use lies after the owner's release. The
    /// walk mirrors [`Self::collect_lowered_temp_owners`] and reports the
    /// bindings so the return can record their loans and the liveness rule
    /// reports the escape once.
    pub(in crate::own) fn lowered_owner_bindings(&self, value: &Value) -> BTreeSet<usize> {
        let mut owners = BTreeSet::new();
        self.collect_lowered_owner_bindings(value, &mut owners);
        owners
    }

    /// The adopted view backings a value's view-like positions read.
    ///
    /// `view_position` marks whether the value itself is a position a view
    /// reads: the declared view type of a return, or a field the aggregate
    /// gates below admitted. A projection, a cast, or a conditional keeps the
    /// mark, so a chain that roots at an owner counts that owner, while an
    /// owning position's projection of the same owner does not. An aggregate
    /// gates each of its positions by the declared field or element type, and
    /// a place contributes its generated-owner identity together with the
    /// backings its binding carries. A value that can hold neither a view that ends
    /// nor a pointer, such as a number or a `static str` read from a struct that
    /// also holds another view, reads no backing.
    pub(in crate::own) fn carried_view_owners(
        &self,
        value: &Value,
        view_position: bool,
    ) -> BTreeSet<LoanOwner> {
        let mut owners = BTreeSet::new();
        let table = &self.sema.table;
        if view_position || table.can_hold_ending_view(&value.ty) || table.can_hold_pointer(&value.ty) {
            self.collect_carried_view_owners(value, view_position, &mut owners);
        }
        owners
    }

    /// The owners whose storage a returned value may still read.
    ///
    /// Only a result that can hold a view that ends hands one to the caller: a
    /// number, a `static str` or an owned value computed from a struct that
    /// carries a view does not.
    pub(in crate::own) fn returned_view_owners(&self, value: &Value, returns: &Ty) -> BTreeSet<LoanOwner> {
        if !self.sema.table.can_hold_ending_view(returns) {
            return BTreeSet::new();
        }
        let mut owners = self.carried_view_owners(value, is_view_like(returns));
        owners.extend(self.carrier_return_owners(value, returns));
        owners
    }

    /// Refuses a stored struct that views a value which ends before the
    /// variable `target` does: one that the statement releases, or an owner of
    /// a block inside the variable's.
    pub(in crate::own) fn refuse_ending_owners(&mut self, target: usize, owners: &BTreeSet<LoanOwner>, span: Span) {
        let scope = self.bindings[target].scope;
        let subject = owners.iter().find_map(|owner| match owner {
            LoanOwner::Temp(temp) if self.pending_releases.iter().any(|pending| pending.owner == LoanOwner::Temp(*temp)) => {
                Some("a statement temporary")
            }
            // An owner the first pass over a loop made and took back is one of
            // an earlier round.
            LoanOwner::Binding(id)
                if self.bindings.get(*id).is_none_or(|binding| binding.generated && binding.needs_drop && binding.scope > scope) =>
            {
                Some("a compiler-generated owner")
            }
            _ => None,
        });
        if let Some(subject) = subject {
            self.error(
                "E10030",
                format!("borrow of {subject} does not live long enough"),
                "finish the use before the owner's scope ends",
                span,
            );
        }
    }

    /// Remembers which adopted backings the value stored in `temp` reads.
    ///
    /// A later read names the temporary only, so without the record a view
    /// that leaves the statement or the function through it would no longer
    /// be judged against the owners it reads.
    pub(super) fn note_carried_owners(&mut self, temp: ir::TempId, value: &Value, ty: &Ty) {
        let carried = self.carried_view_owners(value, is_view_like(ty));
        if !carried.is_empty() {
            self.temp_carried_owners.entry(temp).or_default().extend(carried);
        }
        let lent = self.lowered_temp_owners(value);
        if !lent.is_empty() {
            self.temp_loan_owners.entry(temp).or_default().extend(lent);
        }
    }

    /// Adds what a view of a temporary, or a copy of it, reads: the temporary
    /// itself when a view position reads what it owns, and what the views
    /// stored in it read.
    fn collect_temp_carried_owners(&self, temp: ir::TempId, value: &Value, view_position: bool, owners: &mut BTreeSet<LoanOwner>) {
        if view_position && (self.owns_drop(&value.ty) || self.maybe_owns(&value.ty)) {
            owners.insert(LoanOwner::Temp(temp));
        }
        owners.extend(self.temp_carried_owners.get(&temp).into_iter().flatten().cloned());
    }

    /// The arguments whose views a call's struct result may hold.
    ///
    /// An aggregate call result may copy any argument's view-like positions
    /// into its result — a pass-through or borrowing callee hands back views of
    /// its arguments' storage — so every argument that can carry a view counts.
    /// An owner passed for a view parameter crosses as a view of it.
    fn carrier_call_sources<'v>(&self, value: &'v Value) -> Vec<&'v Value> {
        let ValueKind::Call { callee, args, .. } = &value.kind else {
            return Vec::new();
        };
        if is_view_like(&value.ty) || !self.may_carry_view(&value.ty) {
            return Vec::new();
        }
        let declared = match self.resolved_callee(callee) {
            Some(Callee::User(decl)) => decl.params.as_slice(),
            _ => &[],
        };
        args.iter()
            .enumerate()
            .filter(|(index, arg)| {
                let as_view = declared.get(*index).is_some_and(|param| is_view_like(&self.resolve_with(&param.ty, &[])));
                as_view || self.may_carry_view(&arg.ty)
            })
            .map(|(_, arg)| arg)
            .collect()
    }

    /// Collects one value's carried view backings into `owners`.
    pub(super) fn collect_carried_view_owners(
        &self,
        value: &Value,
        view_position: bool,
        owners: &mut BTreeSet<LoanOwner>,
    ) {
        if let Some(fill) = self.pending_fill_at(value) {
            match &fill.target {
                PendingTarget::Temp(temp) => self.collect_temp_carried_owners(*temp, value, view_position, owners),
                PendingTarget::Place(place) if view_position => owners.extend(self.filled_owner(place).map(LoanOwner::Binding)),
                PendingTarget::Place(_) => {}
            }
            self.collect_carried_view_owners(&fill.value, view_position, owners);
            return;
        }
        match &value.kind {
            // A copy of an element holds what the element reads. The array
            // behind a stored slice is not among that.
            ValueKind::Index { base, .. }
                if !view_position
                    && is_view_like(&base.ty)
                    && !base.ty.is_fixed_array()
                    && (matches!(base.kind, ValueKind::Temp(_)) || self.pending_fill_at(base).is_some()) => {}
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.collect_carried_view_owners(base, view_position, owners);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.collect_carried_view_owners(inner, view_position, owners);
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.collect_carried_view_owners(then_value, view_position, owners);
                self.collect_carried_view_owners(else_value, view_position, owners);
            }
            ValueKind::StructLit { name, fields } => {
                let declared = self.instance_fields(&value.ty, name);
                for (field_name, field_value) in fields {
                    let position = declared
                        .iter()
                        .find(|(declared, _)| declared == field_name)
                        .map(|(_, ty)| ty.clone())
                        .unwrap_or_else(|| field_value.ty.clone());
                    if self.may_carry_view(&position) {
                        self.collect_carried_view_owners(field_value, true, owners);
                    }
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                // The declared element type decides whether the position can
                // carry a view: an element whose own recorded type is an owner
                // converted to a view still reads the position's storage.
                if self.may_carry_view(&value.ty.iterated_element()) {
                    for element in elements {
                        self.collect_carried_view_owners(element, true, owners);
                    }
                    if let Some(fill) = fill {
                        self.collect_carried_view_owners(fill, true, owners);
                    }
                }
            }
            ValueKind::Temp(temp) => self.collect_temp_carried_owners(*temp, value, view_position, owners),
            ValueKind::Place(place) => {
                if let ir::PlaceBase::Local(name) = &place.base {
                    if let Some(id) = self
                        .bindings
                        .iter()
                        .position(|binding| binding.ir_name == *name)
                    {
                        if view_position && self.bindings[id].generated && self.bindings[id].needs_drop
                        {
                            owners.insert(LoanOwner::Binding(id));
                        }
                        owners.extend(self.binding_carried_owners(id));
                    }
                }
            }
            ValueKind::RawView { pointer, length, .. } => {
                if view_position && is_view_like(&value.ty) {
                    for temp in self.lowered_temp_owners(value) {
                        owners.insert(LoanOwner::Temp(temp));
                    }
                    for id in self.lowered_owner_bindings(value) {
                        owners.insert(LoanOwner::Binding(id));
                    }
                    for arg in [pointer.as_ref(), length.as_ref()] {
                        if self.may_carry_view(&arg.ty) {
                            self.collect_carried_view_owners(arg, true, owners);
                        }
                    }
                }
            }
            ValueKind::SliceView { source, lo, hi, .. } => {
                if view_position && is_view_like(&value.ty) {
                    for temp in self.lowered_temp_owners(value) {
                        owners.insert(LoanOwner::Temp(temp));
                    }
                    for id in self.lowered_owner_bindings(value) {
                        owners.insert(LoanOwner::Binding(id));
                    }
                    for arg in [source.as_ref(), lo.as_ref(), hi.as_ref()] {
                        if self.may_carry_view(&arg.ty) {
                            self.collect_carried_view_owners(arg, true, owners);
                        }
                    }
                }
            }
            ValueKind::Call { callee, args, .. } => {
                if !is_view_like(&value.ty) && self.may_carry_view(&value.ty) {
                    for arg in self.carrier_call_sources(value) {
                        self.collect_carried_view_owners(arg, true, owners);
                        owners.extend(self.lent_loan_owners(arg));
                    }
                } else if view_position && is_view_like(&value.ty) {
                    // A view-like result reads the storage of the call's
                    // single lend source, so that source is walked directly:
                    // the lowered collectors below stop at a struct literal,
                    // while the walk reaches the adopted owner a view-element
                    // field holds. The collectors still cover a derivation
                    // with no single source, such as an intrinsic.
                    if let Some(source) = self
                        .lowered_lend_source(callee)
                        .and_then(|index| args.get(index))
                    {
                        self.collect_carried_view_owners(source, true, owners);
                    }
                    for temp in self.lowered_temp_owners(value) {
                        owners.insert(LoanOwner::Temp(temp));
                    }
                    for id in self.lowered_owner_bindings(value) {
                        owners.insert(LoanOwner::Binding(id));
                    }
                }
            }
            _ => {
                if view_position && is_view_like(&value.ty) {
                    for temp in self.lowered_temp_owners(value) {
                        owners.insert(LoanOwner::Temp(temp));
                    }
                    for id in self.lowered_owner_bindings(value) {
                        owners.insert(LoanOwner::Binding(id));
                    }
                }
            }
        }
    }

    /// True when a type can hold a view in one of its positions.
    ///
    /// A view-like type holds storage a view reads directly; a struct or array
    /// holds views when any field or element can. Every other type — a scalar,
    /// a handle, or a raw pointer — owns or reaches its value without carrying
    /// a view into frame storage.
    pub(in crate::own) fn may_carry_view(&self, ty: &Ty) -> bool {
        self.sema.table.may_carry_view(ty)
    }

    /// The declared fields of a struct type with the instance's type arguments
    /// substituted.
    ///
    /// The list is empty when the type is not a known struct, so a caller can
    /// treat an unresolvable type as carrying nothing.
    pub(in crate::own) fn instance_fields(&self, ty: &Ty, name: &str) -> Vec<(String, Ty)> {
        let TyKind::Struct(_, args) = &ty.kind else {
            return Vec::new();
        };
        let Some(fields) = self.sema.table.struct_fields(name) else {
            return Vec::new();
        };
        let params = self.sema.table.struct_type_params(name).unwrap_or(&[]);
        fields
            .iter()
            .map(|(field, field_ty)| {
                (
                    field.clone(),
                    crate::types::substitute_instance(field_ty, params, args),
                )
            })
            .collect()
    }

    /// The generated owners that a view variable reads, when a call that hands
    /// its views on gets the variable: such a variable records them as loans.
    fn lent_loan_owners(&self, value: &Value) -> Vec<LoanOwner> {
        let ValueKind::Place(Place { base: ir::PlaceBase::Local(name), .. }) = &value.kind else {
            return Vec::new();
        };
        let Some(id) = self.bindings.iter().position(|binding| binding.ir_name == *name && is_view_like(&binding.ty)) else {
            return Vec::new();
        };
        self.binding_loan_owners(id).into_iter().filter(|owner| self.open_owner(owner).is_some()).collect()
    }

    /// The generated owner that `owner` names, unless the first pass over a
    /// loop made it and took it back.
    fn open_owner(&self, owner: &LoanOwner) -> Option<usize> {
        match owner {
            LoanOwner::Binding(id) if self.bindings.get(*id).is_some_and(|binding| binding.generated && binding.needs_drop) => Some(*id),
            _ => None,
        }
    }

    /// The generated owner that a fill on a skippable path stores into.
    fn filled_owner(&self, place: &Place) -> Option<usize> {
        let ir::PlaceBase::Local(name) = &place.base else {
            return None;
        };
        self.generated_owner_id(name).filter(|id| self.bindings[*id].needs_drop)
    }

    /// The binding id whose IR spelling names a generated owner.
    ///
    /// A place names its base by IR spelling, so the generated-owner check
    /// maps the spelling back to the binding table entry.
    pub(super) fn generated_owner_id(&self, name: &str) -> Option<usize> {
        self.bindings
            .iter()
            .position(|binding| binding.generated && binding.ir_name == name)
    }

    /// Collects the generated owner bindings a value reads through.
    pub(super) fn collect_lowered_owner_bindings(&self, value: &Value, owners: &mut BTreeSet<usize>) {
        if let Some(fill) = self.pending_fill_at(value) {
            if let PendingTarget::Place(place) = &fill.target {
                owners.extend(self.filled_owner(place));
            }
            self.collect_lowered_owner_bindings(&fill.value, owners);
        }
        match &value.kind {
            ValueKind::Place(place) => {
                if let ir::PlaceBase::Local(name) = &place.base {
                    if let Some(id) = self.generated_owner_id(name) {
                        if self.bindings[id].needs_drop {
                            owners.insert(id);
                        }
                    }
                }
            }
            // A view that is already stored still reads the owners it was
            // taken from.
            ValueKind::Temp(temp) => {
                let carried = self.temp_carried_owners.get(temp).into_iter().flatten();
                owners.extend(carried.filter_map(|owner| self.open_owner(owner)));
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.collect_lowered_owner_bindings(base, owners);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.collect_lowered_owner_bindings(inner, owners);
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.collect_lowered_owner_bindings(then_value, owners);
                self.collect_lowered_owner_bindings(else_value, owners);
            }
            ValueKind::Call {
                callee,
                args,
                receiver: None,
                ..
            } => {
                if let Some(source) = self
                    .lowered_lend_source(callee)
                    .and_then(|index| args.get(index))
                {
                    self.collect_lowered_owner_bindings(source, owners);
                }
                // A struct argument hands on what its own views read.
                for source in self.carrier_call_sources(value) {
                    self.collect_lowered_owner_bindings(source, owners);
                    owners.extend(self.carried_view_owners(source, true).iter().filter_map(|owner| self.open_owner(owner)));
                    owners.extend(self.lent_loan_owners(source).iter().filter_map(|owner| self.open_owner(owner)));
                }
            }
            ValueKind::SliceView { source, .. } => {
                self.collect_lowered_owner_bindings(source, owners);
            }
            // An array literal's elements and fill value are the value's
            // storage, so a view element read through a generated owner
            // contributes that owner like any other projection.
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_lowered_owner_bindings(element, owners);
                }
                if let Some(fill) = fill {
                    self.collect_lowered_owner_bindings(fill, owners);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    if self.sema.table.can_hold_ending_view(&field.ty) {
                        self.collect_lowered_owner_bindings(field, owners);
                    }
                }
            }
            _ => {}
        }
    }

    /// The argument a view-returning call reborrows, when it elides one.
    ///
    /// Mirrors the source-level provenance rule on the lowered call: a user
    /// callee that returns an elided view and has exactly one lend parameter
    /// reborrows that argument; a standard-library `ViewOf` effect names its
    /// source argument directly. The lowered argument list already carries a
    /// dot call's receiver first, so the parameter index is the argument
    /// index.
    pub(in crate::own) fn lowered_lend_source(&self, callee: &str) -> Option<usize> {
        // A callee that names a local binding is a call through its func
        // value, so the value's own type decides any reborrow; a same-named
        // module function must not claim the call, or its declared lend would
        // suppress the result's binding and leak the owned result.
        if self.lookup(callee).is_some() {
            return None;
        }
        match self.resolved_callee(callee) {
            Some(Callee::User(decl)) => {
                let type_params: Vec<String> = decl
                    .type_params
                    .iter()
                    .map(|param| param.name.clone())
                    .collect();
                let returns = self.resolve_with(&decl.returns, &type_params);
                // A generic reborrow returns its type parameter, which is the
                // view at the call site; only a call whose result is a view
                // reaches this collector, so the parameter return qualifies.
                if !is_elided_view(&returns) && !returns.is_param() {
                    return None;
                }
                let candidates: Vec<usize> = decl
                    .params
                    .iter()
                    .enumerate()
                    .filter(|(_, param)| {
                        param.mode != Mode::Take
                            && (is_lend_candidate(&self.resolve_with(&param.ty, &type_params))
                                || mentions_type_param(&self.resolve_with(
                                    &param.ty,
                                    &type_params,
                                )))
                    })
                    .map(|(index, _)| index)
                    .collect();
                if candidates.len() == 1 {
                    Some(candidates[0])
                } else {
                    None
                }
            }
            Some(Callee::Stdlib {
                effect: StdlibEffect::ViewOf { arg, .. },
                ..
            }) => Some(arg),
            _ => None,
        }
    }
}
