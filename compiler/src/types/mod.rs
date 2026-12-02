//! The semantic type universe.
//!
//! A [`Ty`] is the checked counterpart of an [`crate::ast::Type`]: the same
//! surface forms (scalars, views, raw pointers, handles, structs, enums,
//! arrays, function pointers, generic parameters) with an explicit nullability
//! flag. The type table, which collects a whole program's declarations, lives
//! in the [`table`] submodule.
//!
//! The conversions here are the ones the specification calls the "T1a"
//! widenings: same-signedness integer growth and `f32` to `f64`. Every other
//! conversion needs an explicit cast, and a cast the language does not allow is
//! reported by the checking stage.

use std::collections::BTreeMap;

use crate::ast::{Expr, ExprKind, Mode, ScalarType};

pub(crate) mod facts;
mod keys;
mod layout;
mod table;

pub(crate) use keys::{closure_key, type_component, type_key, view_element, view_type};
pub use layout::AbiLayout;
pub use table::{resolve_ty, resolve_ty_folded, resolve_ty_with, resolve_ty_with_alias, FuncSig, TypeParamSig, TypeTable, MAX_TYPE_BYTES};

/// A checked type: a shape plus the `?` empty-state flag.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ty {
    /// The type shape.
    pub kind: TyKind,
    /// True when the `?` suffix adds `null` as a value.
    pub nullable: bool,
}

/// The shapes a checked type can have.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TyKind {
    /// `void`, a return type only.
    Void,
    /// A fixed-width scalar, including `bool`, `usize`, and `isize`.
    Scalar(ScalarType),
    /// The `str` view.
    Str,
    /// The zero-terminated `cstring` view.
    CString,
    /// The `static str` value.
    StaticStr,
    /// A raw pointer `raw T`.
    Raw(Box<Ty>),
    /// An owned handle, user-declared or the built-in `String`.
    Handle(String),
    /// A named struct with its concrete type arguments.
    ///
    /// A non-generic struct carries an empty argument list; the growable
    /// `Array<T>` keeps its element type here so callers can infer `T` from a
    /// receiver.
    Struct(String, Vec<Ty>),
    /// A named enum.
    Enum(String),
    /// A fixed array or slice view; `None` extents are omitted ones.
    Array {
        /// The element type.
        element: Box<Ty>,
        /// One entry per bracketed extent.
        extents: Vec<Option<usize>>,
    },
    /// An exact-signature function pointer.
    Func(FuncTy),
    /// A built-in owning pointer `Box<T>`.
    ///
    /// The value is one opaque pointer to a heap block holding a `T`. The
    /// element is kept in the type so every stage can name the pointee for the
    /// allocation and drop helpers, the display spelling, and the generic key.
    Box(Box<Ty>),
    /// A capturing closure's ephemeral type.
    ///
    /// A closure is a two-word callable (a function pointer plus an environment
    /// pointer). It is not duplicable, it cannot be a stored value, and it is
    /// valid only for the synchronous call that receives it, so the checker
    /// reports `E10404` when one is bound, stored, returned, or captured.
    Closure(ClosureTy),
    /// A generic type parameter, treated as opaque while checking.
    Param(String),
    /// An imported or otherwise unresolved type; it accepts every operation.
    Unknown,
}

/// One parameter of a function-pointer signature.
///
/// The mode travels with the parameter type because a `borrow` parameter
/// reaches the callee as a pointer, so two signatures that differ only in a
/// parameter mode are different types.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FuncParam {
    /// Parameter type.
    pub ty: Ty,
    /// Parameter mode.
    pub mode: Mode,
}

impl FuncParam {
    /// The source-like spelling of the parameter, including its mode.
    ///
    /// The mode is rendered so a signature mismatch between `func(Entity)` and
    /// `func(borrow Entity)` names the difference that caused it.
    pub fn display(&self) -> String {
        match self.mode {
            Mode::None => self.ty.display(),
            Mode::Const => format!("const {}", self.ty.display()),
            Mode::Borrow => format!("borrow {}", self.ty.display()),
            Mode::Take => format!("take {}", self.ty.display()),
        }
    }
}

/// A function-pointer signature.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FuncTy {
    /// Parameter types and modes in order.
    pub params: Vec<FuncParam>,
    /// Return type.
    pub returns: Box<Ty>,
}

/// A capturing closure's ephemeral type.
///
/// `id` is the stable index of the lambda site, in source order. The emitter
/// names the lifted function, the environment struct, and the two-word value
/// from it, and the monomorphization key uses it, so the same site always names
/// the same instance across runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClosureTy {
    /// Stable lambda-site index.
    pub id: usize,
    /// Parameter types in order.
    pub params: Vec<Ty>,
    /// Return type.
    pub returns: Box<Ty>,
    /// The enclosing instance this closure was specialized for, when its
    /// generic enclosing body was emitted for a concrete instance.
    ///
    /// The emitter appends this key to the callable and environment names, so
    /// two specializations of one site never share a C type.
    pub instance: Option<String>,
}

/// How a lambda captures one enclosing binding.
///
/// The capture decision follows the captured binding's type: a duplicable value
/// is copied into the environment, while a non-duplicable value is captured as
/// a read-only borrow so the owner is not moved. A written `[borrow x]` capture
/// is a writable borrow that the lambda may assign through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    /// A duplicable value is copied into the environment.
    Copy,
    /// A non-duplicable value is borrowed read-only.
    ReadOnlyBorrow,
    /// A `[borrow x]` capture the lambda may write through.
    WriteBorrow,
}

/// One binding a lambda captures, with the type and mode chosen for it.
///
/// The semantic stage records this list per lambda site so the ownership and
/// emission stages do not re-derive the capture decision from the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureInfo {
    /// The captured binding's name.
    pub name: String,
    /// The captured binding's checked type.
    pub ty: Ty,
    /// How the binding is captured.
    pub mode: CaptureMode,
}

