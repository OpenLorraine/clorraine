//! The C types of the program's types, and symbol naming for the emitter.
//!
//! The mapping is the codegen contract table: fixed-width typedefs, view
//! structs, contract-table handle types, user aggregates, and the FFI ABI. A
//! type is built as tree nodes; the program's planned parameter forms are
//! passed in, so a function type passes each parameter the way the
//! named-function ABI does, and no function touches the output.

use std::collections::BTreeMap;

use crate::abi;
use clc_front::backend::ast::ScalarType;
use clc_front::backend::ir::{ParameterForm, ParameterForms};
use clc_front::backend::types::{contains_param, type_component, FuncTy, Ty, TyKind};

use super::ctree::ident::{CIdent, CTypeName, Helper};
use super::ctree::print;
use super::ctree::ty::{CDeclarator, CType};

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
pub(super) fn zero_view_helper(ty: &Ty) -> Option<CIdent> {
    match &ty.kind {
        TyKind::Str | TyKind::StaticStr => Some(CIdent::helper(Helper::ZeroText)),
        TyKind::Array { extents, .. } if extents.iter().any(Option::is_none) => {
            Some(CIdent::helper(Helper::ZeroSlice(&type_key(&view_element(ty)))))
        }
        _ => None,
    }
}

/// The helper that returns the zero value of the struct type `ty`.
pub(super) fn zero_struct_helper(ty: &Ty) -> CIdent {
    CIdent::helper(Helper::ZeroStruct(struct_name(ty).as_str()))
}

