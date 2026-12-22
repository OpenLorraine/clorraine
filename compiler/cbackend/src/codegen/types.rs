//! C type surface and symbol naming for the emitter.
//!
//! The mapping is the codegen contract table: fixed-width typedefs, view
//! structs, contract-table handle types, user aggregates, and the FFI ABI. The
//! functions here are pure spellings: the program's planned parameter forms are
//! passed in, so a function type spells each
//! parameter the way the named-function ABI passes it, and no function
//! touches the output buffer.

use std::collections::BTreeMap;

use crate::abi;
use clc_front::backend::ast::ScalarType;
use clc_front::backend::ir::{ParameterForm, ParameterForms};
use clc_front::backend::types::{contains_param, ClosureTy, Ty, TyKind};

pub(super) use clc_front::backend::types::{type_key, view_element};

/// What a C spelling reads beside the type itself: the planned passing form of
/// every formal the program spells, so a function-pointer type passes each
/// parameter exactly as a named function of that signature does.
#[derive(Clone, Copy)]
pub(super) struct Spelling<'a> {
    /// The program's planned parameter forms.
    pub(super) forms: &'a ParameterForms,
}

/// Replaces the dots of a dotted module path with underscores.
pub(super) fn mangle_module(module: &str) -> String {
    module.replace('.', "_")
}

/// Every file-scope C identifier beginning with `cl_` that a runtime shim
/// defines.
///
/// A user definition emits `cl_<module>_<name>`, so a source name can spell a
/// shim function, typedef, or global. The emitter renames the user symbol when
/// that happens; this scan is the reserved side of the check. Only column-zero
/// lines are examined: a shim's local variables cannot collide with a
/// file-scope user symbol, and including them would rename harmless names.
/// Comments and string literals are skipped so documentation never reserves a
/// spelling. Functions, typedefs, globals, and object-like macros are all
/// tokenized the same way.
pub(super) fn runtime_symbols(text: &str) -> std::collections::BTreeSet<String> {
    let mut symbols = std::collections::BTreeSet::new();
    let mut in_block_comment = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if in_block_comment {
            if trimmed.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }
        if trimmed.starts_with("/*") {
            if !trimmed.contains("*/") {
                in_block_comment = true;
            }
            continue;
        }
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('*')
            || line.chars().next().is_some_and(char::is_whitespace)
        {
            continue;
        }
        let mut current = String::new();
        let mut in_string = false;
        let mut escaped = false;
        for ch in line.chars() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            if ch == '"' {
                in_string = true;
                current.clear();
            } else if ch.is_ascii_alphanumeric() || ch == '_' {
                current.push(ch);
            } else {
                if current.starts_with("cl_") {
                    symbols.insert(current.clone());
                }
                current.clear();
            }
        }
        if current.starts_with("cl_") {
            symbols.insert(current);
        }
    }
    symbols
}

/// True when a type is a view emitted as a value struct rather than a pointer.
///
/// `str`, `static str`, and slice arrays (`T[]`) lower to pointer-and-length
/// structs (`ClStr`, `ClSlice_T`), so their empty state is the zero struct, not
/// a null pointer. Handles, `raw`, and `cstring` already are C pointers and
/// keep the pointer spelling.
pub(super) fn is_struct_view(ty: &Ty) -> bool {
    matches!(ty.kind, TyKind::Str | TyKind::StaticStr)
        || matches!(&ty.kind, TyKind::Array { extents, .. } if extents.iter().any(Option::is_none))
}

/// The C helper name returning the empty value of a struct-typed view.
///
/// The helper is emitted next to the view typedefs, so an empty view in an
/// expression position obeys the C99-subset contract without a compound
/// literal. `None` for every other type, which spells its empty state as a
/// null pointer.
pub(super) fn zero_view_helper(ty: &Ty) -> Option<String> {
    match &ty.kind {
        TyKind::Str | TyKind::StaticStr => Some("cl_zero_ClStr".to_owned()),
        TyKind::Array { extents, .. } if extents.iter().any(Option::is_none) => {
            Some(format!("cl_zero_ClSlice_{}", type_key(&view_element(ty))))
        }
        _ => None,
    }
}