/// The captured bindings of one lambda site.
///
/// The site id matches the [`ClosureTy`] of the same lambda, so a closure value
/// can be connected to its environment layout and lifted function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureSite {
    /// Stable lambda-site index.
    pub id: usize,
    /// Parameter types in order.
    pub params: Vec<Ty>,
    /// Return type.
    pub returns: Ty,
    /// The bindings captured by the lambda, in the order they are stored.
    pub captures: Vec<CaptureInfo>,
}

impl Ty {
    /// Builds a non-nullable scalar type.
    pub fn scalar(scalar: ScalarType) -> Self {
        Self {
            kind: TyKind::Scalar(scalar),
            nullable: false,
        }
    }

    /// The `bool` type.
    pub fn boolean() -> Self {
        Self::scalar(ScalarType::Bool)
    }

    /// The `i32` type, the default for an untyped integer literal.
    pub fn i32_ty() -> Self {
        Self::scalar(ScalarType::I32)
    }

    /// The `usize` type.
    pub fn usize_ty() -> Self {
        Self::scalar(ScalarType::Usize)
    }

    /// The `void` return type.
    pub fn void() -> Self {
        Self {
            kind: TyKind::Void,
            nullable: false,
        }
    }

    /// The opaque type for anything the checker cannot name.
    pub fn unknown() -> Self {
        Self {
            kind: TyKind::Unknown,
            nullable: false,
        }
    }

    /// A handle type with the given name.
    pub fn handle(name: impl Into<String>) -> Self {
        Self {
            kind: TyKind::Handle(name.into()),
            nullable: false,
        }
    }

    /// A struct type with the given name and no type arguments.
    pub fn struct_(name: impl Into<String>) -> Self {
        Self::struct_with(name, Vec::new())
    }

    /// A struct type with the given name and type arguments.
    pub fn struct_with(name: impl Into<String>, args: Vec<Ty>) -> Self {
        Self {
            kind: TyKind::Struct(name.into(), args),
            nullable: false,
        }
    }

    /// An enum type with the given name.
    pub fn enum_(name: impl Into<String>) -> Self {
        Self {
            kind: TyKind::Enum(name.into()),
            nullable: false,
        }
    }

    /// An array or slice type.
    ///
    /// A fixed-array element under a fixed outer extent folds into one flat
    /// extent list: `U[3]` under `[2]` is the same type as `U[2][3]`. The flat
    /// form is what the C declarator, element iteration, and the row stores
    /// assume, because a nested constructor would print only its base element
    /// and lose the inner extent. A slice on either side never folds, since an
    /// array of slices and a slice of fixed rows are different types.
    pub fn array(element: Ty, extents: Vec<Option<usize>>) -> Self {
        if extents.iter().all(Option::is_some) {
            if let TyKind::Array {
                element: inner,
                extents: inner_extents,
            } = &element.kind
            {
                if inner_extents.iter().all(Option::is_some) {
                    let mut folded = extents;
                    folded.extend(inner_extents.iter().copied());
                    return Self {
                        kind: TyKind::Array {
                            element: inner.clone(),
                            extents: folded,
                        },
                        nullable: false,
                    };
                }
            }
        }
        Self {
            kind: TyKind::Array {
                element: Box::new(element),
                extents,
            },
            nullable: false,
        }
    }

    /// A raw pointer type with the given pointee.
    pub fn raw(inner: Ty) -> Self {
        Self {
            kind: TyKind::Raw(Box::new(inner)),
            nullable: false,
        }
    }

    /// A built-in owning pointer `Box<T>`.
    pub fn boxed(inner: Ty) -> Self {
        Self {
            kind: TyKind::Box(Box::new(inner)),
            nullable: false,
        }
    }

    /// True when the type is a `Box<T>`.
    pub fn is_box(&self) -> bool {
        matches!(self.kind, TyKind::Box(_))
    }

    /// A function-pointer type.
    pub fn func(signature: FuncTy) -> Self {
        Self {
            kind: TyKind::Func(signature),
            nullable: false,
        }
    }

    /// True when the type is `void`.
    pub fn is_void(&self) -> bool {
        matches!(self.kind, TyKind::Void)
    }

    /// True when the type is the opaque placeholder.
    pub fn is_unknown(&self) -> bool {
        matches!(self.kind, TyKind::Unknown)
    }

    /// True when the type is a generic parameter.
    pub fn is_param(&self) -> bool {
        matches!(self.kind, TyKind::Param(_))
    }

    /// True when the type is a capturing closure.
    pub fn is_closure(&self) -> bool {
        matches!(self.kind, TyKind::Closure(_))
    }

    /// True when the type contains a capturing closure anywhere.
    ///
    /// Used to reject an aggregate instantiated with an ephemeral type
    /// argument, where the closure is nested inside a struct or array.
    pub fn contains_closure(&self) -> bool {
        contains_closure(self)
    }

    /// True when the type is `bool`.
    pub fn is_bool(&self) -> bool {
        matches!(self.kind, TyKind::Scalar(ScalarType::Bool))
    }

    /// True when the type is an integer scalar.
    pub fn is_integer(&self) -> bool {
        matches!(self.kind, TyKind::Scalar(scalar) if is_integer_scalar(scalar))
    }

    /// True when the type is an integer or floating-point scalar.
    pub fn is_numeric(&self) -> bool {
        matches!(self.kind, TyKind::Scalar(scalar) if !matches!(scalar, ScalarType::Bool))
    }

    /// True for a slice `T[]`: an array view with at least one omitted extent.
    ///
    /// A fixed array (`T[N]`) is an owned aggregate; a slice is a pointer and a
    /// length. The two share [`TyKind::Array`], so this is the one place the
    /// distinction lives for the view, elision, nullability, and aggregate
    /// consumers.
    pub fn is_slice(&self) -> bool {
        matches!(&self.kind, TyKind::Array { extents, .. } if extents.iter().any(Option::is_none))
    }

