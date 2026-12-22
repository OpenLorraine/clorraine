//! What the C backend reads about a program's declarations.
//!
//! The backend writes C from the IR alone, so every fact it needs about a
//! module, a function, a type or a module-level binding is recorded here once,
//! after planning, with its types already resolved. The records hold no syntax
//! and answer no question by searching a module or its imports: what a written
//! name means is recorded per module in [`Resolutions`].

use std::collections::BTreeMap;

use super::GlobalId;
use crate::ops::Mode;
use crate::span::Span;
use crate::types::{substitute_instance, Ty, TyKind};

/// A declared function, by its module and name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FunctionId {
    /// The dotted name of the declaring module.
    pub module: String,
    /// The declared name.
    pub name: String,
}

/// An `ffi` function, by its declaring module and name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FfiId {
    /// The dotted name of the declaring module.
    pub module: String,
    /// The declared name, which is the literal C name.
    pub name: String,
}

/// One loaded module.
#[derive(Clone, Debug)]
pub struct ModuleDecl {
    /// The dotted module name.
    pub name: String,
    /// True for a module of the embedded standard library.
    pub embedded: bool,
    /// The span of the `module` declaration.
    pub span: Span,
}

/// One parameter of a declared function.
#[derive(Clone, Debug)]
pub struct ParameterDecl {
    /// The written name.
    pub name: String,
    /// The resolved type, in terms of the function's type parameters.
    pub ty: Ty,
    /// The written mode.
    pub mode: Mode,
}

/// One declared function, generic or not.
#[derive(Clone, Debug)]
pub struct FunctionDecl {
    /// The declaring module and the declared name.
    pub id: FunctionId,
    /// The names of the type parameters, in order; empty when not generic.
    pub type_params: Vec<String>,
    /// The parameters in order.
    pub params: Vec<ParameterDecl>,
    /// The resolved return type, in terms of the type parameters.
    pub returns: Ty,
    /// True for an `export` function, which has external linkage.
    pub exported: bool,
    /// The span of the whole declaration.
    pub span: Span,
    /// The span of the declared name.
    pub name_span: Span,
}

/// One field of a declared struct.
#[derive(Clone, Debug)]
pub struct FieldDecl {
    /// The declared name.
    pub name: String,
    /// The declared type, in terms of the struct's type parameters.
    pub ty: Ty,
    /// True for a `volatile` field.
    pub volatile: bool,
}

/// One declared struct, generic or not.
#[derive(Clone, Debug)]
pub struct StructDecl {
    /// The declared name, unique in the program.
    pub name: String,
    /// The names of the type parameters, in order; empty when not generic.
    pub type_params: Vec<String>,
    /// The fields in declaration order.
    pub fields: Vec<FieldDecl>,
}

/// One enum name of the program.
///
/// Two modules may declare enums of one name, and the program's types do not
/// tell them apart. The C typedef and the member values come from the first
/// such declaration in module order, and the `ffi` spelling from the type
/// table, which holds the last.
#[derive(Clone, Debug)]
pub struct EnumDecl {
    /// The declared name.
    pub name: String,
    /// The backing type of the C typedef.
    pub typedef_backing: Ty,
    /// The backing type an `ffi` parameter or result of the enum has.
    pub abi_backing: Option<Ty>,
    /// Each member's folded value, in declaration order.
    pub members: Vec<(String, i128)>,
}

/// One module-level `let` or `const`.
#[derive(Clone, Debug)]
pub struct GlobalDecl {
    /// The declared type.
    pub ty: Ty,
    /// True for a `volatile let`.
    pub volatile: bool,
}

/// One parameter of an `ffi` function.
#[derive(Clone, Debug)]
pub struct FfiParameter {
    /// The declared type.
    pub ty: Ty,
    /// The written mode.
    pub mode: Mode,
}

/// One `ffi` function.
///
/// Its types are resolved from the written names alone: an import alias or a
/// `const` extent is not followed, so such a type can be unknown here.
#[derive(Clone, Debug)]
pub struct FfiDecl {
    /// The declaring module and the literal C name.
    pub id: FfiId,
    /// The parameters in order.
    pub params: Vec<FfiParameter>,
    /// The return type.
    pub returns: Ty,
    /// The span of the declared name.
    pub name_span: Span,
}

