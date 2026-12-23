//! FFI ABI mapping.
//!
//! An `ffi` declaration is typed by the target ABI, not by the Clorraine
//! surface types. The declared type alone fixes the C parameter type; a
//! parameter mode is semantic and never shapes the prototype. The mapping is
//! the table in the codegen contract, implemented literally.

use clc_front::backend::ast::ScalarType;
use clc_front::backend::types::{Ty, TyKind};

use crate::codegen::ctree::ident::CTypeName;
use crate::codegen::ctree::print;
use crate::codegen::ctree::ty::{CDeclarator, CType};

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

/// The C type of a contract handle, when a contract names one.
pub(crate) fn contract_type(name: &str) -> Option<CType> {
    let spelled = contract_handle(name)?;
    Some(match spelled.strip_suffix(" *") {
        Some(target) => CType::pointer(builtin(target)),
        None => builtin(spelled),
    })
}

/// The C type of a name the runtime, the target's headers or C itself define.
fn builtin(name: &'static str) -> CType {
    CType::name(CTypeName::builtin(name))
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
    ffi_type_with(ty, &|_| None)
}

/// The C ABI type of an `ffi` parameter or return value, with an enum backing.
///
/// `enum_backing` gives the declared scalar of a named enum, when the caller
/// can resolve it. An enum always lowers to its backing type; the fallback is
/// the fixed-width `i32` the emitter uses when the backing is unknown.
pub fn ffi_type_with(ty: &Ty, enum_backing: &dyn Fn(&str) -> Option<ScalarType>) -> String {
    print::ty(&ffi_ctype(ty, enum_backing), "an ffi type")
}

/// The C ABI type of [`ffi_type_with`] as a node.
pub(crate) fn ffi_ctype(ty: &Ty, enum_backing: &dyn Fn(&str) -> Option<ScalarType>) -> CType {
    let nominal = |name: &str| CType::name(CTypeName::nominal(name));
    match &ty.kind {
        TyKind::Void => builtin("void"),
        TyKind::CString => CType::pointer(builtin("char")),
        TyKind::Str | TyKind::StaticStr | TyKind::Raw(_) | TyKind::Array { .. } => builtin("APTR"),
        TyKind::Box(_) => CType::pointer(builtin("void")),
        TyKind::Handle(name) => contract_type(name).unwrap_or_else(|| nominal(name)),
        TyKind::Struct(name, _) | TyKind::Param(name) => nominal(name),
        TyKind::Enum(name) => builtin(enum_backing(name).map(scalar_c_type).unwrap_or("i32")),
        TyKind::Scalar(scalar) => builtin(scalar_c_type(*scalar)),
        // A `func` parameter crosses the boundary as a C function pointer, not
        // as an object pointer: the target ABI calls it, so an `APTR` argument
        // would not convert to the pointer type the shim expects. Its own
        // parameters and result map through this table too.
        TyKind::Func(signature) => {
            let params =
                signature.params.iter().map(|param| CDeclarator::unnamed(ffi_ctype(&param.ty, enum_backing))).collect();
            CType::pointer(CType::function(ffi_ctype(&signature.returns, enum_backing), params))
        }
        // A closure is ephemeral and never crosses the FFI boundary; the
        // opaque pointer keeps the mapping total for an unreachable case.
        TyKind::Closure(_) | TyKind::Unknown => builtin("APTR"),
    }
}

/// The fixed-width C typedef of a scalar, as the ABI table spells it.
pub fn scalar_c_type(scalar: ScalarType) -> &'static str {
    use ScalarType::*;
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
        assert_eq!(ffi_type_with(&color, &|_| Some(U8)), "UBYTE");
        assert_eq!(ffi_type_with(&color, &|_| Some(I16)), "WORD");
        assert_eq!(ffi_type(&color), "i32");
    }
}