    /// True for a fixed array `T[N]` with every extent present.
    ///
    /// A fixed array is inline storage the value owns, unlike a slice, which is
    /// a view over storage owned elsewhere.
    pub fn is_fixed_array(&self) -> bool {
        matches!(&self.kind, TyKind::Array { extents, .. } if extents.iter().all(Option::is_some))
    }

    /// The element one step of an element loop binds.
    ///
    /// A fixed or slice array with more than one extent iterates its rows: the
    /// result keeps every extent after the first, so `T[N][M]` and `T[][M]`
    /// both yield `T[M]`. A single-extent array or slice iterates its element
    /// type unchanged. Any other type yields `Ty::unknown()`; the caller
    /// reports or ignores it as before.
    pub fn iterated_element(&self) -> Ty {
        match &self.kind {
            TyKind::Array { element, extents } => {
                if extents.len() > 1 {
                    Ty::array((**element).clone(), extents[1..].to_vec())
                } else {
                    (**element).clone()
                }
            }
            _ => Ty::unknown(),
        }
    }

    /// Renders the type the way a diagnostic shows it.
    pub fn display(&self) -> String {
        let base = match &self.kind {
            TyKind::Void => "void".to_owned(),
            TyKind::Scalar(scalar) => scalar_name(*scalar).to_owned(),
            TyKind::Str => "str".to_owned(),
            TyKind::CString => "cstring".to_owned(),
            TyKind::StaticStr => "static str".to_owned(),
            TyKind::Raw(inner) => format!("raw {}", inner.display()),
            TyKind::Box(inner) => format!("Box<{}>", inner.display()),
            TyKind::Handle(name) | TyKind::Enum(name) => name.clone(),
            TyKind::Struct(name, args) => {
                if args.is_empty() {
                    name.clone()
                } else {
                    let rendered: Vec<String> = args.iter().map(Ty::display).collect();
                    format!("{name}<{}>", rendered.join(", "))
                }
            }
            TyKind::Param(name) => name.clone(),
            TyKind::Unknown => "?".to_owned(),
            TyKind::Array { element, extents } => {
                let mut text = element.display();
                for extent in extents {
                    match extent {
                        Some(size) => text.push_str(&format!("[{size}]")),
                        None => text.push_str("[]"),
                    }
                }
                text
            }
            TyKind::Func(signature) => {
                let params: Vec<String> = signature.params.iter().map(FuncParam::display).collect();
                format!("func({}): {}", params.join(", "), signature.returns.display())
            }
            TyKind::Closure(closure) => {
                let params: Vec<String> = closure.params.iter().map(Ty::display).collect();
                format!("closure({}): {}", params.join(", "), closure.returns.display())
            }
        };
        if self.nullable {
            format!("{base}?")
        } else {
            base
        }
    }
}

/// The name of a scalar type as it is written in source.
pub fn scalar_name(scalar: ScalarType) -> &'static str {
    match scalar {
        ScalarType::I8 => "i8",
        ScalarType::I16 => "i16",
        ScalarType::I32 => "i32",
        ScalarType::U8 => "u8",
        ScalarType::U16 => "u16",
        ScalarType::U32 => "u32",
        ScalarType::F32 => "f32",
        ScalarType::F64 => "f64",
        ScalarType::Bool => "bool",
        ScalarType::Usize => "usize",
        ScalarType::Isize => "isize",
    }
}

/// Applies a generic substitution to a type.
///
/// A parameter atom is replaced by its binding; an array, raw pointer, or
/// struct recurses into its element, pointee, or type arguments. Every other
/// shape is unchanged. An empty substitution returns the type unchanged.
pub fn substitute(ty: &Ty, bindings: &BTreeMap<String, Ty>) -> Ty {
    if bindings.is_empty() {
        return ty.clone();
    }
    match &ty.kind {
        TyKind::Param(name) => bindings.get(name).cloned().unwrap_or_else(|| ty.clone()),
        // Route through the constructor so a fixed-array binding under a fixed
        // extent folds to the flat shape, exactly as a written type would.
        TyKind::Array { element, extents } => {
            let mut result = Ty::array(substitute(element, bindings), extents.clone());
            result.nullable = ty.nullable;
            result
        }
        TyKind::Raw(inner) => Ty {
            kind: TyKind::Raw(Box::new(substitute(inner, bindings))),
            nullable: ty.nullable,
        },
        TyKind::Box(inner) => Ty {
            kind: TyKind::Box(Box::new(substitute(inner, bindings))),
            nullable: ty.nullable,
        },
        TyKind::Struct(name, args) => Ty {
            kind: TyKind::Struct(
                name.clone(),
                args.iter().map(|arg| substitute(arg, bindings)).collect(),
            ),
            nullable: ty.nullable,
        },
        // A function type can name the parameters it was declared with, as in a
        // `F: func(T): T` bound, so its signature is substituted too.
        TyKind::Func(signature) => Ty {
            kind: TyKind::Func(FuncTy {
                params: signature
                    .params
                    .iter()
                    .map(|param| FuncParam {
                        ty: substitute(&param.ty, bindings),
                        mode: param.mode,
                    })
                    .collect(),
                returns: Box::new(substitute(&signature.returns, bindings)),
            }),
            nullable: ty.nullable,
        },
        TyKind::Closure(closure) => Ty {
            kind: TyKind::Closure(ClosureTy {
                id: closure.id,
                params: closure
                    .params
                    .iter()
                    .map(|param| substitute(param, bindings))
                    .collect(),
                returns: Box::new(substitute(&closure.returns, bindings)),
                instance: closure.instance.clone(),
            }),
            nullable: ty.nullable,
        },
        _ => ty.clone(),
    }
}