/// True when a type's innermost array element is a struct.
///
/// A row-element type such as `P[2]` names the struct by value in the array
/// form of a slice's pointer declarator, so the struct must be complete when
/// the typedef is written; a plain pointer element only needs the forward
/// declaration.
pub(super) fn innermost_is_struct(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Array { element, .. } => innermost_is_struct(element),
        TyKind::Struct(..) => true,
        _ => false,
    }
}

/// The C spelling of a type in a value position.
pub(super) fn c_type(ty: &Ty, table: Spelling<'_>) -> String {
    match &ty.kind {
        TyKind::Void => "void".to_owned(),
        TyKind::Scalar(scalar) => scalar_c_type(*scalar).to_owned(),
        TyKind::Str | TyKind::StaticStr => "ClStr".to_owned(),
        TyKind::CString => "char *".to_owned(),
        // A pointer to a row keeps the row's extents attached to the pointer:
        // `T (*)[M]` points at a whole `T[M]`, while `T *` points at one `T`.
        TyKind::Raw(inner) => raw_pointer_type(inner, table),
        TyKind::Box(_) => "void *".to_owned(),
        TyKind::Handle(name) => handle_type(name),
        TyKind::Enum(name) => format!("Cl{}", clc_front::backend::types::type_component(name)),
        TyKind::Struct(name, args) => {
            if args.is_empty() {
                format!("Cl{}", clc_front::backend::types::type_component(name))
            } else {
                format!("Cl{}", type_key(ty))
            }
        }
        TyKind::Array { element, extents } => {
            if extents.iter().all(Option::is_some) {
                c_type(element, table)
            } else {
                format!("ClSlice_{}", type_key(&view_element(ty)))
            }
        }
        TyKind::Func(signature) => func_pointer_type(signature, table),
        TyKind::Closure(closure) => closure_type(closure),
        TyKind::Param(_) => format!("Cl{}", type_key(ty)),
        // The null literal's shape carries no C type of its own; it lowers to
        // the generic pointer its null value can inhabit. A non-nullable
        // unknown keeps the integer default.
        TyKind::Unknown if ty.nullable => "void *".to_owned(),
        TyKind::Unknown => "i32".to_owned(),
    }
}

/// The C spelling of a function-pointer type in a value position.
///
/// A `func` value is a C function pointer, so it can be stored in a field and
/// called through the field. An unnamed `ret (*)(params)` is a complete type
/// usable in casts and `sizeof`.
fn func_pointer_type(signature: &clc_front::backend::types::FuncTy, table: Spelling<'_>) -> String {
    function_declarator(
        &signature.returns,
        func_pointer_params(signature, table),
        "(*)",
        None,
        table,
    )
}

/// The spelling of a function-pointer declarator that names the pointer.
fn func_pointer_declarator(signature: &clc_front::backend::types::FuncTy, name: &str, table: Spelling<'_>) -> String {
    function_declarator(
        &signature.returns,
        func_pointer_params(signature, table),
        &format!("(*{name})"),
        None,
        table,
    )
}

/// The parameter declarations of a function pointer, without names.
///
/// A function-pointer type lists only each parameter's type, so the same
/// spelling fits a field, a cast, or a nested return. A parameter the plan
/// passes by address (a nullable out-slot, a struct lent in place) is the
/// pointer to the value, exactly as the named-function ABI spells it, and
/// every other parameter stays by value.
fn func_pointer_params(signature: &clc_front::backend::types::FuncTy, table: Spelling<'_>) -> Vec<String> {
    signature
        .params
        .iter()
        .map(|param| {
            if table.forms.form(&param.ty, param.mode) == ParameterForm::ByPointer {
                declarator(&Ty::raw(param.ty.clone()), "", table)
                    .trim()
                    .to_owned()
            } else {
                declarator(&param.ty, "", table).trim().to_owned()
            }
        })
        .collect()
}

