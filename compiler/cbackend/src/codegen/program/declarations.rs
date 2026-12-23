//! Closure, box, handle, enum, struct, prototype and global declarations.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ir::{self, BodyPlan, CaptureKind};
use clc_front::backend::types::{substitute_instance, Ty, TyKind};

use super::super::types::{
    c_type, declarator, declared_type, environment_parameter, function_type, scalar_of, type_key,
};
use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::item::{CItem, Storage};
use super::super::ctree::print;
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::Emitter;

use super::struct_units::{StructUnit, collect_value_deps, order_struct_units};

impl<'a> Emitter<'a> {
    /// Writes the environment and two-word callable structs of every capturing
    /// lambda.
    ///
    /// The environment holds one field per recorded capture: the copied value
    /// for a `Copy` capture, or a pointer to the captured place for a borrow.
    /// The callable pairs the lifted function pointer with an environment
    /// pointer. A lambda in a generic body gets one pair per enclosing
    /// instance, named with the instance key, so the environment a creation
    /// site builds matches the specialized function it passes to. Both are
    /// emitted before the prototypes, because a closure-typed parameter
    /// appears there.
    pub(in crate::codegen) fn emit_closure_declarations(&mut self) {
        // One environment and callable struct per capturing site, or per
        // specialization when the site's enclosing instance changes the
        // capture or parameter types.
        let mut units: Vec<(usize, Option<(BTreeMap<String, Ty>, String)>)> = Vec::new();
        for emission in self.lifted_emissions() {
            if !emission.capturing {
                continue;
            }
            let key = emission.body.key().map(str::to_owned);
            units.push((emission.site, key.map(|key| (emission.body.substitution().clone(), key))));
        }
        for (site, instance) in units {
            let Some(info) = self.closure(site) else {
                continue;
            };
            let subst = instance
                .as_ref()
                .map(|(subst, _)| subst.clone())
                .unwrap_or_default();
            let key = instance.as_ref().map(|(_, key)| key.as_str());
            let env_name = CIdent::environment(site, key);
            let closure_name = CTypeName::closure(site, key);
            let closure_name = closure_name.as_str();
            self.push(&format!("struct {env_name} {{"));
            for capture in &info.captures {
                let field = &capture.name;
                let captured = super::super::substitute_in(&capture.ty, &subst);
                let ty = match capture.mode {
                    CaptureKind::Copy => captured,
                    CaptureKind::ReadOnlyBorrow | CaptureKind::WriteBorrow => Ty::raw(captured),
                };
                let member = super::super::member_c_name(field);
                self.push(&format!("    {};", declarator(&ty, &member, self.types)));
            }
            self.push("};");
            // The field's declarator shares the lifted function's signature
            // builder, so the environment prefix, a by-value fixed-array
            // return's hidden destination, and a nested func-typed return all
            // spell the same way on both sides.
            let params = info
                .params
                .iter()
                .map(|ty| CDeclarator::unnamed(declared_type(&super::super::substitute_in(ty, &subst), self.types)));
            let params = std::iter::once(environment_parameter(site, key)).chain(params).collect();
            let returns = super::super::substitute_in(&info.returns, &subst);
            let pointer = CType::attached_pointer(function_type(&returns, params, self.types));
            let field = print::declarator(&CDeclarator::named(pointer, CIdent::member("fn")), closure_name);
            self.push(&format!("typedef struct {closure_name} {{"));
            self.push(&format!("    {field};"));
            self.push(&format!("    struct {env_name} *env;"));
            self.push(&format!("}} {closure_name};"));
            self.push("");
        }
    }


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
            self.push(&format!("typedef void *Cl{};", clc_front::backend::types::type_component(name)));
        }
        self.push("");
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

    /// Writes the forward typedef of every emitted struct.
    ///
    /// A non-generic struct is emitted once under its bare name; a generic
    /// struct is emitted once per instantiation the program uses. The forward
    /// typedef declares the tag alone, so a pointer field can name a struct
    /// whose definition follows, and the slice typedefs can name struct
    /// elements whose definitions follow.
    pub(in crate::codegen) fn emit_struct_forward_typedefs(&mut self) {
        let lines: Vec<String> = self
            .struct_units()
            .iter()
            .map(|unit| format!("typedef struct {s} {s};", s = unit.symbol))
            .collect();
        if lines.is_empty() {
            return;
        }
        for line in &lines {
            self.push(line);
        }
        self.push("");
    }

    /// Writes one definition per emitted struct, dependencies first.
    ///
    /// A definition is ordered after every struct it embeds by value, and
    /// after the enum typedefs and slice typedefs it names.
    pub(in crate::codegen) fn emit_struct_definitions(&mut self) {
        let mut lines: Vec<String> = Vec::new();
        for unit in self.struct_units() {
            lines.push(format!("struct {} {{", unit.symbol));
            for (name, ty, volatile) in &unit.fields {
                let qualifier = if *volatile { "volatile " } else { "" };
                let member = super::super::member_c_name(name);
                lines.push(format!("    {qualifier}{};", declarator(ty, &member, self.types)));
            }
            lines.push("};".to_owned());
            // The empty value of a struct is a zeroed temporary returned
            // through a helper, exactly like the view helpers: the
            // C99-subset contract forbids the compound literal an empty
            // return would otherwise spell. The temporary is cleared with
            // the shim's `cl_zero` (a `memset`) rather than a `{0}`
            // initializer, which the C compiler would expand through every
            // nested member: on a deep chain of structs that expansion makes
            // the build time grow with the cube of the depth.
            lines.push(format!(
                "static inline {} cl_zero_{}(void)",
                unit.symbol, unit.symbol
            ));
            lines.push("{".to_owned());
            lines.push(format!("    {} value;", unit.symbol));
            lines.push("    cl_zero(&value);".to_owned());
            lines.push("    return value;".to_owned());
            lines.push("}".to_owned());
            lines.push(String::new());
        }
        for line in &lines {
            self.push(line);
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
                .ownership
                .struct_instances()
                .iter()
                .filter(|instance| instance.name == decl.name)
            {
                units.push(self.struct_unit(decl, &instance.args));
            }
        }
        units
    }

    /// Builds the definition of one struct: a non-generic declaration or one
    /// generic instance with its parameters substituted.
    pub(super) fn struct_unit(&self, decl: &ir::StructDecl, args: &[Ty]) -> StructUnit {
        let mut fields = Vec::with_capacity(decl.fields.len());
        let symbol = if decl.type_params.is_empty() {
            format!("Cl{}", clc_front::backend::types::type_component(&decl.name))
        } else {
            format!(
                "Cl{}",
                type_key(&Ty::struct_with(decl.name.clone(), args.to_vec()))
            )
        };
        let mut deps: Vec<String> = Vec::new();
        for field in &decl.fields {
            let ty = substitute_instance(&field.ty, &decl.type_params, args);
            collect_value_deps(&ty, &mut deps, self.types);
            fields.push((field.name.clone(), ty, field.volatile));
        }
        StructUnit {
            symbol,
            fields,
            deps,
        }
    }

    /// Writes the typedef of one enum over its backing integer type.
    ///
    /// No member is written as a macro: each use is emitted as its folded
    /// value.
    pub(in crate::codegen) fn emit_enum(&mut self, decl: &ir::EnumDecl) {
        self.push(&format!(
            "typedef {} Cl{};",
            c_type(&decl.typedef_backing, self.types),
            clc_front::backend::types::type_component(&decl.name)
        ));
        self.push("");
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
        let mut lines: Vec<String> = Vec::new();
        // A synchronous hook's trampoline and wrapper are used from the body
        // that writes the call, so both need a prototype before the bodies.
        let mut hook_trampolines = BTreeSet::new();
        for wrapper in self.hooks() {
            for callback in &wrapper.callbacks {
                if hook_trampolines.insert(callback.hook_id) {
                    lines.push(format!(
                        "static {};",
                        self.hook_trampoline_signature(callback)
                    ));
                }
            }
        }
        for wrapper in self.hooks() {
            let signature = self.ffi_function_declarator(
                &wrapper.returns,
                self.hook_wrapper_params(wrapper),
                &CIdent::hook_wrapper(wrapper.id),
            );
            lines.push(format!("static {signature};"));
        }
        for decl in &self.declarations.ffi {
            lines.push(format!("{};", self.ffi_signature(decl)));
        }
        if prototypes.is_empty() && lines.is_empty() {
            return;
        }
        for (storage, signature) in prototypes {
            self.item(&CItem::prototype(storage, signature));
        }
        for line in lines {
            self.push(&line);
        }
        self.push("");
    }

    /// Builds the C prototype of one `ffi` declaration.
    ///
    /// An `ffi` signature lowers through the ABI mapping, so a parameter mode
    /// never shapes it: the declared type alone fixes the C type. The
    /// parameters are unnamed because the prototype only declares the ABI.
    pub(in crate::codegen) fn ffi_signature(&self, decl: &ir::FfiDecl) -> String {
        let ret_c = self.ffi_c_type(&decl.returns);
        let mut params: Vec<String> = decl.params.iter().map(|param| self.ffi_c_type(&param.ty)).collect();
        if params.is_empty() {
            params.push("void".to_owned());
        }
        format!("{ret_c} {}({})", decl.id.name, params.join(", "))
    }

    /// The C ABI type of an `ffi` type, resolving an enum's backing scalar.
    ///
    /// A function-pointer type recurses so a nested enum or function pointer
    /// keeps the same spelling the trampoline and wrapper use.
    pub(in crate::codegen) fn ffi_c_type(&self, ty: &Ty) -> String {
        if let TyKind::Func(signature) = &self.substitute(ty).kind {
            return self.ffi_function_pointer_type(signature);
        }
        print::ty(&self.ffi_ctype(ty), "an ffi type")
    }

    /// The node of [`Self::ffi_c_type`].
    pub(in crate::codegen) fn ffi_ctype(&self, ty: &Ty) -> CType {
        crate::abi::ffi_ctype(&self.substitute(ty), &|name| {
            self.declarations.enums.get(name).and_then(|decl| decl.abi_backing.as_ref()).and_then(scalar_of)
        })
    }

    /// The unnamed C function-pointer type of an `ffi` callback signature.
    pub(super) fn ffi_function_pointer_type(&self, signature: &clc_front::backend::types::FuncTy) -> String {
        let returns = self.ffi_c_type(&signature.returns);
        let params: Vec<String> = signature
            .params
            .iter()
            .map(|param| self.ffi_c_type(&param.ty))
            .collect();
        if params.is_empty() {
            format!("{returns} (*)(void)")
        } else {
            format!("{returns} (*)({})", params.join(", "))
        }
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
            let symbol = self.global_symbol(id);
            let empty = self.empty_state(&global.ty);
            let qualifier = if global.volatile { "volatile " } else { "" };
            self.push(&format!(
                "static {qualifier}{} = {};",
                declarator(&global.ty, &symbol, self.types),
                empty
            ));
        }
        self.push("");
    }

}