/// One step of a place's projection path from a binding root.
///
/// The ownership rules judge a moved place, not only its root: moving a
/// duplicable field out of a struct copies it, while moving an owning field is
/// a real move. A capture duty records the moved path so the per-instance
/// audit can substitute the root's type and project the same steps.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlacePathStep {
    /// A named struct field.
    Field(String),
    /// An array or slice element.
    Element,
}

/// The type of a place reached by following a projection path from `ty`.
///
/// A step that cannot be resolved — a member of a type this stage does not
/// model, or a field a struct does not declare — yields `Unknown`, matching
/// the checker's opaque-type convention: the caller leaves the judgment to the
/// per-instance audit or accepts the place rather than reporting on a guess.
pub fn project_place_path(ty: &Ty, steps: &[PlacePathStep], table: &TypeTable) -> Ty {
    let mut current = ty.clone();
    for step in steps {
        current = match step {
            PlacePathStep::Field(name) => project_field(&current, name, table),
            PlacePathStep::Element => project_element(&current),
        };
        if current.is_unknown() {
            break;
        }
    }
    current
}

/// The declared type of one field, with the struct's arguments substituted.
fn project_field(ty: &Ty, name: &str, table: &TypeTable) -> Ty {
    let TyKind::Struct(struct_name, args) = &ty.kind else {
        return Ty::unknown();
    };
    let Some(fields) = table.struct_fields(struct_name) else {
        return Ty::unknown();
    };
    let Some((_, field_ty)) = fields.iter().find(|(field, _)| field == name) else {
        return Ty::unknown();
    };
    let params = table.struct_type_params(struct_name).unwrap_or(&[]);
    substitute_instance(field_ty, params, args)
}

/// The element type of an array or slice, or `Unknown` for any other type.
fn project_element(ty: &Ty) -> Ty {
    ty.iterated_element()
}

/// Substitutes a generic instance's type arguments into a declared type.
///
/// `declared` is written in terms of `params`; `args` are the instance's
/// arguments in the same order. This is the one place an instance's arguments
/// are mapped onto a declaration, so every stage that inspects a field through
/// an instance types it the same way. A missing argument leaves the parameter in
/// place, so a partially written type is never corrupted; with no parameters or
/// no arguments the declared type is returned unchanged.
pub fn substitute_instance(declared: &Ty, params: &[String], args: &[Ty]) -> Ty {
    if params.is_empty() || args.is_empty() {
        return declared.clone();
    }
    let bindings: BTreeMap<String, Ty> =
        params.iter().cloned().zip(args.iter().cloned()).collect();
    substitute(declared, &bindings)
}

/// True for `i8`-`u32`, `usize`, and `isize`.
pub fn is_integer_scalar(scalar: ScalarType) -> bool {
    !matches!(scalar, ScalarType::F32 | ScalarType::F64 | ScalarType::Bool)
}

/// True for `f32` and `f64`.
pub fn is_float_scalar(scalar: ScalarType) -> bool {
    matches!(scalar, ScalarType::F32 | ScalarType::F64)
}

/// The bit width of a scalar type.
///
/// `usize` and `isize` are reported as 32-bit, matching the primary m68k
/// target. The width drives constant folding, where an operation wraps at the
/// width of its context type and a shift count is masked to it.
pub fn scalar_bits(scalar: ScalarType) -> u32 {
    match scalar {
        ScalarType::I8 | ScalarType::U8 | ScalarType::Bool => 8,
        ScalarType::I16 | ScalarType::U16 => 16,
        ScalarType::I32
        | ScalarType::U32
        | ScalarType::F32
        | ScalarType::Usize
        | ScalarType::Isize => 32,
        ScalarType::F64 => 64,
    }
}

/// True for the signed integer scalars.
pub fn is_signed_scalar(scalar: ScalarType) -> bool {
    matches!(
        scalar,
        ScalarType::I8 | ScalarType::I16 | ScalarType::I32 | ScalarType::Isize
    )
}

/// The integer scalar a type denotes, when it is an integer scalar.
///
/// A constant folder uses this to learn the width an expression wraps at; a
/// non-integer context, such as `bool` or a float, yields `None` so the folder
/// keeps its context-free behavior.
pub fn integer_scalar(ty: &Ty) -> Option<ScalarType> {
    match ty.kind {
        TyKind::Scalar(scalar) if is_integer_scalar(scalar) => Some(scalar),
        _ => None,
    }
}

/// True when `from` widens to `to` implicitly (the T1a set).
fn scalar_widens(from: ScalarType, to: ScalarType) -> bool {
    matches!(
        (from, to),
        (ScalarType::U8, ScalarType::U16)
            | (ScalarType::U8, ScalarType::U32)
            | (ScalarType::U16, ScalarType::U32)
            | (ScalarType::I8, ScalarType::I16)
            | (ScalarType::I8, ScalarType::I32)
            | (ScalarType::I16, ScalarType::I32)
            | (ScalarType::F32, ScalarType::F64)
    )
}

/// True when a value of `from` may be used where `to` is expected without a
/// cast. Nullability is ignored here; the possibly-null rules are separate.
pub fn implicit_conversion(from: &Ty, to: &Ty) -> bool {
    if from.kind == to.kind {
        return true;
    }
    if from.is_unknown()
        || to.is_unknown()
        || from.is_param()
        || to.is_param()
        || contains_param(from)
        || contains_param(to)
    {
        return true;
    }
    match (&from.kind, &to.kind) {
        (TyKind::StaticStr, TyKind::Str) => true,
        (TyKind::Handle(name), TyKind::Str) if name == "String" => true,
        (TyKind::Scalar(a), TyKind::Scalar(b)) => scalar_widens(*a, *b),
        // Two views describe the same view when their elements are the same
        // type: the written `T[][M]` and the inferred `T[]` whose element is
        // `T[M]` are one view of `T[M]` rows, so they convert to each other.
        // The comparison is identity, not the conversion relation, so an
        // element that merely widens (`u8[]` to `u16[]`, `String[]` to
        // `str[]`) is still rejected: its view has a different C type.
        _ if from.is_slice() && to.is_slice() => {
            view_element(from).kind == view_element(to).kind
        }
        _ => false,
    }
}

