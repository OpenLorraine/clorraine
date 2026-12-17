//! Local and parameter bindings, owner predicates and place types.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Declares a local binding and returns its index.
    pub(super) fn declare_local(&mut self, name: &str, ty: Ty, is_const: bool, span: Span) -> usize {
        let needs_drop = self.owns_drop(&ty) || self.maybe_owns(&ty);
        self.declare(
            name,
            span,
            ty,
            BindingKind::Local,
            Mode::None,
            is_const,
            needs_drop,
            true,
        )
    }

    /// Declares a compiler-generated local and returns its index.
    ///
    /// The binding joins its scope's cleanup order like any local, but it
    /// never enters the scope's name map: a source binding can never resolve
    /// to generated storage, so a source local spelled like a generated owner
    /// (`__cl_owned<N>`) keeps its own identity. Every use of the generated
    /// binding goes through its binding id. The owner is recorded as made by
    /// the current full expression, which decides at its end whether the owner
    /// is released there or keeps its cleanup entry.
    pub(super) fn declare_generated_local(&mut self, name: &str, ty: Ty, span: Span) -> usize {
        let needs_drop = self.owns_drop(&ty) || self.maybe_owns(&ty);
        let id = self.declare(
            name,
            span,
            ty,
            BindingKind::Local,
            Mode::None,
            false,
            needs_drop,
            false,
        );
        self.bindings[id].generated = true;
        if let Some(registration) = self.builder.origins_mut().registrations.last_mut() {
            registration.role = ir::origins::Role::Generated;
        }
        self.note_created_owner(id);
        id
    }

    /// The binding indices of the compiler-generated owners.
    ///
    /// A generated owner has no source name a reader could recognize, so the
    /// liveness report renders it as a display phrase and needs the
    /// generated bindings' identities to do so. A deferred body's copy is
    /// declared, recorded in an event, and then rolled back with its binding
    /// table range, so its id is reported from the remembered set; an id a
    /// later binding has since taken belongs to that binding instead.
    pub(super) fn generated_owner_ids(&self) -> BTreeSet<usize> {
        let mut ids: BTreeSet<usize> = self
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, binding)| binding.generated)
            .map(|(id, _)| id)
            .collect();
        ids.extend(
            self.rolled_back_generated
                .iter()
                .filter(|id| **id >= self.bindings.len()),
        );
        ids
    }

    /// Declares a function parameter.
    pub(super) fn declare_param(&mut self, param: &Param) {
        let ty = self.resolve(&param.ty);
        self.check_nullable_decl(&ty, param.name_span);
        let out_slot = param.mode == Mode::Borrow && ty.nullable;
        let kind = if out_slot {
            BindingKind::OutSlot
        } else {
            BindingKind::Param
        };
        let deleter_parameter = param.mode == Mode::Take
            && matches!(
                &ty.kind,
                TyKind::Handle(name) if self.deleter_handle.as_deref() == Some(name.as_str())
            );
        let needs_drop = param.mode == Mode::Take
            && !deleter_parameter
            && (self.owns_drop(&ty) || self.maybe_owns(&ty));
        let id = self.declare(
            &param.name,
            param.name_span,
            ty,
            kind,
            param.mode,
            false,
            needs_drop,
            true,
        );
        self.set_place(id, PlaceState {
            initialized: true,
            ..PlaceState::default()
        });
    }

    /// Inserts a binding into the innermost scope.
    ///
    /// `register_name` controls the scope's name map: source bindings register
    /// so `lookup` can resolve them, while a compiler-generated binding skips
    /// registration so no source name can ever resolve to generated storage.
    /// The binding joins the scope's cleanup order either way.
    pub(super) fn declare(
        &mut self,
        name: &str,
        span: Span,
        ty: Ty,
        kind: BindingKind,
        mode: Mode,
        is_const: bool,
        needs_drop: bool,
        register_name: bool,
    ) -> usize {
        let id = self.bindings.len();
        self.binding_names.insert(id, name.to_owned());
        let scope = self.scopes.len();
        let registration = self.register_cleanup();
        let provenance = if kind == BindingKind::Param && is_lend_candidate(&ty) {
            Provenance::Param(id)
        } else {
            Provenance::None
        };
        let ir_name = self.unique_ir_name(name);
        let role = match kind {
            BindingKind::Param => ir::origins::Role::Parameter,
            BindingKind::OutSlot => ir::origins::Role::OutSlot,
            BindingKind::Local => ir::origins::Role::Local,
        };
        let scope_id = self.current_scope();
        let at = self.builder.point();
        self.builder.origins_mut().registrations.push(ir::origins::Registration {
            owner: ir::origins::Owner::Binding(ir_name.clone()),
            ty: ty.clone(),
            scope: scope_id,
            order: registration,
            role,
            owns: needs_drop,
            at,
        });
        self.bindings.push(Binding {
            name: name.to_owned(),
            ir_name,
            ty,
            span,
            used: false,
            scope,
            scope_end: self.scopes.last().map(|s| s.close_span).unwrap_or_default(),
            kind,
            mode,
            is_const,
            needs_drop,
            registration,
            provenance,
            copy_source: None,
            rebound: false,
            base: None,
            alias_root: None,
            generated: false,
            kept_owner: false,
            capture_dies_with_frame: false,
            capture_caller_slot: false,
            capture_read_only: false,
            static_view_carrier: false,
            capture_whole_out_slot: false,
            capture_written: false,
        });
        if let Some(scope) = self.scopes.last_mut() {
            if register_name {
                scope.names.insert(name.to_owned(), id);
            }
            scope.order.push(id);
        }
        id
    }

    /// The unique IR spelling for a new binding named `name`.
    ///
    /// The first binding with a source name keeps it; a later binding that
    /// shadows it appends `#<binding-index>`. The binding table is not
    /// truncated when a scope closes, so every binding declared so far in the
    /// function counts and sibling scopes get distinct spellings even though
    /// neither shadows the other. A binding whose name matches a module-level
    /// callee is suffixed for every binding kind: the emitter would otherwise
    /// resolve a call through that binding to the same-named function, and the
    /// binding must win because it shadows the module name. The suffix makes
    /// the name unresolvable by the module lookup, so every name-based
    /// consumer treats the call as a call through the binding.
    pub(super) fn unique_ir_name(&self, name: &str) -> String {
        let shadowed = self.bindings.iter().any(|binding| binding.name == name);
        let masks_callee = self.program.callee(name).is_some();
        if shadowed || masks_callee {
            format!("{name}#{}", self.bindings.len())
        } else {
            name.to_owned()
        }
    }

    /// Copies the declared parameter spellings onto a finished function.
    ///
    /// A parameter that shares its written name with a module callee keeps a
    /// masked IR name, so the emitted signature, the local-name table, and the
    /// lowered callee names all agree. Parameters are the first bindings
    /// declared, in declaration order, so the function's parameter list lines
    /// up with the binding table.
    pub(super) fn sync_param_names(function: &mut ir::Function, bindings: &[Binding]) {
        for (index, param) in function.params.iter_mut().enumerate() {
            if let Some(binding) = bindings.get(index) {
                param.name = binding.ir_name.clone();
            }
        }
    }

    /// Looks a name up from innermost scope outwards.
    pub(super) fn lookup(&self, name: &str) -> Option<usize> {
        for scope in self.scopes.iter().rev() {
            if let Some(id) = scope.names.get(name) {
                return Some(*id);
            }
        }
        None
    }

    /// True when a value of this type needs a drop.
    pub(super) fn owns_drop(&self, ty: &Ty) -> bool {
        !self.sema.table.duplicable(ty)
            && !is_view(ty)
            && !ty.is_unknown()
            && !ty.is_param()
            && !ty.is_void()
    }

    /// True when a value of this type may own storage once a type argument is
    /// substituted.
    ///
    /// A type that mentions a generic parameter is treated as maybe-owning when
    /// it is not a view, unknown, or void. At every recorded instantiation the
    /// substituted type either owns (the emitted drop and release run) or does
    /// not (they are no-ops), so the checker can register the duty without
    /// knowing the argument. The parameter mode is not consulted here;
    /// `declare_param` applies its own `take` gate, so a `borrow` parameter or
    /// an out-slot never becomes maybe-owning.
    pub(super) fn maybe_owns(&self, ty: &Ty) -> bool {
        maybe_owns_ty(ty)
    }

    /// The IR place for a binding.
    pub(super) fn binding_place(&self, id: usize) -> Place {
        let binding = &self.bindings[id];
        // A lifted lambda's capture is rooted at its environment field rather
        // than at a C local, so it never takes a name in the enclosing frame.
        if let Some(base) = &binding.base {
            return Place {
                base: base.clone(),
                projections: Vec::new(),
                ty: binding.ty.clone(),
            };
        }
        let place = match binding.kind {
            BindingKind::Param | BindingKind::OutSlot => Place::param(&binding.ir_name),
            BindingKind::Local => Place::local(&binding.ir_name),
        };
        place.with_type(binding.ty.clone())
    }

    /// The IR place for a resolved target, keeping the binding's own name.
    pub(super) fn target_place(&self, target: &PlaceTarget) -> Place {
        match target {
            PlaceTarget::Local(id, projections) => Place {
                base: self.binding_place(*id).base,
                projections: projections.clone(),
                ty: self.projected_type(*id, projections),
            },
            PlaceTarget::Global(id, projections) => Place {
                base: ir::PlaceBase::Global(id.clone()),
                projections: projections.clone(),
                ty: self
                    .program
                    .globals
                    .get(id)
                    .map(|global| self.projected_ty(global.ty.clone(), projections))
                    .unwrap_or_else(Ty::unknown),
            },
        }
    }

    /// The type a projection chain reaches from a base type.
    ///
    /// An element projection removes the outermost extent but keeps the
    /// remaining ones, so indexing a `T[M][N]` reaches `T[N]`, not the base
    /// scalar. Keeping the array type matters for a store: an assignment to a
    /// row is a whole-array copy, not a scalar assignment.
    pub(super) fn projected_ty(&self, ty: Ty, projections: &[ir::Projection]) -> Ty {
        let mut ty = ty;
        for projection in projections {
            ty = match projection {
                ir::Projection::Field(field) => self.member_type(&ty, field),
                // A raw element read sees through the raw pointer to its
                // pointee, so the moved type is the pointee itself rather than
                // unknown or the pointee's element.
                ir::Projection::Element(_) | ir::Projection::ElementTemp(_) => {
                    match &ty.kind {
                        crate::types::TyKind::Raw(inner) => (**inner).clone(),
                        _ => ty.iterated_element(),
                    }
                }
            };
        }
        ty
    }

    /// The type a projection chain reaches from a local binding.
    pub(super) fn projected_type(&self, id: usize, projections: &[ir::Projection]) -> Ty {
        self.projected_ty(self.bindings[id].ty.clone(), projections)
    }

}
