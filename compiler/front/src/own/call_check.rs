//! Call checking for the ownership stage.
//!
//! This walk checks calls against the declared parameter modes, the `ffi`
//! contracts, and the standard-library view helpers. A dot-call receiver is
//! checked like an argument at index zero, so a receiver-only read counts as a
//! use and a live view of the receiver blocks a reallocating call.

use super::place::ViewCallSource;
use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {

    /// Checks a call expression.
    ///
    /// A `func`-typed field call is not a method taking the receiver: the
    /// field's own signature (already checked by the type stage) types it, so
    /// the ownership walk reads the field and applies the signature's
    /// parameter modes to the arguments — a `take` marks its move, a `borrow`
    /// records its lend, and a plain lend only reads.
    /// True when a call can write a module binding.
    ///
    /// A user or `ffi` function has no effect summary here, so it is treated
    /// conservatively; a callable field or value is the same. The compiler
    /// intrinsics (`len` and the view builders) only read their operands.
    pub(super) fn call_may_write_globals(&self, callee: &Expr) -> bool {
        // A local, parameter, or capture binding shadows a module function of
        // the same written name, so its callable identity comes first.
        if self.func_binding_callee(callee).is_some() {
            return true;
        }
        if let Some(field_ty) = self.callee_field_type(callee) {
            if matches!(field_ty.kind, TyKind::Func(_) | TyKind::Param(_)) {
                return true;
            }
        }
        if self
            .recorded_ty(callee)
            .is_some_and(|ty| matches!(ty.kind, TyKind::Func(_) | TyKind::Param(_)))
        {
            return true;
        }
        let name = self.callee_name(callee);
        let simple = name.as_deref().and_then(|name| name.rsplit('.').next());
        if let Some(simple) = simple {
            if matches!(simple, "len" | "slice" | "rawSlice" | "rawStr") {
                if matches!(
                    name.as_deref().and_then(|name| self.resolved_callee(name)),
                    Some(Callee::User(_)) | Some(Callee::Ffi(_))
                ) {
                    return true;
                }
                return false;
            }
        }
        if let Some(name) = name.as_deref() {
            if matches!(
                self.resolved_callee(name),
                Some(Callee::User(_)) | Some(Callee::Ffi(_))
            ) {
                return true;
            }
        }
        // Any remaining value callee or dot call is conservatively a writer.
        true
    }

    pub(super) fn check_call_expr(
        &mut self,
        callee: &'a Expr,
        type_args: &'a [crate::ast::Type],
        args: &'a [Arg],
        span: Span,
    ) {
        if let Some(field_ty) = self.callee_field_type(callee) {
            if let Some(params) = self.callable_signature(&field_ty) {
                // The callee is a field, not a named function, so the
                // receiver is only read and the field's own signature types
                // the call: its `take` arguments are marked moved, its
                // `borrow` arguments record their lend, and a same-named
                // module function's modes are never applied to it. A
                // call-site marker must still match the declared mode.
                self.eval_dot_receiver(callee);
                if let Some(name) = self.shown_callee(callee) {
                    self.check_marker_matches(&name, args, &params);
                }
                let effective: Vec<Ty> = params.iter().map(|(_, ty)| ty.clone()).collect();
                let mut lent: BTreeSet<usize> = BTreeSet::new();
                self.check_arguments(args, &params, &effective, span, &mut lent, None, false);
                return;
            }
        }
        // The compiler-known `text` has one by-value parameter and no modes;
        // a program-wide same-named function must not supply its `take` modes.
        if self.is_builtin_text_call(callee) {
            for arg in args {
                self.eval(&arg.value);
            }
            return;
        }
        // A callee that is itself a call is called through the function value
        // it returns; the recorded result type carries the signature, so the
        // arguments are checked exactly like a func-typed binding's. The
        // inner call is evaluated first, exactly as the lowering lowers it.
        if matches!(callee.kind, ExprKind::Call { .. }) {
            let result_ty = self.ty(callee);
            if let Some(params) = self.callable_signature(&result_ty) {
                self.eval(callee);
                // The returned signature declares the parameter modes, so a
                // written marker must match it exactly like any other
                // value callee's; the inner callee names the declaration.
                if let ExprKind::Call { callee: inner, .. } = &callee.kind {
                    if let Some(name) = self.shown_callee(inner) {
                        self.check_marker_matches(&name, args, &params);
                    }
                }
                let effective: Vec<Ty> = params.iter().map(|(_, ty)| ty.clone()).collect();
                let mut lent: BTreeSet<usize> = BTreeSet::new();
                self.check_arguments(args, &params, &effective, span, &mut lent, None, false);
                return;
            }
        }
        // A name that resolves to a `func`-typed local, parameter, or capture
        // is called through its binding: the binding's own signature types the
        // call and carries its parameter modes, and a same-named module
        // function keeps its own identity. The arguments are walked like a
        // module call's, so a `take` argument is marked moved and a `borrow`
        // argument records its lend.
        if let Some(id) = self.func_binding_callee(callee) {
            self.bindings[id].used = true;
            if let Some(params) = self.callable_signature(&self.bindings[id].ty) {
                let name = self.callee_name(callee).unwrap_or_default();
                self.check_marker_matches(&name, args, &params);
                let effective: Vec<Ty> = params.iter().map(|(_, ty)| ty.clone()).collect();
                let mut lent: BTreeSet<usize> = BTreeSet::new();
                self.check_arguments(args, &params, &effective, span, &mut lent, None, false);
                return;
            }
        }
        // A module-qualified intrinsic is not a dot call. Its arguments carry
        // the same judgments as the bare spelling: `len` reads its operand
        // through a view, and the view builders borrow their source.
        if let Some(intrinsic) = self.qualified_intrinsic_name(callee) {
            self.check_qualified_intrinsic_call(&intrinsic, args);
            return;
        }
        // A non-name callee whose recorded type is callable — an inline lambda
        // or a conditional over func values — is called through its value. The
        // expression's own signature types the call and carries its parameter
        // modes exactly as a func-typed binding's does.
        if self.callee_name(callee).is_none() {
            if let Some(params) = self.value_callee_signature(&self.ty(callee)) {
                self.eval(callee);
                let unsafe_capture_write = self.mark_written_captures(callee);
                let captures_call_view = self.closure_captures_call_view(callee);
                let writes_capture =
                    unsafe_capture_write || self.closure_has_write_capture(callee);
                if writes_capture {
                    let fresh_argument = args.iter().any(|arg| {
                        (matches!(
                            arg.value.kind,
                            ExprKind::Member { .. } | ExprKind::Index { .. }
                        ) && Self::mentions_call(&arg.value))
                            || self.call_result_view_with_fresh_argument(&arg.value)
                    });
                    if fresh_argument || captures_call_view {
                        self.error(
                            "E10030",
                            "borrow of a compiler-generated owner does not live long enough",
                            "finish the use before the owner's scope ends",
                            span,
                        );
                    }
                }
                self.check_marker_matches("the callable value", args, &params);
                // A closure's parameters are unmarked read-only lends. The
                // closure-call lowering materializes an owned argument itself,
                // so only the marker check and the argument reads run here.
                if matches!(self.ty(callee).kind, TyKind::Closure(_)) {
                    for arg in args {
                        self.eval(&arg.value);
                    }
                    return;
                }
                let effective: Vec<Ty> = params.iter().map(|(_, ty)| ty.clone()).collect();
                let mut lent: BTreeSet<usize> = BTreeSet::new();
                self.check_arguments(args, &params, &effective, span, &mut lent, None, false);
                return;
            }
        }
        let callee_name = self.callee_name(callee);
        let Some(name) = callee_name else {
            self.eval(callee);
            for arg in args {
                self.eval(&arg.value);
            }
            return;
        };
        // A module-level func-typed global is a value callee even when a
        // same-named function exists in another loaded module: the global's
        // own signature, not the foreign function's modes, types the call.
        if let Some(params) = self
            .value_callee_global_type(callee)
            .and_then(|ty| self.callable_signature(&ty))
        {
            if let Some(name) = self.callee_name(callee) {
                self.check_marker_matches(&name, args, &params);
            }
            let effective: Vec<Ty> = params.iter().map(|(_, ty)| ty.clone()).collect();
            let mut lent: BTreeSet<usize> = BTreeSet::new();
            self.check_arguments(args, &params, &effective, span, &mut lent, None, false);
            return;
        }
        let Some(resolved) = self.resolved_callee(&name) else {
            // The callee may be an intrinsic reached as a dot-call, such as
            // `xs.len()`; its receiver is still read, so a local used only
            // there must not be reported unused. A `func`-typed local or a
            // closure parameter used as the callee is marked read directly, so
            // a variable used only as a callable is not reported unused.
            if self.is_dot_call(callee) {
                self.eval_dot_receiver(callee);
            } else if let Some(PlaceTarget::Local(id, _)) = self.place_target(callee) {
                self.bindings[id].used = true;
            }
            for arg in args {
                self.eval(&arg.value);
            }
            return;
        };
        match resolved {
            Callee::User(decl) => {
                let type_params: Vec<String> =
                    decl.type_params.iter().map(|p| p.name.clone()).collect();
                // An explicit instantiation fixes the callee's parameter types,
                // so a nullable slot argument is not read as a possibly-null
                // value. An inferred call keeps the declared parameter types.
                let mut bindings: BTreeMap<String, Ty> = decl
                    .type_params
                    .iter()
                    .zip(type_args)
                    .map(|(param, ty)| (param.name.clone(), self.resolve(ty)))
                    .collect();
                let params: Vec<(Mode, Ty)> = decl
                    .params
                    .iter()
                    .map(|param| {
                        let ty = self.resolve_with(&param.ty, &type_params);
                        (param.mode, crate::types::substitute(&ty, &bindings))
                    })
                    .collect();
                // A dot-call's receiver is the first parameter; the written
                // arguments line up with the parameters after it. The receiver
                // is walked and borrow-checked like an argument, so a local
                // used only as a receiver counts as used and a live view of it
                // blocks a reallocating call.
                let is_dot = self.is_dot_call(callee);
                let skip = usize::from(is_dot).min(params.len());
                let written_params = &params[skip..];
                // The effective parameter types also fold in the inferred
                // bindings of a generic call, so a slot that resolves to a
                // nullable type is recognized even when the call spells no
                // type arguments. Every other check keeps the declared types,
                // which defer a parameter-typed slot to its instances.
                let mut inferred = false;
                if bindings.is_empty() && !decl.type_params.is_empty() {
                    let mut arg_types: Vec<Ty> = Vec::new();
                    if is_dot {
                        arg_types.push(self.dot_receiver_type(callee));
                    }
                    arg_types.extend(args.iter().map(|arg| self.ty(&arg.value)));
                    if let Some(found) = self.infer_call_types(&name, &arg_types) {
                        for (param, ty) in decl.type_params.iter().zip(found) {
                            bindings.insert(param.name.clone(), ty);
                        }
                        inferred = true;
                    }
                }
                let effective_params: Vec<Ty> = if inferred {
                    decl.params
                        .iter()
                        .map(|param| {
                            let ty = self.resolve_with(&param.ty, &type_params);
                            crate::types::substitute(&ty, &bindings)
                        })
                        .collect()
                } else {
                    params.iter().map(|(_, ty)| ty.clone()).collect()
                };
                self.check_marker_matches(&self.shown_callee(callee).unwrap_or_default(), args, written_params);
                let mut lent: BTreeSet<usize> = BTreeSet::new();
                let identity = super::function_identity(self.loaded, decl);
                let outer_get = std::mem::replace(&mut self.lends_to_get, identity == "std.mem.get");
                if is_dot {
                    self.check_dot_receiver(
                        callee,
                        params.first(),
                        effective_params.first(),
                        &mut lent,
                    );
                }
                let callee_stores_whole_out_slot = callee_has_whole_out_slot_store(decl, self.sema);
                self.check_arguments(
                    args,
                    written_params,
                    &effective_params[skip..],
                    span,
                    &mut lent,
                    if is_dot {
                        params.first().map(|param| (callee, param))
                    } else {
                        None
                    },
                    callee_stores_whole_out_slot,
                );
                self.lends_to_get = outer_get;
                for (index, arg) in args.iter().enumerate() {
                    self.take_call_arguments.push(super::TakeCallArgument {
                        function: identity.clone(),
                        parameter_index: index + skip,
                        arg_ty: self.ty(&arg.value),
                        safe: self.take_argument_is_static(&arg.value),
                    });
                }
                // A slot parameter whose declared type still mentions a type
                // parameter may become a nullable out-slot only at the
                // instance; the audit applies the exact-place rule once the
                // type argument is known.
                for (index, arg) in args.iter().enumerate() {
                    let Some((mode, slot)) = written_params.get(index) else {
                        continue;
                    };
                    if *mode != Mode::Borrow || !crate::types::contains_param(slot) {
                        continue;
                    }
                    self.out_slot_duties.push(ir::RequiresOutSlotPlace {
                        function: self.decl.name.clone(),
                        argument: self.ty(&arg.value),
                        slot: slot.clone(),
                        place: self.place_target(&arg.value).is_some(),
                        span: arg.span,
                    });
                }
            }
            Callee::Ffi(signature) => {
                if self.is_dot_call(callee) {
                    self.eval_dot_receiver(callee);
                }
                self.check_ffi_call(&name, signature, args, span);
            }
            Callee::Stdlib { effect, .. } => {
                if self.is_dot_call(callee) {
                    self.eval_dot_receiver(callee);
                }
                self.check_stdlib_call(effect, args);
            }
        }
    }

    /// Reads the receiver of a volatile intrinsic dot call as the free form
    /// reads its address operand: no non-null requirement, which the free
    /// form does not have either. A bare name is read as a name, without the
    /// final-slot check a longer path gets.
    pub(super) fn eval_volatile_receiver(&mut self, callee: &'a Expr) {
        match &callee.kind {
            ExprKind::Member { base, .. } => {
                self.eval(base);
            }
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                let last = name.segments.len() - 1;
                let path = crate::ast::QualifiedName {
                    segments: name.segments[..last].to_vec(),
                    span: name.span,
                };
                self.eval_qualified(&path, name.span, last > 1);
            }
            _ => {}
        }
    }

    /// Walks a dot-call receiver for its reads and raw dereferences.
    ///
    /// The receiver expression is not a written argument, so this only records
    /// the read; the borrow effect is applied by [`Self::check_dot_receiver`]
    /// for a resolved user function.
    pub(super) fn eval_dot_receiver(&mut self, callee: &'a Expr) {
        match &callee.kind {
            ExprKind::Member { base, .. } => {
                self.eval(base);
                // The receiver is read for the call, so a possibly-null
                // receiver reports like any other member read — the check
                // covers the view-consuming intrinsics reached as dot calls
                // (`s.len()`), whose receiver otherwise bypasses the member
                // read path.
                let base_ty = self.ty(base);
                if base_ty.nullable || matches!(base_ty.kind, TyKind::CString) {
                    self.check_nonnull_expr(base, callee.span);
                }
            }
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                let last = name.segments.len() - 1;
                let path = crate::ast::QualifiedName {
                    segments: name.segments[..last].to_vec(),
                    span: name.span,
                };
                self.eval_qualified(&path, name.span, true);
                // The receiver is read for the call, so a possibly-null
                // receiver reports like any other member read — the check
                // covers the view-consuming intrinsics reached as dot calls
                // (`s.len()`, `h.s.len()`), whose receiver otherwise bypasses
                // the member read path. The gate tests the receiver path's
                // type: a nullable owner under a non-nullable receiver, or a
                // non-nullable field under a nullable-typed head, is judged
                // by what the call actually reads.
                let receiver_ty = self.dot_receiver_type(callee);
                if receiver_ty.nullable || matches!(receiver_ty.kind, TyKind::CString) {
                    let receiver = if path.segments.len() == 1 {
                        Expr {
                            kind: ExprKind::Name(path.segments[0].clone()),
                            span: name.span,
                        }
                    } else {
                        Expr {
                            kind: ExprKind::Qualified(path),
                            span: name.span,
                        }
                    };
                    self.check_nonnull_expr(&receiver, name.span);
                }
            }
            _ => {}
        }
    }

    /// The name a callee carries into the ownership and emission stages.
    ///
    /// A bare name and a member name keep their spelling. A module-qualified
    /// path names the loaded module and its declaration, so it keeps every
    /// segment: the caller's same-named function must never displace it. A
    /// qualified path whose receiver names a lexical binding or a module-level
    /// binding is a member access (a dot call), and its callee is the last
    /// segment; the receiver may itself be a module-path binding, so the whole
    /// receiver path decides the question. The function of a dot call that no
    /// scope binds has its full path where its name alone could mean another
    /// declaration.
    pub(super) fn callee_name(&self, callee: &Expr) -> Option<String> {
        match &callee.kind {
            ExprKind::Name(name) => Some(name.clone()),
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                if self.is_dot_call(callee) {
                    let method = name.segments.last()?;
                    let shadowed = self.lookup(name.segments.first()?).is_some();
                    let by_module = (!shadowed)
                        .then(|| super::methods::module_method_path(self.loaded, &self.sema.table, self.module, &name.segments))
                        .flatten();
                    by_module
                        .or_else(|| self.receiver_path_type(&name.segments).and_then(|receiver| self.method_path(&receiver, method)))
                        .or_else(|| Some(method.clone()))
                } else {
                    Some(name.segments.join("."))
                }
            }
            ExprKind::Qualified(name) => name.segments.last().cloned(),
            ExprKind::Member { base, name } => {
                self.recorded_ty(base).and_then(|receiver| self.method_path(&receiver, name)).or_else(|| Some(name.clone()))
            }
            _ => None,
        }
    }

    /// The name a message gives a callee: a dot call's as it is written, whatever
    /// path the later stages need.
    pub(super) fn shown_callee(&self, callee: &Expr) -> Option<String> {
        match &callee.kind {
            ExprKind::Member { name, .. } => Some(name.clone()),
            ExprKind::Qualified(name) if self.is_dot_call(callee) => name.segments.last().cloned(),
            _ => self.callee_name(callee),
        }
    }

    /// The full path of the function a dot call reaches, where its name alone
    /// could mean another declaration.
    fn method_path(&self, receiver: &Ty, method: &str) -> Option<String> {
        super::methods::method_path(self.loaded, &self.sema.table, self.module, receiver, method)
    }

    /// The simple name of a compiler intrinsic reached through a module path.
    ///
    /// A module-qualified intrinsic is never a dot call: its leading segments
    /// name the declaring module and its final segment the helper. A user or
    /// `ffi` declaration of the same spelling, a callable field, and an
    /// unresolved name all keep their ordinary route. The standard-library
    /// fallback covers a program checked without the embedded module loaded,
    /// where the declaration table cannot answer.
    fn qualified_intrinsic_name(&self, callee: &Expr) -> Option<String> {
        if self.is_dot_call(callee) {
            return None;
        }
        let written = self.callee_name(callee)?;
        let (module, simple) = written.rsplit_once('.')?;
        let declared = self
            .loaded
            .module(module)
            .and_then(|target| target.decl(simple))
            .map(|decl| decl.kind);
        if matches!(declared, Some(crate::load::DeclKind::Intrinsic))
            || (crate::stdlib::is_standard_module(module)
                && crate::stdlib::is_compiler_intrinsic(simple))
        {
            return Some(simple.to_owned());
        }
        None
    }

    /// Applies a qualified intrinsic's argument judgments.
    ///
    /// `len` reads its operand through a view, so a possibly-null operand
    /// reports like the bare and dot spellings. The view builders derive a
    /// view over their first argument, so the source keeps the imported
    /// spelling's loan rules: a borrowed global or a possibly-null source
    /// reports. A fixed-array `len` operand is structural and is not read.
    fn check_qualified_intrinsic_call(&mut self, name: &str, args: &'a [Arg]) {
        if name == "len" {
            for arg in args {
                // The operand is a read even when its length folds, so a local
                // used only here is used. The lowering still emits no read for
                // a pure fixed-array place, which keeps the C unused marker.
                self.eval(&arg.value);
                // The lowering path applies the operand's null judgment once;
                // repeating it here would report the same site twice.
            }
            return;
        }
        self.check_stdlib_call(
            StdlibEffect::ViewOf {
                arg: 0,
                kind: LoanKind::Shared,
            },
            args,
        );
    }

    /// The binding a callee name resolves to when that binding is callable.
    ///
    /// A local, a parameter, or a lambda capture can hold a `func` value or a
    /// callable-bound type parameter, and such a call goes through the
    /// binding's own signature — a parameter-typed callee through its bound's.
    /// A module function of the same written name must keep its own identity,
    /// so this resolves through the scope lookup rather than the module tables.
    pub(super) fn func_binding_callee(&self, callee: &Expr) -> Option<usize> {
        let ExprKind::Name(written) = &callee.kind else {
            return None;
        };
        let id = self.lookup(written)?;
        matches!(
            self.bindings[id].ty.kind,
            TyKind::Func(_) | TyKind::Param(_)
        )
        .then_some(id)
    }

    /// Marks an enclosing local written through a lambda capture as unknown.
    ///
    /// A write-borrow capture can replace the local with a view the closure
    /// computed. The closure body is checked in its lifted function, so the
    /// enclosing checker would otherwise keep the local's initial provenance
    /// and miss a later escape. Conservatively marking the local's own frame as
    /// its backing rejects that escape; a later read inside the frame is
    /// unaffected.
    fn mark_written_captures(&mut self, callee: &Expr) -> bool {
        let callee = super::expr::structural_wrapper_inner(callee);
        let ExprKind::Lambda { body, .. } = &callee.kind else {
            return false;
        };
        let TyKind::Closure(closure) = &self.ty(callee).kind else {
            return false;
        };
        let captures = self
            .sema
            .closures
            .get(&closure.id)
            .map(|site| site.captures.clone())
            .unwrap_or_default();
        let mut unsafe_write = false;
        for capture in &captures {
            if capture.mode != CaptureMode::WriteBorrow {
                continue;
            }
            let Some(id) = self.lookup(&capture.name) else {
                continue;
            };
            let binding = &self.bindings[id];
            let owns_frame_storage = binding.kind == BindingKind::Local
                || (binding.kind == BindingKind::Param && binding.mode == Mode::Take);
            if !owns_frame_storage {
                continue;
            }
            match self.capture_write_summary(body, &capture.name, &captures) {
                // No write leaves the local's value unchanged.
                None => {}
                Some(true) if !self.capture_source_dies_with_frame(id) => {}
                Some(_) => {
                    self.bindings[id].provenance = Provenance::Local(id);
                    self.bindings[id].capture_written = true;
                    self.bindings[id].static_view_carrier = false;
                    // A recorded static position from the initializer no longer
                    // describes the value the closure wrote.
                    self.state.element_loans.remove(&id);
                    unsafe_write = true;
                }
            }
        }
        unsafe_write
    }

    /// True when a lambda captures any call-returned local view by value.
    ///
    /// A copied view of a generated owner keeps pointing at the owner after
    /// the loop body releases it; a write capture can then store that dangling
    /// view into an outer binding.
    fn closure_captures_call_view(&self, callee: &Expr) -> bool {
        let callee = super::expr::structural_wrapper_inner(callee);
        let ExprKind::Lambda { .. } = &callee.kind else {
            return false;
        };
        let TyKind::Closure(closure) = &self.ty(callee).kind else {
            return false;
        };
        self.sema
            .closures
            .get(&closure.id)
            .map(|site| {
                site.captures.iter().any(|capture| {
                    self.lookup(&capture.name)
                        .is_some_and(|id| self.call_view_locals.contains(&id))
                })
            })
            .unwrap_or(false)
    }

    /// True when a lambda has any write-borrow capture.
    fn closure_has_write_capture(&self, callee: &Expr) -> bool {
        let callee = super::expr::structural_wrapper_inner(callee);
        let ExprKind::Lambda { .. } = &callee.kind else {
            return false;
        };
        let TyKind::Closure(closure) = &self.ty(callee).kind else {
            return false;
        };
        self.sema
            .closures
            .get(&closure.id)
            .map(|site| {
                site.captures
                    .iter()
                    .any(|capture| capture.mode == CaptureMode::WriteBorrow)
            })
            .unwrap_or(false)
    }

    /// Summarizes the whole-name writes to one write-borrow capture.
    ///
    /// `Some(true)` when at least one write exists and every write stores a
    /// value that survives the enclosing frame (a static view, a module path, a
    /// capture backed by caller storage, or a conditional of those).
    /// `Some(false)` when any write may store frame-backed storage or the walk
    /// cannot classify it. `None` when the body never writes the capture.
    fn capture_write_summary(
        &self,
        body: &LambdaBody,
        name: &str,
        captures: &[crate::types::CaptureInfo],
    ) -> Option<bool> {
        let mut written = false;
        let mut safe = true;
        match body {
            LambdaBody::Expr(value) => {
                self.scan_capture_expr(value, name, captures, &mut written, &mut safe);
            }
            LambdaBody::Block(block) => {
                self.scan_capture_block(block, name, captures, &mut written, &mut safe);
            }
        }
        written.then_some(safe)
    }

    /// Scans one lambda-body expression for writes to the captured name.
    ///
    /// A nested lambda that names the capture may write it on a later call, so
    /// it makes the summary unsafe. A write through a projection of the capture
    /// or a shadowing binding is likewise unclassified and unsafe.
    fn scan_capture_expr(
        &self,
        expr: &Expr,
        name: &str,
        captures: &[crate::types::CaptureInfo],
        written: &mut bool,
        safe: &mut bool,
    ) {
        match &expr.kind {
            ExprKind::Assign { target, value, .. } => {
                if expression_root_name(target) == Some(name) {
                    *written = true;
                    if !self.capture_rhs_survives(value, captures) {
                        *safe = false;
                    }
                } else if matches!(target.kind, ExprKind::Name(_)) {
                    // A write to another name is unrelated.
                } else if expression_mentions_name(target, name) {
                    *written = true;
                    *safe = false;
                }
                self.scan_capture_expr(value, name, captures, written, safe);
            }
            ExprKind::Lambda { captures: inner, .. } => {
                if inner.iter().any(|capture| capture.name == name) {
                    *written = true;
                    *safe = false;
                }
            }
            ExprKind::Call { callee, args, .. } => {
                self.scan_capture_expr(callee, name, captures, written, safe);
                for arg in args {
                    self.scan_capture_expr(&arg.value, name, captures, written, safe);
                }
            }
            ExprKind::Index { base, index } => {
                self.scan_capture_expr(base, name, captures, written, safe);
                self.scan_capture_expr(index, name, captures, written, safe);
            }
            ExprKind::Member { base, .. } => {
                self.scan_capture_expr(base, name, captures, written, safe);
            }
            ExprKind::Unary { op, operand } => {
                if matches!(op, crate::ast::UnaryOp::AddressOf)
                    && expression_mentions_name(operand, name)
                {
                    *written = true;
                    *safe = false;
                }
                self.scan_capture_expr(operand, name, captures, written, safe);
            }
            ExprKind::Binary { left, right, .. } => {
                self.scan_capture_expr(left, name, captures, written, safe);
                self.scan_capture_expr(right, name, captures, written, safe);
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.scan_capture_expr(condition, name, captures, written, safe);
                self.scan_capture_expr(then_value, name, captures, written, safe);
                self.scan_capture_expr(else_value, name, captures, written, safe);
            }
            ExprKind::Cast { value, .. }
            | ExprKind::RawCast { value, .. }
            | ExprKind::Unsafe(value) => {
                self.scan_capture_expr(value, name, captures, written, safe);
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.scan_capture_expr(&field.value, name, captures, written, safe);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.scan_capture_expr(element, name, captures, written, safe);
                }
                if let Some(fill) = fill {
                    self.scan_capture_expr(fill, name, captures, written, safe);
                }
            }
            ExprKind::IntrinsicCall { args, .. } => {
                for arg in args {
                    if let crate::ast::IntrinsicArg::Expr(inner) = arg {
                        self.scan_capture_expr(inner, name, captures, written, safe);
                    }
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let crate::ast::TemplatePiece::Placeholder(inner) = piece {
                        self.scan_capture_expr(inner, name, captures, written, safe);
                    }
                }
            }
            _ => {}
        }
    }

    /// Scans one lambda-body block for writes to the captured name.
    fn scan_capture_block(
        &self,
        block: &Block,
        name: &str,
        captures: &[crate::types::CaptureInfo],
        written: &mut bool,
        safe: &mut bool,
    ) {
        for statement in &block.statements {
            self.scan_capture_stmt(statement, name, captures, written, safe);
        }
    }

    /// Scans one lambda-body statement for writes to the captured name.
    fn scan_capture_stmt(
        &self,
        statement: &Stmt,
        name: &str,
        captures: &[crate::types::CaptureInfo],
        written: &mut bool,
        safe: &mut bool,
    ) {
        match statement {
            Stmt::Let(decl) => {
                self.scan_capture_let(decl, name, captures, written, safe);
            }
            Stmt::Const(decl) => {
                self.scan_capture_const(decl, name, captures, written, safe);
            }
            Stmt::Expr(expr) => {
                self.scan_capture_expr(expr, name, captures, written, safe);
            }
            Stmt::If(decl) => {
                self.scan_capture_if(decl, name, captures, written, safe);
            }
            Stmt::While(decl) => {
                self.scan_capture_expr(&decl.condition, name, captures, written, safe);
                self.scan_capture_block(&decl.body, name, captures, written, safe);
            }
            Stmt::DoWhile(decl) => {
                self.scan_capture_block(&decl.body, name, captures, written, safe);
                self.scan_capture_expr(&decl.condition, name, captures, written, safe);
            }
            Stmt::ForC(decl) => {
                match &decl.init {
                    Some(crate::ast::ForInit::Let(init)) => {
                        self.scan_capture_let(init, name, captures, written, safe);
                    }
                    Some(crate::ast::ForInit::Const(init)) => {
                        self.scan_capture_const(init, name, captures, written, safe);
                    }
                    Some(crate::ast::ForInit::Expr(exprs)) => {
                        for expr in exprs {
                            self.scan_capture_expr(expr, name, captures, written, safe);
                        }
                    }
                    None => {}
                }
                if let Some(condition) = &decl.condition {
                    self.scan_capture_expr(condition, name, captures, written, safe);
                }
                for step in &decl.step {
                    self.scan_capture_expr(step, name, captures, written, safe);
                }
                self.scan_capture_block(&decl.body, name, captures, written, safe);
            }
            Stmt::ForIn(decl) => {
                if decl.name == name {
                    *safe = false;
                }
                self.scan_capture_expr(&decl.iterable, name, captures, written, safe);
                self.scan_capture_block(&decl.body, name, captures, written, safe);
            }
            Stmt::Return { value, .. } => {
                if let Some(value) = value {
                    self.scan_capture_expr(value, name, captures, written, safe);
                }
            }
            Stmt::Switch(decl) => {
                self.scan_capture_expr(&decl.scrutinee, name, captures, written, safe);
                for clause in &decl.clauses {
                    if let crate::ast::SwitchLabel::Case(value) = &clause.label {
                        self.scan_capture_expr(value, name, captures, written, safe);
                    }
                    for statement in &clause.statements {
                        self.scan_capture_stmt(statement, name, captures, written, safe);
                    }
                }
            }
            Stmt::Defer(block) | Stmt::Unsafe(block) | Stmt::Block(block) => {
                self.scan_capture_block(block, name, captures, written, safe);
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }

    /// Scans one `let` declaration for writes to the captured name.
    fn scan_capture_let(
        &self,
        decl: &crate::ast::LetStmt,
        name: &str,
        captures: &[crate::types::CaptureInfo],
        written: &mut bool,
        safe: &mut bool,
    ) {
        // A shadowing binding makes a later write ambiguous.
        if decl.name == name {
            *safe = false;
        }
        if let Some(value) = &decl.value {
            self.scan_capture_expr(value, name, captures, written, safe);
        }
    }

    /// Scans one `const` declaration for writes to the captured name.
    fn scan_capture_const(
        &self,
        decl: &crate::ast::ConstStmt,
        name: &str,
        captures: &[crate::types::CaptureInfo],
        written: &mut bool,
        safe: &mut bool,
    ) {
        if decl.name == name {
            *safe = false;
        }
        self.scan_capture_expr(&decl.value, name, captures, written, safe);
    }

    /// Scans one `if` statement, including a chained `else if`.
    fn scan_capture_if(
        &self,
        decl: &crate::ast::IfStmt,
        name: &str,
        captures: &[crate::types::CaptureInfo],
        written: &mut bool,
        safe: &mut bool,
    ) {
        self.scan_capture_expr(&decl.condition, name, captures, written, safe);
        self.scan_capture_block(&decl.then_block, name, captures, written, safe);
        match &decl.else_branch {
            Some(crate::ast::ElseBranch::If(nested)) => {
                self.scan_capture_if(nested, name, captures, written, safe);
            }
            Some(crate::ast::ElseBranch::Block(block)) => {
                self.scan_capture_block(block, name, captures, written, safe);
            }
            None => {}
        }
    }

    /// True when one assigned value is backed by storage that survives the
    /// enclosing frame.
    fn capture_rhs_survives(
        &self,
        value: &Expr,
        captures: &[crate::types::CaptureInfo],
    ) -> bool {
        match &value.kind {
            ExprKind::Str(_)
            | ExprKind::Int(_, _)
            | ExprKind::Float(_)
            | ExprKind::Char(_)
            | ExprKind::Bool(_) => true,
            ExprKind::Qualified(_) | ExprKind::Member { .. } => {
                // A dotted read that roots at an enclosing binding follows
                // that binding's backing; a module path survives.
                match self.place_target(value) {
                    Some(PlaceTarget::Local(id, _)) => {
                        let id = self.alias_resolved_root(id);
                        let name = &self.bindings[id].name;
                        captures.iter().any(|capture| capture.name == *name)
                            && !self.capture_source_dies_with_frame(id)
                    }
                    Some(PlaceTarget::Global(_, _)) | None => true,
                }
            }
            ExprKind::Name(name) => {
                if captures.iter().any(|capture| capture.name == *name) {
                    match self.lookup(name) {
                        Some(id) => !self.capture_source_dies_with_frame(id),
                        None => true,
                    }
                } else {
                    // A module-level binding survives; any other name is a
                    // lambda-local the enclosing frame cannot see.
                    self.lookup(name).is_none()
                        && crate::init_graph::resolve_name_global(self.loaded, self.module, name)
                            .is_some()
                }
            }
            ExprKind::Unsafe(inner)
            | ExprKind::Cast { value: inner, .. }
            | ExprKind::RawCast { value: inner, .. } => {
                self.capture_rhs_survives(inner, captures)
            }
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.capture_rhs_survives(then_value, captures)
                    && self.capture_rhs_survives(else_value, captures)
            }
            _ => false,
        }
    }

    /// The parameters of a value callee's signature.
    ///
    /// A `func` type and a callable-bound type parameter carry their modes
    /// directly. A closure's parameters are unmarked read-only lends, exactly
    /// like a lifted function's; the marker check and argument reads use that
    /// spelling.
    fn value_callee_signature(&self, ty: &Ty) -> Option<Vec<(Mode, Ty)>> {
        if let TyKind::Closure(closure) = &ty.kind {
            return Some(
                closure
                    .params
                    .iter()
                    .map(|ty| (Mode::None, ty.clone()))
                    .collect(),
            );
        }
        self.callable_signature(ty)
    }

    /// The parameters of the callable a type spells, when it is one.
    ///
    /// A `func` type carries its parameters and their modes directly. A bare
    /// type parameter is callable exactly when its callable bound is a
    /// `func(...)` signature: the bound's parameter types type the call its
    /// value receives, and a bound declares no modes, so they are read-only
    /// lends. Every other type — a closure, a scalar, a handle — spells no
    /// `func` parameters and yields `None`.
    pub(super) fn callable_signature(&self, ty: &Ty) -> Option<Vec<(Mode, Ty)>> {
        match &ty.kind {
            TyKind::Func(signature) => Some(
                signature
                    .params
                    .iter()
                    .map(|param| (param.mode, param.ty.clone()))
                    .collect(),
            ),
            TyKind::Param(name) => {
                let bound = self
                    .decl
                    .type_params
                    .iter()
                    .find(|param| &param.name == name)?
                    .bound
                    .as_ref()?;
                Some(
                    bound
                        .params
                        .iter()
                        .map(|ty| (Mode::None, self.resolve_with(ty, &self.type_params)))
                        .collect(),
                )
            }
            _ => None,
        }
    }

    /// The parameter modes of the callable a type spells, when it is one.
    pub(super) fn callable_modes(&self, ty: &Ty) -> Option<Vec<Mode>> {
        self.callable_signature(ty)
            .map(|params| params.into_iter().map(|(mode, _)| mode).collect())
    }

    /// Reports `E10039` when a call-site marker contradicts a declaration.
    pub(super) fn check_marker_matches(&mut self, name: &str, args: &[Arg], params: &[(Mode, Ty)]) {
        for (arg, (mode, _)) in args.iter().zip(params) {
            if arg.marker != Mode::None && marker_kind(arg.marker) != marker_kind(*mode) {
                self.error(
                    "E10039",
                    format!("call-site marker does not match the declaration of '{name}'"),
                    "remove the marker or correct it",
                    arg.span,
                );
                return;
            }
        }
    }

    /// Checks a call's arguments against user-declared parameter modes.
    ///
    /// An exclusive lend is call-scoped, so `lent` accumulates the owners
    /// already lent in this one call (including the dot-call receiver): lending
    /// the same place twice in one call is a conflicting loan even though two
    /// separate calls are fine.
    pub(super) fn check_arguments(
        &mut self,
        args: &'a [Arg],
        params: &[(Mode, Ty)],
        effective: &[Ty],
        span: Span,
        lent: &mut BTreeSet<usize>,
        receiver: Option<(&'a Expr, &(Mode, Ty))>,
        callee_stores_whole_out_slot: bool,
    ) {
        for (index, arg) in args.iter().enumerate() {
            let expected = params.get(index).map(|(_, ty)| ty.clone());
            let resolved = effective.get(index);
            let arg_ty = self.eval(&arg.value);
            if let Some(expected) = &expected {
                // An inferred parameter that resolved to the null shape is not
                // a type an instance can carry: the argument reports the frozen
                // null rule exactly as a concrete parameter would, instead of
                // deriving a null-shaped instance key. The effective type is
                // the substituted one; the declared type drives every other
                // judgment.
                let null_parameter = resolved.is_some_and(crate::types::is_null_shaped);
                let null_argument = crate::types::is_null_shaped(&arg_ty);
                // A sibling argument can fix the parameter concretely, so the
                // frozen null rule fires at every use site whose instance
                // resolved the parameter to a concrete non-nullable type,
                // exactly as a concrete parameter would; a null-capable
                // resolution keeps the legal null use.
                // Only a concrete resolution counts: a parameter-typed one is
                // judged by the deferred record and its audit, so a nullable
                // instance stays legal and a concrete one reports once.
                let sibling_fixed = resolved.is_some_and(|ty| {
                    !ty.is_unknown() && !ty.nullable && !crate::types::contains_param(ty)
                });
                if null_argument {
                    if null_parameter || sibling_fixed {
                        self.report_null_rule(arg.span);
                    } else if resolved.is_some_and(|ty| ty.nullable) {
                        // The inferred instance resolved the parameter to a
                        // nullable type, so the null argument is legal exactly
                        // as it is at the explicit nullable instance.
                    } else {
                        self.check_value_into(&arg.value, expected, arg.span);
                    }
                } else {
                    // A concrete non-nullable instance still rejects a
                    // possibly-null argument. The declared parameter may still
                    // name a type parameter, so the ordinary conversion walk
                    // defers the judgment; the flow state here is the same one
                    // the concrete call uses.
                    let concrete_nonnull = resolved.is_some_and(|ty| {
                        !ty.is_unknown() && !ty.nullable && !crate::types::contains_param(ty)
                    });
                    let declared_parameterized = crate::types::contains_param(expected);
                    if concrete_nonnull && declared_parameterized && arg_ty.nullable {
                        self.check_nonnull_expr(&arg.value, arg.span);
                    }
                    self.check_value_into(&arg.value, expected, arg.span);
                }
            }
            let mode = params.get(index).map(|(mode, _)| *mode).unwrap_or(Mode::None);
            self.check_argument_place(
                &arg.value,
                arg.span,
                mode,
                expected.as_ref(),
                resolved,
                &arg_ty,
                lent,
            );
        }
        self.check_cross_frame_pass_through(
            args,
            params,
            receiver,
            span,
            callee_stores_whole_out_slot,
        );
    }

    /// Judges a view pass-through into a slot that lives further out.
    ///
    /// The callee cannot see the frame relation between one of its lend
    /// parameters and the caller's frame: `fill(b.v, borrow slot)` hands a
    /// view of the caller's local into a slot that belongs to the caller's
    /// caller, and the local dies before that slot's reader runs. The call
    /// site sees both argument relations, so it judges the pass-through
    /// exactly like the direct store: a view whose backing dies with this
    /// frame, at a call that also passes a borrow slot rooted in a further-out
    /// frame, reports one `E10030`. The receiver is parameter zero, so a
    /// dot-call's slot counts too. A parameter-backed view and a same-frame
    /// slot keep their acceptance.
    fn check_cross_frame_pass_through(
        &mut self,
        args: &'a [Arg],
        params: &[(Mode, Ty)],
        receiver: Option<(&'a Expr, &(Mode, Ty))>,
        span: Span,
        callee_stores_whole_out_slot: bool,
    ) {
        // A callee that writes its own whole out-slot reports the store at
        // its definition or instance. The caller-side frame report would
        // repeat the same store; leave the callee-side judgment as the one
        // report. An opaque callee has no body to judge, so the caller keeps
        // the conservative frame guard.
        if callee_stores_whole_out_slot {
            return;
        }
        // A borrow parameter whose type can hold a view is a slot the callee
        // may write one into — a view-like slot directly, or a struct or
        // array slot with a view-like position. The slot's own root decides
        // where it lives: a parameter's storage belongs to this function's
        // caller — a further-out frame — while a local's dies with this frame.
        let mut slot_lives_further_out = false;
        for (index, arg) in args.iter().enumerate() {
            let Some((mode, param_ty)) = params.get(index) else {
                continue;
            };
            if *mode != Mode::Borrow || !self.may_carry_view(param_ty) {
                continue;
            }
            if self.place_roots_in_a_further_out_frame(&arg.value) {
                slot_lives_further_out = true;
                break;
            }
        }
        if !slot_lives_further_out {
            if let Some((callee, (mode, param_ty))) = receiver {
                if *mode == Mode::Borrow && self.may_carry_view(param_ty) {
                    slot_lives_further_out = self.receiver_roots_in_a_further_out_frame(callee);
                }
            }
        }
        if !slot_lives_further_out {
            return;
        }
        // One report per call site: the first view source whose backing dies
        // with this frame names the escape. A dot call's receiver is parameter
        // zero and is not a written argument, so it is judged first.
        let mut failing: Option<Option<usize>> = None;
        if let Some((callee, (mode, param_ty))) = receiver {
            let view_parameter =
                self.may_carry_view(param_ty) || self.may_view_from_storage(param_ty);
            if *mode != Mode::Take || is_view_like(param_ty) {
                if view_parameter {
                    failing = match &callee.kind {
                        ExprKind::Member { base, .. } => self.frame_owned_view_owner(base),
                        // A dotted receiver names the head binding and the
                        // fields selected from it. Judge the receiver's
                        // backing, not the head's lifetime: a view backed by a
                        // parameter, a module global, or static storage stays
                        // accepted, while an owned local aggregate or a view
                        // of this frame's storage reports.
                        ExprKind::Qualified(name) => {
                            self.qualified_receiver_frame_owner(name)
                        }
                        _ => None,
                    };
                }
            }
        }
        for (index, arg) in args.iter().enumerate() {
            if failing.is_some() {
                break;
            }
            // An owned value widens to the view its parameter declares, so the
            // parameter type decides too: `b.v: String` passed as `str` hands
            // the callee a view of `b`'s storage exactly as a `str` argument
            // would.
            // An aggregate parameter can carry a view in one of its fields
            // (`Box { v: String }` passed to a callee that reads `h.v`), so
            // the whole aggregate is a view source for this judgment.
            let Some((mode, param_ty)) = params.get(index) else {
                continue;
            };
            // A take aggregate's storage belongs to the callee, so the
            // callee-side out-slot rule owns the judgment; the caller does not
            // add a second report for the same argument. A taken view is
            // different: its backing is still the caller's storage, so the
            // caller's escape report stays.
            if *mode == Mode::Take && !is_view_like(param_ty) {
                continue;
            }
            let view_parameter =
                self.may_carry_view(param_ty) || self.may_view_from_storage(param_ty);
            if !view_parameter && !is_view_like(&self.ty(&arg.value)) {
                continue;
            }
            let owner = self.frame_owned_view_owner(&arg.value).or_else(|| {
                // A whole aggregate carries no view itself, but a view of one
                // of its retaining fields (`Box.v: String`) derives from the
                // aggregate's storage. A local aggregate dies with this frame,
                // so the callee's out-slot store would dangle; a parameter or
                // a module value outlives the call and stays accepted.
                // Only an owned aggregate takes this fallback. A view-carrying
                // aggregate names its backings through the recorded positions
                // above; a caller-backed backing keeps its acceptance.
                if !is_view_like(&self.ty(&arg.value))
                    && !self.may_carry_view(&self.ty(&arg.value))
                    && self.may_view_from_storage(param_ty)
                    && self.has_owned_viewable_storage(param_ty)
                {
                    self.frame_owned_place_owner(&arg.value)
                } else {
                    None
                }
            });
            if let Some(owner) = owner {
                failing = Some(owner);
                break;
            }
        }
        let Some(failing) = failing else { return };
        let subject = match failing {
            Some(id) => super::liveness::owner_subject(
                &self.bindings[id].name,
                self.bindings[id].generated,
            ),
            None => "a statement temporary".to_owned(),
        };
        self.error(
            "E10030",
            format!("borrow of {subject} does not live long enough"),
            "finish the use before the owner's scope ends",
            span,
        );
    }

    /// True when a place's root binding is a parameter or an out-slot.
    ///
    /// Such a place lives in a further-out frame: a parameter's storage
    /// belongs to this function's caller and an out-slot's to its caller —
    /// either way the frame reading it outlives this one.
    fn place_roots_in_a_further_out_frame(&self, expr: &Expr) -> bool {
        match self.place_target(expr) {
            // A loop alias has no storage of its own; its place reaches the
            // container, whose kind decides whether the slot lives further out.
            Some(PlaceTarget::Local(id, _)) => {
                let id = self.alias_resolved_root(id);
                matches!(
                    self.bindings[id].kind,
                    BindingKind::Param | BindingKind::OutSlot
                )
            }
            _ => false,
        }
    }

    /// True when a dot call's receiver roots in a further-out frame.
    ///
    /// A member receiver is a place like any other; a qualified receiver names
    /// its head binding, so that binding's kind decides.
    fn receiver_roots_in_a_further_out_frame(&self, callee: &Expr) -> bool {
        match &callee.kind {
            ExprKind::Member { base, .. } => self.place_roots_in_a_further_out_frame(base),
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                let Some(id) = name.segments.first().and_then(|first| self.lookup(first)) else {
                    return false;
                };
                let id = self.alias_resolved_root(id);
                matches!(
                    self.bindings[id].kind,
                    BindingKind::Param | BindingKind::OutSlot
                )
            }
            _ => false,
        }
    }

    /// The frame-owned storage a view argument reads, when it reads any.
    ///
    /// The view's owners are resolved in order: a single-lend call walks its
    /// source; a binding's recorded view positions are authoritative — the
    /// storage its views actually read — so a position loaned to this frame's
    /// storage reports while one loaned to the caller's parameters or module
    /// storage keeps the acceptance; a view-only aggregate with no owned handle
    /// or raw field owns no frame storage of its own; a single view binding
    /// consults the loans its generated or temporary leaf owners record; a
    /// value with no place of its own carries its loans on the value itself; a
    /// binding without recorded positions is judged by its own provenance; and
    /// an ownerless chain that roots at a fresh call result, a struct literal,
    /// or a conditional or array of either reads statement storage, which dies
    /// with the frame. `Some(None)` names statement storage, `Some(Some(id))` a
    /// frame binding, and `None` no frame-owned storage at all.
    pub(super) fn frame_owned_view_owner(&self, expr: &Expr) -> Option<Option<usize>> {
        // A wrapper contributes no storage of its own: an `unsafe` block, a
        // cast, and a conditional each hand back what their inner value reads,
        // so the judgment descends to the wrapped value. A conditional may
        // select either arm, so both are judged.
        match &expr.kind {
            ExprKind::Unsafe(inner) => return self.frame_owned_view_owner(inner),
            ExprKind::RawCast { value, .. } | ExprKind::Cast { value, .. } => {
                return self.frame_owned_view_owner(value);
            }
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                return self
                    .frame_owned_view_owner(then_value)
                    .or_else(|| self.frame_owned_view_owner(else_value));
            }
            // A projection chain rooted at a carrier-returning call reads the
            // returned view positions exactly as the whole call does. The call
            // at the root decides the backing; a chain rooted anywhere else
            // keeps the ordinary place judgment below.
            ExprKind::Member { .. } | ExprKind::Index { .. } => {
                if let Some((callee, args)) = self.carrier_call_root(expr) {
                    if let Some(owner) = self.frame_owned_carrier_source_owner(callee, args) {
                        return Some(owner);
                    }
                }
            }
            // A literal materializes its fields in this frame. A view-carrying
            // position whose value derives from frame storage hands that
            // backing to the destination, so the same judgment descends each
            // such field or element.
            ExprKind::StructLiteral { name, fields, .. } => {
                let struct_name = name.segments.last().cloned().unwrap_or_default();
                let declared = self.instance_fields(&self.ty(expr), &struct_name);
                for field in fields {
                    let position = declared
                        .iter()
                        .find(|(declared, _)| declared == &field.name)
                        .map(|(_, ty)| ty.clone())
                        .unwrap_or_else(|| self.ty(&field.value));
                    if !self.may_carry_view(&position) {
                        continue;
                    }
                    // A field whose provenance already names a frame binding is
                    // reported by the literal's own field judgment; adding the
                    // destination's report would repeat one site. Only an
                    // ownerless derivation — a carrier call behind a
                    // conditional — needs this walk.
                    if self.provenance_dies_with_frame(&self.view_provenance(&field.value)) {
                        continue;
                    }
                    if let Some(owner) = self.frame_owned_view_owner(&field.value) {
                        return Some(owner);
                    }
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                if self.may_carry_view(&self.ty(expr).iterated_element()) {
                    for element in elements {
                        if self.provenance_dies_with_frame(&self.view_provenance(element)) {
                            continue;
                        }
                        if let Some(owner) = self.frame_owned_view_owner(element) {
                            return Some(owner);
                        }
                    }
                    if let Some(fill) = fill {
                        if let Some(owner) = self.frame_owned_view_owner(fill) {
                            return Some(owner);
                        }
                    }
                }
            }
            _ => {}
        }
        // A binding a lambda wrote through a capture may now hold a view the
        // enclosing frame cannot attribute. Judge it as frame-backed before
        // any recorded initializer position can mask it.
        if let Some(PlaceTarget::Local(id, _)) = self.place_target(expr) {
            let id = self.alias_resolved_root(id);
            if self.bindings[id].capture_written {
                return Some(Some(id));
            }
        }
        // A view returned through a single-lend call reads its source's
        // storage; the source decides whether the backing dies with this
        // frame. Walk it here so a call-mediated view of an inline temporary
        // reports at the caller's out-slot store. A carrier-returning call
        // hands back the view positions of every source argument it may read,
        // so the same walk names the backing.
        if let ExprKind::Call { callee, args, .. } = &expr.kind {
            for source in self.call_view_sources(callee, args) {
                match source {
                    super::place::ViewCallSource::Expr(source) => {
                        if let Some(owner) = self.frame_owned_view_owner(source) {
                            return Some(owner);
                        }
                    }
                    super::place::ViewCallSource::Receiver(provenance)
                    | super::place::ViewCallSource::Capture(provenance) => {
                        if let Some(owner) = self.frame_owner_of_provenance(&provenance) {
                            return Some(owner);
                        }
                    }
                }
            }
            if let Some(owner) = self.frame_owned_carrier_source_owner(callee, args) {
                return Some(owner);
            }
        }
        if let Some(owners) = self.recorded_position_frame_owners(expr) {
            if let Some(owner) = owners.into_iter().next() {
                return Some(self.frame_view_owner(owner));
            }
            // Every recorded view position is known-safe, but an aggregate can
            // still own storage a view reads: a `tag: static str` position
            // accepted above does not cover the owned `name: String` field.
            // The whole-place judgment names the aggregate's frame when it
            // owns reachable storage, and stays silent for a parameter- or
            // module-backed carrier.
            if self.has_owned_viewable_storage(&self.ty(expr)) {
                if let Some(owner) = self.frame_owned_place_owner(expr) {
                    return Some(owner);
                }
            }
            return None;
        }
        // A single view binding records its loans in the binding's loan set,
        // not in the carrier's element-position map. A call-mediated view of a
        // generated owner (`pick([mk().v; ...], 0)`) names that owner here, so
        // the binding's own loans must be judged too.
        if let Some(PlaceTarget::Local(id, _)) = self.place_target(expr) {
            if is_view(&self.bindings[id].ty) {
                if let Some(owner) = self
                    .binding_loan_owners(id)
                    .into_iter()
                    .find(|owner| match owner {
                        // A generated owner is the leaf storage behind a
                        // call-mediated view. A loan of a named local keeps
                        // the existing one-report behavior of its own write
                        // or direct-argument check.
                        LoanOwner::Binding(owner_id) => {
                            self.bindings[*owner_id].generated
                                && self.owner_dies_with_frame(*owner)
                        }
                        LoanOwner::Temp(_) => self.owner_dies_with_frame(*owner),
                    })
                {
                    return Some(self.frame_view_owner(owner));
                }
            }
        }
        // A value that names no place carries its loans on the value itself:
        // a call result reborrows its argument's storage, and a conditional or
        // an array of such results carries every arm's or element's loans.
        // A binding records the same loans as positions above, so only a
        // non-place value consults the carried set here; a binding's union
        // spans every element its container holds and would name storage the
        // selected element does not read.
        if self.place_target(expr).is_none() {
            if let Some(owner) = self.value_loan_frame_owners(expr).into_iter().next() {
                return Some(self.frame_view_owner(owner));
            }
        }
        // An alias reads the iterable element, so its storage is the
        // container's: the container binding's provenance names it.
        let provenance = match self.alias_container_binding(expr) {
            Some(container) => self.place_provenance(container),
            None => self.view_provenance(expr),
        };
        for atom in Self::storage_atoms(&provenance) {
            match atom {
                Provenance::Local(id) | Provenance::Param(id) => {
                    // A projected loop alias (`e.v`) names the iterable's
                    // storage, not the alias binding: resolve it to the
                    // container before the frame judgment.
                    let resolved = self.alias_resolved_root(id);
                    let id = resolved;
                    if self.owner_dies_with_frame(LoanOwner::Binding(id)) {
                        return Some(Some(id));
                    }
                    // A caller-backed component survives this frame, but a
                    // later component or the value's own fresh storage still
                    // reports: the walk continues past it.
                }
                Provenance::Temp(_) => return Some(None),
                _ => {}
            }
        }
        // A view whose provenance is static or module-backed names storage
        // that outlives every frame; a call result can carry that provenance
        // when its return expression reads no lend parameter. The ownerless
        // fresh-root fallback must not turn it into a statement temporary.
        if matches!(
            self.view_provenance(expr),
            Provenance::Static | Provenance::Global(_)
        ) {
            return None;
        }
        if self.view_reads_fresh_root(expr) {
            return Some(None);
        }
        None
    }

    /// The frame-owned backing a carrier-returning call's sources name.
    ///
    /// Every source the returned positions may read is judged; the first one
    /// whose storage dies with this frame supplies the report. A dot call's
    /// receiver is a source at parameter zero, and a receiver whose own
    /// provenance is static still reads its binding's element loans, so its
    /// place is judged as well.
    fn frame_owned_carrier_source_owner(
        &self,
        callee: &Expr,
        args: &[Arg],
    ) -> Option<Option<usize>> {
        for source in self.call_carrier_sources(callee, args) {
            match source {
                super::place::ViewCallSource::Expr(source) => {
                    if let Some(owner) = self.frame_owned_view_owner(source) {
                        return Some(owner);
                    }
                }
                super::place::ViewCallSource::Receiver(provenance) => {
                    if let Some(owner) = self.frame_owner_of_provenance(&provenance) {
                        return Some(owner);
                    }
                    match &callee.kind {
                        ExprKind::Member { base, .. } => {
                            if let Some(owner) = self.frame_owned_view_owner(base) {
                                return Some(owner);
                            }
                        }
                        ExprKind::Qualified(name) => {
                            if let Some(owner) = self.qualified_receiver_frame_owner(name) {
                                return Some(owner);
                            }
                        }
                        _ => {}
                    }
                }
                // A capturing lambda's returned view reads the captured
                // binding's backing; the enclosing provenance decides whether
                // that storage dies with this frame.
                super::place::ViewCallSource::Capture(provenance) => {
                    if let Some(owner) = self.frame_owner_of_provenance(&provenance) {
                        return Some(owner);
                    }
                }
            }
        }
        None
    }

    /// True when a type contains an owned handle or raw field a view can
    /// retain, so a local aggregate of this type may back a view that dies
    /// with the frame.
    ///
    /// A view-only struct (`str[N]`) names storage it does not own: a
    /// static-only or parameter-backed field contributes no frame owner and
    /// keeps its acceptance. An owned handle (`String`) or a raw field does
    /// own reachable storage.
    fn has_owned_viewable_storage(&self, ty: &Ty) -> bool {
        self.sema.table.has_owned_viewable_storage(ty)
    }

    /// True when a type owns storage a view can be derived from.
    ///
    /// A handle (`String`), a view, a raw pointer, a struct containing any of
    /// them, or an array of them is a possible source of a view the callee can
    /// store into an out-slot. The caller-side pass-through check cannot see
    /// which field the callee views, so it treats the owned argument as a
    /// potential source.
    pub(super) fn may_view_from_storage(&self, ty: &Ty) -> bool {
        self.sema.table.may_view_from_storage(ty)
    }

    /// The owner of a place whose storage dies with this frame, when the
    /// place is a local aggregate handed to a view-carrying parameter.
    ///
    /// A parameter or out-slot roots in a further-out frame and stays
    /// accepted; a module value names no binding and owns no frame storage.
    fn frame_owned_place_owner(&self, expr: &Expr) -> Option<Option<usize>> {
        let Some(PlaceTarget::Local(id, _)) = self.place_target(expr) else {
            return None;
        };
        // A `for (borrow e in xs)` alias names the iterable's storage, not its
        // own binding: a parameter- or module-backed container outlives this
        // frame and keeps its acceptance. Resolve the chain for a projected
        // alias too (`e.v`).
        let id = self.alias_resolved_root(id);
        self.owner_dies_with_frame(LoanOwner::Binding(id))
            .then_some(Some(id))
    }

    /// True when a provenance names storage that dies with this frame.
    ///
    /// A local always dies; a parameter dies only when it is a `take` parameter
    /// or a by-value capture. A plain parameter belongs to the caller and stays
    /// live, so a literal field backed by one still needs the destination walk
    /// for its other arm.
    fn provenance_dies_with_frame(&self, provenance: &Provenance) -> bool {
        Self::storage_atoms(provenance).iter().any(|atom| match atom {
            Provenance::Local(_) => true,
            Provenance::Param(id) => self.binding_dies_with_frame(*id),
            _ => false,
        })
    }

    /// The frame-owned storage a provenance names, when it reads any.
    ///
    /// A local or a `take` parameter dies with this frame; a plain or `borrow`
    /// parameter, a module global, and a static literal survive it. A
    /// statement temporary always dies at the end of its statement.
    fn frame_owner_of_provenance(&self, provenance: &Provenance) -> Option<Option<usize>> {
        for atom in Self::storage_atoms(provenance) {
            match atom {
                Provenance::Local(id) | Provenance::Param(id) => {
                    if self.owner_dies_with_frame(LoanOwner::Binding(id)) {
                        return Some(self.frame_view_owner(LoanOwner::Binding(id)));
                    }
                }
                Provenance::Temp(_) => return Some(None),
                _ => {}
            }
        }
        None
    }

    /// The frame-owned backing of a dotted receiver path.
    ///
    /// The head names a binding and the trailing segments select fields from
    /// it. A view receiver is judged by the loans it carries, so a `str` backed
    /// by a parameter, a module global, or static storage stays accepted. An
    /// aggregate is judged by its recorded loans and then by whether it owns
    /// viewable storage; every other receiver is the head's own storage. A
    /// head that resolves to no local is module-level and survives every
    /// frame.
    fn qualified_receiver_frame_owner(
        &self,
        name: &crate::ast::QualifiedName,
    ) -> Option<Option<usize>> {
        let id = name.segments.first().and_then(|first| self.lookup(first))?;
        let id = self.alias_resolved_root(id);
        if !self.owner_dies_with_frame(LoanOwner::Binding(id)) {
            return None;
        }
        // The final segment is the method name, not a field of the receiver.
        let method = name.segments.len().saturating_sub(1);
        let mut ty = self.bindings[id].ty.clone();
        if method > 1 {
            for segment in &name.segments[1..method] {
                ty = self.member_type(&ty, segment);
            }
        }
        if is_view(&ty) || self.may_carry_view(&ty) {
            if let Some(owner) = self
                .binding_loan_owners(id)
                .into_iter()
                .find(|owner| self.owner_dies_with_frame(*owner))
            {
                return Some(self.frame_view_owner(owner));
            }
            if is_view(&ty) || !self.has_owned_viewable_storage(&ty) {
                return None;
            }
        }
        Some(Some(id))
    }

    /// The report subject a frame-dying view owner names.
    ///
    /// A compiler-generated owner is backing the checker created for a
    /// statement's value. It has no written name, so it renders as the same
    /// statement-temporary phrase a lowered temporary does; a written binding
    /// keeps its own identity.
    fn frame_view_owner(&self, owner: LoanOwner) -> Option<usize> {
        match owner {
            LoanOwner::Binding(id) if !self.bindings[id].generated => Some(id),
            _ => None,
        }
    }

    /// True when a view expression reads into fresh statement storage.
    ///
    /// A projection chain that roots at a call whose result owns storage reads
    /// storage the statement owns: `mk().v` names the member of a result that
    /// dies when the statement ends. A conditional or an array contributes
    /// every arm or element, because either may be chosen or stored, and a
    /// struct literal reads the selected position's own value — storing it
    /// directly reads frame storage, while a view-typed position reads the
    /// storage its initializer names. A chain rooted at a place or a call that
    /// owns nothing names no statement storage here.
    fn view_reads_fresh_root(&self, expr: &Expr) -> bool {
        let mut cursor = expr;
        let mut member: Option<&str> = None;
        loop {
            match &cursor.kind {
                ExprKind::Member { base, name } => {
                    member = Some(name);
                    cursor = base;
                }
                ExprKind::Index { base, .. } => {
                    member = None;
                    cursor = base;
                }
                ExprKind::Unsafe(inner) => cursor = inner,
                ExprKind::RawCast { value, .. } | ExprKind::Cast { value, .. } => cursor = value,
                ExprKind::Conditional {
                    then_value,
                    else_value,
                    ..
                } => {
                    return self.view_reads_fresh_root(then_value)
                        || self.view_reads_fresh_root(else_value);
                }
                ExprKind::ArrayLiteral { elements, fill } => {
                    return elements.iter().any(|element| self.view_reads_fresh_root(element))
                        || fill
                            .as_deref()
                            .is_some_and(|fill| self.view_reads_fresh_root(fill));
                }
                ExprKind::Call { .. } => {
                    let ty = self.ty(cursor);
                    return self.owns_drop(&ty) || self.maybe_owns(&ty);
                }
                ExprKind::StructLiteral { fields, .. } => {
                    let selected = member.and_then(|name| {
                        fields
                            .iter()
                            .find(|field| field.name == name)
                            .map(|field| &field.value)
                    });
                    return match selected {
                        // The selected position reads the storage its own
                        // initializer names: a static or caller-backed value is
                        // safe, while a fresh or local-backed one dies with the
                        // frame.
                        Some(value) => self.frame_owned_view_owner(value).is_some(),
                        // A whole-literal or positional read names the
                        // literal's own frame storage.
                        None => true,
                    };
                }
                _ => return false,
            }
        }
    }

    /// Walks and borrow-checks a dot-call's receiver as parameter zero.
    ///
    /// The receiver is not written at the call site, so its type comes from the
    /// checked expression or the head binding rather than from a call argument.
    /// It shares the call's `lent` set, so lending the receiver twice in one
    /// call is rejected even when the second lend is a written argument.
    pub(super) fn check_dot_receiver(
        &mut self,
        callee: &'a Expr,
        expected: Option<&(Mode, Ty)>,
        effective: Option<&Ty>,
        lent: &mut BTreeSet<usize>,
    ) {
        let arg_ty = self.dot_receiver_type(callee);
        let (mode, param_ty) = match expected {
            Some((mode, ty)) => (*mode, Some(ty.clone())),
            None => (Mode::None, None),
        };
        self.eval_dot_receiver(callee);
        if let Some(name) = self.callee_name(callee) {
            if let Some(Callee::User(decl)) = self.resolved_callee(&name) {
                // A dot receiver is an unproven call form for the summary; a
                // static method call is conservatively rejected rather than
                // silently omitted.
                self.take_call_arguments.push(super::TakeCallArgument {
                    function: super::function_identity(self.loaded, decl),
                    parameter_index: 0,
                    arg_ty: arg_ty.clone(),
                    safe: false,
                });
            }
        }
        let receiver = match &callee.kind {
            ExprKind::Member { .. } => None,
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                let last = name.segments.len() - 1;
                let path = crate::ast::QualifiedName {
                    segments: name.segments[..last].to_vec(),
                    span: name.span,
                };
                Some(Expr {
                    kind: ExprKind::Qualified(path),
                    span: name.span,
                })
            }
            _ => return,
        };
        // The walk above already read the receiver; this borrow check only
        // needs its place and provenance, so a synthesized qualified path is
        // enough and the type-stage lookup is never consulted.
        match &receiver {
            None => {
                let base = match &callee.kind {
                    ExprKind::Member { base, .. } => base,
                    _ => return,
                };
                self.check_argument_place(
                    base,
                    base.span,
                    mode,
                    param_ty.as_ref(),
                    effective,
                    &arg_ty,
                    lent,
                );
            }
            Some(receiver) => {
                self.check_argument_place(
                    receiver,
                    receiver.span,
                    mode,
                    param_ty.as_ref(),
                    effective,
                    &arg_ty,
                    lent,
                );
            }
        }
    }

    /// The type of a dot-call receiver, without evaluating it.
    pub(super) fn dot_receiver_type(&self, callee: &Expr) -> Ty {
        match &callee.kind {
            ExprKind::Member { base, .. } => self.ty(base),
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                let last = name.segments.len() - 1;
                if let Some(ty) = self.receiver_path_type(&name.segments) {
                    return ty;
                }
                let Some(head) = name.segments.first() else {
                    return Ty::unknown();
                };
                let mut ty = if let Some(id) = self.lookup(head) {
                    self.bindings[id].ty.clone()
                } else if let Some(ty) = self.global_type(head) {
                    ty
                } else {
                    return Ty::unknown();
                };
                for segment in &name.segments[1..last] {
                    ty = self.member_type(&ty, segment);
                }
                ty
            }
            _ => Ty::unknown(),
        }
    }

    /// True when a writable lend is a needless lend of a duplicable value.
    ///
    /// The decision uses the parameter's effective type — its declared type
    /// with the call's explicit or inferred substitutions — so a slot that
    /// resolves to a nullable type is recognized as an out-parameter slot no
    /// matter how the argument is spelled. A slot whose declared type is
    /// nullable is exempt for every instance, and a type that still mentions
    /// an unresolved parameter falls back to the argument's type, matching the
    /// declared-parameter behavior.
    fn warns_needless_lend(&self, effective: Option<&Ty>, arg_ty: &Ty) -> bool {
        match effective {
            Some(ty) if !crate::types::contains_param(ty) => {
                !ty.nullable && self.sema.table.duplicable(ty) && !is_view(ty)
            }
            Some(ty) if ty.nullable => false,
            _ => self.sema.table.duplicable(arg_ty) && !is_view(arg_ty),
        }
    }

    /// True when a call argument is a proven-static carrier for a take pass.
    ///
    /// A local carrier is trusted only when it carries no live view loan and
    /// no adopted view owner; a dynamic view carrier records one of those. A
    /// literal is walked position by position so a `stringOf(...)` or a
    /// `String` field is rejected even though the destination field is `str`.
    /// Every other form (a call result, a parameter, a field) fails closed.
    fn take_argument_is_static(&self, expr: &Expr) -> bool {
        let ty = self.ty(expr);
        if let Some(PlaceTarget::Local(id, _)) = self.place_target(expr) {
            let id = self.alias_resolved_root(id);
            if self.bindings[id].kind != BindingKind::Local
                || !self.bindings[id].static_view_carrier
            {
                return false;
            }
            return self.binding_loans(id).is_empty()
                && self
                    .state
                    .element_loans
                    .get(&id)
                    .is_none_or(|paths| paths.values().all(|loans| loans.is_empty()))
                && self
                    .state
                    .carried_owners
                    .get(&id)
                    .is_none_or(|owners| owners.is_empty());
        }
        self.static_carrier_literal(expr, &ty)
    }

    /// Proves an initializer's view positions static for a take carrier.
    ///
    /// A literal is walked directly. A zero-argument user factory is accepted
    /// only when every return in its body is a proven-static literal; a call
    /// with arguments, a parameter, or a local without an initializer stays
    /// unproven. This keeps the static factory carrier accepted without
    /// trusting a call result that hides a temporary or a lend.
    pub(super) fn static_initializer(&self, value: &Expr, target: &Ty) -> bool {
        if let ExprKind::Call { callee, args, .. } = &value.kind {
            if args.is_empty() {
                if let Some(name) = self.callee_name(callee) {
                    if let Some(Callee::User(decl)) = self.resolved_callee(&name) {
                        return self.function_returns_static_carrier(decl);
                    }
                }
            }
            return false;
        }
        self.static_carrier_literal(value, target)
    }

    /// True when every return in a user function is a static carrier literal.
    fn function_returns_static_carrier(&self, decl: &crate::ast::FuncDecl) -> bool {
        let returns = self.resolve(&decl.returns);
        let mut seen = false;
        let mut all = true;
        fn walk(
            checker: &FunctionChecker<'_, '_>,
            block: &crate::ast::Block,
            returns: &Ty,
            seen: &mut bool,
            all: &mut bool,
        ) {
            for statement in &block.statements {
                match statement {
                    crate::ast::Stmt::Return { value: Some(value), .. } => {
                        *seen = true;
                        *all &= checker.static_carrier_syntax(value, returns);
                    }
                    crate::ast::Stmt::Return { value: None, .. } => *all = false,
                    crate::ast::Stmt::If(decl) => {
                        walk(checker, &decl.then_block, returns, seen, all);
                        if let Some(crate::ast::ElseBranch::Block(block)) = &decl.else_branch {
                            walk(checker, block, returns, seen, all);
                        } else if let Some(crate::ast::ElseBranch::If(nested)) = &decl.else_branch {
                            let _ = nested;
                            *all = false;
                        }
                    }
                    crate::ast::Stmt::Block(block) | crate::ast::Stmt::Unsafe(block) => {
                        walk(checker, block, returns, seen, all)
                    }
                    crate::ast::Stmt::While(decl) => walk(checker, &decl.body, returns, seen, all),
                    crate::ast::Stmt::DoWhile(decl) => walk(checker, &decl.body, returns, seen, all),
                    crate::ast::Stmt::ForC(decl) => walk(checker, &decl.body, returns, seen, all),
                    crate::ast::Stmt::ForIn(decl) => walk(checker, &decl.body, returns, seen, all),
                    crate::ast::Stmt::Switch(_) => *all = false,
                    _ => {}
                }
            }
        }
        walk(self, &decl.body, &returns, &mut seen, &mut all);
        seen && all
    }

    /// Proves a factory return syntactic without consulting caller bindings.
    ///
    /// A factory's local names are not the caller's, so the proof there may
    /// only use literal positions and static text. A place, call, or owned
    /// value is unproven and keeps the call-site judgment rejecting it.
    fn static_carrier_syntax(&self, expr: &Expr, position: &Ty) -> bool {
        match &expr.kind {
            ExprKind::StructLiteral { fields, .. } => fields.iter().all(|field| {
                let field_ty = self
                    .sema
                    .table
                    .instance_field(position, &field.name)
                    .unwrap_or_else(|| self.ty(&field.value));
                self.static_carrier_syntax(&field.value, &field_ty)
            }),
            ExprKind::ArrayLiteral { elements, fill } => {
                let element = position.iterated_element();
                elements
                    .iter()
                    .all(|value| self.static_carrier_syntax(value, &element))
                    && fill
                        .as_deref()
                        .is_none_or(|value| self.static_carrier_syntax(value, &element))
            }
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.static_carrier_syntax(then_value, position)
                    && self.static_carrier_syntax(else_value, position)
            }
            ExprKind::Unsafe(inner)
            | ExprKind::Cast { value: inner, .. }
            | ExprKind::RawCast { value: inner, .. } => {
                self.static_carrier_syntax(inner, position)
            }
            _ => {
                let expression_ty = self.ty(expr);
                if !is_view_like(position)
                    && !is_view_like(&expression_ty)
                    && !self.may_carry_view(position)
                    && !self.may_carry_view(&expression_ty)
                {
                    return true;
                }
                matches!((&expr.kind, &expression_ty.kind), (ExprKind::Str(_), TyKind::StaticStr))
            }
        }
    }

    /// Walks a literal carrier's positions and proves each view leaf static.
    fn static_carrier_literal(&self, expr: &Expr, position: &Ty) -> bool {
        match &expr.kind {
            ExprKind::StructLiteral { fields, .. } => fields.iter().all(|field| {
                let field_ty = self
                    .sema
                    .table
                    .instance_field(position, &field.name)
                    .unwrap_or_else(|| self.ty(&field.value));
                self.static_carrier_literal(&field.value, &field_ty)
            }),
            ExprKind::ArrayLiteral { elements, fill } => {
                let element = position.iterated_element();
                elements
                    .iter()
                    .all(|value| self.static_carrier_literal(value, &element))
                    && fill
                        .as_deref()
                        .is_none_or(|value| self.static_carrier_literal(value, &element))
            }
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.static_carrier_literal(then_value, position)
                    && self.static_carrier_literal(else_value, position)
            }
            ExprKind::Unsafe(inner)
            | ExprKind::Cast { value: inner, .. }
            | ExprKind::RawCast { value: inner, .. } => {
                self.static_carrier_literal(inner, position)
            }
            _ => {
                let expression_ty = self.ty(expr);
                if !is_view_like(position)
                    && !is_view_like(&expression_ty)
                    && !self.may_carry_view(position)
                    && !self.may_carry_view(&expression_ty)
                {
                    return true;
                }
                if matches!(expression_ty.kind, TyKind::StaticStr) {
                    return true;
                }
                if matches!(expression_ty.kind, TyKind::Handle(_)) {
                    return false;
                }
                if let Some(PlaceTarget::Local(id, _)) = self.place_target(expr) {
                    let id = self.alias_resolved_root(id);
                    let binding = &self.bindings[id];
                    return binding.kind == BindingKind::Local
                        && binding.static_view_carrier
                        && self.binding_loans(id).is_empty()
                        && self
                            .state
                            .element_loans
                            .get(&id)
                            .is_none_or(|paths| paths.values().all(|loans| loans.is_empty()))
                        && self
                            .state
                            .carried_owners
                            .get(&id)
                            .is_none_or(|owners| owners.is_empty());
                }
                false
            }
        }
    }

    /// Applies the ownership effect of one argument.
    ///
    /// `effective` is the parameter's declared type with the call's explicit
    /// or inferred substitutions, when the call resolved one; the warning
    /// decision uses it so a slot that resolves to nullable stays exempt.
    pub(super) fn check_argument_place(
        &mut self,
        expr: &Expr,
        span: Span,
        mode: Mode,
        expected: Option<&Ty>,
        effective: Option<&Ty>,
        arg_ty: &Ty,
        lent: &mut BTreeSet<usize>,
    ) {
        let target = self.place_target(expr);
        match mode {
            Mode::Take => {
                // A raw-deref take moves the pointee. In a loop condition the
                // same place is a candidate on every iteration, so the second
                // iteration would consume a moved value. The loop fixpoint
                // cannot see the pointee move through a raw pointer, so reject
                // the shape at its site rather than emit a double free.
                if (self.in_loop_condition || self.in_loop_condition_check)
                    && contains_raw_deref(expr)
                    && !self.sema.table.duplicable(arg_ty)
                {
                    self.error(
                        "E10020",
                        "a loop-head take may move its pointee again on the next iteration"
                            .to_owned(),
                        "move the take outside the loop or reinitialize the pointee each iteration",
                        span,
                    );
                    return;
                }
                let maybe_owning = self.maybe_owns(arg_ty);
                // The callee's parameter type is the destination of the take.
                // A view instance copies a lend arm instead of consuming it,
                // exactly as its concrete twin does; only an owning
                // destination reports the lend move.
                let destination = expected.unwrap_or(arg_ty);
                // A move through a borrow element view is the v1 element-move
                // limit once the moved place owns; while its type is still a
                // parameter the site records the duty for the per-instance
                // audit.
                if let Some(PlaceTarget::Local(id, projections)) = &target {
                    self.note_borrowed_element_move(*id, projections, arg_ty, span);
                    self.note_take_element_move(*id, projections, arg_ty, span);
                    // A `take` call argument that reads an opaque member of a
                    // `borrow`/`const`/unmarked parameter is a lend move: the
                    // audit substitutes the root and reports E10034 when the
                    // member owns. A whole take value is legal; the take duty
                    // above only records a deeper projection.
                    if self.bindings[*id].kind == BindingKind::Param
                        && self.bindings[*id].mode != Mode::Take
                        && (arg_ty.is_unknown() || crate::types::contains_param(arg_ty))
                    {
                        self.mark_moved_if_owning_into(
                            PlaceTarget::Local(*id, projections.clone()),
                            span,
                            destination,
                        );
                    }
                }
                // An unresolved conditional argument selects one arm at run
                // time, so each arm is judged per instance: an owned arm is
                // marked for its move (a later use deposits the duplicability
                // duty), and a borrow-element arm records the element-move
                // duty, exactly as its concrete twin judges the arm.
                if arg_ty.is_unknown() && target.is_none() {
                    if let Some(arms) = self.unresolved_conditional_place_arms(expr) {
                        for (source, arm_ty) in arms {
                            if self.root_owns_moves(&source) {
                                self.mark_moved_if_owning_into(source, span, destination);
                                continue;
                            }
                            if let PlaceTarget::Local(id, projections) = &source {
                                self.note_borrowed_element_move(
                                    *id, projections, &arm_ty, span,
                                );
                            }
                        }
                    }
                }
                // A conditional arm rooted at a type parameter is judged at
                // its instance: a projected member records the lend duty and a
                // whole arm records the maybe-owning move, exactly as the same
                // arm does at a return or a binding.
                for source in self.type_param_conditional_sources(expr) {
                    self.mark_moved_if_owning_into(source, span, destination);
                }
                // A projection over a conditional names each inner lend arm
                // even when the projected conditional is the whole argument.
                for source in self.maybe_owning_projection_move_sources(expr) {
                    self.mark_moved_if_owning_into(source, span, destination);
                }
                if !self.sema.table.duplicable(arg_ty) || maybe_owning {
                    if let Some(target) = target {
                        if maybe_owning {
                            self.mark_moved_if_owning_into(target, span, destination);
                        } else {
                            self.move_target(target, span);
                        }
                    } else {
                        let sources = if maybe_owning {
                            let mut sources = self.maybe_owning_move_sources(expr);
                            if sources.is_empty() {
                                sources = self.maybe_owning_projection_move_sources(expr);
                            }
                            sources
                        } else {
                            let mut sources = self.conditional_move_sources(expr);
                            if sources.is_empty() {
                                sources = self.conditional_projection_move_sources(expr);
                            }
                            sources
                        };
                        if sources.is_empty() {
                            if !maybe_owning
                                && (self.is_ownerless_element_move(expr)
                                    || self.conditional_ownerless_element_move(expr))
                            {
                                // A `take` argument owns the value it receives,
                                // and an element of a call result has no owner
                                // that outlives the statement.
                                self.report_element_move_limit(span);
                            }
                        } else {
                            // The callee consumes whichever arm the condition
                            // selects, so either arm may be gone; a maybe-owning
                            // argument records the duplicability duty instead.
                            for source in sources {
                                if maybe_owning {
                                    self.mark_moved_if_owning_into(source, span, destination);
                                } else {
                                    self.move_target(source, span);
                                }
                            }
                        }
                    }
                }
            }
            Mode::Borrow => {
                // A writable lend can install a view through the alias, so a
                // local carrier's declaration proof no longer covers it.
                if let Some(PlaceTarget::Local(id, _)) = &target {
                    let root = self.alias_resolved_root(*id);
                    self.bindings[root].static_view_carrier = false;
                }
                // A borrow reads the place, so a later use of a consumed
                // maybe-owning path records the duplicability duty here.
                if let Some(PlaceTarget::Local(id, projections)) = &target {
                    let (id, projections) = (*id, projections.clone());
                    self.note_maybe_moved_use(id, &projections, span);
                }
                if let Some(PlaceTarget::Global(id, _)) = &target {
                    // A global receiver is lent exactly like a written
                    // argument; only a `const` global is exempt.
                    if !self.global_is_const(id) {
                        self.error(
                            "E10038",
                            format!("cannot borrow global '{}'", id.name),
                            "borrow from a local owner",
                            span,
                        );
                    }
                    return;
                }
                if self.warns_needless_lend(effective, arg_ty) {
                    // A writable lend of a duplicable value binds a copy, so
                    // the write reaches the copy only.
                    let name = match &target {
                        Some(PlaceTarget::Local(id, _)) => self.bindings[*id].name.clone(),
                        _ => String::from("value"),
                    };
                    self.warn(
                        "W10001",
                        format!("unnecessary lend of duplicable '{name}'"),
                        span,
                    );
                }
                // The owner may be a direct place or a view derived from a
                // call such as `slice(buf, ...)`; both lend the base storage.
                // A lend of a chosen place reaches every place of the choice.
                let mut owners: BTreeMap<usize, Vec<ir::Projection>> = BTreeMap::new();
                match &target {
                    Some(PlaceTarget::Local(id, projections)) => {
                        owners.insert(*id, projections.clone());
                    }
                    _ => {
                        for chosen in self.lent_targets(expr) {
                            match chosen {
                                PlaceTarget::Local(id, projections) => {
                                    let root = self.alias_resolved_root(id);
                                    self.bindings[root].static_view_carrier = false;
                                    owners.entry(id).or_insert(projections);
                                }
                                PlaceTarget::Global(id, _) if self.global_is_const(&id) => {}
                                PlaceTarget::Global(id, _) => self.error(
                                    "E10038",
                                    format!("cannot borrow global '{}'", id.name),
                                    "borrow from a local owner",
                                    span,
                                ),
                            }
                        }
                    }
                }
                for (owner, path) in owners {
                    self.check_writable_owner(owner, &path, expected, arg_ty, lent, span);
                }
            }
            Mode::None | Mode::Const => {
                if let Some(PlaceTarget::Global(id, _)) = &target {
                    if !self.global_is_const(id) {
                        self.error(
                            "E10038",
                            format!("cannot borrow global '{}'", id.name),
                            "borrow from a local owner",
                            span,
                        );
                    }
                }
            }
        }
    }

    /// Records the writable lend of one owner's storage, at `path` inside it,
    /// and reports a second lend of it in the same call and a write through a
    /// read-only parameter or view.
    fn check_writable_owner(
        &mut self,
        owner: usize,
        path: &[ir::Projection],
        expected: Option<&Ty>,
        arg_ty: &Ty,
        lent: &mut BTreeSet<usize>,
        span: Span,
    ) {
        if expected.is_some_and(is_view) && self.is_readonly_borrow(owner) {
            let name = self.bindings[owner].name.clone();
            self.error(
                "E10041",
                format!("cannot write through a view of read-only borrow '{name}'"),
                "take the owner by `borrow`",
                span,
            );
            return;
        }
        if !self.sema.table.duplicable(arg_ty) {
            // The callee may write what it is lent, so the lend is a write
            // through the parameter. The library's `get` only reads.
            let changes = !self.lends_to_get && (expected.is_some_and(|ty| ty.nullable) || Self::callee_may_change(arg_ty));
            if changes && self.is_readonly_param(owner) && !self.writes_through_raw_binding(owner, path) {
                let name = self.bindings[owner].name.clone();
                self.error(
                    "E10024",
                    format!("cannot write through read-only parameter '{name}'"),
                    "declare the parameter `borrow`",
                    span,
                );
                return;
            }
            // Two lends of one owner in the same call are a duplicate;
            // whether the lend conflicts with a persistent loan is decided by
            // the liveness post-pass.
            if !lent.insert(owner) {
                let name = self.bindings[owner].name.clone();
                self.error("E10032", format!("'{name}' is already borrowed"), "end the first borrow first", span);
            }
            self.record_event(
                LoanEventKind::Request { owner: LoanOwner::Binding(owner), kind: LoanKind::Exclusive },
                span,
            );
        }
        // A writable lend can only invalidate a null narrowing when the lent
        // type admits `null`: a `borrow T` of a non-nullable `T` cannot write
        // `null` back. Fall back to the owner's type when no parameter type is
        // known.
        let writes_nullable = match expected {
            Some(ty) => ty.nullable,
            None => self.bindings[owner].ty.nullable,
        };
        if writes_nullable {
            self.with_place(owner, |place| place.narrowed.clear());
        }
    }

    /// True when a callee can change a value of this type that it is lent for
    /// writing: a field, an element, or a slot that may become `null`.
    ///
    /// A handle has no part to write and the callee may not replace it, so the
    /// lend only gives access to what the handle stands for.
    fn callee_may_change(ty: &Ty) -> bool {
        ty.nullable || matches!(ty.kind, TyKind::Struct(..) | TyKind::Array { .. })
    }

    /// True for a choice, a part of one, or a view that a call takes of one.
    fn lends_a_choice(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Conditional { .. } => true,
            ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => self.lends_a_choice(base),
            ExprKind::Unsafe(inner) => self.lends_a_choice(inner),
            ExprKind::Call { callee, args, .. } => self
                .call_view_sources(callee, args)
                .iter()
                .any(|source| matches!(source, ViewCallSource::Expr(source) if self.lends_a_choice(source))),
            _ => false,
        }
    }

    /// The places a lend of `expr` may reach when it names none itself: the
    /// place in each arm of a choice, or the owner of a view's storage.
    fn lent_targets(&self, expr: &Expr) -> Vec<PlaceTarget> {
        if self.lends_a_choice(expr) {
            return match &expr.kind {
                ExprKind::Call { callee, args, .. } => self
                    .call_view_sources(callee, args)
                    .iter()
                    .flat_map(|source| match source {
                        ViewCallSource::Expr(source) => self.lent_targets(source),
                        _ => Vec::new(),
                    })
                    .collect(),
                ExprKind::Conditional { then_value, else_value, .. } => {
                    let mut targets = self.lent_targets(then_value);
                    targets.extend(self.lent_targets(else_value));
                    targets
                }
                ExprKind::Member { base: inner, .. } | ExprKind::Index { base: inner, .. } | ExprKind::Unsafe(inner) => {
                    self.lent_targets(inner)
                }
                _ => Vec::new(),
            };
        }
        self.place_target(expr)
            .or_else(|| self.argument_owner(expr).map(|owner| PlaceTarget::Local(owner, Vec::new())))
            .into_iter()
            .collect()
    }

    /// The binding that owns the storage a view value points into.
    pub(super) fn argument_owner(&self, expr: &Expr) -> Option<usize> {
        match self.view_provenance(expr) {
            Provenance::Local(id) | Provenance::Param(id) => Some(id),
            _ => None,
        }
    }

    /// True when the module-level binding is a `const`.
    pub(super) fn global_is_const(&self, id: &ir::GlobalId) -> bool {
        self.program
            .globals
            .get(id)
            .is_some_and(|global| global.is_const)
    }

    /// True when the binding is a read-only borrow of view storage.
    ///
    /// A local view is read-only when the parameter it was derived from is a
    /// read-only lend; a view derived from a `borrow` or `take` parameter is
    /// writable, because that parameter owns or may write the storage.
    pub(super) fn is_readonly_borrow(&self, id: usize) -> bool {
        let binding = &self.bindings[id];
        if binding.kind == BindingKind::Param {
            return matches!(binding.mode, Mode::None | Mode::Const);
        }
        matches!(
            &binding.provenance,
            Provenance::Param(owner)
                if matches!(self.bindings[*owner].mode, Mode::None | Mode::Const)
        )
    }

    /// Checks a call to an `ffi`-declared function.
    pub(super) fn check_ffi_call(
        &mut self,
        name: &str,
        signature: &crate::ast::FuncSignature,
        args: &'a [Arg],
        span: Span,
    ) {
        let uncontracted = ffi::is_uncontracted(signature, &self.sema.table);
        if uncontracted && self.unsafe_depth == 0 {
            self.error(
                "E10100",
                format!("uncontracted call to '{name}' requires 'unsafe'"),
                "wrap the call, or add a contract declaration",
                span,
            );
        }
        let mut params: Vec<(Mode, Ty)> = Vec::new();
        for param in &signature.params {
            params.push((
                param.mode,
                ffi::signature_param_type(&param.ty, &self.sema.table),
            ));
        }
        self.check_marker_matches(name, args, &params);
        let mut lent: BTreeSet<usize> = BTreeSet::new();
        for (index, arg) in args.iter().enumerate() {
            let arg_ty = self.eval(&arg.value);
            let Some((mode, expected)) = params.get(index) else {
                continue;
            };
            if ffi::is_uncontracted_param(*mode, expected) {
                // An uncontracted parameter accepts only scalars, `raw`,
                // `cstring`, views, and a literal `null`. A handle or
                // aggregate is rejected whether or not it is nullable: a
                // narrowed value still owns storage.
                if (is_handle_or_aggregate(&arg_ty)
                    || crate::types::is_null_shaped(&arg_ty))
                    && !matches!(arg.value.kind, ExprKind::Null)
                {
                    let param_name = signature.params[index].name.clone();
                    self.error(
                        "E10101",
                        format!("'{name}' has no contract for parameter '{param_name}'"),
                        "pass a `raw` pointer derived inside `unsafe`",
                        arg.span,
                    );
                }
                continue;
            }
            self.check_value_into(&arg.value, expected, arg.span);
            self.check_argument_place(
                &arg.value,
                arg.span,
                *mode,
                Some(expected),
                Some(expected),
                &arg_ty,
                &mut lent,
            );
        }
    }

    /// Applies the ownership effect of a standard-library helper.
    pub(super) fn check_stdlib_call(&mut self, effect: StdlibEffect, args: &'a [Arg]) {
        if let StdlibEffect::ViewOf { arg, .. } = effect {
            for (index, written) in args.iter().enumerate() {
                self.eval(&written.value);
                if index == arg {
                    if let Some(PlaceTarget::Global(id, _)) = self.place_target(&written.value) {
                        if !self.global_is_const(&id) {
                            self.error(
                                "E10038",
                                format!("cannot borrow global '{}'", id.name),
                                "borrow from a local owner",
                                written.span,
                            );
                        }
                    }
                    // A view builder reads its source through the view, so a
                    // possibly-null source widens its handle before that read;
                    // the widening is a use and reports like a direct use.
                    if self.ty(&written.value).nullable {
                        self.check_nonnull_expr(&written.value, written.span);
                    }
                }
            }
            return;
        }
        for written in args {
            self.eval(&written.value);
        }
    }
}