/// True for the null literal's shape: an unresolved type that is nullable.
///
/// A local inferred from `null` carries this shape: it has no concrete value
/// type, so a use that requires one — a store, a return, an argument, or an
/// iterable — reports the null rule, while comparisons and nullable targets
/// stay accepted.
pub fn is_null_shaped(ty: &Ty) -> bool {
    ty.is_unknown() && ty.nullable
}

/// The synthetic parameter name that carries an opaque iterable's element.
///
/// A `for (v in xs)` whose iterable is a bare type parameter cannot name its
/// element at the declaration, so the ownership stage types the binding with
/// this placeholder and each instantiation fills it from the substituted
/// argument's one-step element. The name cannot collide with a written
/// parameter: it contains characters the language cannot spell in an
/// identifier.
pub fn element_param(name: &str) -> String {
    format!("#element of {name}")
}

/// The substitution bindings of one generic instance.
///
/// Each declared parameter binds to its concrete argument, and the loop
/// element placeholder (`#element of T`) binds to that argument's one-step
/// element, so a type written for an element of the opaque parameter resolves
/// at the instance exactly as the codegen substitution resolves it.
pub fn instance_bindings(params: &[String], args: &[Ty]) -> BTreeMap<String, Ty> {
    let mut bindings = BTreeMap::new();
    let mut levels: Vec<(String, Ty)> = Vec::new();
    for (param, arg) in params.iter().zip(args) {
        bindings.insert(param.clone(), arg.clone());
        levels.push((param.clone(), arg.clone()));
    }
    // A nested element loop mints one placeholder per level (`#element of
    // #element of T`), so each level's element binds the next placeholder, to
    // a fixed point: the element of the element resolves like the element
    // itself, exactly as the loops that mint the names iterate one step each.
    // A level continues while its element still has an index surface: an
    // array row keeps yielding rows, and a text view or a raw pointer yields
    // its byte or pointee, so a nested element of `str[2]` resolves to its
    // byte rather than leaving the placeholder unbound.
    let mut index = 0;
    while index < levels.len() {
        let (name, ty) = levels[index].clone();
        let inner = element_param(&name);
        let element = index_element(&ty);
        if !bindings.contains_key(&inner) {
            bindings.insert(inner.clone(), element.clone());
            if has_index_surface(&element) {
                levels.push((inner, element));
            }
        }
        index += 1;
    }
    bindings
}

/// True when a type has an index surface, so its element can be indexed
/// again.
///
/// An array row, a text view, and a raw pointer all accept a further indexing
/// step; every other kind ends the element chain and leaves any deeper
/// placeholder unresolved.
fn has_index_surface(ty: &Ty) -> bool {
    matches!(
        &ty.kind,
        TyKind::Array { .. }
            | TyKind::Str
            | TyKind::StaticStr
            | TyKind::CString
            | TyKind::Raw(_)
    )
}

/// The element one indexing step binds.
///
/// The element is one step of iteration: a multi-extent array or slice yields
/// the whole row and a single-extent one its element; a string view (owned,
/// static, or `cstring`) yields its byte; a `raw` pointer yields its pointee.
/// Every other kind has no index surface and keeps the unknown placeholder.
pub fn index_element(ty: &Ty) -> Ty {
    match &ty.kind {
        TyKind::Array { .. } => ty.iterated_element(),
        TyKind::Str | TyKind::StaticStr | TyKind::CString => Ty::scalar(ScalarType::U8),
        TyKind::Raw(inner) => (**inner).clone(),
        _ => Ty::unknown(),
    }
}

/// The type of a view's ABI member (`.ptr` or `.len`), when the base is a
/// view.
///
/// `.ptr` is the pointer to the view's element — the byte pointer for the
/// text views, the element pointer for slices (a fixed array has no pointer
/// member) — and `.len` is the element count. `None` for every other base or
/// member, so the caller keeps its own unknown-member handling.
pub fn view_member_ty(ty: &Ty, name: &str) -> Option<Ty> {
    match &ty.kind {
        TyKind::Str | TyKind::StaticStr => match name {
            "ptr" => Some(Ty::raw(Ty::scalar(ScalarType::U8))),
            "len" => Some(Ty::usize_ty()),
            _ => None,
        },
        TyKind::Array { extents, .. } => match name {
            "ptr" if extents.iter().any(|extent| extent.is_none()) => {
                Some(Ty::raw(ty.iterated_element()))
            }
            "len" => Some(Ty::usize_ty()),
            _ => None,
        },
        _ => None,
    }
}

/// True when a view pointer member read reaches a `cstring` destination.
///
/// The frozen conversion table has no raw-pointer-to-`cstring` widening, so
/// only the view's own pointer member — whose ABI type is that byte pointer —
/// takes the sanctioned conversion (`toCString`'s body); every other raw
/// pointer keeps the explicit-cast rule.
pub fn converts_view_pointer_member(base: &Ty, member: &str, expected: &Ty) -> bool {
    member == "ptr"
        && matches!(expected.kind, TyKind::CString)
        && (matches!(base.kind, TyKind::Str | TyKind::StaticStr) || base.is_slice())
}

/// The deepest type arguments an instance may have, in type levels.
///
/// Every type a program may write (64 levels, the parser's written-type
/// limit) can be instantiated, and generic recursion that wraps its argument
/// still gets 32 levels of growth before it is reported as recursive.
pub const MAX_INSTANCE_DEPTH: usize = crate::parse::MAX_TYPE_NESTING as usize + 32;

