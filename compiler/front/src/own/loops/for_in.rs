//! `for-in` loop checking and lowering.

use super::super::*;
use super::shape::join_breaks;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Binds the loop element to the element at the current index.
    ///
    /// The element is bound fresh on every iteration, so the declaration and
    /// its initial state live inside the loop body. The element scope is pushed
    /// here and popped by the caller after the body, which gives the element
    /// its own per-iteration cleanup.
    ///
    /// A `borrow` element is an alias of the iterable element: its place is
    /// rooted at the compiler temporary that holds the element's address, and
    /// that address is refreshed at the top of every iteration. Reads and
    /// writes through the binding therefore reach the iterable directly, and
    /// no copy-in or write-back step exists. A copied element keeps the
    /// per-iteration copy into its own local.
    fn bind_for_in_element(
        &mut self,
        decl: &'a ForInStmt,
        element: &Ty,
        iterable: &Value,
        index: &Value,
        address_temp: ir::TempId,
    ) -> usize {
        self.push_scope(decl.span);
        let id = self.declare(
            &decl.name,
            decl.name_span,
            element.clone(),
            BindingKind::Local,
            if decl.borrow { Mode::Borrow } else { Mode::None },
            false,
            false,
            true,
        );
        self.set_place(
            id,
            PlaceState {
                initialized: true,
                ..PlaceState::default()
            },
        );
        let selected = Value::new(
            element.clone(),
            ValueKind::Index {
                base: Box::new(iterable.clone()),
                index: Box::new(index.clone()),
            },
        );
        if decl.borrow {
            self.bindings[id].base = Some(ir::PlaceBase::DerefTemp {
                temp: address_temp,
                ty: element.clone(),
            });
            // The alias writes the iterable element. Its container may be a
            // nested alias itself, so the chain is resolved once here and the
            // stored root names the outermost storage.
            if let Some(target) = self.place_target(&decl.iterable) {
                let root = self.resolve_alias_container(target);
                self.bindings[id].alias_root = Some(root);
            }
            // The binding is the element itself, so the iterable keeps owning
            // the value even when the body never touches the binding; mark it
            // used so an unused element alias is not reported as a dead local.
            self.bindings[id].used = true;
            let target = Place {
                base: ir::PlaceBase::Temp(address_temp),
                projections: Vec::new(),
                ty: Ty::raw(element.clone()),
            };
            let address = Value::new(
                Ty::raw(element.clone()),
                ValueKind::Unary {
                    op: UnaryOp::AddressOf,
                    operand: Box::new(selected),
                },
            );
            self.emit(Statement::Assign {
                target,
                value: address,
            });
        } else {
            let target = self.binding_place(id);
            self.emit(Statement::Assign {
                target,
                value: selected,
            });
        }
        id
    }

    /// Checks an element loop, requiring `borrow` for non-duplicable elements.
    ///
    /// The loop lowers to an index loop: a hidden counter runs from zero to the
    /// length of the iterable, the element binds to the element at that index,
    /// and the body runs. `continue` advances the counter, so an element view
    /// is created and ended once per iteration; a `borrow` element refreshes
    /// its aliasing address temporary there. The element binding and the body
    /// are analyzed to a fixed point like the other loops, so a value moved in
    /// one iteration is seen as moved in the next. The loop may run zero times,
    /// so the exit joins the pre-loop state.
    pub(in crate::own) fn check_for_in(&mut self, decl: &'a ForInStmt) {
        let flat_before = self.flat_loops;
        let iterable_ty = self.eval(&decl.iterable);
        // The null literal's shape has no element sequence at all, so the loop
        // reports the null rule instead of reaching the emitter. A nullable
        // iterable (a nullable binding) or a conditional with a null arm can
        // select null, so it is the same invalid loop head. The conditional's
        // typed result may not carry the nullable flag, so its arm types are
        // inspected directly.
        let null_arm = match &decl.iterable.kind {
            crate::ast::ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                crate::types::is_null_shaped(&self.ty(then_value))
                    || crate::types::is_null_shaped(&self.ty(else_value))
            }
            _ => false,
        };
        if crate::types::is_null_shaped(&iterable_ty) || null_arm {
            self.error(
                "E10012",
                "'null' is not allowed here",
                "declare the type `T?` or avoid the empty state",
                decl.span,
            );
        } else if iterable_ty.nullable {
            // A nullable iterable is usable only after a flow narrowing proves
            // it non-null here. A conditional judges each arm; a bare place
            // uses the same narrowing check as any other nullable read. A
            // nullable value with no place to narrow keeps the null rule.
            let mut narrowed_place = false;
            if let crate::ast::ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } = &decl.iterable.kind
            {
                for arm in [then_value.as_ref(), else_value.as_ref()] {
                    if self.ty(arm).nullable && self.plain_binding(arm).is_some() {
                        narrowed_place = true;
                        self.check_nonnull_expr(arm, arm.span);
                    }
                }
            } else if self.plain_binding(&decl.iterable).is_some() {
                narrowed_place = true;
                self.check_nonnull_expr(&decl.iterable, decl.span);
            }
            if !narrowed_place {
                self.error(
                    "E10012",
                    "'null' is not allowed here",
                    "declare the type `T?` or avoid the empty state",
                    decl.span,
                );
            } else if !matches!(
                iterable_ty.kind,
                TyKind::Array { .. } | TyKind::Param(_) | TyKind::Unknown
            ) {
                self.error(
                    "E10043",
                    format!("type '{}' cannot be iterated", iterable_ty.display()),
                    "iterate a fixed array or a slice",
                    decl.span,
                );
            }
        } else if !matches!(
            iterable_ty.kind,
            TyKind::Array { .. } | TyKind::Param(_) | TyKind::Unknown
        ) {
            // The element form walks a fixed array or a slice; a concrete type
            // of any other kind has no element sequence to bind. An opaque
            // type parameter (or an unresolved type) may be either once its
            // instance is known, so it keeps its accepted path and is judged
            // at the instance.
            self.error(
                "E10043",
                format!("type '{}' cannot be iterated", iterable_ty.display()),
                "iterate a fixed array or a slice",
                decl.span,
            );
        }
        // An opaque iterable's instance decides: the audit substitutes the
        // concrete type and reports the loop's judgment when the sequence is
        // not an array, or when a non-borrow copy of a non-duplicable element
        // needs the `borrow` form.
        if matches!(iterable_ty.kind, TyKind::Param(_)) {
            self.iterable_requirements.push(ir::RequiresIterable {
                function: self.decl.name.clone(),
                ty: iterable_ty.clone(),
                borrow: decl.borrow,
                span: decl.span,
            });
        }
        // A bare type parameter cannot name its element, so the binding
        // carries a placeholder the instantiation fills from the substituted
        // argument's one-step element; a concrete iterable names its element
        // directly.
        let element = match &iterable_ty.kind {
            TyKind::Param(name) => Ty {
                kind: TyKind::Param(crate::types::element_param(name)),
                nullable: false,
            },
            _ => iterable_ty.iterated_element(),
        };
        if !decl.borrow && !self.sema.table.duplicable(&element) {
            self.error(
                "E10040",
                format!(
                    "element loop requires 'borrow' for non-duplicable '{}'",
                    element.display()
                ),
                "write `for (borrow e in xs)`",
                decl.span,
            );
        }

        let floor = self.scopes.len();
        self.push_scope(decl.span);
        let index_temp = self.new_temp(Ty::usize_ty());
        // A `borrow` element aliases the iterable through one address
        // temporary per loop. It is allocated before both the speculative and
        // the real binding pass, exactly like the index temporary, so the two
        // passes agree on its id.
        let address_temp = self.new_temp(Ty::raw(element.clone()));
        let index_place = Place {
            base: ir::PlaceBase::Temp(index_temp),
            projections: Vec::new(),
            ty: Ty::usize_ty(),
        };
        let index_value = Value::new(Ty::usize_ty(), ValueKind::Temp(index_temp));
        let iterable_floor = self.owner_floor();
        let iterable = self.lower_value(&decl.iterable);
        // A whole-array conditional iterable reads the selected arm in place
        // (an exclusive element view per iteration), so no arm becomes
        // maybe-moved: a later use of either array stays accepted. The
        // element and projection spellings keep their own marks where the
        // emission moves the selected storage.
        let iterable = self.materialize_for_in_iterable(&decl.iterable, iterable);
        // The iterable lives until control leaves the loop statement: its
        // temporaries, and the owners it made unless it is view-carrying,
        // become releases of the loop's own scope instead of pending releases
        // a `continue` or an early `return` would run.
        let carries = self.iterable_carries_view(&decl.iterable, &element, &decl.name);
        self.settle_full_expression(iterable_floor, carries);
        self.move_releases_to_scope(iterable_floor, floor);
        self.emit(Statement::Assign {
            target: index_place.clone(),
            value: Value::new(Ty::usize_ty(), ValueKind::Int(0)),
        });

        let head = self.new_block();
        self.terminate(Terminator::Goto(head));
        self.switch_to(head);
        let condition = self.for_in_condition(&iterable, &index_value);
        let body_block = self.new_block();
        let step_block = self.new_block();
        let exit = self.new_block();
        let shape = if self.block_has_statements(head) {
            BranchShape::Plain
        } else {
            BranchShape::Loop {
                kind: LoopKind::For,
                header: head,
                body: body_block,
                exit,
                step: Some(step_block),
            }
        };
        self.terminate(Terminator::Branch {
            condition,
            on_true: body_block,
            on_false: exit,
            shape,
        });

        let pre = self.state.clone();
        let continue_floor = floor + 1;
        let (entry, _post) = self.loop_entry_state(pre.clone(), Some(step_block), |checker| {
            checker.switch_to(body_block);
            checker.exits.push(ExitFrame::new(
                exit,
                Some(step_block),
                floor,
                continue_floor,
            ));
            checker.bind_for_in_element(
                decl,
                &element,
                &iterable,
                &index_value,
                address_temp,
            );
            checker.check_block(&decl.body);
            checker.exits.pop();
            checker.pop_scope();
        });

        self.state = entry.clone();
        self.exits.push(ExitFrame::new(
            exit,
            Some(step_block),
            floor,
            continue_floor,
        ));
        self.switch_to(body_block);
        self.bind_for_in_element(decl, &element, &iterable, &index_value, address_temp);
        self.check_block(&decl.body);
        if !self.is_terminated() {
            self.terminate(Terminator::Goto(step_block));
        }
        self.pop_scope();
        self.switch_to(step_block);
        self.emit_index_step(&index_place, &index_value);
        if !self.is_terminated() {
            self.terminate(Terminator::Goto(head));
        }
        self.settle_loop_shape(head, flat_before);
        let frame = self.exits.pop().expect("loop frame");
        self.state = join_breaks(entry, &frame);
        self.switch_to(exit);
        // The normal exit closes the loop scope at its end marker, so its
        // cleanup (the iterable's releases) runs here even when an early
        // `return` also gave the scope a rung of the cleanup ladder.
        let loop_scope = &self.scopes[floor];
        if !loop_scope.order.is_empty() || !loop_scope.releases.is_empty() {
            let scope = loop_scope.id;
            self.emit(Statement::ScopeEnd { scope });
        }
        self.pop_scope();
    }

    /// Materializes an ownerless iterable so the loop reads one stored value.
    ///
    /// A place-rooted iterable already names storage, so it is used as it is.
    /// An ownerless value — a call result, a literal, or a conditional — has
    /// no storage of its own, and the loop reads its length and its elements,
    /// so leaving it inline would evaluate it once per iteration and render an
    /// invalid element expression. A fixed-array projection of a conditional
    /// keeps its arms in place instead: the conditional of the arms' own
    /// fields decays to the element pointer in C, so a place arm's storage is
    /// only read — never copied or moved — and each ownerless arm's root binds
    /// at its own path and releases with the loop's statement. Every other
    /// ownerless projection root binds first, exactly as the store and return
    /// spellings do, because the value copy takes the projection's address.
    /// The value is stored once into a temporary before the loop, and the
    /// temporary is released after the loop statement. A type that mentions a
    /// generic parameter materializes like any other candidate: the temporary
    /// is declared with the substituted type per instance and a maybe-owning
    /// release is a no-op for a duplicable one.
    fn materialize_for_in_iterable(&mut self, expr: &Expr, value: Value) -> Value {
        if self.place_target(expr).is_some() {
            return value;
        }
        if value.ty.is_fixed_array() && self.roots_in_conditional(&value) {
            return self.hoist_fixed_array_conditional_root(value);
        }
        let value = if value.ty.is_fixed_array()
            && matches!(
                value.kind,
                ValueKind::Member { .. } | ValueKind::Index { .. }
            )
            && !self.projects_from_place(&value)
        {
            self.bind_fixed_array_root(value)
        } else {
            value
        };
        let ty = self.materialized_ty(&value);
        self.materialize_value_type(value, ty)
    }

    /// The `index < len(iterable)` condition of an element loop.
    fn for_in_condition(&self, iterable: &Value, index: &Value) -> Value {
        let length = if let TyKind::Array { extents, .. } = &iterable.ty.kind {
            if extents.iter().all(Option::is_some) {
                let extent = extents.first().and_then(|size| *size).unwrap_or(0);
                Value::new(Ty::usize_ty(), ValueKind::Int(extent as i128))
            } else {
                let form = crate::ir::LenForm::for_type(&iterable.ty);
                Value::new(
                    Ty::usize_ty(),
                    ValueKind::Len {
                        value: Box::new(iterable.clone()),
                        form,
                    },
                )
            }
        } else {
            let form = crate::ir::LenForm::for_type(&iterable.ty);
            Value::new(
                Ty::usize_ty(),
                ValueKind::Len {
                    value: Box::new(iterable.clone()),
                    form,
                },
            )
        };
        Value::new(
            Ty::boolean(),
            ValueKind::Binary {
                op: BinaryOp::Lt,
                left: Box::new(index.clone()),
                right: Box::new(length),
            },
        )
    }

    /// Emits `index = index + 1` in the loop's step block.
    fn emit_index_step(&mut self, index_place: &Place, index: &Value) {
        let one = Value::new(Ty::usize_ty(), ValueKind::Int(1));
        let next = Value::new(
            Ty::usize_ty(),
            ValueKind::Binary {
                op: BinaryOp::Add,
                left: Box::new(index.clone()),
                right: Box::new(one),
            },
        );
        self.emit(Statement::Assign {
            target: index_place.clone(),
            value: next,
        });
    }
}