/// The exclusive/shared class a call-site or declaration marker denotes.
///
/// An unmarked parameter and an explicit `const` both grant read-only access,
/// so they are treated as the same assertion.
fn marker_kind(mode: Mode) -> Mode {
    match mode {
        Mode::None | Mode::Const => Mode::Const,
        other => other,
    }
}

/// The whole-name root of an assignment target, when it is a bare name.
fn expression_root_name(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Name(name) => Some(name),
        _ => None,
    }
}

/// True when one expression mentions a name anywhere in a place or value.
fn expression_mentions_name(expr: &Expr, name: &str) -> bool {
    match &expr.kind {
        ExprKind::Name(written) => written == name,
        ExprKind::Qualified(qualified) => qualified
            .segments
            .first()
            .is_some_and(|first| first == name),
        ExprKind::Call { callee, args, .. } => {
            expression_mentions_name(callee, name)
                || args
                    .iter()
                    .any(|arg| expression_mentions_name(&arg.value, name))
        }
        ExprKind::Index { base, index } => {
            expression_mentions_name(base, name) || expression_mentions_name(index, name)
        }
        ExprKind::Member { base, .. } => expression_mentions_name(base, name),
        ExprKind::Unary { operand, .. } => expression_mentions_name(operand, name),
        ExprKind::Binary { left, right, .. } => {
            expression_mentions_name(left, name) || expression_mentions_name(right, name)
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            expression_mentions_name(condition, name)
                || expression_mentions_name(then_value, name)
                || expression_mentions_name(else_value, name)
        }
        ExprKind::Cast { value, .. }
        | ExprKind::RawCast { value, .. }
        | ExprKind::Unsafe(value) => expression_mentions_name(value, name),
        ExprKind::StructLiteral { fields, .. } => fields
            .iter()
            .any(|field| expression_mentions_name(&field.value, name)),
        ExprKind::ArrayLiteral { elements, fill } => {
            elements
                .iter()
                .any(|element| expression_mentions_name(element, name))
                || fill
                    .as_deref()
                    .is_some_and(|fill| expression_mentions_name(fill, name))
        }
        _ => false,
    }
}

