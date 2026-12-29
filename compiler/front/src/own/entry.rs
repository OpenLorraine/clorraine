//! Ownership-stage entry point and module-initializer context.

use super::*;

/// Checks the ownership, borrow, and FFI rules of every function body and
/// returns the lowered IR and the monomorphization inputs codegen consumes.
///
/// The stage is run only after a clean name and type pass, so it never
/// cascades a diagnostic from a program that already failed earlier.
pub fn check(
    loaded: &Loaded,
    sema: &SemaOutput,
    diagnostics: &mut Diagnostics,
) -> OwnershipOutput {
    let mut program = ProgramInfo::collect(loaded, &sema.table);
    program.launders_view_pointers = program::launders_view_pointers(loaded, sema);
    let deleter_identities: BTreeMap<String, program::DeleterRef> = program
        .handles
        .iter()
        .filter_map(|(name, handle)| {
            handle
                .resolved
                .clone()
                .map(|resolved| (name.clone(), resolved))
        })
        .collect();
    ffi::check_items(&program, &sema.table, diagnostics);
    for module in loaded.modules.values() {
        program::check_globals(module, loaded, &program, sema, diagnostics);
        program::check_struct_declarations(module, loaded, sema, diagnostics);
    }
    let mut functions = Vec::new();
    let mut duplicable_requirements = Vec::new();
    let mut element_move_requirements = Vec::new();
    let mut not_lend_requirements = Vec::new();
    let mut whole_out_slot_duties = Vec::new();
    let mut iterable_duties = Vec::new();
    let mut out_slot_duties = Vec::new();
    let mut storable_duties = Vec::new();
    let mut self_assign_duties = Vec::new();
    let mut opaque_store_duties = Vec::new();
    let mut view_return_duties = Vec::new();
    let mut conditional_narrowing_duties = Vec::new();
    let mut len_operand_duties = Vec::new();
    let mut template_placeholder_duties = Vec::new();
    let mut intrinsic_message_narrowing = BTreeMap::new();
    let mut take_view_requirements: Vec<TakeViewRequirement> = Vec::new();
    let mut take_call_arguments: Vec<TakeCallArgument> = Vec::new();
    let mut function_value_uses: BTreeSet<String> = BTreeSet::new();
    let mut hook_wrappers: Vec<HookWrapper> = Vec::new();
    // Capture-less lambda sites have no recorded semantic site, so the stage
    // hands out ids above every recorded capturing site. The prefix keeps the
    // lifted function names of the two kinds disjoint.
    let mut next_lifted = sema
        .closures
        .keys()
        .max()
        .map_or(0usize, |highest| highest + 1);
    for module in loaded.modules.values() {
        for item in &module.items {
            if let Item::Func(decl) = item {
                let checker = FunctionChecker::new(
                    &program,
                    loaded,
                    module,
                    sema,
                    decl,
                    diagnostics,
                    &mut next_lifted,
                );
                let (
                    mut function,
                    lifted,
                    requirements,
                    element_moves,
                    lend_duties,
                    whole_out_slot_reqs,
                    iterable_reqs,
                    slot_duties,
                    store_duties,
                    self_assign_reqs,
                    opaque_store_reqs,
                    view_returns,
                    conditional_narrowing,
                    len_operands,
                    template_placeholders,
                    message_narrowing,
                    take_requirements,
                    take_calls,
                    value_uses,
                    wrappers,
                ) = checker.check();
                function.module = module.name.clone();
                functions.push(function);
                functions.extend(lifted);
                hook_wrappers.extend(wrappers);
                duplicable_requirements.extend(requirements);
                element_move_requirements.extend(element_moves);
                not_lend_requirements.extend(lend_duties);
                whole_out_slot_duties.extend(whole_out_slot_reqs);
                iterable_duties.extend(iterable_reqs);
                out_slot_duties.extend(slot_duties);
                storable_duties.extend(store_duties);
                self_assign_duties.extend(self_assign_reqs);
                opaque_store_duties.extend(opaque_store_reqs);
                view_return_duties.extend(view_returns);
                conditional_narrowing_duties.extend(conditional_narrowing);
                len_operand_duties.extend(len_operands);
                template_placeholder_duties.extend(template_placeholders);
                intrinsic_message_narrowing.extend(message_narrowing);
                take_view_requirements.extend(take_requirements);
                take_call_arguments.extend(take_calls);
                function_value_uses.extend(value_uses);
            }
        }
    }
    collect_global_value_uses(loaded, &program, &mut function_value_uses);
    // A take parameter's view store is safe only when every call to the
    // declaration passes a proven-static carrier for the stored path. A
    // function used as a value has call forms this pass cannot see, so it
    // fails closed. No call site at all keeps the callee rejection.
    for requirement in take_view_requirements {
        let calls: Vec<&TakeCallArgument> = take_call_arguments
            .iter()
            .filter(|call| {
                call.function == requirement.function
                    && call.parameter_index == requirement.parameter_index
            })
            .collect();
        let safe = !requirement.path.is_empty()
            && !calls.is_empty()
            && !function_value_uses.contains(&requirement.function)
            && calls.iter().all(|call| call.safe)
            && calls.iter().all(|call| {
                take_path_is_view(&sema.table, &call.arg_ty, &requirement.path)
            });
        if !safe {
            diagnostics.push(
                Diagnostic::error(
                    "E10030",
                    format!(
                        "borrow of '{}' does not live long enough",
                        requirement.parameter
                    ),
                    requirement.span,
                )
                .with_help("finish the use before the owner's scope ends"),
            );
        }
    }

    // A module initializer has no enclosing body, so the capture-less lambdas
    // it spells are lifted here through a synthetic function context; the
    // emitter resolves each one by the lambda node's address.
    let mut init_lambdas: BTreeMap<usize, usize> = BTreeMap::new();
    let mut initializer_functions: BTreeMap<String, ir::Function> = BTreeMap::new();
    for module in loaded.modules.values() {
        let values: Vec<&Expr> = module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::GlobalLet(decl) => Some(&decl.value),
                Item::GlobalConst(decl) => Some(&decl.value),
                _ => None,
            })
            .collect();
        if values.is_empty() {
            continue;
        }
        let decl = init_decl(module);
        let mut checker = FunctionChecker::new(
            &program,
            loaded,
            module,
            sema,
            &decl,
            diagnostics,
            &mut next_lifted,
        );
        checker.check_initializer_writes(&values);
        for item in &module.items {
            match item {
                Item::GlobalLet(decl) => {
                    let ty = sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    checker.check_initializer_reads(&decl.value);
                    checker.check_initializer_nulls(&ty, &decl.value);
                }
                Item::GlobalConst(decl) => {
                    let ty = sema
                        .table
                        .global(&module.name, &decl.name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    checker.check_initializer_reads(&decl.value);
                    checker.check_initializer_nulls(&ty, &decl.value);
                }
                _ => {}
            }
        }
        let (sites, lifted) = checker.lift_initializer_lambdas(&values);
        for (expression, site) in &sites {
            checker.initializer_lambdas.insert(*expression, *site);
        }
        init_lambdas.extend(sites);
        functions.extend(lifted);
        if let Some(function) = checker.lower_simple_initializers() {
            initializer_functions.insert(module.name.clone(), function);
        }
        hook_wrappers.extend(checker.hook_wrappers);
    }
    let mut monomorphization = generics::collect(loaded, &program, sema);
    for requirement in duplicable_requirements {
        monomorphization.require_duplicable(requirement);
    }
    for requirement in element_move_requirements {
        monomorphization.require_element_move(requirement);
    }
    for requirement in not_lend_requirements {
        monomorphization.require_not_lend(requirement);
    }
    for duty in whole_out_slot_duties {
        monomorphization.require_whole_out_slot_store(duty);
    }
    for duty in iterable_duties {
        monomorphization.require_iterable(duty);
    }
    for duty in out_slot_duties {
        monomorphization.require_out_slot(duty);
    }
    for duty in storable_duties {
        monomorphization.require_storable_slot(duty);
    }
    for duty in self_assign_duties {
        monomorphization.require_self_assign(duty);
    }
    for duty in opaque_store_duties {
        monomorphization.require_opaque_store(duty);
    }
    for duty in view_return_duties {
        monomorphization.require_view_return(duty);
    }
    for duty in conditional_narrowing_duties {
        monomorphization.require_conditional_narrowing(duty);
    }
    for duty in len_operand_duties {
        monomorphization.require_len_operand(duty);
    }
    for duty in template_placeholder_duties {
        monomorphization.require_template_placeholder(duty);
    }
    generics::collect_ir_instances(&functions, &program, sema, &mut monomorphization);
    // The IR walk records struct instances a declaration-only walk cannot
    // see, such as a `sizeof(T[])` type argument at a concrete function
    // instance. Expand their fields now so a nested `Pair<T>` inside
    // `Box<i32>` is recorded before the emitter writes the unit.
    generics::collect_struct_instances(loaded, sema, &mut monomorphization);
    // An instantiation bound stopped the collectors, so the instance set is
    // partial: report the one instance that passed it, and skip the audits,
    // which would only judge the partial set.
    if let Some(trip) = monomorphization.trip() {
        diagnostics.push(
            Diagnostic::error(
                "E10305",
                format!("instantiation of '{}' is recursive beyond the limit", trip.name),
                trip.span,
            )
            .with_help("break the generic recursion"),
        );
        return OwnershipOutput {
            functions,
            monomorphization,
            initializer_functions,
            init_lambdas,
            deleter_identities,
            hook_wrappers,
            launders_view_pointers: program.launders_view_pointers,
            passed_arrays: Default::default(),
        };
    }
    // A concrete generic instance can turn a `Box<T>` field into `Box<str>`,
    // `Box<u8[]>`, or `Box<Overlay>` after substitution. The declaration sees
    // only the parameter, so audit each concrete instance once.
    for instance in monomorphization.struct_instances() {
        if instance.args.is_empty() {
            continue;
        }
        let ty = Ty::struct_with(instance.name.clone(), instance.args.clone());
        if let Some((code, message)) = crate::types::box_rule_violation(&sema.table, &ty) {
            let span = program
                .structs
                .get(&instance.name)
                .map(|decl| decl.name_span)
                .unwrap_or_default();
            let help = match code {
                "E10227" => "box an owner, or use `static str` for literals",
                "E10207" => "access it through a `raw` pointer inside `unsafe`",
                _ => "use a storable type",
            };
            diagnostics.push(Diagnostic::error(code, message, span).with_help(help));
        }
    }
    // A generic function instance can turn its `Box<T>` parameter or return
    // into a view/overlay/closure box without the caller ever spelling a Box
    // type (`boxNew<u8[]>(bytes(s))`). Audit the substituted signature too.
    for instance in monomorphization.instances() {
        let Some(decl) = program.user_function(&instance.function) else {
            continue;
        };
        if decl.type_params.len() != instance.args.len() {
            continue;
        }
        let Some(module) = loaded.modules.values().find(|module| {
            module
                .items
                .iter()
                .any(|item| matches!(item, Item::Func(candidate) if std::ptr::eq(candidate, decl)))
        }) else {
            continue;
        };
        let params: Vec<String> = decl.type_params.iter().map(|p| p.name.clone()).collect();
        let mut reported = false;
        let mut check = |ty: &Ty| {
            if reported {
                return;
            }
            let substituted = substitute_instance(ty, &params, &instance.args);
            if let Some((code, message)) =
                crate::types::box_rule_violation(&sema.table, &substituted)
            {
                let help = match code {
                    "E10227" => "box an owner, or use `static str` for literals",
                    "E10207" => "access it through a `raw` pointer inside `unsafe`",
                    _ => "use a storable type",
                };
                diagnostics.push(
                    Diagnostic::error(code, message, decl.name_span).with_help(help),
                );
                reported = true;
            }
        };
        for param in &decl.params {
            let ty = resolve_ty_folded(&param.ty, &params, &sema.table, module, loaded);
            check(&ty);
        }
        let returns = resolve_ty_folded(&decl.returns, &params, &sema.table, module, loaded);
        check(&returns);
    }
    instance_check::check(
        loaded, &program, &functions, sema, &monomorphization, &intrinsic_message_narrowing, diagnostics,
    );
    let mut output = OwnershipOutput {
        functions,
        monomorphization,
        initializer_functions,
        init_lambdas,
        deleter_identities,
        hook_wrappers,
        launders_view_pointers: program.launders_view_pointers,
        passed_arrays: Default::default(),
    };
    if diagnostics.error_count() == 0 {
        output.passed_arrays = crate::ir::array_params::arguments::passed(loaded, sema, &output);
    }
    array_views::check(loaded, sema, &output, diagnostics);
    output
}

/// A synthetic declaration naming one module's initializer context.
///
/// The checker machinery names its generated artifacts after the enclosing
/// declaration; a module initializer has none, so the initializer-lambda lift
/// runs under this placeholder. Its body is never lowered.
fn init_decl(module: &crate::load::Module) -> FuncDecl {
    FuncDecl {
        exported: false,
        name: format!("__cl_init_{}", module.name),
        name_span: Span::default(),
        type_params: Vec::new(),
        params: Vec::new(),
        returns: Type {
            kind: TypeKind::Void,
            nullable: false,
            span: Span::default(),
        },
        body: Block {
            statements: Vec::new(),
            span: Span::default(),
        },
        span: Span::default(),
    }
}

/// True when a type may own once a type argument is substituted.
///
/// A type that mentions a type parameter is maybe-owning unless it is a view,
/// unknown, or void. The predicate is free-standing so the checker and its
/// tests share one definition.
pub(super) fn maybe_owns_ty(ty: &Ty) -> bool {
    lower::mentions_type_param(ty) && !is_view(ty) && !ty.is_unknown() && !ty.is_void()
}