/// Builds a full C function declarator with the shared ABI rules.
///
/// `name` is the declared name in place, so a nested declarator can be built
/// by passing an already-suffixed name: a function returning a function pointer
/// passes the pointer's own `name(params)` text. `params` are the rendered
/// parameter declarations and `env` is an optional leading environment
/// parameter (a capturing lambda's struct pointer). A fixed-array return
/// appends the hidden `__cl_ret` destination parameter and returns `void`,
/// exactly as the named-function ABI spells it; a function-typed return nests
/// the pointer declarator around the name.
pub(super) fn function_declarator(
    returns: &Ty,
    params: Vec<String>,
    name: &str,
    env: Option<String>,
    table: Spelling<'_>,
) -> String {
    let mut params = params;
    if let Some(env) = env {
        params.insert(0, env);
    }
    if returns.is_fixed_array() {
        params.push(declarator(returns, "__cl_ret", table));
        return format!("void {name}({})", parameter_list(params));
    }
    // A function returning a pointer to a row spells the row's extent on the
    // pointer declarator: `T (*name(...))[M]`. A pointer to a function pointer
    // needs one more star inside the declarator:
    // `T (**name(...))(...)`.
    if points_to_row_or_function(returns) {
        return declarator(returns, &format!("{name}({})", parameter_list(params)), table);
    }
    if let TyKind::Func(signature) = &returns.kind {
        let pointer = format!("(*{name}({}))", parameter_list(params));
        return function_declarator(
            &signature.returns,
            func_pointer_params(signature, table),
            &pointer,
            None,
            table,
        );
    }
    format!("{} {name}({})", c_type(returns, table), parameter_list(params))
}

/// Joins a rendered parameter list, spelling an empty list as `void`.
fn parameter_list(params: Vec<String>) -> String {
    if params.is_empty() {
        "void".to_owned()
    } else {
        params.join(", ")
    }
}

/// The C type of a handle: its contract ABI type, or an opaque `Cl<Name>`.
pub(super) fn handle_type(name: &str) -> String {
    if name == "String" {
        return "ClString".to_owned();
    }
    abi::contract_handle(name)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Cl{}", clc_front::backend::types::type_component(name)))
}

/// The C spelling of a pointer-to-array type: `T (*)[M]` for a fixed row.
///
/// A row address (`raw T[M]`) needs the extent suffix attached to the pointer,
/// not to the element type; `T (*)[M]` is a pointer to a whole row, while
/// `T *` is a pointer to one element. `None` for a non-array type or a slice,
/// which keeps the ordinary pointer spelling.
pub(super) fn pointer_to_array_type(row: &Ty, table: Spelling<'_>) -> Option<String> {
    pointer_to_array_declarator(row, "", table)
}

/// The C spelling of a pointer-to-array declarator that names the pointer:
/// `T (*name)[M]` for a fixed row. `None` when the inner type is not a fixed
/// array.
///
/// The row's own declarator is written around the pointer, so a row of
/// function pointers keeps both inside the element's parentheses:
/// `ret (*(*name)[M])(params)`.
pub(super) fn pointer_to_array_declarator(
    row: &Ty,
    name: &str,
    table: Spelling<'_>,
) -> Option<String> {
    row.is_fixed_array().then(|| declarator(row, &format!("(*{name})"), table))
}

/// True for a pointer whose targets end in a fixed array or a function.
///
/// C writes such a pointer around the declared name (`T (*name)[M]`,
/// `T (**name)(params)`), so a name, an extent or another star belongs inside
/// its parentheses and can never be appended to its finished text.
pub(super) fn points_to_row_or_function(ty: &Ty) -> bool {
    let TyKind::Raw(target) = &ty.kind else {
        return false;
    };
    target.is_fixed_array() || matches!(target.kind, TyKind::Func(_)) || points_to_row_or_function(target)
}

/// The C type of a raw pointer to `inner`.
///
/// A pointer to a row keeps the row extent (`T (*)[M]`). A pointer to a
/// function pointer needs the two indirections inside the declarator
/// (`T (**)(params)`), not an appended ` *`, which C rejects, and so does a
/// pointer to either. Every other pointee appends the ordinary pointer star.
fn raw_pointer_type(inner: &Ty, table: Spelling<'_>) -> String {
    if points_to_row_or_function(inner) {
        return declarator(inner, "*", table);
    }
    if let Some(array) = pointer_to_array_type(inner, table) {
        return array;
    }
    if let TyKind::Func(signature) = &inner.kind {
        return function_declarator(
            &signature.returns,
            func_pointer_params(signature, table),
            "(**)",
            None,
            table,
        );
    }
    format!("{} *", c_type(inner, table))
}

