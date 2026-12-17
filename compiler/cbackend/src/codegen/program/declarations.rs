//! Closure, box, handle, enum, struct, prototype and global declarations.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ast::{
    EnumDecl, Item, StructDecl,
};
use clc_front::backend::ir::{
    BodyPlan, Origin, RecipeId, RecipeKind,
};
use clc_front::backend::types::{resolve_ty, substitute_instance, CaptureMode, Ty, TyKind};

use super::super::types::{
    c_type, declarator, function_declarator, scalar_of, type_key,
};
use super::super::Emitter;

use super::struct_units::{StructUnit, collect_value_deps, decayed_array_parameter, order_struct_units};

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
            let Some(info) = self.sema.closures().get(&site) else {
                continue;
            };
            let subst = instance
                .as_ref()
                .map(|(subst, _)| subst.clone())
                .unwrap_or_default();
            let env_name = match &instance {
                Some((_, key)) => format!("ClEnv_{site}__{key}"),
                None => format!("ClEnv_{site}"),
            };
            let closure_name = match &instance {
                Some((_, key)) => format!("ClClosure_{site}__{key}"),
                None => format!("ClClosure_{site}"),
            };
            self.push(&format!("struct {env_name} {{"));
            for capture in &info.captures {
                let field = &capture.name;
                let captured = super::super::substitute_in(&capture.ty, &subst);
                let ty = match capture.mode {
                    CaptureMode::Copy => captured,
                    CaptureMode::ReadOnlyBorrow | CaptureMode::WriteBorrow => Ty::raw(captured),
                };
                let member = super::super::member_c_name(field);
                self.push(&format!("    {};", declarator(&ty, &member, self.types)));
            }
            self.push("};");
            // The field's declarator shares the lifted function's signature
            // builder, so the environment prefix, a by-value fixed-array
            // return's hidden destination, and a nested func-typed return all
            // spell the same way on both sides.
            let params: Vec<String> = info
                .params
                .iter()
                .map(|ty| {
                    declarator(&super::super::substitute_in(ty, &subst), "", self.types)
                        .trim()
                        .to_owned()
                })
                .collect();
            let returns = super::super::substitute_in(&info.returns, &subst);
            let field = function_declarator(
                &returns,
                params,
                "(*fn)",
                Some(format!("struct {env_name} *__env")),
                self.types,
            );
            self.push(&format!("typedef struct {closure_name} {{"));
            self.push(&format!("    {field};"));
            self.push(&format!("    struct {env_name} *env;"));
            self.push(&format!("}} {closure_name};"));
            self.push("");
        }
    }

    /// Writes the allocation and recursive drop helpers for `Box<T>`.
    ///
    /// One pair per concrete element type, sorted by the element key so the
    /// output is deterministic. The prototypes precede every definition, so
    /// two helpers that drop each other (an `A`/`B` boxed pair) are valid C99.
    /// `static inline` keeps an unused pair warning-free. The drop helper's
    /// parameter has the reserved spelling `__cl_box`, so a user or `ffi`
    /// function named `box` (a handle's deleter) stays callable in its body.
    pub(in crate::codegen) fn emit_box_helpers(&mut self) {
        // Each boxed element's box recipe names how its helper releases the
        // element.
        let mut elements: BTreeMap<String, (Ty, Option<RecipeId>)> = BTreeMap::new();
        for recipe in self.action.map(|plan| plan.box_helpers()).unwrap_or_default() {
            let RecipeKind::Box { element: element_recipe } = self.recipe(*recipe).kind() else {
                continue;
            };
            let TyKind::Box(element) = &self.recipe_type(*recipe).kind else {
                continue;
            };
            elements
                .entry(type_key(element))
                .or_insert_with(|| ((**element).clone(), *element_recipe));
        }
        let (struct_helpers, array_helpers) = self.planned_drop_helpers();
        if elements.is_empty() && struct_helpers.is_empty() && array_helpers.is_empty() {
            return;
        }
        // Every prototype comes first, so helpers that call each other (a
        // box helper, the struct helper of its element, and the box helper
        // that struct holds) are valid in any order.
        for key in elements.keys() {
            self.push(&format!("static inline void *cl_box_alloc__{key}(void);"));
            self.push(&format!("static inline void cl_box_drop__{key}(void *__cl_box);"));
        }
        for (key, recipe) in &struct_helpers {
            let ty = self.recipe_type(*recipe);
            self.push(&format!("static inline int cl_drop__{key}({} *__cl_p);", c_type(ty, self.types)));
        }
        for (key, recipe) in &array_helpers {
            let parameter = decayed_array_parameter(self.recipe_type(*recipe), "__cl_p", self.types);
            self.push(&format!("static inline int cl_drop_arr__{key}({parameter});"));
        }
        self.push("");
        for (key, (element, element_recipe)) in &elements {
            let pointer = c_type(&Ty::raw(element.clone()), self.types);
            let element_c = declarator(element, "", self.types).trim().to_owned();
            self.push(&format!("static inline void *cl_box_alloc__{key}(void)"));
            self.push("{");
            self.push(&format!("    return cl_box_alloc(sizeof({element_c}));"));
            self.push("}");
            self.push(&format!("static inline void cl_box_drop__{key}(void *__cl_box)"));
            self.push("{");
            self.push("    if (!__cl_box) { return; }");
            let place = format!("(*({pointer})__cl_box)");
            if let Some(recipe) = element_recipe {
                self.emit_release(&place, *recipe);
            }
            self.push("    cl_box_free(__cl_box);");
            self.push("}");
            self.push("");
        }
        for (key, recipe) in &struct_helpers {
            let ty = self.recipe_type(*recipe);
            self.push(&format!("static inline int cl_drop__{key}({} *__cl_p)", c_type(ty, self.types)));
            self.push("{");
            let outer = std::mem::replace(&mut self.used_names, BTreeSet::from(["__cl_p".to_owned()]));
            self.emit_struct_helper_body("(*__cl_p)", *recipe);
            self.used_names = outer;
            self.push("    return 0;");
            self.push("}");
            self.push("");
        }
        for (key, recipe) in &array_helpers {
            let Some((element, extents)) = self.array_helper_parts(*recipe) else {
                continue;
            };
            let parameter = decayed_array_parameter(self.recipe_type(*recipe), "__cl_p", self.types);
            self.push(&format!("static inline int cl_drop_arr__{key}({parameter})"));
            self.push("{");
            let outer = std::mem::replace(&mut self.used_names, BTreeSet::from(["__cl_p".to_owned()]));
            let indices: Vec<String> = extents.iter().map(|_| self.unique_local("__cl_i")).collect();
            for (level, (index, extent)) in indices.iter().zip(extents).enumerate() {
                let indent = "    ".repeat(level + 1);
                self.push(&format!("{indent}usize {index} = 0;"));
                self.push(&format!("{indent}while ({index} < {extent}) {{"));
            }
            let place: String = std::iter::once("__cl_p".to_owned()).chain(indices.iter().map(|index| format!("[{index}]"))).collect();
            self.emit_release(&place, element);
            for (level, index) in indices.iter().enumerate().rev() {
                let indent = "    ".repeat(level + 1);
                self.push(&format!("{indent}    {index} = {index} + 1;"));
                self.push(&format!("{indent}}}"));
            }
            self.used_names = outer;
            self.push("    return 0;");
            self.push("}");
            self.push("");
        }
    }

    /// Writes an opaque typedef for each user handle with no contract type.
    pub(in crate::codegen) fn emit_handle_typedefs(&mut self) {
        let mut names: BTreeSet<String> = BTreeSet::new();
        for module in self.modules.modules().values() {
            for item in &module.items {
                if let Item::Handle(decl) = item {
                    if crate::abi::contract_handle(&decl.name).is_none() {
                        names.insert(decl.name.clone());
                    }
                }
            }
        }
        if names.is_empty() {
            return;
        }
        for name in names {
            self.push(&format!("typedef void *Cl{};", clc_front::backend::types::type_component(&name)));
        }
        self.push("");
    }

    /// Writes the enum typedefs.
    ///
    /// An enum typedef precedes every struct definition (a field may name an
    /// enum), every slice typedef (an element may be an enum), and every
    /// function body that reads an enum value.
    pub(in crate::codegen) fn emit_enum_typedefs(&mut self) {
        let enums: Vec<&'a EnumDecl> = self.enums.values().map(|info| info.decl).collect();
        for decl in enums {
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
        for &decl in self.structs.values() {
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
    pub(super) fn struct_unit(&self, decl: &'a StructDecl, args: &[Ty]) -> StructUnit {
        let params: Vec<String> = decl.type_params.iter().map(|p| p.name.clone()).collect();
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
        let declared_fields = self.types.struct_fields(&decl.name);
        for (index, field) in decl.fields.iter().enumerate() {
            // The type table resolves imported type aliases in the declaring
            // module; the AST alone cannot recover the alias binding here.
            let ty = declared_fields
                .and_then(|fields| fields.get(index))
                .map(|(_, ty)| ty.clone())
                .unwrap_or_else(|| resolve_ty(&field.ty, &params, self.types.table));
            let ty = substitute_instance(&ty, &params, args);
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
    pub(in crate::codegen) fn emit_enum(&mut self, decl: &EnumDecl) {
        let backing = resolve_ty(&decl.backing, &[], self.types.table);
        self.push(&format!(
            "typedef {} Cl{};",
            c_type(&backing, self.types),
            clc_front::backend::types::type_component(&decl.name)
        ));
        self.push("");
    }

    /// Writes a prototype for every emitted function and `ffi` declaration.
    pub(in crate::codegen) fn emit_prototypes(&mut self) {
        let mut lines: Vec<String> = Vec::new();
        for info in self.functions.values() {
            if !info.decl.type_params.is_empty() {
                continue;
            }
            lines.push(format!("{};", self.function_signature(&info.module, info.decl)));
        }
        for (body, name, key) in self.instance_bodies() {
            let Origin::Instance { module, .. } = body.origin() else {
                continue;
            };
            let Some(info) = self.functions.get(&(module.clone(), name.to_owned())) else {
                continue;
            };
            let symbol = self.instance_symbol(name, key);
            let forms = self.instance_plan(name, key).map(BodyPlan::parameter_forms);
            lines.push(format!(
                "{};",
                self.signature_with_symbol(&info.module, info.decl, body.substitution(), forms, &symbol)
            ));
        }
        // A lifted lambda is used from the body that writes it, which is
        // printed before the lifted function's own definition, so it needs a
        // prototype too. A specialized prototype takes the instance's
        // concrete types so they match the creation site's value.
        for emission in self.lifted_emissions() {
            let symbol = emission.symbol();
            lines.push(format!(
                "{};",
                self.lifted_signature(emission.body, emission.site, emission.capturing, &symbol)
            ));
        }
        // A synchronous hook's trampoline and wrapper are used from the body
        // that writes the call, so both need a prototype before the bodies.
        let mut hook_trampolines = BTreeSet::new();
        for wrapper in self.ownership.hook_wrappers() {
            for callback in &wrapper.callbacks {
                if hook_trampolines.insert(callback.hook_id) {
                    lines.push(format!(
                        "static {};",
                        self.hook_trampoline_signature(callback)
                    ));
                }
            }
        }
        for wrapper in self.ownership.hook_wrappers() {
            let signature = self.ffi_function_declarator(
                &wrapper.returns,
                self.hook_wrapper_params(wrapper),
                &wrapper.name,
            );
            lines.push(format!("static {signature};"));
        }
        for module in self.modules.modules().values() {
            for item in &module.items {
                if let Item::Ffi(block) = item {
                    for signature in &block.decls {
                        lines.push(format!("{};", self.ffi_signature(signature)));
                    }
                }
            }
        }
        if lines.is_empty() {
            return;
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
    pub(in crate::codegen) fn ffi_signature(&self, signature: &clc_front::backend::ast::FuncSignature) -> String {
        let ret = resolve_ty(&signature.returns, &[], self.types.table);
        let ret_c = self.ffi_c_type(&ret);
        let mut params: Vec<String> = Vec::new();
        for param in &signature.params {
            let ty = resolve_ty(&param.ty, &[], self.types.table);
            params.push(self.ffi_c_type(&ty));
        }
        if params.is_empty() {
            params.push("void".to_owned());
        }
        format!("{ret_c} {}({})", signature.name, params.join(", "))
    }

    /// The C ABI type of an `ffi` type, resolving an enum's backing scalar.
    ///
    /// A function-pointer type recurses so a nested enum or function pointer
    /// keeps the same spelling the trampoline and wrapper use.
    pub(in crate::codegen) fn ffi_c_type(&self, ty: &Ty) -> String {
        let ty = self.substitute(ty);
        if let TyKind::Func(signature) = &ty.kind {
            return self.ffi_function_pointer_type(signature);
        }
        let backing = match &ty.kind {
            TyKind::Enum(name) => self.types.enum_backing(name).and_then(scalar_of),
            _ => None,
        };
        crate::abi::ffi_type_with(&ty, backing)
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
        if self.globals.is_empty() {
            return;
        }
        let globals: Vec<(String, String, Ty, bool)> = self
            .globals
            .values()
            .map(|global| {
                (
                    global.name.clone(),
                    global.module.clone(),
                    global.ty.clone(),
                    global.volatile,
                )
            })
            .collect();
        for (name, module, ty, volatile) in globals {
            let symbol = self.global_symbol(&module, &name);
            let empty = self.empty_state(&ty);
            let qualifier = if volatile { "volatile " } else { "" };
            self.push(&format!(
                "static {qualifier}{} = {};",
                declarator(&ty, &symbol, self.types),
                empty
            ));
        }
        self.push("");
    }

}
