//! Module initializer functions and their owner bookkeeping.


use clc_front::backend::ir::{
    Value, ValueKind,
};
use clc_front::backend::types::Ty;

use super::super::types::{declarator, mangle_module};
use super::super::{sanitize_identifier, Emitter};

use super::{InitStep, ViewSelect};

impl<'a> Emitter<'a> {
    /// Writes the `cl_init_<module>` functions in topological order.
    pub(in crate::codegen) fn emit_init_functions(&mut self) {
        // A module initializer has no IR function body, so no prepared body's
        // temporary types, plan or sites apply.
        self.body = None;
        self.body_plan = None;
        self.sites = clc_front::backend::ir::SiteIndex::default();
        for module_name in self.init_order() {
            if let Some(function) = self.ownership.initializer_function(&module_name) {
                self.emit_ir_init_function(&module_name, function);
                continue;
            }
            // A legacy initializer has no prepared body plan, so it must not
            // inherit the body plan and sites of a preceding IR initializer.
            self.body = None;
            self.body_plan = None;
            self.sites = clc_front::backend::ir::SiteIndex::default();
            // The initializer belongs to the module's declaration line, so its
            // header and any statement before the first mapped one point there.
            if let Some(span) = self.modules.module(&module_name).map(|module| module.decl_span) {
                self.emit_line_directive(span);
            }
            self.push(&format!(
                "static void cl_init_{}(void)",
                mangle_module(&module_name)
            ));
            self.push("{");
            self.init_locals = 0;
            self.init_templates = 0;
            self.init_owners.clear();
            self.init_slot_owners.clear();
            self.init_move_outs.clear();
            self.init_local_occurrences.clear();
            self.init_literal_locals.clear();
            // An initializer resolves its names in its own module: a
            // same-named function elsewhere must not supply the callee's
            // symbol, signature, or parameter modes.
            self.current_module = module_name.clone();
            let globals = self.global_init_order(&module_name);
            for (name, value) in globals {
                let floor = self.init_owners.len();
                self.init_slot_base = floor;
                self.init_plan = self.action.and_then(|plan| {
                    plan.initializers().iter().find(|init| init.module == module_name && init.global == name)
                });
                self.emit_global_init(&module_name, &name, value);
                // The owners the initializer took over are its plan's
                // registered slots, in the order it registered their locals;
                // each holds the value of its slot's expression.
                let taken: Vec<(String, Option<u32>, Ty)> = self.init_owners[floor..].to_vec();
                if let Some(plan) = self.init_plan {
                    debug_assert_eq!(plan.registered().len(), taken.len(), "the initializer registers its plan's owners");
                    for (slot, (owner, occurrence, ty)) in plan.registered().iter().zip(&taken) {
                        debug_assert_eq!(
                            slot.occurrence,
                            occurrence.unwrap_or(u32::MAX),
                            "the init local {owner} holds the value of its slot's expression"
                        );
                        let recipe = plan.slots().iter().find(|known| known.id == *slot).and_then(|known| known.recipe);
                        self.init_slot_owners.push((slot.clone(), owner.clone(), recipe, ty.clone()));
                    }
                }
                // An initializer's temporaries live to the end of that
                // initializer, like those of any statement: the plan releases
                // them newest first right after its own store, before the
                // next initializer runs, unless the binding keeps its owners
                // to the function's end.
                if !self.init_keeps_owners() {
                    self.init_owners.truncate(floor);
                    let releases = self.init_plan.map(|plan| plan.releases()).unwrap_or_default();
                    for slot in releases {
                        if let Some((owner, recipe, ty)) = self.init_slot_owner(slot) {
                            self.emit_typed_release(&owner, recipe, &ty);
                        }
                    }
                }
            }
            // Release the kept owners, as the plan orders them: newest first
            // across the module. A local an untaken conditional path left
            // zero drops nothing.
            self.init_plan = None;
            self.init_owners.clear();
            let releases = self.action.map(|plan| plan.module_releases(&module_name)).unwrap_or_default();
            for slot in releases {
                if let Some((owner, recipe, ty)) = self.init_slot_owner(slot) {
                    self.emit_typed_release(&owner, recipe, &ty);
                }
            }
            self.push("}");
            self.push("");
        }
    }