/// The whole out-slot parameters of one function declaration.
///
/// A `borrow` parameter is a whole out-slot when its written type is nullable
/// or is a type parameter that may resolve to a nullable instance. A
/// non-nullable view slot, an array element slot, and an opaque handle slot
/// keep the field or element judgment and are not out-slots here.
fn whole_out_slot_params(decl: &crate::ast::FuncDecl) -> BTreeSet<String> {
    let type_params: BTreeSet<&str> = decl
        .type_params
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    decl.params
        .iter()
        .filter(|param| {
            if param.mode != Mode::Borrow {
                return false;
            }
            if param.ty.nullable {
                return true;
            }
            matches!(
                &param.ty.kind,
                TypeKind::Named { name, args }
                    if args.is_empty()
                        && name.segments.len() == 1
                        && type_params.contains(name.segments[0].as_str())
            )
        })
        .map(|param| param.name.clone())
        .collect()
}

/// True when the declaration's body stores a foreign source into a whole
/// out-slot that the callee-side judgment rejects.
///
/// The caller-side frame check is a conservative guard for an opaque callee.
/// When the callee reports the store itself, the caller-side consequence
/// report would duplicate it, so the caller withholds its `E10030`. This scan
/// resolves the stored value's source instead of matching any name anywhere in
/// the expression: a static field or a conditional condition is not a source,
/// while a local copy of a parameter and an immediately-called lambda are.
fn callee_has_whole_out_slot_store(
    decl: &crate::ast::FuncDecl,
    sema: &SemaOutput,
) -> bool {
    let slots = whole_out_slot_params(decl);
    if slots.is_empty() {
        return false;
    }
    let lends: BTreeSet<String> = decl
        .params
        .iter()
        .filter(|param| param.mode != Mode::Take)
        .map(|param| param.name.clone())
        .collect();
    let mut locals = BTreeMap::new();
    collect_local_initializers(&decl.body, &mut locals);
    // The scan follows each local's sources as a flow-sensitive set. A
    // declaration seeds the set, a top-level assignment replaces it, and a
    // branch or loop joins the paths, so a later store sees exactly the
    // storage it may hand out.
    let sources: BTreeMap<String, Vec<&Expr>> = locals
        .iter()
        .map(|(name, value)| (name.clone(), vec![*value]))
        .collect();
    let mut scan = WholeSlotStoreScan {
        slots: &slots,
        lends: &lends,
        sources,
        rebound: BTreeSet::new(),
        sema,
    };
    scan.block(&decl.body)
}

