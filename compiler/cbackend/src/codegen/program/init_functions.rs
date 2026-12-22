//! Module initializer functions rendered from the front end's IR bodies.

use super::super::types::{declarator, mangle_module};
use super::super::{sanitize_identifier, Emitter};

impl<'a> Emitter<'a> {
    /// Writes the `cl_init_<module>` functions in topological order from
    /// their front-end IR bodies.
    pub(in crate::codegen) fn emit_init_functions(&mut self) {
        self.body = None;
        self.body_plan = None;
        self.sites = clc_front::backend::ir::SiteIndex::default();
        for module_name in &self.declarations.init_order {
            if let Some(function) = self.ownership.initializer_function(module_name) {
                self.emit_ir_init_function(module_name, function);
            } else {
                self.emit_empty_init_function(module_name);
            }
        }
    }

    /// Writes an empty initializer for a module with no module-level bindings.
    fn emit_empty_init_function(&mut self, module_name: &str) {
        if let Some(span) = self.declarations.module(module_name).map(|module| module.span) {
            self.emit_line_directive(span);
        }
        self.push(&format!(
            "static void cl_init_{}(void)",
            mangle_module(module_name)
        ));
        self.push("{");
        self.push("}");
        self.push("");
    }

    /// Writes an IR-lowered initializer body with the ordinary IR statement
    /// renderer.
    fn emit_ir_init_function(&mut self, module_name: &str, function: &'a clc_front::backend::ir::Function) {
        if let Some(span) = self.declarations.module(module_name).map(|module| module.span) {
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
        self.module_initializer = true;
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
            self.reset_statement_lines();
            for instr in &function.blocks[function.entry].statements {
                match &instr.statement {
                    clc_front::backend::ir::Statement::Nop
                    | clc_front::backend::ir::Statement::ScopeEnd { .. } => {}
                    statement => self.emit_statement(instr.span, statement),
                }
            }
            self.end_statement_lines();
        }
        self.function = None;
        self.module_initializer = false;
        self.push("}");
        self.push("");
    }
}