/// The C type name of a struct: its bare name, or the key of a generic
/// instance.
pub(super) fn struct_name(ty: &Ty) -> CTypeName {
    match &ty.kind {
        TyKind::Struct(name, args) if args.is_empty() => CTypeName::nominal(&type_component(name)),
        _ => CTypeName::nominal(&type_key(ty)),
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

/// The C type of a value of type `ty`: of a cast, a `sizeof`, a return or an
/// array element.
///
/// A fixed array stands for its element there, because C has no array values.
pub(super) fn value_type(ty: &Ty, table: Spelling<'_>) -> CType {
    let named = |name: CTypeName| CType::name(name);
    let builtin = |name: &'static str| CType::name(CTypeName::builtin(name));
    match &ty.kind {
        TyKind::Void => builtin("void"),
        TyKind::Scalar(scalar) => builtin(scalar_c_type(*scalar)),
        TyKind::Str | TyKind::StaticStr => builtin("ClStr"),
        TyKind::CString => CType::pointer(builtin("char")),
        TyKind::Raw(inner) => CType::pointer(pointee_type(inner, table)),
        TyKind::Box(_) => CType::pointer(builtin("void")),
        TyKind::Handle(name) => handle_type(name),
        TyKind::Enum(name) => named(CTypeName::nominal(&type_component(name))),
        TyKind::Struct(..) | TyKind::Param(_) => named(struct_name(ty)),
        TyKind::Array { element, extents } => {
            if extents.iter().all(Option::is_some) {
                value_type(element, table)
            } else {
                named(CTypeName::slice(&type_key(&view_element(ty))))
            }
        }
        TyKind::Func(signature) => CType::pointer(signature_type(signature, table)),
        TyKind::Closure(closure) => named(CTypeName::closure(closure.id, closure.instance.as_deref())),
        // The null literal's shape carries no C type of its own; it lowers to
        // the generic pointer its null value can inhabit. A non-nullable
        // unknown keeps the integer default.
        TyKind::Unknown if ty.nullable => CType::pointer(builtin("void")),
        TyKind::Unknown => builtin("i32"),
    }
}

/// The type a pointer to `target` points at.
///
/// A pointer to a row keeps the row's extents: `T (*)[M]` points at a whole
/// `T[M]`, while `T *` points at one `T`.
fn pointee_type(target: &Ty, table: Spelling<'_>) -> CType {
    if target.is_fixed_array() {
        declared_type(target, table)
    } else {
        value_type(target, table)
    }
}

/// The C type of a declared object of type `ty`: a local, a field, a parameter
/// or a global. A fixed array keeps its extents, and the star of a pointer
/// touches the name.
pub(super) fn declared_type(ty: &Ty, table: Spelling<'_>) -> CType {
    match &ty.kind {
        TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
            CType::array(value_type(element, table), extents.iter().map(|extent| extent.unwrap_or(0)).collect())
        }
        TyKind::Raw(inner) => CType::attached_pointer(pointee_type(inner, table)),
        TyKind::CString => CType::attached_pointer(CType::name(CTypeName::builtin("char"))),
        _ => value_type(ty, table),
    }
}

/// The function type behind a function-pointer type.
///
/// A parameter the plan passes by address (a nullable out-slot, a struct lent
/// in place) is the pointer to the value, exactly as the named-function ABI
/// passes it, and every other parameter stays by value.
fn signature_type(signature: &FuncTy, table: Spelling<'_>) -> CType {
    let params = signature
        .params
        .iter()
        .map(|param| CDeclarator::unnamed(parameter_type(&param.ty, table.forms.form(&param.ty, param.mode), table)))
        .collect();
    function_type(&signature.returns, params, table)
}

/// The C type of a parameter of type `ty` passed in the planned `form`.
pub(super) fn parameter_type(ty: &Ty, form: ParameterForm, table: Spelling<'_>) -> CType {
    match form {
        ParameterForm::ByPointer => CType::attached_pointer(pointee_type(ty, table)),
        _ => declared_type(ty, table),
    }
}

/// The type of a C function that returns `returns` by the shared ABI rules.
///
/// C returns no array: a function with a fixed-array result is `void` and
/// takes the caller's destination as a last parameter, `__cl_ret`.
pub(super) fn function_type(returns: &Ty, mut params: Vec<CDeclarator>, table: Spelling<'_>) -> CType {
    if returns.is_fixed_array() {
        params.push(CDeclarator::named(declared_type(returns, table), CIdent::runtime("__cl_ret")));
        return CType::function(CType::name(CTypeName::builtin("void")), params);
    }
    CType::function(value_type(returns, table), params)
}

/// The text of [`value_type`], for a part of the emitter that builds no nodes.
pub(super) fn c_type(ty: &Ty, table: Spelling<'_>) -> String {
    print::ty(&value_type(ty, table), OWNER)
}

/// The text of a declaration of `name` with type `ty`, for a part of the
/// emitter that builds no nodes; an empty name gives the unnamed type.
pub(super) fn declarator(ty: &Ty, name: &str, table: Spelling<'_>) -> String {
    let ctype = declared_type(ty, table);
    let declared = if name.is_empty() {
        CDeclarator::unnamed(ctype)
    } else {
        CDeclarator::named(ctype, CIdent::verbatim(name))
    };
    print::declarator(&declared, OWNER)
}

/// What a type is called in the printer's errors.
const OWNER: &str = "a type";

/// The C type of a handle: its contract ABI type, or an opaque `Cl<Name>`.
fn handle_type(name: &str) -> CType {
    if name == "String" {
        return CType::name(CTypeName::builtin("ClString"));
    }
    abi::contract_type(name).unwrap_or_else(|| CType::name(CTypeName::nominal(&type_component(name))))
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

/// The form of the initializer that puts a value in its empty state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EmptyState {
    /// The null value of a pointer or handle.
    Null,
    /// The all-zero pattern of a struct or array: `{0}`.
    Zeroed,
    /// The number zero.
    Zero,
}

/// The empty state of a type.
///
/// A droppable type's empty state is the all-zero pattern, so a hoisted
/// declaration starts safe and a later drop is a no-op. An enum is a scalar
/// typedef in C, so its empty state is `0` like any other scalar; braces
/// around it would fail a strict C build.
pub(super) fn empty_state(ty: &Ty) -> EmptyState {
    match &ty.kind {
        TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString | TyKind::Func(_) => EmptyState::Null,
        // The null literal's shape spells its empty state the way its
        // declaration type does, so the two agree.
        TyKind::Unknown if ty.nullable => EmptyState::Null,
        TyKind::Str | TyKind::StaticStr | TyKind::Struct(..) | TyKind::Closure(_) | TyKind::Array { .. } => {
            EmptyState::Zeroed
        }
        _ => EmptyState::Zero,
    }
}

/// The first parameter of a capturing lambda's lifted function: a pointer to
/// the environment that holds the captures.
pub(super) fn environment_parameter(site: usize, key: Option<&str>) -> CDeclarator {
    let environment = CType::name(CTypeName::tagged(&CIdent::environment(site, key)));
    CDeclarator::named(CType::attached_pointer(environment), CIdent::runtime("__env"))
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
        assert_eq!(empty_state(&Ty::handle("File")), EmptyState::Null);
        assert_eq!(empty_state(&Ty::i32_ty()), EmptyState::Zero);
        assert_eq!(
            empty_state(&Ty {
                kind: TyKind::Enum("Color".to_owned()),
                nullable: false,
            }),
            EmptyState::Zero
        );
        assert_eq!(
            empty_state(&Ty {
                kind: TyKind::Str,
                nullable: false,
            }),
            EmptyState::Zeroed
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