/// The C type of a scalar in generated code.
pub(super) fn scalar_c_type(scalar: ScalarType) -> &'static str {
    match scalar {
        ScalarType::I8 => "i8",
        ScalarType::I16 => "i16",
        ScalarType::I32 => "i32",
        ScalarType::U8 => "u8",
        ScalarType::U16 => "u16",
        ScalarType::U32 => "u32",
        ScalarType::Usize => "usize",
        ScalarType::Isize => "isize",
        ScalarType::Bool => "bool",
        ScalarType::F32 => "float",
        ScalarType::F64 => "double",
    }
}

/// A declaration of `name` with type `ty`, handling array suffixes.
pub(super) fn declarator(ty: &Ty, name: &str, table: Spelling<'_>) -> String {
    match &ty.kind {
        TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
            let mut suffix = String::new();
            for extent in extents {
                suffix.push_str(&format!("[{}]", extent.unwrap_or(0)));
            }
            // A function-pointer element keeps the array inside its own
            // declarator: the extents follow the name inside the pointer's
            // parentheses (`ret (*name[N])(params)`), because the element's
            // own text (`ret (*)(params)`) followed by an extent would declare
            // a function returning an array. A pointer to a row or to a
            // function pointer is written around its name the same way
            // (`T (*name[N])[M]`).
            if matches!(element.kind, TyKind::Func(_)) || points_to_row_or_function(element) {
                return declarator(element, &format!("{name}{suffix}"), table);
            }
            format!("{} {name}{suffix}", c_type(element, table))
        }
        TyKind::Raw(inner) => {
            // A pointer to a function pointer is a nested declarator: the
            // element's own `ret (*)(params)` text followed by `*name` would
            // declare a function returning a pointer, not a pointer to a
            // function pointer.
            if let TyKind::Func(signature) = &inner.kind {
                return func_pointer_declarator(signature, &format!("*{name}"), table);
            }
            if points_to_row_or_function(inner) {
                return declarator(inner, &format!("*{name}"), table);
            }
            pointer_to_array_declarator(inner, name, table)
                .unwrap_or_else(|| format!("{} *{name}", c_type(inner, table)))
        }
        TyKind::CString => format!("char *{name}"),
        TyKind::Func(signature) => func_pointer_declarator(signature, name, table),
        _ => format!("{} {name}", c_type(ty, table)),
    }
}

/// The initializer that puts a value in its empty state.
///
/// A droppable type's empty state is the all-zero pattern, so a hoisted
/// declaration starts safe and a later drop is a no-op. An enum is a scalar
/// typedef in C, so its empty state is `0` like any other scalar; braces
/// around it would fail a strict C build.
pub(super) fn empty_state(ty: &Ty) -> String {
    match &ty.kind {
        TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString | TyKind::Func(_) => "NULL".to_owned(),
        // The null literal's shape spells its empty state the way its
        // declaration type does, so the two agree.
        TyKind::Unknown if ty.nullable => "NULL".to_owned(),
        TyKind::Str | TyKind::StaticStr | TyKind::Struct(..) | TyKind::Closure(_) => "{0}".to_owned(),
        TyKind::Array { .. } => "{0}".to_owned(),
        _ => "0".to_owned(),
    }
}

/// The C struct name of a closure's two-word value.
///
/// A closure specialized for an enclosing instance carries the instance key in
/// its name, so two specializations of one site name different C structs.
pub(super) fn closure_type(closure: &ClosureTy) -> String {
    lambda_name(LambdaPart::Callable, closure.id, closure.instance.as_deref())
}

/// One of the C declarations a lambda site has.
#[derive(Clone, Copy)]
pub(super) enum LambdaPart {
    /// The lifted function.
    Function,
    /// The two-word struct of a capturing lambda: function and environment.
    Callable,
    /// The struct that holds a capturing lambda's captures.
    Environment,
}

