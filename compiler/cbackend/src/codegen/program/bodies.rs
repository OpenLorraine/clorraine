//! Function-body dispatch, the entry stub and lifted emissions.

use clc_ir::{decls, graph};
use clc_ir::concrete::{ConcreteBody, Origin};

use super::super::ctree::expr::CExpr;
use super::super::ctree::ident::{CIdent, CTypeName, Helper};
use super::super::ctree::item::Storage;
use super::super::ctree::stmt::CStmt;
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Writes every prepared body in the front end's order: user functions
    /// in module and source order, then one body per generic instance, then
    /// the lifted lambdas (once when shared, once per enclosing instance when
    /// the body mentions a parameter).
    pub(in crate::codegen) fn emit_bodies(&mut self) {
        for (body, plan) in self.concrete.iter().zip(self.plans) {
            if matches!(body.origin(), Origin::Lifted { .. }) {
                self.emit_lifted_function(body, plan);
            } else if let Some(decl) = self.origin_function(body.origin()) {
                self.emit_function(decl, body, plan);
            }
        }
    }

    /// The declaration a prepared body comes from; none for a lifted lambda.
    pub(in crate::codegen) fn origin_function(&self, origin: &Origin) -> Option<&'a decls::FunctionDecl> {
        match origin {
            Origin::Declared { module, name } | Origin::Instance { module, name, .. } => {
                let id = decls::FunctionId { module: module.clone(), name: name.clone() };
                self.declarations.functions.get(&id)
            }
            Origin::Lifted { .. } => None,
        }
    }

    /// Writes the `int main(void)` stub that runs inits then the user `main`.
    pub(in crate::codegen) fn emit_entry_stub(&mut self) {
        let entry = self.declarations.entry.as_ref();
        // The call is always spelled `main`. A function that only an import
        // names `main` then reaches a symbol nothing declares, so the C build
        // fails instead of the program running that function (issue #349).
        let main = entry.map(|entry| self.user_symbol(&entry.function.module, "main"));
        // A module-private function is emitted `static`, so a helper no caller
        // reaches would fail `-Wunused-function`. Referencing each private
        // function once from the entry stub keeps the definition used without
        // a compiler extension. The reference is an address read inside a
        // `sizeof`, which is portable: both GCC and vbcc accept it, whereas a
        // bare `(void)fn;` cast is flagged by vbcc as a no-effect statement.
        let references = self.private_function_references();
        // The entry stub stands for the program's `main` declaration.
        if let Some(entry) = entry {
            self.emit_line_directive(entry.span);
        }
        let signature = CDeclarator::named(CType::function(CType::name(CTypeName::builtin("int")), Vec::new()), CIdent::runtime("main"));
        self.define(Storage::External, signature, |emitter| {
            let call = |name| CExpr::call(CExpr::name(name), Vec::new());
            for module in &emitter.declarations.init_order {
                emitter.statement(CStmt::expression(4, call(CIdent::helper(Helper::ModuleInit(module)))));
            }
            for symbol in &references {
                emitter.mark_address_used(symbol);
            }
            emitter.statement(CStmt::ret(4, Some(main.map_or(CExpr::integer(0), call))));
        });
    }

    /// The C symbols of every module-private function and generic instance.
    ///
    /// A generic template is not defined on its own, so only its concrete
    /// instances are referenced. An exported function already has external
    /// linkage and never triggers the unused-function warning.
    pub(super) fn private_function_references(&self) -> Vec<CIdent> {
        let mut symbols: Vec<CIdent> = Vec::new();
        for decl in self.declarations.functions.values() {
            if decl.exported || !decl.type_params.is_empty() {
                continue;
            }
            symbols.push(self.function_symbol(&decl.id));
        }
        for (_, name, key) in self.instance_bodies() {
            symbols.push(self.instance_symbol(name, key));
        }
        for emission in self.lifted_emissions() {
            symbols.push(emission.symbol());
        }
        symbols
    }

    /// The lifted lambda emissions this program needs, in the front end's
    /// order.
    ///
    /// A lifted function in a non-generic declaration, or one whose types never
    /// mention an enclosing parameter, keeps the single shared emission. A
    /// lifted function that mentions a parameter is emitted once per recorded
    /// enclosing specialization; with no recorded instance it is not emitted at
    /// all, because its body cannot be spelled with an unresolved parameter.
    /// The prepared program lists each (site, instance) once, so a site the
    /// loop's speculative pass lowered twice never redefines the environment
    /// struct, the closure typedef, or the lifted function.
    pub(in crate::codegen) fn lifted_emissions(&self) -> Vec<LiftedEmission<'a>> {
        self.concrete
            .iter()
            .filter_map(|body| {
                let Origin::Lifted { site, .. } = body.origin() else {
                    return None;
                };
                let capturing = self
                    .closure(*site)
                    .is_some_and(|closure| !closure.captures.is_empty());
                Some(LiftedEmission {
                    function: &self.program.functions[body.function()],
                    body,
                    site: *site,
                    capturing,
                })
            })
            .collect()
    }
}

/// One lifted lambda emission: the lifted function, its prepared body, its
/// site and whether it captures.
pub(in crate::codegen) struct LiftedEmission<'a> {
    /// The lifted function to write.
    pub(in crate::codegen) function: &'a graph::Function,
    /// The prepared body: the enclosing instance's key and substitution for
    /// a specialization (none for a shared emission) and the concrete types.
    pub(in crate::codegen) body: &'a ConcreteBody,
    /// The lambda site the lifted function came from.
    pub(super) site: usize,
    /// True when the lambda captures at least one binding.
    pub(super) capturing: bool,
}

impl LiftedEmission<'_> {
    /// The C symbol of the lifted function.
    pub(super) fn symbol(&self) -> CIdent {
        CIdent::lambda(self.site, self.body.key())
    }
}