/// The most type nodes an instance's type arguments may hold together.
///
/// Types are trees, so recursion through `P<T, T>` doubles the arguments on
/// each round; this cap stops it long before memory runs out. The value is
/// far above anything the corpus, the examples, the benchmarks, or the
/// standard library instantiate.
pub const MAX_INSTANCE_TYPE_SIZE: usize = 1024;

/// The most function and struct instances one program may have.
pub const MAX_INSTANCES: usize = 4096;

/// Which instantiation bound a set of type arguments passes, if any:
/// `"depth"` when they are deeper than [`MAX_INSTANCE_DEPTH`], `"size"` when
/// they hold more than [`MAX_INSTANCE_TYPE_SIZE`] nodes together.
///
/// The walk stops as soon as a bound is passed, so testing a very large type
/// costs no more than the bounds themselves.
///
/// # Example
///
/// ```
/// use clc::types::{instance_over_cap, Ty};
/// assert_eq!(instance_over_cap(&[Ty::struct_with("W".to_owned(), vec![Ty::i32_ty()])]), None);
/// ```
pub fn instance_over_cap<'a>(args: impl IntoIterator<Item = &'a Ty>) -> Option<&'static str> {
    let mut nodes = 0usize;
    for arg in args {
        if let Err(bound) = bounded_measure(arg, 1, &mut nodes) {
            return Some(bound);
        }
    }
    None
}

/// Counts the nodes of `ty` into `nodes`, failing with the bound that is
/// passed; `level` is the type level `ty` sits at.
fn bounded_measure(ty: &Ty, level: usize, nodes: &mut usize) -> Result<(), &'static str> {
    if level > MAX_INSTANCE_DEPTH {
        return Err("depth");
    }
    *nodes += 1;
    if *nodes > MAX_INSTANCE_TYPE_SIZE {
        return Err("size");
    }
    let next = level + 1;
    match &ty.kind {
        TyKind::Struct(_, args) => args.iter().try_for_each(|arg| bounded_measure(arg, next, nodes)),
        TyKind::Array { element, .. } => bounded_measure(element, next, nodes),
        TyKind::Raw(inner) | TyKind::Box(inner) => bounded_measure(inner, next, nodes),
        TyKind::Func(signature) => {
            signature
                .params
                .iter()
                .try_for_each(|param| bounded_measure(&param.ty, next, nodes))?;
            bounded_measure(&signature.returns, next, nodes)
        }
        TyKind::Closure(closure) => {
            closure
                .params
                .iter()
                .try_for_each(|param| bounded_measure(param, next, nodes))?;
            bounded_measure(&closure.returns, next, nodes)
        }
        _ => Ok(()),
    }
}

/// True when a type mentions a generic parameter anywhere inside it.
///
/// The checker treats such a type as compatible with any concrete type, the
/// same way it treats a bare parameter, so an unsubstituted generic signature
/// does not cascade into conversion errors. Call lowering also uses this to
/// tell a concrete parameter type from one the instance still has to fix.
pub(crate) fn contains_param(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Param(_) => true,
        TyKind::Array { element, .. } => contains_param(element),
        TyKind::Raw(inner) => contains_param(inner),
        TyKind::Box(inner) => contains_param(inner),
        TyKind::Struct(_, args) => args.iter().any(contains_param),
        TyKind::Func(signature) => {
            signature.params.iter().any(|param| contains_param(&param.ty))
                || contains_param(&signature.returns)
        }
        TyKind::Closure(closure) => {
            closure.params.iter().any(contains_param) || contains_param(&closure.returns)
        }
        _ => false,
    }
}

/// True when a capturing closure appears anywhere inside a type.
///
/// An ephemeral closure has no storable form, so an aggregate or generic
/// argument that contains one is rejected by the caller.
pub fn contains_closure(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Closure(_) => true,
        TyKind::Array { element, .. } => contains_closure(element),
        TyKind::Raw(inner) => contains_closure(inner),
        TyKind::Box(inner) => contains_closure(inner),
        TyKind::Struct(_, args) => args.iter().any(contains_closure),
        TyKind::Func(signature) => {
            signature
                .params
                .iter()
                .any(|param| contains_closure(&param.ty))
                || contains_closure(&signature.returns)
        }
        _ => false,
    }
}

/// The first rule a `Box<T>` node violates, if any.
///
/// The walk follows the element through nested boxes, arrays, raw pointers,
/// function signatures, and struct fields after instance substitution. The
/// declaration-time check sees a written `Box<str>`; this checker also sees a
/// concrete `Box<str>` born from `Holder<str>` where `Holder<T>` stores a
/// `Box<T>`. Returns the registered code and its first line.
pub fn box_rule_violation(table: &TypeTable, ty: &Ty) -> Option<(&'static str, String)> {
    box_rule_violation_at(table, ty, 0)
}

/// Depth-limited worker for [`box_rule_violation`].
fn box_rule_violation_at(
    table: &TypeTable,
    ty: &Ty,
    depth: usize,
) -> Option<(&'static str, String)> {
    if depth > 32 {
        return None;
    }
    match &ty.kind {
        TyKind::Box(inner) => {
            if type_contains_non_static_view(inner) {
                return Some(("E10227", "view-typed box element is not allowed".to_owned()));
            }
            if let Some(name) = overlay_reached_type(table, inner, 0) {
                return Some((
                    "E10207",
                    format!("overlay type '{name}' cannot be used by value"),
                ));
            }
            if inner.contains_closure() {
                return Some((
                    "E10306",
                    format!(
                        "'Box<{}>' cannot be instantiated with an ephemeral type argument",
                        inner.display()
                    ),
                ));
            }
            box_rule_violation_at(table, inner, depth + 1)
        }
        TyKind::Struct(name, args) => {
            let params = table.struct_type_params(name).unwrap_or(&[]);
            for (_, field) in table.struct_fields(name).unwrap_or(&[]) {
                let field = substitute_instance(field, params, args);
                if let Some(violation) = box_rule_violation_at(table, &field, depth + 1) {
                    return Some(violation);
                }
            }
            None
        }
        TyKind::Array { element, .. } | TyKind::Raw(element) => {
            box_rule_violation_at(table, element, depth + 1)
        }
        TyKind::Func(signature) => {
            for param in &signature.params {
                if let Some(violation) = box_rule_violation_at(table, &param.ty, depth + 1) {
                    return Some(violation);
                }
            }
            box_rule_violation_at(table, &signature.returns, depth + 1)
        }
        _ => None,
    }
}