/// The C name of one part of the lambda at `site`, emitted for the enclosing
/// instance `key` or, without one, once for every use.
///
/// Every declaration, creation site and call spells its names here, so the
/// environment a creation site builds is the one the lifted function takes.
pub(super) fn lambda_name(part: LambdaPart, site: usize, key: Option<&str>) -> String {
    let family = match part {
        LambdaPart::Function => "cl_lambda",
        LambdaPart::Callable => "ClClosure",
        LambdaPart::Environment => "ClEnv",
    };
    match key {
        Some(key) => format!("{family}_{site}__{key}"),
        None => format!("{family}_{site}"),
    }
}

/// The scalar a type denotes, when it is a scalar.
pub(super) fn scalar_of(ty: &Ty) -> Option<ScalarType> {
    match ty.kind {
        TyKind::Scalar(scalar) => Some(scalar),
        _ => None,
    }
}

/// Records every slice element type reachable from `ty`.
///
/// A function-pointer type spells its parameter and result types in C, so a
/// slice written only inside one (`func(Ov[]): u8`) still needs its typedef.
pub(super) fn collect_slice_types(ty: &Ty, found: &mut BTreeMap<String, Ty>) {
    match &ty.kind {
        TyKind::Array { element, extents } => {
            // A slice over a generic parameter has no concrete element type to
            // declare; its concrete instances add the typedefs they need. The
            // typedef is keyed by the view's element — the whole row for a
            // multi-extent view — so a written row slice and an inferred one
            // share the spelling.
            if extents.iter().any(Option::is_none) {
                let view_element = view_element(ty);
                if !contains_param(&view_element) {
                    found
                        .entry(type_key(&view_element))
                        .or_insert_with(|| view_element.clone());
                }
            }
            collect_slice_types(element, found);
        }
        TyKind::Raw(inner) => collect_slice_types(inner, found),
        TyKind::Func(signature) => {
            for param in &signature.params {
                collect_slice_types(&param.ty, found);
            }
            collect_slice_types(&signature.returns, found);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_paths_mangle_dots_to_underscores() {
        assert_eq!(mangle_module("Demo.Copy"), "Demo_Copy");
        assert_eq!(mangle_module("Main"), "Main");
    }

    #[test]
    fn empty_states_match_the_drop_contract() {
        assert_eq!(empty_state(&Ty::handle("File")), "NULL");
        assert_eq!(empty_state(&Ty::i32_ty()), "0");
        assert_eq!(
            empty_state(&Ty {
                kind: TyKind::Enum("Color".to_owned()),
                nullable: false,
            }),
            "0"
        );
        assert_eq!(
            empty_state(&Ty {
                kind: TyKind::Str,
                nullable: false,
            }),
            "{0}"
        );
    }

    #[test]
    fn struct_views_are_distinguished_from_pointer_likes() {
        let string_view = Ty {
            kind: TyKind::Str,
            nullable: true,
        };
        assert!(is_struct_view(&string_view));
        assert!(is_struct_view(&Ty::array(Ty::i32_ty(), vec![None])));
        assert!(!is_struct_view(&Ty::array(Ty::i32_ty(), vec![Some(2)])));
        assert!(!is_struct_view(&Ty::handle("String")));
        assert!(!is_struct_view(&Ty {
            kind: TyKind::CString,
            nullable: true,
        }));
        assert!(!is_struct_view(&Ty {
            kind: TyKind::Raw(Box::new(Ty::i32_ty())),
            nullable: true,
        }));
    }

    #[test]
    fn type_keys_distinguish_extent_lists() {
        assert_eq!(type_key(&Ty::i32_ty()), "i32");
        assert_eq!(type_key(&Ty::array(Ty::i32_ty(), vec![Some(2)])), "arr2_i32");
        assert_eq!(type_key(&Ty::array(Ty::i32_ty(), vec![Some(3)])), "arr3_i32");
        assert_eq!(
            type_key(&Ty::array(Ty::i32_ty(), vec![Some(2), Some(3)])),
            "arr2x3_i32"
        );
        assert_eq!(type_key(&Ty::array(Ty::i32_ty(), vec![None])), "slice_i32");
        assert_eq!(
            type_key(&Ty::array(
                Ty::struct_with("Pair", vec![Ty::i32_ty()]),
                vec![Some(2)]
            )),
            "arr2_Pair__i32"
        );
    }
}
