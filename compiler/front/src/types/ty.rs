//! The pure type vocabulary: the type universe and the questions a type
//! answers by its own shape.
//!
//! Nothing here reads the program's declarations or its syntax. A question that
//! needs a struct's fields, an enum's backing or a written expression belongs
//! to the type table or to the code beside it in the parent module.

use std::collections::BTreeMap;

use crate::ops::{Mode, ScalarType};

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

/// True for a type that is a view over other storage.
///
/// A view is a cheap pointer-and-length value, so binding or copying it does
/// not move the storage it points into. A slice is a view; a fixed array is not
/// — it is inline storage the value owns.
pub fn is_view(ty: &Ty) -> bool {
    match ty.kind {
        TyKind::Str | TyKind::CString | TyKind::StaticStr => true,
        TyKind::Array { .. } => ty.is_slice(),
        _ => false,
    }
}

/// True for a view type, or a fixed array whose element is a view.
///
/// [`is_view`] plus the view-element array spelling: the return's escape
/// checks treat a `str[N]` like the single `str` it repeats, while an array of
/// owned handles (`String[N]`) owns its elements and stays outside.
pub fn is_view_like(ty: &Ty) -> bool {
    if is_view(ty) {
        return true;
    }
    match &ty.kind {
        TyKind::Array { element, .. } => is_view_like(element),
        _ => false,
    }
}
