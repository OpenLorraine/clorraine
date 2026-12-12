//! FFI ABI mapping.
//!
//! An `ffi` declaration is typed by the target ABI, not by the Clorraine
//! surface types. The declared type alone fixes the C parameter type; a
//! parameter mode is semantic and never shapes the prototype. The mapping is
//! the table in the codegen contract, implemented literally.

use clc_front::backend::types::{Ty, TyKind};

/// The C ABI type a handle name maps to, when a contract names one.
///
/// A handle with no contract entry is emitted as the opaque `Cl<Name>`
/// pointer typedef by the type emitter.
pub fn contract_handle(name: &str) -> Option<&'static str> {
    match name {
        "File" | "Lock" => Some("BPTR"),
        "Library" => Some("struct Library *"),
        "Memory" => Some("APTR"),
        _ => None,
    }
}

/// The C ABI type of an `ffi` parameter or return value.
///
/// Views cross the boundary as their pointer only: the length is a separate
/// parameter supplied by the wrapper, so a view maps to `APTR`. A `cstring`
/// maps to `char *`, the same spelling the Clorraine cstring lowers to; the
/// AmigaOS `STRPTR` typedef is `unsigned char *`, so naming it here would make a
/// wrapper's `char *` argument warn under `-Wpointer-sign`. An enum uses its
/// declared backing scalar; the caller resolves that from the type table and
/// passes it in.
pub fn ffi_type(ty: &Ty) -> String {
    ffi_type_with(ty, None)
}

/// The C ABI type of an `ffi` parameter or return value, with an enum backing.
///
/// `enum_backing` is the declared scalar of a named enum, when the caller can
/// resolve it. An enum always lowers to its backing type; the fallback is the
/// fixed-width `i32` the emitter uses when the backing is unknown.
pub fn ffi_type_with(ty: &Ty, enum_backing: Option<clc_front::backend::ast::ScalarType>) -> String {
    match &ty.kind {
        TyKind::Void => "void".to_owned(),
        TyKind::Str | TyKind::StaticStr | TyKind::CString => {
            if matches!(ty.kind, TyKind::CString) {
                "char *".to_owned()
            } else {
                "APTR".to_owned()
            }
        }
        TyKind::Raw(_) => "APTR".to_owned(),
        TyKind::Box(_) => "void *".to_owned(),
        TyKind::Handle(name) => contract_handle(name)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Cl{name}")),
        TyKind::Struct(name, _) => format!("Cl{name}"),
        TyKind::Enum(_) => enum_backing_c_type(enum_backing).to_owned(),
        TyKind::Scalar(scalar) => scalar_c_type(*scalar).to_owned(),
        TyKind::Array { .. } => "APTR".to_owned(),
        // A `func` parameter crosses the boundary as a C function pointer, not
        // as an object pointer: the target ABI calls it, so an `APTR` argument
        // would not convert to the pointer type the shim expects.
        TyKind::Func(signature) => ffi_function_pointer(signature),
        // A closure is ephemeral and never crosses the FFI boundary; the
        // opaque pointer keeps the mapping total for an unreachable case.
        TyKind::Closure(_) => "APTR".to_owned(),
        TyKind::Param(name) => format!("Cl{name}"),
        TyKind::Unknown => "APTR".to_owned(),
    }
}

/// The C type of a `func` type, spelled as an unnamed function pointer.
///
/// The parameter and return types themselves map through the FFI table, so a
/// callback that takes an ABI handle or scalar keeps that spelling. A pointer
/// type like `void (*)(void)` is a valid parameter type in a prototype, which
/// is all the caller needs; a declarator with a name uses
/// [`crate::codegen`]'s own spelling.
fn ffi_function_pointer(signature: &clc_front::backend::types::FuncTy) -> String {
    let returns = ffi_type(&signature.returns);
    let params: Vec<String> = signature
        .params
        .iter()
        .map(|param| ffi_type(&param.ty))
        .collect();
    if params.is_empty() {
        format!("{returns} (*)(void)")
    } else {
        format!("{returns} (*)({})", params.join(", "))
    }
}

/// The fixed-width C typedef of a scalar, as the ABI table spells it.
pub fn scalar_c_type(scalar: clc_front::backend::ast::ScalarType) -> &'static str {
    use clc_front::backend::ast::ScalarType::*;
    match scalar {
        I8 => "BYTE",
        I16 => "WORD",
        I32 => "LONG",
        U8 => "UBYTE",
        U16 => "UWORD",
        U32 => "ULONG",
        Usize => "ULONG",
        Isize => "LONG",
        Bool => "BOOL",
        F32 => "float",
        F64 => "double",
    }
}

/// The backing C type of a named enum.
///
/// The type emitter only reaches here for a well-formed program, where the
/// enum's explicit backing scalar is recorded and passed in. The fallback
/// keeps the emitter total for an unknown backing.
fn enum_backing_c_type(backing: Option<clc_front::backend::ast::ScalarType>) -> &'static str {
    backing.map(scalar_c_type).unwrap_or("i32")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clc_front::backend::types::Ty;

    #[test]
    fn contracted_handles_use_their_declared_abi_type() {
        assert_eq!(contract_handle("File"), Some("BPTR"));
        assert_eq!(contract_handle("Library"), Some("struct Library *"));
        assert_eq!(contract_handle("Memory"), Some("APTR"));
        assert_eq!(contract_handle("Buffer"), None);
    }

    #[test]
    fn views_and_raw_pointers_lower_to_a_plain_pointer() {
        assert_eq!(ffi_type(&Ty::handle("File")), "BPTR");
        assert_eq!(ffi_type(&Ty::handle("Buffer")), "ClBuffer");
        assert_eq!(
            ffi_type(&Ty {
                kind: TyKind::Raw(Box::new(Ty::i32_ty())),
                nullable: false,
            }),
            "APTR"
        );
        assert_eq!(
            ffi_type(&Ty {
                kind: TyKind::Str,
                nullable: false,
            }),
            "APTR"
        );
        assert_eq!(
            ffi_type(&Ty {
                kind: TyKind::CString,
                nullable: false,
            }),
            "char *"
        );
    }

    #[test]
    fn scalars_use_fixed_width_typedefs() {
        use clc_front::backend::ast::ScalarType::*;
        assert_eq!(scalar_c_type(I32), "LONG");
        assert_eq!(scalar_c_type(Usize), "ULONG");
        assert_eq!(scalar_c_type(Bool), "BOOL");
        assert_eq!(scalar_c_type(F64), "double");
    }

    #[test]
    fn enums_use_their_declared_backing_scalar() {
        use clc_front::backend::ast::ScalarType::*;
        let color = Ty {
            kind: TyKind::Enum("Color".to_owned()),
            nullable: false,
        };
        assert_eq!(ffi_type_with(&color, Some(U8)), "UBYTE");
        assert_eq!(ffi_type_with(&color, Some(I16)), "WORD");
        assert_eq!(ffi_type(&color), "i32");
    }
}