/// The source facts of one callee body.
struct WholeSlotStoreScan<'a> {
    slots: &'a BTreeSet<String>,
    lends: &'a BTreeSet<String>,
    /// The sources each local may hold at the current point in the walk.
    sources: BTreeMap<String, Vec<&'a Expr>>,
    /// The locals assigned at least once. A nested use of a rebound local is
    /// not judged by the callee's set, so the scan keeps the caller guard.
    rebound: BTreeSet<String>,
    sema: &'a SemaOutput,
}

impl<'a> WholeSlotStoreScan<'a> {
    /// The recorded type, or the opaque type when the expression was not
    /// recorded (a declaration shape the ownership walk never reads).
    fn ty(&self, expr: &Expr) -> Ty {
        self.sema
            .expr_types
            .get(&(expr as *const Expr as usize))
            .cloned()
            .unwrap_or_else(Ty::unknown)
    }

    fn block(&mut self, block: &'a Block) -> bool {
        let mut found = false;
        let mut deferred = Vec::new();
        for stmt in &block.statements {
            // A deferred block runs at the scope exit, after every later
            // statement. Walking it in place would let its writes reach an
            // earlier store; collect it and walk it with the exit state.
            if let Stmt::Defer(inner) = stmt {
                deferred.push(inner);
            } else {
                found |= self.stmt(stmt);
            }
        }
        for inner in deferred {
            found |= self.block(inner);
        }
        found
    }

