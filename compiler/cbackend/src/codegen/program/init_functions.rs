//! Module initializer functions rendered from the front end's IR bodies.

use std::collections::BTreeSet;

use clc_ir::{concrete, graph};
use clc_ir::types::Ty;

use super::super::ctree::expr::CExpr;
use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::item::Storage;
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Writes the `cl_init_<module>` functions in topological order from
    /// their front-end IR bodies.
    pub(in crate::codegen) fn emit_init_functions(&mut self) {
        self.body = None;
        self.body_plan = None;
        self.sites = concrete::SiteIndex::default();
        for module_name in &self.declarations.init_order {
            if let Some(function) = self.program.initializers.get(module_name) {
                self.emit_ir_init_function(module_name, function);
            } else {
                self.emit_empty_init_function(module_name);
            }
        }
    }

    /// Writes an empty initializer for a module with no module-level bindings.
    fn emit_empty_init_function(&mut self, module_name: &str) {
        self.define_initializer(module_name, |_| {});
    }

    /// Writes the initializer of a module at the line of its declaration.
    fn define_initializer(&mut self, module_name: &str, write: impl FnOnce(&mut Self)) {
        if let Some(span) = self.declarations.module(module_name).map(|module| module.span) {
            self.emit_line_directive(span);
        }
        let ty = CType::function(CType::name(CTypeName::builtin("void")), Vec::new());
        let signature = CDeclarator::named(ty, self.module_initializer_symbol(module_name));
        self.define(Storage::Static, signature, write);
    }

    /// Writes an IR-lowered initializer body with the ordinary IR statement
    /// renderer.
    fn emit_ir_init_function(&mut self, module_name: &str, function: &'a graph::Function) {
        self.open_body(function);
        self.name_locals(function);
        self.body = None;
        self.module_initializer = true;
        self.body_plan = self.program.plan.initializer_body(module_name);
        self.current_module = module_name.to_owned();
        self.return_ty = Ty::void();
        self.subst.clear();
        self.collect_cleanup(function);
        let has_cleanup = self.has_cleanup();
        self.define_initializer(module_name, |emitter| {
            emitter.declare_initializer_locals(function);
            if function.blocks.len() > 1 || has_cleanup {
                emitter.emit_structured_body(function, has_cleanup);
                return;
            }
            for instr in &function.blocks[function.entry].statements {
                match &instr.statement {
                    graph::Statement::Nop | graph::Statement::ScopeEnd { .. } => {}
                    statement => emitter.emit_statement(instr.span, statement),
                }
            }
        });
        self.function = None;
        self.module_initializer = false;
    }

    /// Declares the locals and temporaries of an initializer in their empty
    /// state, each marked as used.
    fn declare_initializer_locals(&mut self, function: &graph::Function) {
        let mut written = BTreeSet::new();
        for local in function.locals.iter().filter(|local| written.insert(local.name.clone())) {
            self.declare_used(&local.ty, self.local_ident(&local.name));
        }
        for (index, ty) in function.temps.iter().enumerate() {
            let ty = self.substitute(ty);
            self.declare_used(&self.stored_type(index as graph::TempId, &ty), CIdent::temp(index));
        }
    }

    /// Declares `name` in its empty state and marks it as used.
    fn declare_used(&mut self, ty: &Ty, name: CIdent) {
        let ty = self.substitute(ty);
        self.declare(4, &ty, &name, self.empty_value(&ty));
        self.mark_used(4, CExpr::name(name));
    }
}