/// The function the C entry point calls.
#[derive(Clone, Debug)]
pub struct EntryDecl {
    /// The called function.
    pub function: FunctionId,
    /// The span of its declaration.
    pub span: Span,
}

/// What a called name may stand for in one module, in the order a call asks.
///
/// More than one answer can be present: the caller's own locals, the call's
/// form and its type arguments decide which one a call takes. A name with no
/// answer is a compiler helper or a value the function declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Callee {
    /// The module-level binding of a function type.
    pub global: Option<GlobalId>,
    /// The declared function.
    pub function: Option<FunctionId>,
    /// The `ffi` function.
    pub ffi: Option<FfiId>,
}

/// What a dotted name in a value position stands for in one module, when no
/// local of the function shadows its first segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueName {
    /// A member of an enum, with its folded value; `None` when the enum the
    /// program keeps under this name has no such member.
    Enum {
        /// The enum's name.
        name: String,
        /// The member's value.
        value: Option<i128>,
    },
    /// A function used as a value.
    Function(FunctionId),
    /// A module-level binding and the fields read from it.
    Global {
        /// The binding.
        id: GlobalId,
        /// The field names after it, outermost first.
        fields: Vec<String>,
    },
    /// No declaration has the name.
    Unresolved,
}

/// What each written name of one module's bodies stands for.
#[derive(Clone, Debug, Default)]
pub struct Resolutions {
    /// The called names.
    pub callees: BTreeMap<String, Callee>,
    /// The dotted names in value positions, joined with dots.
    pub values: BTreeMap<String, ValueName>,
}

/// Every declaration fact of one program.
#[derive(Clone, Debug, Default)]
pub struct Declarations {
    /// The loaded modules, by name.
    pub modules: Vec<ModuleDecl>,
    /// The declared functions, by module and name.
    pub functions: BTreeMap<FunctionId, FunctionDecl>,
    /// The declared structs, by name.
    pub structs: BTreeMap<String, StructDecl>,
    /// The enum names, by name.
    pub enums: BTreeMap<String, EnumDecl>,
    /// The module-level bindings, by module and name.
    pub globals: BTreeMap<GlobalId, GlobalDecl>,
    /// Every `ffi` declaration, in module and item order.
    pub ffi: Vec<FfiDecl>,
    /// The position in [`Self::ffi`] of each `ffi` function's first
    /// declaration, by module and name.
    pub ffi_index: BTreeMap<FfiId, usize>,
    /// The names of the declared handles, sorted.
    pub handles: Vec<String>,
    /// The modules in the order their initializers run.
    pub init_order: Vec<String>,
    /// The element types of the slices each module's initializers spell, by
    /// module.
    pub initializer_slices: BTreeMap<String, Vec<Ty>>,
    /// The function the C entry point calls, when the program has one.
    pub entry: Option<EntryDecl>,
    /// What the names of each module's bodies stand for, by module.
    pub resolutions: BTreeMap<String, Resolutions>,
}

impl Declarations {
    /// The module named `name`.
    pub fn module(&self, name: &str) -> Option<&ModuleDecl> {
        self.modules.binary_search_by(|module| module.name.as_str().cmp(name)).ok().map(|at| &self.modules[at])
    }

    /// The first `ffi` declaration of `id`.
    pub fn ffi_function(&self, id: &FfiId) -> Option<&FfiDecl> {
        self.ffi_index.get(id).map(|&at| &self.ffi[at])
    }

    /// The type of field `field` of the struct type `base`, with the
    /// instance's arguments substituted.
    ///
    /// `None` for a type that is no struct and for a struct nothing declares:
    /// a literal written through an import alias is accepted and names one.
    ///
    /// # Panics
    ///
    /// Panics for a field a declared struct does not have, which no checked
    /// program can name.
    pub fn instance_field(&self, base: &Ty, field: &str) -> Option<Ty> {
        let TyKind::Struct(name, args) = &base.kind else {
            return None;
        };
        let decl = self.structs.get(name)?;
        let declared = decl
            .fields
            .iter()
            .find(|candidate| candidate.name == field)
            .unwrap_or_else(|| panic!("internal compiler error: struct '{name}' has no field '{field}'"));
        Some(substitute_instance(&declared.ty, &decl.type_params, args))
    }
}