    /// Writes an IR-lowered simple initializer body with the ordinary IR
    /// statement renderer.
    fn emit_ir_init_function(&mut self, module_name: &str, function: &'a clc_front::backend::ir::Function) {
        if let Some(span) = self.modules.module(module_name).map(|module| module.decl_span) {
            self.emit_line_directive(span);
        }
        self.push(&format!(
            "static void cl_init_{}(void)",
            mangle_module(module_name)
        ));
        self.push("{");
        self.used_names.clear();
        self.local_names.clear();
        self.pointer_params.clear();
        self.function = Some(function);
        self.seed_generated_names(function.temps.len());
        self.name_locals(function);
        self.body = None;
        self.body_plan = self.action.and_then(|plan| plan.initializer_body(module_name));
        self.sites = clc_front::backend::ir::SiteIndex::of(function);
        self.current_module = module_name.to_owned();
        self.return_ty = clc_front::backend::types::Ty::void();
        self.subst.clear();
        let mut written = std::collections::BTreeSet::new();
        for local in &function.locals {
            if !written.insert(local.name.clone()) {
                continue;
            }
            let ty = self.substitute(&local.ty);
            let c_name = self
                .local_names
                .get(&local.name)
                .cloned()
                .unwrap_or_else(|| sanitize_identifier(&local.name));
            let empty = self.empty_state(&ty);
            self.push(&format!("    {} = {};", declarator(&ty, &c_name, self.types), empty));
            self.push(&format!("    if (sizeof({c_name})) {{ }}"));
        }
        for (index, ty) in function.temps.iter().enumerate() {
            let ty = self.substitute(ty);
            let empty = self.empty_state(&ty);
            self.push(&format!(
                "    {} = {};",
                declarator(&ty, &format!("__cl_tmp{index}"), self.types),
                empty
            ));
            self.push(&format!("    if (sizeof(__cl_tmp{index})) {{ }}"));
        }
        self.stmt_site = None;
        self.store_ops = None;
        self.scope_actions.clear();
        self.deferred_at.clear();
        self.cleanup_at = None;
        self.rungs.clear();
        self.labels.clear();
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.result_var = None;
        self.reachable.clear();
        self.emitted.clear();
        self.pending_labels.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.cleanup_frames.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.loop_entry.clear();
        self.suppress_output = false;
        self.collect_cleanup(function);
        let has_cleanup = self.scope_actions.values().any(|actions| !actions.is_empty());
        if function.blocks.len() > 1 || has_cleanup {
            self.emit_structured_body(function, has_cleanup);
        } else {
            for instr in &function.blocks[function.entry].statements {
                match &instr.statement {
                    clc_front::backend::ir::Statement::Nop
                    | clc_front::backend::ir::Statement::ScopeEnd { .. } => {}
                    statement => self.emit_statement(instr.span, statement),
                }
            }
        }
        self.function = None;
        self.push("}");
        self.push("");
    }

    /// True when the initializer just emitted keeps its owners until the end
    /// of the init function, as its plan decides: a global that stores view
    /// storage or may keep a lend of what the owners hold (a view, a pointer
    /// or a handle), an unknown global, and every initializer of a program
    /// whose own code handles a pointer to view or pointer storage. Every
    /// other initializer releases its owners right after its own store.
    pub(super) fn init_keeps_owners(&self) -> bool {
        self.planned_only(self.init_plan.map(|plan| plan.keeps_owners))
    }

    /// The init local holding the owned slot `slot`, with the recipe the
    /// plan releases the slot with and the local's type.
    pub(super) fn init_slot_owner(&self, slot: &clc_front::backend::ir::SlotId) -> Option<(String, clc_front::backend::ir::RecipeId, Ty)> {
        self.init_slot_owners
            .iter()
            .find(|(known, _, _, _)| known == slot)
            .and_then(|(_, owner, recipe, ty)| Some((owner.clone(), (*recipe)?, ty.clone())))
    }

    /// Registers an init local whose owned value the release pass frees,
    /// with the expression whose value it holds.
    pub(super) fn register_init_owner(&mut self, name: String, ty: Ty) {
        let occurrence = self.init_local_occurrences.get(&name).copied().flatten();
        self.init_owners.push((name, occurrence, ty));
    }

    /// Notes the init local and the position, spelled `.field` and `[index]`
    /// (`[?]` for a run-time index), a move-out statement empties.
    pub(super) fn note_init_move_out(&mut self, statement: &str, local: &str, path: String) {
        self.init_move_outs.insert(statement.to_owned(), (local.to_owned(), path.clone()));
    }

    /// Writes a move-out statement that empties a read position after the
    /// initializer's store, where the plan empties it.
    pub(super) fn push_init_move_out(&mut self, move_out: &str) {
        // The statement empties a position of an owned slot the plan clears
        // or keeps for the binding's view.
        let planned = self.init_move_outs.get(move_out).cloned().and_then(|(local, path)| {
            let plan = self.init_plan?;
            let position = self.init_owners.iter().position(|(owner, _, _)| *owner == local);
            let slot = position
                .and_then(|position| position.checked_sub(self.init_slot_base))
                .and_then(|index| plan.registered().get(index));
            Some(slot.is_some_and(|slot| {
                plan.clears().iter().chain(plan.kept()).any(|clear| clear.slot == *slot && clear.path == path)
            }))
        });
        if !self.planned_only(planned) {
            return;
        }
        self.push(&format!("    {move_out};"));
    }

    /// The constant projection steps from a literal root to a stored value.
    ///
    /// A run-time index or a root that is already a call or a bound local has
    /// no constant path; the caller then keeps the previous whole-retention
    /// behavior. The steps are outermost-first, matching the source spelling.
    pub(super) fn init_projection_steps(value: &Value) -> Option<Vec<InitStep>> {
        let mut steps = Vec::new();
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(InitStep::Field(name.clone()));
                    cursor = base;
                }
                ValueKind::Index { base, index } => {
                    let ValueKind::Int(position) = index.kind else {
                        return None;
                    };
                    steps.push(InitStep::Index(usize::try_from(position).ok()?));
                    cursor = base;
                }
                _ => break,
            }
        }
        if !matches!(cursor.kind, ValueKind::StructLit { .. }) {
            return None;
        }
        steps.reverse();
        Some(steps)
    }

    /// The selection for a global view initializer.
    ///
    /// Only a literal root with at least one constant step can identify which
    /// backing is stored; anything else retains every backing.
    pub(super) fn view_select(value: &Value) -> ViewSelect {
        match Self::init_projection_steps(value) {
            Some(steps) if !steps.is_empty() => ViewSelect::Path(steps),
            _ => ViewSelect::Whole,
        }
    }

}