    fn stmt(&mut self, stmt: &'a Stmt) -> bool {
        use crate::ast::{ForInit, Stmt, SwitchLabel};
        match stmt {
            Stmt::Let(decl) => match &decl.value {
                Some(value) => {
                    let found = self.expr(value);
                    self.sources.insert(decl.name.clone(), vec![value]);
                    found
                }
                None => {
                    self.sources.remove(&decl.name);
                    false
                }
            },
            Stmt::Const(decl) => {
                let found = self.expr(&decl.value);
                self.sources
                    .insert(decl.name.clone(), vec![&decl.value]);
                found
            }
            Stmt::Expr(expr) => self.expr(expr),
            Stmt::If(decl) => self.if_stmt(decl),
            Stmt::While(decl) => {
                let mut found = self.expr(&decl.condition);
                let pre = self.sources.clone();
                found |= self.loop_body(&decl.body, &pre);
                found
            }
            Stmt::DoWhile(decl) => {
                let pre = self.sources.clone();
                let mut found = self.loop_body(&decl.body, &pre);
                found |= self.expr(&decl.condition);
                found
            }
            Stmt::ForC(decl) => {
                let mut found = match &decl.init {
                    Some(ForInit::Let(init)) => {
                        let found = init
                            .value
                            .as_ref()
                            .is_some_and(|value| self.expr(value));
                        if let Some(value) = &init.value {
                            self.sources.insert(init.name.clone(), vec![value]);
                        }
                        found
                    }
                    Some(ForInit::Const(init)) => {
                        let found = self.expr(&init.value);
                        self.sources.insert(init.name.clone(), vec![&init.value]);
                        found
                    }
                    Some(ForInit::Expr(exprs)) => {
                        exprs.iter().any(|expr| self.expr(expr))
                    }
                    None => false,
                };
                found |= decl
                    .condition
                    .as_ref()
                    .is_some_and(|condition| self.expr(condition));
                let pre = self.sources.clone();
                found |= decl.step.iter().any(|step| self.expr(step));
                found |= self.block(&decl.body);
                let after_first = self.sources.clone();
                let merged = Self::merge_sources(&pre, &after_first);
                self.sources = merged.clone();
                found |= decl.step.iter().any(|step| self.expr(step));
                found |= self.block(&decl.body);
                let after_second = self.sources.clone();
                self.sources = Self::merge_sources(&merged, &after_second);
                found
            }
            Stmt::ForIn(decl) => {
                let mut found = self.expr(&decl.iterable);
                let pre = self.sources.clone();
                found |= self.loop_body(&decl.body, &pre);
                found
            }
            Stmt::Return { value, .. } => value.as_ref().is_some_and(|value| self.expr(value)),
            Stmt::Break(_) | Stmt::Continue(_) => false,
            Stmt::Switch(decl) => {
                let mut found = self.expr(&decl.scrutinee);
                let pre = self.sources.clone();
                // A clause may fall through into the next one, so each clause
                // starts from the entry state joined with the previous clause's
                // end state. The final state is the union of every exit.
                let mut carry = pre.clone();
                for clause in &decl.clauses {
                    self.sources = Self::merge_sources(&pre, &carry);
                    let label = match &clause.label {
                        SwitchLabel::Case(value) => self.expr(value),
                        SwitchLabel::Default => false,
                    };
                    found |= label;
                    for statement in &clause.statements {
                        found |= self.stmt(statement);
                    }
                    carry = Self::merge_sources(&carry, &self.sources);
                }
                self.sources = carry;
                found
            }
            Stmt::Defer(block) | Stmt::Unsafe(block) | Stmt::Block(block) => self.block(block),
        }
    }