/// True when a type contains a view whose origin is not static storage.
///
/// A struct with a view field is already rejected by E10205, so this walk
/// stops at a non-`Array` struct: the declaration owns that report. `Array<T>`
/// is special-cased because its element is a type argument, not a field, and a
/// container of views would otherwise smuggle them past the box check.
pub(crate) fn type_contains_non_static_view(ty: &Ty) -> bool {
    if ty.is_slice() {
        return true;
    }
    match &ty.kind {
        TyKind::Str | TyKind::CString => true,
        TyKind::StaticStr => false,
        TyKind::Array { element, .. } | TyKind::Box(element) => {
            type_contains_non_static_view(element)
        }
        TyKind::Struct(name, args) if name == "Array" => {
            args.iter().any(type_contains_non_static_view)
        }
        _ => false,
    }
}

/// The overlay type reached by a value of `ty`, following struct fields.
fn overlay_reached_type(table: &TypeTable, ty: &Ty, depth: usize) -> Option<String> {
    if depth > 32 {
        return None;
    }
    match &ty.kind {
        TyKind::Raw(_) => None,
        TyKind::Box(inner) => overlay_reached_type(table, inner, depth + 1),
        TyKind::Array { element, .. } => overlay_reached_type(table, element, depth + 1),
        TyKind::Struct(name, args) => {
            if table.is_overlay(name) {
                return Some(name.clone());
            }
            let params = table.struct_type_params(name).unwrap_or(&[]);
            table.struct_fields(name).and_then(|fields| {
                fields.iter().find_map(|(_, field)| {
                    overlay_reached_type(
                        table,
                        &substitute_instance(field, params, args),
                        depth + 1,
                    )
                })
            })
        }
        _ => None,
    }
}

/// Unifies two numeric operands to the type a binary operator results in.
///
/// Returns `None` for a mixed-sign integer pair or a pair that is not a T1a
/// widening in either direction; the caller turns that into `E10200`.
pub fn unify_numeric(left: &Ty, right: &Ty) -> Option<Ty> {
    // An unresolved side carries no type of its own: a `null` arm must take
    // the sibling's type, not replace it, or the conditional's result becomes
    // the null shape and every later use reports the null again. The
    // unknown check therefore precedes the type-parameter check.
    if left.is_unknown() {
        return Some(right.clone());
    }
    if right.is_unknown() {
        return Some(left.clone());
    }
    if left.is_param() {
        return Some(right.clone());
    }
    if right.is_param() {
        return Some(left.clone());
    }
    if left.kind == right.kind {
        return Some(left.clone());
    }
    if let (TyKind::Scalar(a), TyKind::Scalar(b)) = (&left.kind, &right.kind) {
        if scalar_widens(*a, *b) {
            return Some(right.clone());
        }
        if scalar_widens(*b, *a) {
            return Some(left.clone());
        }
    }
    None
}

/// True when an explicit scalar cast from `from` to `to` is allowed.
///
/// Explicit casts cover every scalar-to-scalar pair (including `bool`), an
/// enum to its integer form, and a raw pointer to an integer address.
pub fn scalar_cast_allowed(from: &Ty, to: &Ty) -> bool {
    if from.is_unknown() || to.is_unknown() || from.is_param() || to.is_param() {
        return true;
    }
    matches!(
        (&from.kind, &to.kind),
        (TyKind::Scalar(_), TyKind::Scalar(_))
            | (TyKind::Enum(_), TyKind::Scalar(_))
            | (TyKind::Raw(_), TyKind::Scalar(_))
    )
}

/// The type a conditional's two settled arms produce, when they agree.
///
/// This is the one rule both the declaration and the per-instance judgment
/// use: identical kinds agree, a numeric widening joins a scalar pair, and an
/// implicit widening picks its target. `None` means the pair needs the
/// else-arm conversion report. An arm that is still open takes the sibling
/// through [`unify_numeric`], exactly as the declaration accepts it.
pub fn conditional_result(then_ty: &Ty, else_ty: &Ty) -> Option<Ty> {
    if then_ty.kind == else_ty.kind {
        return Some(settle_conditional(then_ty, else_ty, then_ty.clone()));
    }
    if let Some(unified) = unify_numeric(then_ty, else_ty) {
        return Some(settle_conditional(then_ty, else_ty, unified));
    }
    if implicit_conversion(else_ty, then_ty) {
        return Some(settle_conditional(then_ty, else_ty, then_ty.clone()));
    }
    if implicit_conversion(then_ty, else_ty) {
        return Some(settle_conditional(then_ty, else_ty, else_ty.clone()));
    }
    None
}

