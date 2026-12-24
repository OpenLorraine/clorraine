//! The typedefs of handles and enums, the units of structs, and the
//! declarations of functions, `ffi` functions and globals.

use std::collections::BTreeSet;

use clc_ir::decls;
use clc_ir::plan::BodyPlan;
use clc_ir::types::{substitute_instance, type_component, Ty};

use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::item::{CItem, Storage};
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::types::{declared_type, scalar_of, struct_name, value_type};
use super::super::Emitter;

use super::struct_units::{StructUnit, collect_value_deps, order_struct_units};

impl<'a> Emitter<'a> {
    /// Writes an opaque typedef for each user handle with no contract type.
    pub(in crate::codegen) fn emit_handle_typedefs(&mut self) {
        let mut names = self
            .declarations
            .handles
            .iter()
            .filter(|name| crate::abi::contract_handle(name).is_none())
            .peekable();
        if names.peek().is_none() {
            return;
        }
        for name in names {
            let handle = CTypeName::nominal(&type_component(name));
            let pointer = CType::attached_pointer(CType::name(CTypeName::builtin("void")));
            self.item(&CItem::typedef(CDeclarator::named(pointer, CIdent::type_tag(&handle))));
        }
        self.item(&CItem::blank());
    }

    /// Writes the enum typedefs.
    ///
    /// An enum typedef precedes every struct definition (a field may name an
    /// enum), every slice typedef (an element may be an enum), and every
    /// function body that reads an enum value.
    pub(in crate::codegen) fn emit_enum_typedefs(&mut self) {
        for decl in self.declarations.enums.values() {
            self.emit_enum(decl);
        }
    }

    /// One [`StructUnit`] per emitted struct definition, in an order where a
    /// struct embedded by value is defined before its user; built once per
    /// emission.
    pub(in crate::codegen) fn struct_units(&self) -> &[StructUnit] {
        self.struct_unit_cache
            .get_or_init(|| order_struct_units(self.unordered_struct_units()))
    }

    /// One [`StructUnit`] per emitted struct definition, in declaration
    /// order with each generic's instances after its declaration.
    pub(in crate::codegen) fn unordered_struct_units(&self) -> Vec<StructUnit> {
        let mut units: Vec<StructUnit> = Vec::new();
        for decl in self.declarations.structs.values() {
            if decl.type_params.is_empty() {
                units.push(self.struct_unit(decl, &[]));
                continue;
            }
            for instance in self
                .program
                .struct_instances
                .iter()
                .chain(&self.declarations.initializer_structs)
                .filter(|instance| instance.name == decl.name)
            {
                units.push(self.struct_unit(decl, &instance.args));
            }
        }
        units
    }

    /// Builds the definition of one struct: a non-generic declaration or one
    /// generic instance with its parameters substituted.
    pub(super) fn struct_unit(&self, decl: &decls::StructDecl, args: &[Ty]) -> StructUnit {
        let mut fields = Vec::with_capacity(decl.fields.len());
        let name = struct_name(&Ty::struct_with(decl.name.clone(), args.to_vec()));
        let mut deps = Vec::new();
        for field in &decl.fields {
            let ty = substitute_instance(&field.ty, &decl.type_params, args);
            collect_value_deps(&ty, &mut deps);
            fields.push((field.name.clone(), ty, field.volatile));
        }
        StructUnit {
            name,
            fields,
            deps,
        }
    }

    /// Writes the typedef of one enum over its backing integer type.
    ///
    /// No member is written as a macro: each use is emitted as its folded
    /// value.
    pub(in crate::codegen) fn emit_enum(&mut self, decl: &decls::EnumDecl) {
        let name = CIdent::type_tag(&CTypeName::nominal(&type_component(&decl.name)));
        let backing = value_type(&decl.typedef_backing, self.types);
        self.items([CItem::typedef(CDeclarator::named(backing, name)), CItem::blank()]);
    }

    /// Writes a prototype for every emitted function and `ffi` declaration.
    pub(in crate::codegen) fn emit_prototypes(&mut self) {
        let mut prototypes: Vec<(Storage, CDeclarator)> = Vec::new();
        for decl in self.declarations.functions.values() {
            if !decl.type_params.is_empty() {
                continue;
            }
            prototypes.push(self.function_signature(decl));
        }
        for (body, name, key) in self.instance_bodies() {
            let Some(decl) = self.origin_function(body.origin()) else {
                continue;
            };
            let symbol = self.instance_symbol(name, key);
            let forms = self.instance_plan(name, key).map(BodyPlan::parameter_forms);
            prototypes.push(self.signature_with_symbol(decl, body.substitution(), forms, &symbol));
        }
        // A lifted lambda is used from the body that writes it, which is
        // printed before the lifted function's own definition, so it needs a
        // prototype too. A specialized prototype takes the instance's
        // concrete types so they match the creation site's value.
        for emission in self.lifted_emissions() {
            let symbol = emission.symbol();
            let signature = self.lifted_signature(emission.body, emission.site, emission.capturing, &symbol);
            prototypes.push((Storage::Static, signature));
        }
        // A synchronous hook's trampoline and wrapper are used from the body
        // that writes the call, so both need a prototype before the bodies.
        let mut hook_trampolines = BTreeSet::new();
        for wrapper in self.hooks() {
            for callback in &wrapper.callbacks {
                if hook_trampolines.insert(callback.hook_id) {
                    prototypes.push((Storage::Static, self.hook_trampoline_signature(callback)));
                }
            }
        }
        for wrapper in self.hooks() {
            prototypes.push((Storage::Static, self.hook_wrapper_signature(wrapper)));
        }
        for decl in &self.declarations.ffi {
            let signature = CDeclarator::named(self.ffi_function_type(decl), CIdent::ffi(&decl.id.name));
            prototypes.push((Storage::External, signature));
        }
        if prototypes.is_empty() {
            return;
        }
        for (storage, signature) in prototypes {
            self.item(&CItem::prototype(storage, signature));
        }
        self.item(&CItem::blank());
    }

    /// The C function type of one `ffi` declaration.
    ///
    /// An `ffi` signature lowers through the ABI mapping, so a parameter mode
    /// never shapes it: the declared type alone fixes the C type. The
    /// parameters are unnamed because the prototype only declares the ABI.
    pub(in crate::codegen) fn ffi_function_type(&self, decl: &decls::FfiDecl) -> CType {
        let params = decl.params.iter().map(|param| CDeclarator::unnamed(self.ffi_ctype(&param.ty))).collect();
        CType::function(self.ffi_ctype(&decl.returns), params)
    }

    /// The C ABI type of an `ffi` type, resolving an enum's backing scalar.
    pub(in crate::codegen) fn ffi_ctype(&self, ty: &Ty) -> CType {
        crate::abi::ffi_ctype(&self.substitute(ty), &|name| {
            self.declarations.enums.get(name).and_then(|decl| decl.abi_backing.as_ref()).and_then(scalar_of)
        })
    }

    /// Writes the module-level variables with empty-state initializers.
    ///
    /// A `volatile let` keeps its C `volatile` qualifier so the compiler does
    /// not fold, cache, or reorder accesses to memory another agent can change.
    pub(in crate::codegen) fn emit_globals(&mut self) {
        if self.declarations.globals.is_empty() {
            return;
        }
        for (id, global) in &self.declarations.globals {
            let variable = CDeclarator::named(declared_type(&global.ty, self.types), self.global_symbol(id));
            let empty = self.empty_value(&global.ty);
            self.item(&CItem::global(Storage::Static, variable, global.volatile, Some(empty)));
        }
        self.item(&CItem::blank());
    }
}
