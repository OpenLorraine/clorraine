//! Function-checker construction and body entry.

use super::*;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Creates a checker for one function.
    pub(super) fn new(
        program: &'a ProgramInfo<'a>,
        loaded: &'a Loaded,
        module: &'a crate::load::Module,
        sema: &'a SemaOutput,
        decl: &'a crate::ast::FuncDecl,
        diagnostics: &'d mut Diagnostics,
        next_lifted: &'a mut usize,
    ) -> Self {
        let type_params: Vec<String> = decl.type_params.iter().map(|p| p.name.clone()).collect();
        let returns = resolve_ty_folded(&decl.returns, &type_params, &sema.table, module, loaded);
        let params: Vec<ir::Param> = decl
            .params
            .iter()
            .map(|param| ir::Param {
                name: param.name.clone(),
                ty: resolve_ty_folded(&param.ty, &type_params, &sema.table, module, loaded),
                mode: param.mode,
            })
            .collect();
        let deleter_handle = program
            .handles
            .values()
            .find(|handle| {
                handle.resolved.as_ref().is_some_and(|resolved| {
                    !resolved.ffi
                        && resolved.module == module.name
                        && resolved.name == decl.name
                })
            })
            .map(|handle| handle.name.clone());
        Self {
            program,
            loaded,
            module,
            sema,
            initializer_lambdas: BTreeMap::new(),
            decl,
            deleter_handle,
            type_params,
            returns: returns.clone(),
            scopes: Vec::new(),
            bindings: Vec::new(),
            state: FlowState::default(),
            unsafe_depth: 0,
            elision_candidates: 0,
            suppress_elision: false,
            elision_candidate: None,
            elision_type_param_candidate: false,
            elision_candidate_types: Vec::new(),
            view_return_source: None,
            view_return_local_owner: None,
            view_return_fresh: false,
            view_return_source_mixed: false,
            view_return_paths: Vec::new(),
            view_return_requirements: Vec::new(),
            conditional_narrowing_requirements: Vec::new(),
            len_operand_requirements: Vec::new(),
            template_placeholder_requirements: Vec::new(),
            recorded_template_placeholders: BTreeSet::new(),
            intrinsic_message_narrowing: BTreeMap::new(),
            take_view_requirements: Vec::new(),
            recorded_take_escapes: BTreeSet::new(),
            take_call_arguments: Vec::new(),
            function_value_uses: BTreeSet::new(),
            return_derivation_mismatch: false,
            view_array_literal_depth: 0,
            view_destination_adopts: true,
            guarded_view_destination: false,
            call_view_locals: BTreeSet::new(),
            reported_escape_owners: BTreeSet::new(),
            literal_views: LiteralViews::Escaping,
            discarded_conditional: false,
            discarded_literal_field: false,
            discard_conditional_depth: 0,
            builder: Builder::new(&decl.name, params, returns),
            temps: Vec::new(),
            pending_fills: BTreeMap::new(),
            next_pending_fill: 0,
            current_span: Span::default(),
            exits: Vec::new(),
            defer_entries: Vec::new(),
            active_defer_checks: BTreeSet::new(),
            events: Vec::new(),
            next_ordinal: BTreeMap::new(),
            loan_ids: BTreeMap::new(),
            binding_names: BTreeMap::new(),
            state_reports: BTreeMap::new(),
            continue_states: BTreeMap::new(),
            defer_anchor: None,
            next_registration: 0,
            next_owned_temp: 0,
            rolled_back_generated: BTreeSet::new(),
            pending_releases: Vec::new(),
            created_owners: Vec::new(),
            keeps_owners: false,
            lends_to_get: false,
            defer_move_outs: 0,
            address_taken: BTreeSet::new(),
            flat_loops: 0,
            lambda_depth: 0,
            loop_condition_statements: false,
            loop_condition_in_order: false,
            loop_check_test_statements: false,
            literal_leaf_pins: None,
            in_loop_condition: false,
            loop_condition_drain: false,
            in_declaration_initializer: false,
            force_checks: false,
            in_loop_condition_check: false,
            eager_conditional_arm: false,
            view_source_conditional: false,
            destination_temps: Vec::new(),
            lent_snapshot_temps: Vec::new(),
            pin_lends: false,
            materialize_owned_temporaries: true,
            speculative_lowering: false,
            suppress_scalar_settlement: 0,
            temp_loan_owners: BTreeMap::new(),
            temp_carried_owners: BTreeMap::new(),
            report_diagnostics: true,
            defer_body: false,
            next_init_view_root: 1,
            retain_view_backings: false,
            view_retention_places: Vec::new(),
            view_backing_aliases: Vec::new(),
            duplicable_requirements: Vec::new(),
            recorded_duplicable: BTreeMap::new(),
            loan_source_paths: BTreeMap::new(),
            element_move_requirements: Vec::new(),
            not_lend_requirements: Vec::new(),
            whole_out_slot_store_requirements: Vec::new(),
            iterable_requirements: Vec::new(),
            out_slot_duties: Vec::new(),
            storable_slot_requirements: Vec::new(),
            self_assign_requirements: Vec::new(),
            opaque_store_requirements: Vec::new(),
            recorded_opaque_stores: BTreeSet::new(),
            recorded_len_operands: BTreeSet::new(),
            recorded_not_lend: BTreeSet::new(),
            reported_store_spans: BTreeSet::new(),
            recorded_whole_out_slot_store: BTreeSet::new(),
            recorded_storable_slot: BTreeSet::new(),
            recorded_self_assign: BTreeSet::new(),
            recorded_element_moves: BTreeSet::new(),
            lifted: Vec::new(),
            hook_wrappers: Vec::new(),
            next_lifted,
            diagnostics,
        }
    }

    /// Runs the whole function check and finishes the IR.
    ///
    /// Returns the declared body, every lambda lifted out of it, the
    /// duplicability duties the body owes its instances, the lend-move duties
    /// it owes them, the out-slot place duties it owes them, the lend-slot
    /// store duties it owes them, and the whole-binding self-assign duties it
    /// owes them.
    pub(super) fn check(
        mut self,
    ) -> (
        ir::Function,
        Vec<ir::Function>,
        Vec<ir::RequiresDuplicable>,
        Vec<ir::RequiresElementMove>,
        Vec<ir::RequiresNotLend>,
        Vec<ir::RequiresWholeOutSlotStore>,
        Vec<ir::RequiresIterable>,
        Vec<ir::RequiresOutSlotPlace>,
        Vec<ir::RequiresStorableSlot>,
        Vec<ir::RequiresSelfAssign>,
        Vec<ir::RequiresOpaqueStore>,
        Vec<ir::RequiresViewReturnCandidates>,
        Vec<ir::RequiresConditionalArmNarrowing>,
        Vec<ir::RequiresLenOperand>,
        Vec<ir::RequiresTemplatePlaceholder>,
        BTreeMap<crate::sema::IntrinsicMessageSite, bool>,
        Vec<TakeViewRequirement>,
        Vec<TakeCallArgument>,
        BTreeSet<String>,
        Vec<HookWrapper>,
    ) {
        let returns = self.returns.clone();
        self.check_nullable_decl(&returns, self.decl.name_span);
        self.elision_prelude();
        self.address_taken = sequencing::address_taken_names(&self.decl.body);
        self.push_scope(self.decl.body.span);
        for param in &self.decl.params {
            self.declare_param(param);
        }
        self.check_block(&self.decl.body);
        self.pop_scope();
        self.elision_postlude();
        self.report_unused_locals();
        if !self.is_terminated() {
            self.builder
                .terminate(Terminator::Return {
                    value: None,
                    releases: Vec::new(),
                });
        }
        let generated = self.generated_owner_ids();
        let mut function = self.builder.finish();
        Self::sync_param_names(&mut function, &self.bindings);
        function.locals = self
            .bindings
            .iter()
            // A base-overridden binding (a lambda capture or a borrow-element
            // alias) never declares a C local: its places root at the override.
            .filter(|binding| binding.kind == BindingKind::Local && binding.base.is_none())
            .map(|binding| ir::Local {
                name: binding.ir_name.clone(),
                ty: binding.ty.clone(),
                generated: binding.generated,
            })
            .collect();
        function.temps = self.temps.clone();
        liveness::check(
            &function,
            &self.events,
            &self.binding_names,
            &generated,
            &self.reported_escape_owners,
            self.diagnostics,
        );
        (
            function,
            self.lifted,
            self.duplicable_requirements,
            self.element_move_requirements,
            self.not_lend_requirements,
            self.whole_out_slot_store_requirements,
            self.iterable_requirements,
            self.out_slot_duties,
            self.storable_slot_requirements,
            self.self_assign_requirements,
            self.opaque_store_requirements,
            self.view_return_requirements,
            self.conditional_narrowing_requirements,
            self.len_operand_requirements,
            self.template_placeholder_requirements,
            self.intrinsic_message_narrowing,
            self.take_view_requirements,
            self.take_call_arguments,
            self.function_value_uses,
            self.hook_wrappers,
        )
    }

    /// Records a `len` operand whose declared type still mentions a parameter.
    ///
    /// The free and dot spellings share the duty; one site records once even
    /// when the ownership walk visits the expression twice.
    pub(super) fn record_len_operand(
        &mut self,
        ty: &Ty,
        span: Span,
        narrowed: bool,
        base: Option<String>,
    ) {
        if !crate::types::contains_param(ty) {
            return;
        }
        let key = (span.start, span.end);
        if !self.recorded_len_operands.insert(key) {
            return;
        }
        self.len_operand_requirements.push(ir::RequiresLenOperand {
            function: self.decl.name.clone(),
            ty: ty.clone(),
            span,
            narrowed,
            base,
        });
    }
}