/// Carries the nullable flag of a non-null-shaped arm into a settled result.
///
/// A null-shaped arm sets the flag only when the settled result is a handle
/// or `Box`: such a result has the concrete nullable type `T?`, and the
/// ordinary possible-null rule then judges the use. With a
/// view/raw/cstring/slice result the null is the empty state and the result
/// stays non-nullable. A scalar is left to the existing null-arm rule.
fn settle_conditional(then_ty: &Ty, else_ty: &Ty, mut result: Ty) -> Ty {
    let null_arm = is_null_shaped(then_ty) || is_null_shaped(else_ty);
    let then_nullable = then_ty.nullable && !is_null_shaped(then_ty);
    let else_nullable = else_ty.nullable && !is_null_shaped(else_ty);
    let handle_result = matches!(result.kind, TyKind::Handle(_) | TyKind::Box(_));
    result.nullable =
        result.nullable || then_nullable || else_nullable || (null_arm && handle_result);
    result
}

/// How a null-shaped conditional arm settles against its sibling.
///
/// A conditional evaluates exactly one arm, so a null arm's legality depends
/// on the type the sibling supplies: a view-like result carries the empty
/// state directly, a handle/`Box` result becomes nullable, and any other
/// concrete result cannot hold the null.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NullArmSettlement {
    /// The settled result is a bare-null view/`raw`/`cstring`/slice.
    EmptyState,
    /// The settled result is a nullable handle or `Box`.
    Nullable,
    /// The settled result is concrete, non-nullable, and cannot hold null.
    NotAllowed,
    /// The sibling still names a parameter or is unknown.
    Deferred,
}

/// Classifies a null-shaped arm against its sibling.
///
/// Returns `None` when `arm` is not null-shaped. The settlement uses the same
/// [`conditional_result`] the declaration and the instance audit use, so an
/// unknown sibling joins exactly as it does at the conditional itself. A
/// still-open result defers to the instance duty.
///
/// Two null-shaped arms settle to [`NullArmSettlement::Deferred`] because
/// there is no sibling type to classify. A no-destination conditional of that
/// pair is not recorded as an opaque duty (the opaque flag needs an open
/// destination or a parameter), so the value is accepted exactly like a bare
/// `null` binding; a concrete destination still reports each arm through
/// [`null_arm_needs_report`].
pub fn settle_null_arm(arm: &Ty, sibling: &Ty) -> Option<NullArmSettlement> {
    if !is_null_shaped(arm) {
        return None;
    }
    let Some(result) = conditional_result(arm, sibling) else {
        return Some(NullArmSettlement::Deferred);
    };
    if result.is_unknown() || contains_param(&result) {
        return Some(NullArmSettlement::Deferred);
    }
    if result.nullable {
        return Some(NullArmSettlement::Nullable);
    }
    if accepts_bare_null(&result) {
        return Some(NullArmSettlement::EmptyState);
    }
    Some(NullArmSettlement::NotAllowed)
}

/// True when a type accepts the all-zero empty state without a `?` suffix.
///
/// A view, `raw`, `cstring`, and slice carry the empty state directly. A
/// handle or `Box` needs its nullable form, so it is not a bare-null
/// destination. The own stage's destination rule delegates to this predicate.
pub fn accepts_bare_null(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Raw(_) | TyKind::CString | TyKind::Str | TyKind::StaticStr => true,
        TyKind::Array { .. } => ty.is_slice(),
        _ => false,
    }
}

/// True when a conditional's null arm must report at its context.
///
/// The arm reports only when it is the null shape and the context — the
/// destination or the sibling arm — is concrete and non-nullable. A nullable
/// or still-open context accepts the null, exactly as the concrete spelling
/// does.
pub fn null_arm_needs_report(arm: &Ty, context: &Ty) -> bool {
    is_null_shaped(arm) && context_requires_concrete(context)
}

/// True when a type carries a length for the `len` intrinsic.
///
/// The frozen surface is an array or slice, a `str`, a `cstring`, the owned
/// `String` handle, and the growable `Array<T>`. A raw pointer keeps the
/// historical empty-length fallback; a scalar, enum, or arbitrary struct does
/// not.
pub fn len_operand_capable(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Array { .. }
        | TyKind::Str
        | TyKind::StaticStr
        | TyKind::CString
        | TyKind::Raw(_) => true,
        TyKind::Handle(name) => name == "String",
        TyKind::Struct(name, _) => name == "Array",
        _ => false,
    }
}

/// True when a nullable value reaches a context that cannot hold null.
///
/// A non-nullable concrete destination keeps the possible-null rule; a
/// nullable or still-open destination defers the judgment to its instance.
pub fn nullable_value_needs_narrowing(value: &Ty, context: &Ty) -> bool {
    value.nullable && context_requires_concrete(context)
}

/// True when a context cannot hold null and is concrete enough to judge.
fn context_requires_concrete(context: &Ty) -> bool {
    !context.nullable && !context.is_unknown() && !contains_param(context)
}

/// True when an integer value fits the scalar type's range.
///
/// `usize` and `isize` are treated as 32-bit, matching the primary m68k
/// target; the exact width only matters for a literal that nearly fills them.
pub fn int_fits(value: i128, scalar: ScalarType) -> bool {
    match scalar {
        ScalarType::I8 => (-128..=127).contains(&value),
        ScalarType::I16 => (-32768..=32767).contains(&value),
        ScalarType::I32 | ScalarType::Isize => (-2147483648..=2147483647).contains(&value),
        ScalarType::U8 => (0..=255).contains(&value),
        ScalarType::U16 => (0..=65535).contains(&value),
        ScalarType::U32 | ScalarType::Usize => (0..=4294967295).contains(&value),
        ScalarType::F32 | ScalarType::F64 | ScalarType::Bool => true,
    }
}

/// Reads the integer value of a decimal literal, including a negated one.
pub fn int_literal_value(expr: &Expr) -> Option<i128> {
    match &expr.kind {
        ExprKind::Int(value, _) => Some(*value as i128),
        ExprKind::Unary {
            op: crate::ast::UnaryOp::Neg,
            operand,
        } => match &operand.kind {
            ExprKind::Int(value, _) => Some(-(*value as i128)),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests;