    fn if_stmt(&mut self, decl: &'a crate::ast::IfStmt) -> bool {
        let mut found = self.expr(&decl.condition);
        let pre = self.sources.clone();
        found |= self.block(&decl.then_block);
        let then = self.sources.clone();
        self.sources = pre.clone();
        found |= match &decl.else_branch {
            Some(crate::ast::ElseBranch::If(nested)) => self.if_stmt(nested),
            Some(crate::ast::ElseBranch::Block(block)) => self.block(block),
            None => false,
        };
        let otherwise = self.sources.clone();
        self.sources = Self::merge_sources(&Self::merge_sources(&pre, &then), &otherwise);
        found
    }

    /// Walks a loop body twice so a store sees the loop-carried sources.
    ///
    /// The first pass starts from the entry state; the second starts from the
    /// entry joined with the first pass's end state, which is the source set a
    /// later iteration can carry into the same store.
    fn loop_body(
        &mut self,
        body: &'a Block,
        pre: &BTreeMap<String, Vec<&'a Expr>>,
    ) -> bool {
        self.sources = pre.clone();
        let mut found = self.block(body);
        let after_first = self.sources.clone();
        let merged = Self::merge_sources(pre, &after_first);
        self.sources = merged.clone();
        found |= self.block(body);
        let after_second = self.sources.clone();
        self.sources = Self::merge_sources(&merged, &after_second);
        found
    }

    /// Joins the source sets of two paths by union.
    fn merge_sources(
        first: &BTreeMap<String, Vec<&'a Expr>>,
        second: &BTreeMap<String, Vec<&'a Expr>>,
    ) -> BTreeMap<String, Vec<&'a Expr>> {
        let mut merged = first.clone();
        for (name, values) in second {
            let entry = merged.entry(name.clone()).or_default();
            for value in values {
                if !entry.iter().any(|existing| std::ptr::eq(*existing, *value)) {
                    entry.push(*value);
                }
            }
        }
        merged
    }

    fn expr(&mut self, expr: &'a Expr) -> bool {
        use crate::ast::{AssignOp, IntrinsicArg, LambdaBody, TemplatePiece};
        match &expr.kind {
            ExprKind::Assign { op, target, value } => {
                let whole = matches!(op, AssignOp::Assign);
                let target_is_slot = matches!(
                    &target.kind,
                    ExprKind::Name(name) if self.slots.contains(name)
                );
                let foreign = if whole && target_is_slot {
                    match &target.kind {
                        ExprKind::Name(destination) => {
                            let mut visiting = BTreeSet::new();
                            self.value_has_foreign_root(value, destination, &mut visiting)
                        }
                        _ => false,
                    }
                } else {
                    false
                };
                // A top-level assignment replaces the local's sources; a
                // branch assignment is joined by the enclosing `if`/loop.
                if whole && !target_is_slot {
                    if let ExprKind::Name(name) = &target.kind {
                        if !self.lends.contains(name) {
                            self.sources.insert(name.clone(), vec![value.as_ref()]);
                            self.rebound.insert(name.clone());
                        }
                    }
                }
                foreign || self.expr(target) || self.expr(value)
            }
            ExprKind::Call { callee, args, .. } => {
                self.expr(callee)
                    || args.iter().any(|arg| self.expr(&arg.value))
                    || self.value_has_foreign_root(
                        expr,
                        "",
                        &mut BTreeSet::new(),
                    ) && matches!(callee.kind, ExprKind::Lambda { .. })
            }
            ExprKind::Index { base, index } => self.expr(base) || self.expr(index),
            ExprKind::Member { base, .. } => self.expr(base),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { left, right, .. } => self.expr(left) || self.expr(right),
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => self.expr(condition) || self.expr(then_value) || self.expr(else_value),
            ExprKind::Cast { value, .. }
            | ExprKind::RawCast { value, .. }
            | ExprKind::Unsafe(value) => self.expr(value),
            ExprKind::StructLiteral { fields, .. } => {
                fields.iter().any(|field| self.expr(&field.value))
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                elements.iter().any(|element| self.expr(element))
                    || fill.as_deref().is_some_and(|fill| self.expr(fill))
            }
            ExprKind::Lambda { body, .. } => {
                // A capture assignment inside a lambda runs when the lambda
                // is called, and the lifted body has its own binding ids, so
                // it must not update the enclosing scan state.
                let saved = self.sources.clone();
                let found = match body {
                    LambdaBody::Expr(inner) => self.expr(inner),
                    LambdaBody::Block(block) => self.block(block),
                };
                self.sources = saved;
                found
            }
            ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
                IntrinsicArg::Expr(value) => self.expr(value),
                IntrinsicArg::Type(_) => false,
            }),
            ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePiece::Placeholder(value) => self.expr(value),
                TemplatePiece::Literal(_) => false,
            }),
            _ => false,
        }
    }

    /// True when the stored value keeps a foreign non-`take` parameter root.
    ///
    /// Local initializers are followed; a static-typed value, a literal, and a
    /// conditional of static values are not sources. A conditional's condition
    /// is control flow, not stored storage, so it is not inspected.
    fn value_has_foreign_root(
        &self,
        value: &Expr,
        destination: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let value = super::expr::structural_wrapper_inner(value);
        if self.is_static_value(value) {
            return false;
        }
        match &value.kind {
            ExprKind::Name(name) => {
                if name == destination {
                    return false;
                }
                if let Some(values) = self.sources.get(name) {
                    if !visiting.insert(name.clone()) {
                        return false;
                    }
                    let foreign = values.iter().any(|value| {
                        self.value_has_foreign_root(value, destination, visiting)
                    });
                    visiting.remove(name);
                    return foreign;
                }
                self.lends.contains(name)
            }
            ExprKind::Qualified(qualified) => qualified
                .segments
                .first()
                .is_some_and(|first| self.lends.contains(first)),
            ExprKind::Member { base, .. } => {
                self.value_has_foreign_root(base, destination, visiting)
            }
            ExprKind::Index { base, .. } => {
                self.value_has_foreign_root(base, destination, visiting)
            }
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.value_has_foreign_root(then_value, destination, visiting)
                    || self.value_has_foreign_root(else_value, destination, visiting)
            }
            ExprKind::Call { callee, args, .. } => {
                if let ExprKind::Lambda { body, .. } = &callee.kind {
                    return match body {
                        crate::ast::LambdaBody::Expr(inner) => {
                            self.value_has_foreign_root(inner, destination, visiting)
                        }
                        crate::ast::LambdaBody::Block(block) => self.block_has_assignment(block),
                    };
                }
                if !is_whole_slot_view(&self.ty(value)) {
                    return false;
                }
                args.iter()
                    .any(|arg| self.value_has_foreign_root(&arg.value, destination, visiting))
            }
            ExprKind::StructLiteral { fields, .. } => fields
                .iter()
                .any(|field| self.value_has_foreign_root(&field.value, destination, visiting)),
            ExprKind::ArrayLiteral { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.value_has_foreign_root(element, destination, visiting))
                    || fill.as_deref().is_some_and(|fill| {
                        self.value_has_foreign_root(fill, destination, visiting)
                    })
            }
            _ => false,
        }
    }

    /// True when a lambda block body returns or stores a foreign source.
    ///
    /// A static store inside the block is not a source, so it must not hide
    /// the caller's frame report. A returned foreign expression is a source.
    fn block_has_assignment(&self, block: &Block) -> bool {
        block.statements.iter().any(|stmt| match stmt {
            Stmt::Expr(Expr {
                kind:
                    ExprKind::Assign {
                        target,
                        value,
                        ..
                    },
                ..
            }) => match &target.kind {
                ExprKind::Name(destination) if self.slots.contains(destination) => self
                    .value_has_foreign_root(value, destination, &mut BTreeSet::new()),
                _ => false,
            },
            Stmt::Return { value: Some(value), .. } => {
                self.value_has_foreign_root(value, "", &mut BTreeSet::new())
            }
            _ => false,
        })
    }

    /// True for a value whose storage is static for every possible result.
    ///
    /// This mirrors the callee-side static source rule: a `static str` type, a
    /// string or null literal, or a conditional of static values. It does not
    /// follow local initializers, because the callee's rule does not either.
    fn is_static_value(&self, value: &Expr) -> bool {
        if matches!(self.ty(value).kind, TyKind::StaticStr) {
            return true;
        }
        match &value.kind {
            ExprKind::Str(_) | ExprKind::Null => true,
            ExprKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.is_static_value(then_value) && self.is_static_value(else_value)
            }
            ExprKind::Cast { value, .. }
            | ExprKind::RawCast { value, .. }
            | ExprKind::Unsafe(value) => self.is_static_value(value),
            _ => false,
        }
    }
}

/// Collects `let` and `const` initializers from a function body.
///
/// The map is only a source-resolution aid; shadowing keeps the latest
/// declaration in traversal order, matching the body's lexical order for the
/// stores this pre-pass judges.
fn collect_local_initializers<'a>(block: &'a Block, out: &mut BTreeMap<String, &'a Expr>) {
    for stmt in &block.statements {
        collect_statement_initializers(stmt, out);
    }
}

fn collect_statement_initializers<'a>(
    stmt: &'a Stmt,
    out: &mut BTreeMap<String, &'a Expr>,
) {
    use crate::ast::{ForInit, Stmt, SwitchLabel};
    match stmt {
        Stmt::Let(decl) => {
            if let Some(value) = &decl.value {
                out.insert(decl.name.clone(), value);
            }
        }
        Stmt::Const(decl) => {
            out.insert(decl.name.clone(), &decl.value);
        }
        Stmt::If(decl) => {
            collect_local_initializers(&decl.then_block, out);
            match &decl.else_branch {
                Some(crate::ast::ElseBranch::If(nested)) => {
                    collect_if_initializers(nested, out);
                }
                Some(crate::ast::ElseBranch::Block(block)) => collect_local_initializers(block, out),
                None => {}
            }
        }
        Stmt::While(decl) => collect_local_initializers(&decl.body, out),
        Stmt::DoWhile(decl) => collect_local_initializers(&decl.body, out),
        Stmt::ForC(decl) => {
            match &decl.init {
                Some(ForInit::Let(init)) => {
                    if let Some(value) = &init.value {
                        out.insert(init.name.clone(), value);
                    }
                }
                Some(ForInit::Const(init)) => {
                    out.insert(init.name.clone(), &init.value);
                }
                Some(ForInit::Expr(_)) | None => {}
            }
            collect_local_initializers(&decl.body, out);
        }
        Stmt::ForIn(decl) => collect_local_initializers(&decl.body, out),
        Stmt::Switch(decl) => {
            for clause in &decl.clauses {
                for stmt in &clause.statements {
                    collect_statement_initializers(stmt, out);
                }
                if let SwitchLabel::Case(value) = &clause.label {
                    collect_expression_initializers(value, out);
                }
            }
        }
        Stmt::Defer(block) | Stmt::Unsafe(block) | Stmt::Block(block) => {
            collect_local_initializers(block, out);
        }
        Stmt::Expr(expr) => collect_expression_initializers(expr, out),
        Stmt::Return { value, .. } => {
            if let Some(value) = value {
                collect_expression_initializers(value, out);
            }
        }
        Stmt::Break(_) | Stmt::Continue(_) => {}
    }
}

fn collect_if_initializers<'a>(decl: &'a crate::ast::IfStmt, out: &mut BTreeMap<String, &'a Expr>) {
    collect_local_initializers(&decl.then_block, out);
    match &decl.else_branch {
        Some(crate::ast::ElseBranch::If(nested)) => collect_if_initializers(nested, out),
        Some(crate::ast::ElseBranch::Block(block)) => collect_local_initializers(block, out),
        None => {}
    }
}

fn collect_expression_initializers<'a>(expr: &'a Expr, out: &mut BTreeMap<String, &'a Expr>) {
    use crate::ast::{LambdaBody, TemplatePiece};
    match &expr.kind {
        ExprKind::Lambda { body, .. } => match body {
            LambdaBody::Expr(inner) => collect_expression_initializers(inner, out),
            LambdaBody::Block(block) => collect_local_initializers(block, out),
        },
        ExprKind::Call { callee, args, .. } => {
            collect_expression_initializers(callee, out);
            for arg in args {
                collect_expression_initializers(&arg.value, out);
            }
        }
        ExprKind::Assign { target, value, .. } => {
            collect_expression_initializers(target, out);
            collect_expression_initializers(value, out);
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            collect_expression_initializers(condition, out);
            collect_expression_initializers(then_value, out);
            collect_expression_initializers(else_value, out);
        }
        ExprKind::Cast { value, .. }
        | ExprKind::RawCast { value, .. }
        | ExprKind::Unsafe(value) => collect_expression_initializers(value, out),
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                collect_expression_initializers(&field.value, out);
            }
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            for element in elements {
                collect_expression_initializers(element, out);
            }
            if let Some(fill) = fill {
                collect_expression_initializers(fill, out);
            }
        }
        ExprKind::Template(pieces) => {
            for piece in pieces {
                if let TemplatePiece::Placeholder(value) = piece {
                    collect_expression_initializers(value, out);
                }
            }
        }
        _ => {}
    }
}


/// True when an expression reads through a raw dereference anywhere.
///
/// A take of `*p` or of a member/element under `*p` consumes part of the
/// pointee; the loop-head rule only needs to know that the argument reaches
/// through a raw dereference, so the walk stops at the first one.
fn contains_raw_deref(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Unary {
            op: crate::ast::UnaryOp::Deref,
            ..
        } => true,
        ExprKind::Unsafe(inner)
        | ExprKind::Cast { value: inner, .. }
        | ExprKind::RawCast { value: inner, .. } => contains_raw_deref(inner),
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => {
            contains_raw_deref(base)
        }
        _ => false,
    }
}
