//! The program-wide type table.
//!
//! The table collects every struct, enum, handle, function, and global the
//! program declares, so a written type name can be turned into a [`Ty`] and a
//! struct's fields can be looked up. Names are global within a program; the
//! MVP corpus and the diagnostic fixtures declare each type once, so a
//! program-wide name is enough. A future revision can qualify the keys by
//! module without changing the callers.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ast::{CallableBound, Expr, ExprKind, Item, QualifiedName, Type, TypeKind, TypeParam};
use crate::ops::{Mode, ScalarType};
use crate::consts::ConstFolder;
use crate::load::Loaded;
use crate::span::Span;

use super::facts::defs::FactId;
use super::facts::summary::{DeclInput, Summary, TypeFacts};
use super::facts::ByValue;
use super::layout::{AbiLayout, Measure};
use super::{instance_over_cap, int_literal_value, substitute_instance, FuncParam, FuncTy, Ty, TyKind, MAX_INSTANCES};

mod names;
mod sizes;

/// The largest size, in bytes, of any type a program may declare.
///
/// Every profile types `isize` as a 32-bit signed integer, and a larger
/// object is rejected by the m68k C compiler, so a struct, array, or generic
/// instance larger than this is reported instead of emitted.
pub const MAX_TYPE_BYTES: usize = i32::MAX as usize;

/// A function signature collected from a declaration.
#[derive(Clone, Debug)]
pub struct FuncSig {
    /// Parameter types in order.
    pub params: Vec<Ty>,
    /// The declared mode of each parameter, in order.
    ///
    /// The checker keeps the modes so a call can tell a `take` argument, which
    /// moves its value, from a lend. A signature rebuilt from a function
    /// pointer type has no declaration, so its mode list is empty.
    pub modes: Vec<crate::ops::Mode>,
    /// Return type.
    pub returns: Ty,
    /// The function's generic parameters, each with its optional callable bound.
    pub type_params: Vec<TypeParamSig>,
}

/// A generic parameter with its optional callable bound.
///
/// The bound is resolved when the signature is collected, so the checker can
/// verify a concrete argument against it without re-reading the declaration.
#[derive(Clone, Debug)]
pub struct TypeParamSig {
    /// Parameter name.
    pub name: String,
    /// The `func(...)` bound, when the declaration wrote one.
    pub bound: Option<FuncTy>,
}

impl FuncSig {
    /// The function-pointer type of this signature.
    ///
    /// The modes are zipped back with the parameter types, so a declared
    /// `borrow` parameter keeps its mode in the function type. A signature
    /// whose mode list is shorter than its parameter list (the default shape)
    /// leaves the missing entries mode-less.
    pub fn ty(&self) -> FuncTy {
        FuncTy {
            params: self
                .params
                .iter()
                .enumerate()
                .map(|(index, ty)| FuncParam {
                    ty: ty.clone(),
                    mode: self.modes.get(index).copied().unwrap_or(Mode::None),
                })
                .collect(),
            returns: Box::new(self.returns.clone()),
        }
    }
}

impl Default for FuncSig {
    fn default() -> Self {
        Self {
            params: Vec::new(),
            modes: Vec::new(),
            returns: Ty::unknown(),
            type_params: Vec::new(),
        }
    }
}

/// The shape of a declared struct.
#[derive(Default)]
struct StructInfo {
    /// Fields in declaration order.
    fields: Vec<(String, Ty)>,
    /// Written names of the struct's generic parameters.
    type_params: Vec<String>,
    /// True when the struct has a `volatile` field, making it an overlay type.
    overlay: bool,
    /// The struct's measure under the table's layout, recorded when its size
    /// is resolved: `None` for a generic declaration, whose instances are
    /// measured on demand, and for a struct in a cycle, which has no size.
    measure: Option<Measure>,
    /// True once the build has resolved the struct's size, known or not.
    sized: bool,
    /// True when the struct lies in a cycle of the size graph: it contains
    /// itself by value, or one of its by-value extents measures itself.
    cyclic: bool,
}

/// The shape of a declared enum.
struct EnumInfo {
    /// The required integer backing type.
    backing: Ty,
    /// Member names in declaration order.
    members: Vec<String>,
}

/// Where a type is declared.
struct TypeOrigin {
    module: String,
    span: Span,
    kind: DeclaredKind,
    /// True for a declaration of the embedded library.
    library: bool,
}

/// What kind of type a declaration makes.
#[derive(Clone, Copy, PartialEq)]
enum DeclaredKind {
    Struct,
    Enum,
    Handle,
    /// The handle `String`, which the language itself declares. A program may
    /// have a struct of that name, but no other handle and no enum.
    Predeclared,
}

/// Two types of one name in two modules.
pub struct TypeCollision {
    /// The name.
    pub name: String,
    /// The module of the declaration that is reported.
    pub module: String,
    /// The reported declaration's name.
    pub span: Span,
    /// The module of the other declaration.
    pub other: String,
}

/// Every declared type of a loaded program, keyed by its written name.
#[derive(Default)]
pub struct TypeTable {
    structs: BTreeMap<String, StructInfo>,
    /// Every declaration of each simple type name, in build order: structs,
    /// enums and handles share one key.
    type_origins: BTreeMap<String, Vec<TypeOrigin>>,
    enums: BTreeMap<String, EnumInfo>,
    handles: BTreeSet<String>,
    functions: BTreeMap<String, BTreeMap<String, FuncSig>>,
    globals: BTreeMap<String, BTreeMap<String, Ty>>,
    /// The module-level constants that are a pointer to a fixed address
    /// (`raw Regs(0xDFF000)`), by module and name: they name no storage of the
    /// program.
    fixed_addresses: BTreeSet<(String, String)>,
    /// The target ABI's layout, for the sizes an extent position must match.
    layout: AbiLayout,
    /// Which type parameters each struct declaration holds by value.
    by_value: ByValue,
    /// True while the build resolves sizes, when only final sizes may be read.
    building: Cell<bool>,
    /// The measures of generic instances under the table's layout, by type.
    ///
    /// During the build only known measures are kept: in dependency order a
    /// known measure is final, while an unknown one may still change. After
    /// the build every answer is kept.
    measures: RefCell<HashMap<Ty, Option<InstanceMeasure>>>,
    /// The address of every written extent in a struct field or a
    /// module-level type that the build could not fold: one inside a size
    /// cycle, or one that is not constant.
    unfolded_extents: HashSet<usize>,
    /// The reachability facts of every declaration, computed once every field
    /// type is final.
    facts: OnceCell<TypeFacts>,
}

impl TypeTable {
    /// The types of one name that two modules declare: each declaration that has
    /// to be renamed.
    ///
    /// The table keys types by simple name, whatever their kind, so one cannot be
    /// told from the other. A duplicate inside one module is the loader's
    /// declaration error. Where the library declares the name, every declaration
    /// of the program is reported, and otherwise every one after the first.
    pub fn type_collisions(&self) -> Vec<TypeCollision> {
        let mut collisions = Vec::new();
        for (name, origins) in &self.type_origins {
            let other_kind = origins.iter().any(|origin| matches!(origin.kind, DeclaredKind::Handle | DeclaredKind::Enum));
            let origins: Vec<&TypeOrigin> = origins.iter().filter(|origin| origin.kind != DeclaredKind::Predeclared || other_kind).collect();
            let Some(kept) = origins.iter().find(|origin| origin.library).or(origins.first()) else {
                continue;
            };
            for origin in origins.iter().filter(|origin| origin.module != kept.module && !origin.library) {
                collisions.push(TypeCollision { name: name.clone(), module: origin.module.clone(), span: origin.span, other: kept.module.clone() });
            }
        }
        collisions
    }

    /// Collects the declarations of every module: first the name sets (so a
    /// reference can be classified), then the struct fields, enum backings,
    /// and module-level types with every written extent pending, then the
    /// extents and sizes in the order they depend on each other, and last the
    /// function signatures against the finished sizes.
    pub fn build(loaded: &Loaded, layout: AbiLayout) -> Self {
        let mut table = TypeTable {
            layout,
            ..TypeTable::default()
        };
        // No size is final until the size pass has run, so none is kept.
        table.building.set(true);
        table.handles.insert("String".to_owned());
        // The language itself declares `String`; the library's text module holds
        // its operations.
        table.type_origins.insert(
            "String".to_owned(),
            vec![TypeOrigin { module: "std.text".to_owned(), span: Span::default(), kind: DeclaredKind::Predeclared, library: true }],
        );

        for module in loaded.modules.values() {
            let mut declares = |name: &str, span: Span, kind: DeclaredKind| {
                let origin = TypeOrigin { module: module.name.clone(), span, kind, library: module.embedded };
                table.type_origins.entry(name.to_owned()).or_default().push(origin);
            };
            for item in &module.items {
                match item {
                    Item::Struct(decl) => declares(&decl.name, decl.name_span, DeclaredKind::Struct),
                    Item::Enum(decl) => declares(&decl.name, decl.name_span, DeclaredKind::Enum),
                    Item::Handle(decl) => declares(&decl.name, decl.name_span, DeclaredKind::Handle),
                    _ => {}
                }
            }
            for item in &module.items {
                match item {
                    Item::Struct(decl) => {
                        table.structs.entry(decl.name.clone()).or_default();
                    }
                    Item::Enum(decl) => {
                        table.enums.entry(decl.name.clone()).or_insert_with(|| EnumInfo {
                            backing: Ty::unknown(),
                            members: Vec::new(),
                        });
                    }
                    Item::Handle(decl) => {
                        table.handles.insert(decl.name.clone());
                    }
                    Item::Func(decl) | Item::Comptime(decl) => {
                        table
                            .functions
                            .entry(module.name.clone())
                            .or_default()
                            .insert(decl.name.clone(), FuncSig::default());
                    }
                    Item::GlobalLet(decl) => {
                        table
                            .globals
                            .entry(module.name.clone())
                            .or_default()
                            .insert(decl.name.clone(), Ty::unknown());
                    }
                    Item::GlobalConst(decl) => {
                        table
                            .globals
                            .entry(module.name.clone())
                            .or_default()
                            .insert(decl.name.clone(), Ty::unknown());
                    }
                    Item::Ffi(_) | Item::Intrinsic(_) => {}
                }
            }
        }

        for module in loaded.modules.values() {
            for item in &module.items {
                match item {
                    Item::Struct(decl) => {
                        let params = type_param_names(&decl.type_params);
                        let fields = decl
                            .fields
                            .iter()
                            .map(|field| (field.name.clone(), resolve_pending(&field.ty, &params, &table, module)))
                            .collect();
                        let overlay = decl.fields.iter().any(|field| field.volatile);
                        table.structs.insert(
                            decl.name.clone(),
                            StructInfo {
                                fields,
                                type_params: params,
                                overlay,
                                ..StructInfo::default()
                            },
                        );
                    }
                    Item::Enum(decl) => {
                        // Only an integer backing is a size: any other backing
                        // is reported by the type stage, and storing it would
                        // let a measure follow a cycle of enums.
                        let backing = resolve_pending(&decl.backing, &[], &table, module);
                        let backing = if backing.is_integer() { backing } else { Ty::unknown() };
                        let members = decl.members.iter().map(|member| member.name.clone()).collect();
                        table
                            .enums
                            .insert(decl.name.clone(), EnumInfo { backing, members });
                    }
                    Item::GlobalLet(decl) => {
                        let ty = resolve_pending(&decl.ty, &[], &table, module);
                        if let Some(module_globals) = table.globals.get_mut(&module.name) {
                            module_globals.insert(decl.name.clone(), ty);
                        }
                    }
                    Item::GlobalConst(decl) => {
                        let ty = resolve_pending(&decl.ty, &[], &table, module);
                        if is_fixed_address(&decl.value, module) {
                            table.fixed_addresses.insert((module.name.clone(), decl.name.clone()));
                        }
                        if let Some(module_globals) = table.globals.get_mut(&module.name) {
                            module_globals.insert(decl.name.clone(), ty);
                        }
                    }
                    // Signatures are resolved once every size is final.
                    Item::Func(_) | Item::Comptime(_) | Item::Handle(_) | Item::Ffi(_) | Item::Intrinsic(_) => {}
                }
            }
        }
        table.resolve_sizes(loaded);
        // Every field type is final, so the facts are computed now; a
        // concrete answer is kept only from here on.
        let _ = table.facts();
        table
    }

    /// The reachability facts of the table's declarations.
    ///
    /// A table built from a program computes them at the end of its build. A
    /// table assembled directly, as unit tests do, computes them at the first
    /// question, after its declarations are in place.
    pub(crate) fn facts(&self) -> &TypeFacts {
        self.facts.get_or_init(|| {
            let decls: Vec<DeclInput<'_>> = self
                .structs
                .iter()
                .map(|(name, info)| DeclInput {
                    name,
                    params: &info.type_params,
                    fields: info.fields.iter().map(|(_, ty)| ty).collect(),
                    overlay: info.overlay,
                })
                .collect();
            TypeFacts::compute(&decls)
        })
    }

    /// Whether a concrete type satisfies a fact.
    pub(crate) fn holds(&self, fact: FactId, ty: &Ty) -> bool {
        self.facts().holds(fact, ty)
    }

    /// The summary of a struct declaration for a fact.
    pub(crate) fn fact_summary(&self, name: &str, fact: FactId) -> Option<&Summary> {
        self.facts().summary(name, fact)
    }

    /// Collects the struct declarations the type term `ty` holds by value
    /// directly (see [`ByValue::decls_held`]).
    pub(crate) fn by_value_decls<'s>(&'s self, ty: &Ty, out: &mut Vec<&'s str>) {
        self.by_value.decls_held(ty, out);
    }

    /// True when the declaration `name` holds its parameter at `position` by
    /// value.
    pub(crate) fn holds_by_value(&self, name: &str, position: usize) -> bool {
        self.by_value.holds(name, position)
    }

    /// True when the build could not fold this written extent of a struct
    /// field or a module-level type: it lies in a size cycle, or it is not
    /// constant. The type stage reports such an extent as not constant even
    /// when its own fold of the written type succeeds, so the two never
    /// disagree about a field's length.
    pub fn extent_unfolded(&self, expr: &Expr) -> bool {
        self.unfolded_extents.contains(&(expr as *const Expr as usize))
    }

    /// True when the declaration of struct `name` at `span` is the one the
    /// table keeps: a name declared in two modules (an error the type stage
    /// reports) keeps its last declaration.
    pub fn keeps_struct_declared_at(&self, name: &str, span: Span) -> bool {
        self.type_origins
            .get(name)
            .and_then(|origins| origins.iter().rev().find(|origin| origin.kind == DeclaredKind::Struct))
            .is_some_and(|origin| origin.span == span)
    }

    /// True when the program declares a struct with this name.
    pub fn is_struct(&self, name: &str) -> bool {
        self.structs.contains_key(name)
    }

    /// True when the program declares an enum with this name.
    pub fn is_enum(&self, name: &str) -> bool {
        self.enums.contains_key(name)
    }

    /// True when the program declares a handle with this name, or it is the
    /// built-in `String`.
    pub fn is_handle(&self, name: &str) -> bool {
        self.handles.contains(name)
    }

    /// The declared fields of a struct, in declaration order.
    pub fn struct_fields(&self, name: &str) -> Option<&[(String, Ty)]> {
        self.structs.get(name).map(|info| info.fields.as_slice())
    }

    /// The written names of a struct's generic parameters.
    pub fn struct_type_params(&self, name: &str) -> Option<&[String]> {
        self.structs
            .get(name)
            .map(|info| info.type_params.as_slice())
    }

    /// True when a struct has a `volatile` field and is therefore an overlay
    /// type that cannot be used as an ordinary value.
    pub fn is_overlay(&self, name: &str) -> bool {
        self.structs.get(name).is_some_and(|info| info.overlay)
    }

    /// The name of the first overlay struct a value of `ty` holds, in field
    /// order: through struct fields after substitution, array elements
    /// (fixed and slice), and `Box` elements, but not through a `raw`
    /// pointer. Exact at any depth.
    pub fn overlay_reached(&self, ty: &Ty) -> Option<String> {
        super::facts::witness::overlay_reached(self, ty)
    }

    /// The first rule a `Box` reachable from `ty` violates, as its registered
    /// code and first line. Exact at any depth.
    pub fn box_rule_violation(&self, ty: &Ty) -> Option<(&'static str, String)> {
        super::facts::witness::box_rule_violation(self, ty)
    }

    /// True when a value of this type can hold a view, a pointer, or a
    /// handle, that is, when it can keep a lend of other storage alive after
    /// the statement that produced it.
    ///
    /// The leaves are `str`, `static str`, `cstring`, slices, `raw T`, every
    /// handle (the built-in `String` included), and `Box<T>`. The test looks
    /// through fixed-array elements, the substituted fields of a struct, and
    /// every type argument of a generic instance, so every growable
    /// `Array<T>` is lend-capable through its buffer. A type parameter met in
    /// those positions, or a type the checker could not resolve, counts as
    /// lend-capable because its instance may be; a function type does not,
    /// whatever it mentions. Exact at any depth.
    pub fn is_lend_capable(&self, ty: &Ty) -> bool {
        self.holds(FactId::LendCapable, ty)
    }

    /// True when storage of type `ty` can hold a view: a string or array view,
    /// or a field, element, boxed value, or type argument that is one. An
    /// owned handle, a scalar, and a `raw` pointer cannot; a type parameter or
    /// an unknown type may.
    pub fn can_hold_view(&self, ty: &Ty) -> bool {
        self.holds(FactId::CanHoldView, ty)
    }

    /// True when storage of type `ty` can hold a view that reads freed storage
    /// once its owner is released: every view of [`TypeTable::can_hold_view`]
    /// but a `static str`, whose text lives as long as the program.
    pub fn can_hold_ending_view(&self, ty: &Ty) -> bool {
        self.holds(FactId::CanHoldEndingView, ty)
    }

    /// True when storage of type `ty` can hold a `raw` pointer, directly or in
    /// a field, element, boxed value, or type argument. Such a pointer can
    /// point into a view's bytes. A type parameter or an unknown type may.
    pub fn can_hold_pointer(&self, ty: &Ty) -> bool {
        self.holds(FactId::CanHoldPointer, ty)
    }

    /// True when a value of `ty` can hold a `raw` pointer at any depth of
    /// fields, elements, boxed values, and type arguments; the same question
    /// as [`TypeTable::can_hold_pointer`].
    pub fn holds_raw_pointer(&self, ty: &Ty) -> bool {
        self.can_hold_pointer(ty)
    }

    /// True when a value of `ty` carries a view in one of its positions: a
    /// view-like type, or a substituted field or array element that does. A
    /// handle, a scalar, or a raw pointer owns or reaches its value without
    /// carrying a view into frame storage.
    pub fn may_carry_view(&self, ty: &Ty) -> bool {
        self.holds(FactId::MayCarryView, ty)
    }

    /// True when `ty` owns storage a view can be derived from: a handle or a
    /// `raw` field, element, or nested field. A view-only struct (`str[N]`)
    /// names storage it does not own.
    pub fn has_owned_viewable_storage(&self, ty: &Ty) -> bool {
        self.holds(FactId::OwnedViewableStorage, ty)
    }

    /// True when a view can be derived from storage of type `ty`: a string
    /// view, a handle, a `raw` pointer, or a struct field or array element
    /// that is one.
    pub fn may_view_from_storage(&self, ty: &Ty) -> bool {
        self.holds(FactId::ViewFromStorage, ty)
    }

    /// True when a value of `ty` holds an owned handle or box (directly, in a
    /// fixed array, or in a struct field or type argument), so a copy of it
    /// may be the very handle another binding owns. A type parameter or an
    /// unknown type is assumed to hold one. `ty` is the substituted type.
    pub fn holds_handle(&self, ty: &Ty) -> bool {
        self.holds(FactId::HoldsHandle, ty)
    }

    /// True when a view can be taken of storage a value of `ty` owns: a
    /// `String` or `Buffer`, a fixed array, a box, or an aggregate, closure,
    /// or type parameter that may hold one. `ty` is the substituted type.
    pub fn viewable(&self, ty: &Ty) -> bool {
        self.holds(FactId::Viewable, ty)
    }

    /// True when a value of `ty` can hold a view or a pointer, and so can lead
    /// to storage it does not own; with `views` false, string and array views
    /// do not count. `ty` is the substituted type.
    pub fn reaches_storage(&self, ty: &Ty, views: bool) -> bool {
        let fact = if views { FactId::ReachesStorage } else { FactId::ReachesStorageNoViews };
        self.holds(fact, ty)
    }

    /// True when a declared type stores a view anywhere, reading struct
    /// fields as declared.
    pub fn stores_view_storage(&self, ty: &Ty) -> bool {
        self.holds(FactId::StoresViewStorage, ty)
    }

    /// True when releasing an old value of `ty` emits a drop: a handle or
    /// box, or a struct with a substituted field that does. A fixed array
    /// does not: its assignment keeps the old value with a byte copy.
    pub fn emits_drop(&self, ty: &Ty) -> bool {
        self.holds(FactId::EmitsDrop, ty)
    }

    /// The type of one struct field.
    pub fn struct_field(&self, name: &str, field: &str) -> Option<Ty> {
        self.structs
            .get(name)
            .and_then(|info| info.fields.iter().find(|(f, _)| f == field))
            .map(|(_, ty)| ty.clone())
    }

    /// The declared type of a struct field with the instance's arguments
    /// substituted.
    ///
    /// `base` is the struct instance type (`Pair<i32>`), so a field written in
    /// terms of the declaration's parameters is resolved to the instance's
    /// argument. Returns `None` when `base` is not a struct, or the struct or
    /// field is unknown.
    pub fn instance_field(&self, base: &Ty, field: &str) -> Option<Ty> {
        let TyKind::Struct(name, args) = &base.kind else {
            return None;
        };
        let declared = self.struct_field(name, field)?;
        let params = self.struct_type_params(name).unwrap_or(&[]);
        Some(substitute_instance(&declared, params, args))
    }

    /// The backing integer type of an enum.
    pub fn enum_backing(&self, name: &str) -> Option<&Ty> {
        self.enums.get(name).map(|info| &info.backing)
    }

    /// True when the enum declares this member name.
    pub fn enum_has_member(&self, name: &str, member: &str) -> bool {
        self.enums
            .get(name)
            .is_some_and(|info| info.members.iter().any(|known| known == member))
    }

    /// The signature of a module-level function.
    pub fn function(&self, module: &str, name: &str) -> Option<&FuncSig> {
        self.functions.get(module).and_then(|fns| fns.get(name))
    }

    /// The declared type of a module-level `let` or `const`.
    pub fn global(&self, module: &str, name: &str) -> Option<&Ty> {
        self.globals.get(module).and_then(|globals| globals.get(name))
    }

    /// True when values of the type copy instead of moving.
    ///
    /// Duplicability is derived from the type's fields and elements: a handle,
    /// a `Box`, and a capturing closure own a resource and are move-only, and
    /// an aggregate that holds one by value, at any depth, is move-only as
    /// well. A slice is a view and copies; a type parameter is treated as
    /// duplicable. The answer comes from the declarations' facts, so it is
    /// exact however deep or recursive the declarations are.
    pub fn duplicable(&self, ty: &Ty) -> bool {
        !self.holds(FactId::OwnsMoveOnly, ty)
    }

    /// True when a call passes the whole container by value.
    ///
    /// A duplicable struct is copied, so a view store fills only the callee's
    /// copy. A slice copies only its pointer and length, so it still reaches the
    /// caller's storage; a view-like root is shared storage by definition, not a
    /// copy of its backing. C passes a fixed array by address and the function
    /// that changes one makes the copy, so the call itself copies nothing.
    pub fn copies_whole_value(&self, ty: &Ty) -> bool {
        self.duplicable(ty)
            && !matches!(
                ty.kind,
                TyKind::Array { .. }
                    | TyKind::Str
                    | TyKind::StaticStr
                    | TyKind::CString
                    | TyKind::Raw(_)
            )
    }

    /// The storage size of a type in bytes, when it is known at this stage.
    ///
    /// The value is the declared width without padding, which a value-position
    /// constant fold uses; a type whose size is not modelled yields `None` so
    /// the caller can defer.
    pub fn size_of(&self, ty: &Ty) -> Option<usize> {
        self.measure(self.layout, ty).map(|measure| measure.packed)
    }

    /// The byte size of a type under the target ABI.
    ///
    /// The declared layout sums field widths without the target's alignment
    /// padding and assumes 32-bit pointers; an array extent must equal the C
    /// type the emitter spells, so the extent position measures through this
    /// ABI-faithful counterpart instead.
    pub fn abi_size_of(&self, ty: &Ty) -> Option<usize> {
        self.layout.size_of(self, ty)
    }

    /// The type's ABI size when it is larger than [`MAX_TYPE_BYTES`], the
    /// largest size any profile can hold; `None` when it fits or its size is
    /// unknown.
    pub fn too_large(&self, ty: &Ty) -> Option<usize> {
        self.abi_size_of(ty).filter(|size| *size > MAX_TYPE_BYTES)
    }

    /// The measure of a type under `layout`.
    pub(super) fn measure(&self, layout: AbiLayout, ty: &Ty) -> Option<Measure> {
        layout.term(ty, &mut |inner| self.struct_measure(layout, inner), self)
    }

    /// The measure of one struct type under `layout`.
    ///
    /// Under the table's own layout a non-generic declaration reads the size
    /// the build recorded, and a generic instance is measured once and kept.
    /// Anything else is measured bottom-up by [`TypeTable::measure_struct`].
    fn struct_measure(&self, layout: AbiLayout, ty: &Ty) -> Option<Measure> {
        let TyKind::Struct(name, args) = &ty.kind else {
            return None;
        };
        let info = self.structs.get(name)?;
        let own = layout == self.layout;
        if own && info.sized && info.type_params.is_empty() {
            return info.measure;
        }
        // An instance that holds a type parameter inline has no size until it
        // is instantiated; measuring it would walk its whole chain of
        // instances only to meet the parameter at the end.
        if args.iter().enumerate().any(|(position, arg)| self.by_value.holds(name, position) && self.holds_param_inline(arg)) {
            return None;
        }
        debug_assert!(
            !own || !self.building.get() || !info.type_params.is_empty(),
            "the size of '{name}' is read before the build resolved it"
        );
        let key = self.layout_key(&Ty::struct_with(name.clone(), args.clone()));
        if own {
            if let Some(known) = self.measures.borrow().get(&key) {
                return known.map(|instance| instance.measure);
            }
        }
        let measured = self.measure_struct(layout, &key);
        if own && measured.is_none() && !self.building.get() {
            self.measures.borrow_mut().insert(key, None);
        }
        measured.map(|instance| instance.measure)
    }

    /// True when a value of `ty` holds a type parameter inline: the
    /// parameter itself, the element of a fixed array that does, or an
    /// argument a struct holds by value that does. The recursion follows the
    /// written term only, so its depth is bounded by the type's nesting.
    fn holds_param_inline(&self, ty: &Ty) -> bool {
        match &ty.kind {
            TyKind::Param(_) => true,
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => self.holds_param_inline(element),
            TyKind::Struct(name, args) => args
                .iter()
                .enumerate()
                .any(|(position, arg)| self.by_value.holds(name, position) && self.holds_param_inline(arg)),
            _ => false,
        }
    }

    /// The struct type `ty` with every type argument its layout cannot depend
    /// on erased: an argument the declaration does not hold by value (one
    /// behind `raw`, `Box`, a slice, a function type, or `Array`) is replaced
    /// by one placeholder, and an argument it holds by value is keyed the same
    /// way. Two instances with the same key have the same layout, so a chain
    /// of declarations that wraps such an argument at every level
    /// (`S_k<T> { f: S_{k-1}<W<T>>; }` over `S0<T> { p: raw T; }`) is measured
    /// once per declaration, not once per instance, and the instance bounds
    /// apply to what is stored inline.
    fn layout_key(&self, ty: &Ty) -> Ty {
        match &ty.kind {
            TyKind::Struct(name, args) => Ty::struct_with(
                name.clone(),
                args.iter()
                    .enumerate()
                    .map(|(position, arg)| {
                        if self.by_value.holds(name, position) {
                            self.layout_key(arg)
                        } else {
                            Ty {
                                kind: TyKind::Param(String::new()),
                                nullable: false,
                            }
                        }
                    })
                    .collect(),
            ),
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => Ty {
                kind: TyKind::Array {
                    element: Box::new(self.layout_key(element)),
                    extents: extents.clone(),
                },
                nullable: false,
            },
            _ => ty.clone(),
        }
    }

    /// Measures a struct type bottom-up: every struct type it holds by value
    /// is measured before it, on an explicit stack, so a long chain of
    /// generic declarations costs no compiler stack. Under the table's own
    /// layout every generic instance measured on the way is kept.
    ///
    /// The answer is unknown when a struct reached lies in a cycle of the
    /// size graph or contains itself, when the arguments an instance holds by
    /// value pass the instance bounds (the others are erased by
    /// [`TypeTable::layout_key`]), or when the instance count of a generic instance
    /// reached passes [`MAX_INSTANCES`]. That count is one for the instance
    /// plus the counts of the distinct generic instances it holds by value
    /// directly, so it counts an instance once per path to it: it depends
    /// only on the type, never on the queries made before, and it bounds the
    /// work of measuring a chain whose generic arguments branch.
    fn measure_struct(&self, layout: AbiLayout, root: &Ty) -> Option<InstanceMeasure> {
        let own = layout == self.layout;
        let mut measured: HashMap<Ty, InstanceMeasure> = HashMap::new();
        let mut entered: HashSet<Ty> = HashSet::new();
        let mut stack: Vec<(Ty, bool)> = vec![(root.clone(), false)];
        // The measure of a struct type that needs no pass of its own: a
        // recorded declaration, or a generic instance measured before.
        // `Some(None)` is a type known to have no size.
        let known = |ty: &Ty, measured: &HashMap<Ty, InstanceMeasure>| -> Option<Option<InstanceMeasure>> {
            if let Some(instance) = measured.get(ty) {
                return Some(Some(*instance));
            }
            let TyKind::Struct(name, _) = &ty.kind else {
                return Some(None);
            };
            let Some(info) = self.structs.get(name) else {
                return Some(None);
            };
            if !own {
                return None;
            }
            if info.sized && info.type_params.is_empty() {
                return Some(info.measure.map(|measure| InstanceMeasure { measure, instances: 0 }));
            }
            self.measures.borrow().get(ty).copied()
        };
        while let Some((ty, expanded)) = stack.pop() {
            if measured.contains_key(&ty) {
                continue;
            }
            let TyKind::Struct(name, args) = &ty.kind else {
                return None;
            };
            let info = self.structs.get(name)?;
            let params = info.type_params.as_slice();
            let fields: Vec<Ty> = info
                .fields
                .iter()
                .map(|(_, field)| substitute_instance(field, params, args))
                .collect();
            let mut deps = Vec::new();
            for field in &fields {
                struct_deps(field, &mut deps);
            }
            let mut distinct: Vec<Ty> = Vec::new();
            for dep in deps {
                let dep = self.layout_key(&dep);
                if !distinct.contains(&dep) {
                    distinct.push(dep);
                }
            }
            if expanded {
                let mut instances = usize::from(!args.is_empty());
                for dep in &distinct {
                    let dep = known(dep, &measured).flatten()?;
                    instances = instances.saturating_add(dep.instances);
                }
                if instances > MAX_INSTANCES {
                    return None;
                }
                let measure = layout.fields(
                    fields.iter(),
                    &mut |inner| {
                        let inner = self.layout_key(&struct_key(inner)?);
                        known(&inner, &measured).flatten().map(|instance| instance.measure)
                    },
                    self,
                )?;
                let instance = InstanceMeasure { measure, instances };
                if own && !args.is_empty() {
                    self.measures.borrow_mut().insert(ty.clone(), Some(instance));
                }
                measured.insert(ty, instance);
                continue;
            }
            if info.cyclic || !entered.insert(ty.clone()) {
                return None;
            }
            if !args.is_empty() && instance_over_cap(args).is_some() {
                return None;
            }
            stack.push((ty.clone(), true));
            for dep in distinct.into_iter().rev() {
                match known(&dep, &measured) {
                    Some(Some(_)) => {}
                    Some(None) => return None,
                    None => {
                        debug_assert!(
                            !own || !self.building.get() || !matches!(&dep.kind, TyKind::Struct(dep_name, _)
                                if self.structs.get(dep_name).is_some_and(|dep_info| dep_info.type_params.is_empty())),
                            "a struct size is read before the build resolved it"
                        );
                        stack.push((dep, false));
                    }
                }
            }
        }
        measured.get(root).copied()
    }

    /// The byte offset of a struct field under the target ABI.
    ///
    /// `offset_of` sums the declared widths without alignment padding; an
    /// emitted `offsetof` and an extent position both use the C layout, so the
    /// two positions agree on a padded struct.
    pub fn abi_offset_of(&self, base: &Ty, field: &str) -> Option<usize> {
        self.layout.offset_of(self, base, field)
    }

    /// The byte offset of a struct field, when every earlier field's size is
    /// known.
    ///
    /// `base` is the struct instance type, so a generic instance's arguments are
    /// substituted into each preceding field's size before it is added.
    pub fn offset_of(&self, base: &Ty, field: &str) -> Option<usize> {
        let TyKind::Struct(name, args) = &base.kind else {
            return None;
        };
        let params = self.struct_type_params(name).unwrap_or(&[]);
        let mut offset = 0usize;
        for (field_name, field_ty) in self.struct_fields(name)? {
            if field_name == field {
                return Some(offset);
            }
            offset = offset.saturating_add(self.size_of(&substitute_instance(field_ty, params, args))?);
        }
        None
    }
}

/// A generic instance's measure with its instance count: one for the
/// instance plus the counts of the distinct generic instances it holds by
/// value directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InstanceMeasure {
    /// The instance's measure under the table's layout.
    measure: Measure,
    /// The instance count, at most [`MAX_INSTANCES`].
    instances: usize,
}

/// The key a struct type's measure is kept under: the same type without its
/// `?` flag, which does not change its layout.
fn struct_key(ty: &Ty) -> Option<Ty> {
    match &ty.kind {
        TyKind::Struct(name, args) => Some(Ty::struct_with(name.clone(), args.clone())),
        _ => None,
    }
}

/// Collects the struct types a field type stores inline: a struct, or the
/// element of a fixed array. The arguments of a struct are its own business.
fn struct_deps(ty: &Ty, out: &mut Vec<Ty>) {
    match &ty.kind {
        TyKind::Struct(..) => out.extend(struct_key(ty)),
        TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
            struct_deps(element, out);
        }
        _ => {}
    }
}

/// True for a number cast to a pointer, such as a hardware address: a literal,
/// or arithmetic over literals and constants of `module` that are numbers.
fn is_fixed_address(value: &Expr, module: &crate::load::Module) -> bool {
    fn number(value: &Expr, module: &crate::load::Module, depth: usize) -> bool {
        match &value.kind {
            ExprKind::Int(..) => true,
            ExprKind::Binary { left, right, .. } => number(left, module, depth) && number(right, module, depth),
            ExprKind::Cast { value, .. } => number(value, module, depth),
            ExprKind::Name(name) if depth < 8 => module.items.iter().any(|item| {
                matches!(item, Item::GlobalConst(decl) if decl.name == *name && number(&decl.value, module, depth + 1))
            }),
            _ => false,
        }
    }
    match &value.kind {
        ExprKind::Unsafe(inner) => is_fixed_address(inner, module),
        ExprKind::RawCast { value, .. } => number(value, module, 0),
        _ => false,
    }
}

/// Resolves a written type with every extent expression left pending: a
/// pending extent becomes a placeholder length, so the array keeps its fixed
/// shape until the size pass folds the real one.
fn resolve_pending(ty: &Type, type_params: &[String], table: &TypeTable, module: &crate::load::Module) -> Ty {
    let mut alias = |name: &str| module.import(name).map(|binding| binding.original.clone());
    resolve_ty_with_alias(
        ty,
        type_params,
        table,
        &mut |_| Some(0),
        &mut alias,
        module.embedded && module.name == "std.mem",
    )
}

/// The byte width of a scalar.
pub(super) fn scalar_size(scalar: crate::ops::ScalarType) -> Option<usize> {
    use crate::ops::ScalarType;
    match scalar {
        ScalarType::I8 | ScalarType::U8 | ScalarType::Bool => Some(1),
        ScalarType::I16 | ScalarType::U16 => Some(2),
        ScalarType::I32 | ScalarType::U32 | ScalarType::F32 => Some(4),
        ScalarType::F64 => Some(8),
        ScalarType::Usize | ScalarType::Isize => Some(4),
    }
}

/// Collects the written names of a declaration's type parameters.
fn type_param_names(params: &[TypeParam]) -> Vec<String> {
    params.iter().map(|param| param.name.clone()).collect()
}

/// Collects a declaration's type parameters, resolving any callable bound.
///
/// `names` is the same parameter list's names, reused so a bound that mentions a
/// sibling parameter (as in `F: func(T): T`) resolves it to an opaque
/// [`TyKind::Param`].
fn type_param_sigs(params: &[TypeParam], names: &[String], table: &TypeTable) -> Vec<TypeParamSig> {
    params
        .iter()
        .map(|param| TypeParamSig {
            name: param.name.clone(),
            bound: param
                .bound
                .as_ref()
                .map(|bound| resolve_callable_bound(bound, names, table)),
        })
        .collect()
}

/// Resolves a `func(...)` bound into a function-pointer signature.
fn resolve_callable_bound(
    bound: &CallableBound,
    type_params: &[String],
    table: &TypeTable,
) -> FuncTy {
    FuncTy {
        params: bound
            .params
            .iter()
            .map(|param| FuncParam {
                ty: resolve_ty(param, type_params, table),
                mode: Mode::None,
            })
            .collect(),
        returns: Box::new(resolve_ty(&bound.returns, type_params, table)),
    }
}

/// Resolves an AST type against the collected declarations.
///
/// A name that is not a known struct, enum, handle, type parameter, or the
/// built-in `String` becomes [`TyKind::Unknown`], so a not-yet-modelled type
/// does not cascade into false diagnostics.
///
/// Array extents are folded by [`int_literal_value`], which reads plain and
/// negated integer literals only. Callers that can evaluate a constant name or
/// arithmetic use [`resolve_ty_with`] to supply their own folder.
pub fn resolve_ty(ty: &Type, type_params: &[String], table: &TypeTable) -> Ty {
    resolve_ty_with(ty, type_params, table, &mut |expr| int_literal_value(expr))
}

/// Resolves an AST type, folding constant array extents through the module's
/// constant environment.
///
/// [`resolve_ty`] folds integer literals only, so a `const`-sized extent
/// becomes an omitted (slice) extent. A declaration type must resolve the same
/// way wherever it is read — the type stage, the ownership stage, and the
/// emitter — or the view a call builds disagrees with the view a signature
/// declares; those shared readers use this resolver.
pub fn resolve_ty_folded(
    ty: &Type,
    type_params: &[String],
    table: &TypeTable,
    module: &crate::load::Module,
    loaded: &Loaded,
) -> Ty {
    let mut folder = ConstFolder::for_extents(table, module, loaded);
    let mut alias = |name: &str| {
        module.import(name).map(|binding| binding.original.clone())
    };
    resolve_ty_with_alias(
        ty,
        type_params,
        table,
        &mut |expr| folder.integer_at(expr, Some(ScalarType::Usize)),
        &mut alias,
        module.embedded && module.name == "std.mem",
    )
}

/// Resolves an AST type, folding each array extent with `fold`.
///
/// `fold` returns the wide integer value of an extent expression, or `None`
/// when it is not constant. A negative or too-large value that does not fit a
/// `usize` leaves the extent unknown so the caller can report the fault.
pub fn resolve_ty_with<F>(
    ty: &Type,
    type_params: &[String],
    table: &TypeTable,
    fold: &mut F,
) -> Ty
where
    F: FnMut(&Expr) -> Option<i128>,
{
    resolve_ty_with_alias(ty, type_params, table, fold, &mut |_| None, false)
}

/// Resolves a written type with a module's import aliases.
///
/// `alias` maps a simple written name (for example `A`) to its original
/// declaration name (`Array`). It is consulted before the table lookup, so an
/// imported type alias reaches the same `Ty` as its original spelling.
pub fn resolve_ty_with_alias<F, A>(
    ty: &Type,
    type_params: &[String],
    table: &TypeTable,
    fold: &mut F,
    alias: &mut A,
    prefer_builtin_box: bool,
) -> Ty
where
    F: FnMut(&Expr) -> Option<i128>,
    A: FnMut(&str) -> Option<String>,
{
    let kind = match &ty.kind {
        TypeKind::Void => TyKind::Void,
        TypeKind::Scalar(scalar) => TyKind::Scalar(*scalar),
        TypeKind::Str => TyKind::Str,
        TypeKind::CString => TyKind::CString,
        TypeKind::StaticStr => TyKind::StaticStr,
        TypeKind::Raw(inner) => TyKind::Raw(Box::new(resolve_ty_with_alias(
            inner, type_params, table, fold, alias, prefer_builtin_box,
        ))),
        TypeKind::Array { element, extents } => TyKind::Array {
            element: Box::new(resolve_ty_with_alias(
                element, type_params, table, fold, alias, prefer_builtin_box,
            )),
            extents: extents
                .iter()
                .map(|extent| {
                    let value = extent.size.as_ref().and_then(|expr| fold(expr))?;
                    usize::try_from(value).ok()
                })
                .collect(),
        },
        TypeKind::Function { params, returns } => TyKind::Func(FuncTy {
            params: params
                .iter()
                .map(|param| FuncParam {
                    ty: resolve_ty_with_alias(
                        &param.ty,
                        type_params,
                        table,
                        fold,
                        alias,
                        prefer_builtin_box,
                    ),
                    mode: param.mode,
                })
                .collect(),
            returns: Box::new(resolve_ty_with_alias(
                returns, type_params, table, fold, alias, prefer_builtin_box,
            )),
        }),
        TypeKind::Named { name, args } => {
            let mut resolved_args = Vec::with_capacity(args.len());
            for arg in args {
                resolved_args.push(resolve_ty_with_alias(
                    arg,
                    type_params,
                    table,
                    fold,
                    alias,
                    prefer_builtin_box,
                ));
            }
            let aliased = if name.segments.len() == 1
                && !name
                    .segments
                    .first()
                    .is_some_and(|name| type_params.iter().any(|param| param == name))
            {
                name.segments.first().and_then(|name| alias(name)).map(|original| {
                    QualifiedName {
                        segments: vec![original],
                        span: name.span,
                    }
                })
            } else {
                None
            };
            resolve_named(
                aliased.as_ref().unwrap_or(name),
                resolved_args,
                type_params,
                table,
                prefer_builtin_box,
            )
        }
        TypeKind::Error => TyKind::Unknown,
    };
    Ty {
        kind,
        nullable: ty.nullable,
    }
}

/// Resolves a named type to its kind.
///
/// A struct keeps its concrete type arguments so a generic consumer can infer
/// its parameters; every other named type ignores them. A qualified path
/// resolves through its last segment: a type table is keyed by the simple
/// declaration name, so `std.mem.Array<i32>` names the same instance as the
/// imported `Array<i32>`. A type parameter is only reachable by its bare name,
/// because a qualified spelling belongs to a module path.
fn resolve_named(
    name: &QualifiedName,
    args: Vec<Ty>,
    type_params: &[String],
    table: &TypeTable,
    prefer_builtin_box: bool,
) -> TyKind {
    let Some(last) = name.segments.last() else {
        return TyKind::Unknown;
    };
    if name.segments.len() == 1 && type_params.iter().any(|param| param == last) {
        return TyKind::Param(last.clone());
    }
    // Inside the embedded `std.mem`, the built-in box wins over a same-named
    // user struct, so the library's own `Box<T>` signatures stay the built-in.
    // A user module keeps the ordinary shadowing order.
    if prefer_builtin_box && last == "Box" && args.len() == 1 {
        return TyKind::Box(Box::new(args.into_iter().next().expect("one argument")));
    }
    if table.is_struct(last) {
        return TyKind::Struct(last.clone(), args);
    }
    if last == "String" {
        return TyKind::Handle("String".to_owned());
    }
    if table.is_handle(last) {
        return TyKind::Handle(last.clone());
    }
    if table.is_enum(last) {
        return TyKind::Enum(last.clone());
    }
    // The built-in owning pointer is a type-only name. A wrong argument count
    // stays unresolved so the declaration check reports E10300 once, rather
    // than inventing a Box of the wrong shape.
    if last == "Box" && args.len() == 1 {
        return TyKind::Box(Box::new(args.into_iter().next().expect("one argument")));
    }
    TyKind::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::ScalarType;
    use crate::diag::Diagnostics;
    use crate::parse::Parser;
    use crate::span::SourceMap;

    /// Builds the table of one module from source, with an empty `main`.
    fn table_from(declarations: &str) -> TypeTable {
        let mut source_map = SourceMap::new();
        let mut diagnostics = Diagnostics::new(false, None);
        let source = format!("module test;\n{declarations}func main(): i32 {{ return 0; }}\n");
        let id = source_map.add_file("test.clo".to_owned(), source);
        let program = Parser::new(&source_map, id, &mut diagnostics).parse_program();
        let loaded = crate::load::load(vec![(id, program)], &mut diagnostics);
        assert_eq!(diagnostics.error_count(), 0, "the test source must load");
        TypeTable::build(&loaded, AbiLayout::host())
    }

    /// A generic-parameter atom, as a struct field is declared before an
    /// instance supplies the argument.
    fn param(name: &str) -> Ty {
        Ty {
            kind: TyKind::Param(name.to_owned()),
            nullable: false,
        }
    }

    /// A non-nullable scalar type.
    fn scalar(scalar: ScalarType) -> Ty {
        Ty::scalar(scalar)
    }

    #[test]
    fn a_handle_field_makes_a_struct_move_only() {
        let table = table_from("struct Label { name: String; }\nstruct Point { x: i32; y: i32; }\n");
        assert!(!table.duplicable(&Ty::struct_("Label")));
        assert!(table.duplicable(&Ty::struct_("Point")));
        assert!(!table.duplicable(&Ty::handle("String")));
        let fixed = Ty::array(Ty::i32_ty(), vec![Some(2)]);
        assert!(table.duplicable(&fixed));
        assert!(!table.copies_whole_value(&fixed));
        let slice = Ty::array(Ty::i32_ty(), vec![None]);
        assert!(table.duplicable(&slice));
        assert!(!table.copies_whole_value(&slice));
        assert!(table.copies_whole_value(&Ty::struct_("Point")));
        assert!(!table.copies_whole_value(&Ty::struct_("Label")));
        assert!(table.duplicable(&scalar(ScalarType::F64)));
    }

    #[test]
    fn duplicability_recurses_through_fields_and_elements() {
        let table = table_from(
            "struct Owner { name: String; }\nstruct Nested { owner: Owner; }\nstruct Plain { n: i32; }\nstruct Batch { items: String[2]; }\n",
        );
        assert!(!table.duplicable(&Ty::struct_("Owner")));
        assert!(!table.duplicable(&Ty::struct_("Nested")));
        assert!(!table.duplicable(&Ty::struct_("Batch")));
        assert!(table.duplicable(&Ty::struct_("Plain")));
        assert!(table.duplicable(&Ty::array(Ty::i32_ty(), vec![Some(4)])));
        // A raw pointer is a copy even when it names an owner.
        assert!(table.duplicable(&Ty::raw(Ty::struct_("Owner"))));
        assert!(table.duplicable(&Ty::unknown()));
    }

    #[test]
    fn a_generic_struct_holding_a_handle_is_move_only() {
        // `Box<String>` owns the `String`, so it copies only if the instance's
        // argument reaches the field; reading the declared `T` would call it
        // duplicable and let a handle be copied without a diagnostic.
        let table = table_from("struct Box<T> { value: T; }\n");
        assert!(table.duplicable(&Ty::struct_with("Box", vec![Ty::i32_ty()])));
        assert!(!table.duplicable(&Ty::struct_with("Box", vec![Ty::handle("String")])));
    }

    #[test]
    fn duplicability_is_exact_past_any_struct_depth() {
        // A handle held 40 struct levels deep still makes every level move
        // only; a copyable chain stays copyable.
        let mut owners = String::from("struct O0 { s: String; }\n");
        let mut plain = String::from("struct P0 { v: i32; }\n");
        for level in 1..=40 {
            owners.push_str(&format!("struct O{level} {{ a: O{}; }}\n", level - 1));
            plain.push_str(&format!("struct P{level} {{ a: P{}; }}\n", level - 1));
        }
        let table = table_from(&format!("{owners}{plain}"));
        assert!(!table.duplicable(&Ty::struct_("O40")));
        assert!(table.duplicable(&Ty::struct_("P40")));
    }

    #[test]
    fn a_generic_struct_size_substitutes_its_type_argument() {
        // `sizeof(Box<i32>)` folds to the concrete field width rather than
        // deferring because the field is the bare parameter `T`.
        let table = table_from("struct Box<T> { value: T; }\n");
        assert_eq!(table.size_of(&Ty::struct_with("Box", vec![Ty::i32_ty()])), Some(4));
    }

    #[test]
    fn a_generic_struct_field_offset_substitutes_its_type_argument() {
        // `offsetof(Pair<i32>, second)` folds to the width of the substituted
        // first field rather than deferring on the bare parameter.
        let table = table_from("struct Pair<T> { first: T; second: T; }\n");
        assert_eq!(table.offset_of(&Ty::struct_with("Pair", vec![Ty::i32_ty()]), "second"), Some(4));
    }

    #[test]
    fn substitute_instance_keeps_an_unbound_parameter() {
        // No parameters or no arguments is a no-op, so a non-generic type is
        // returned unchanged and a partial list never corrupts one.
        let declared = param("T");
        assert_eq!(substitute_instance(&declared, &[], &[]), declared);
        assert_eq!(substitute_instance(&declared, &["T".to_owned()], &[]), declared);
        // A short argument list binds what it can and leaves the rest in place.
        let params = ["T".to_owned(), "U".to_owned()];
        assert_eq!(substitute_instance(&param("U"), &params, &[Ty::i32_ty()]), param("U"));
        assert_eq!(substitute_instance(&param("T"), &params, &[Ty::i32_ty()]), Ty::i32_ty());
    }

    #[test]
    fn instance_field_substitutes_and_is_a_no_op_without_arguments() {
        let table = table_from("struct Box<T> { value: T; }\nstruct Point { x: i32; }\n");
        // A generic instance resolves the field to its argument.
        assert_eq!(
            table.instance_field(&Ty::struct_with("Box", vec![Ty::i32_ty()]), "value"),
            Some(Ty::i32_ty())
        );
        // A non-generic struct's field is returned unchanged.
        assert_eq!(table.instance_field(&Ty::struct_("Point"), "x"), Some(Ty::i32_ty()));
        assert_eq!(table.instance_field(&Ty::struct_("Point"), "missing"), None);
        // `offset_of` on a non-generic struct is unchanged.
        assert_eq!(table.offset_of(&Ty::struct_("Point"), "x"), Some(0));
    }

    #[test]
    fn sizes_and_offsets_fold_for_plain_layouts() {
        let table = table_from("struct Point { x: i32; y: i32; }\n");
        assert_eq!(table.size_of(&Ty::struct_("Point")), Some(8));
        assert_eq!(table.offset_of(&Ty::struct_("Point"), "y"), Some(4));
        assert_eq!(table.offset_of(&Ty::struct_("Point"), "missing"), None);
    }

    #[test]
    fn mixed_field_widths_drive_size_and_field_offsets() {
        let table = table_from("struct Mixed { tag: u8; count: u16; value: u32; scale: f64; }\n");
        assert_eq!(table.size_of(&Ty::struct_("Mixed")), Some(15));
        assert_eq!(table.offset_of(&Ty::struct_("Mixed"), "tag"), Some(0));
        assert_eq!(table.offset_of(&Ty::struct_("Mixed"), "count"), Some(1));
        assert_eq!(table.offset_of(&Ty::struct_("Mixed"), "value"), Some(3));
        assert_eq!(table.offset_of(&Ty::struct_("Mixed"), "scale"), Some(7));
        assert_eq!(table.offset_of(&Ty::struct_("Mixed"), "missing"), None);
    }

    #[test]
    fn the_target_layouts_measure_the_emitted_c_types() {
        let table = table_from("struct S { a: i32; b: u8; }\nstruct Mixed { tag: u8; count: u16; value: u32; }\n");
        let host = AbiLayout::host();
        let m68k = AbiLayout::m68k();
        let view = Ty {
            kind: TyKind::Str,
            nullable: false,
        };
        // The host C ABI pads `S` to its four-byte alignment and the view to
        // its eight-byte pointer alignment; the m68k ABI aligns to two bytes.
        // Both numbers are the ones the host `cc` and `m68k-amigaos-gcc`
        // report for the emitted C types.
        assert_eq!(host.size_of(&table, &Ty::struct_("S")), Some(8));
        assert_eq!(m68k.size_of(&table, &Ty::struct_("S")), Some(6));
        assert_eq!(host.size_of(&table, &view), Some(16));
        assert_eq!(m68k.size_of(&table, &view), Some(8));
        assert_eq!(host.size_of(&table, &Ty::struct_("Mixed")), Some(8));
        assert_eq!(m68k.size_of(&table, &Ty::struct_("Mixed")), Some(8));
        // The declared layout keeps its unpadded numbers for the value folds.
        assert_eq!(table.size_of(&Ty::struct_("S")), Some(5));
    }

    #[test]
    fn aggregate_sizes_follow_scalars_extents_and_elements() {
        let table = TypeTable::default();
        assert_eq!(table.size_of(&Ty::boolean()), Some(1));
        assert_eq!(table.size_of(&scalar(ScalarType::I16)), Some(2));
        assert_eq!(table.size_of(&scalar(ScalarType::F32)), Some(4));
        assert_eq!(table.size_of(&scalar(ScalarType::F64)), Some(8));
        assert_eq!(table.size_of(&scalar(ScalarType::Usize)), Some(4));
        assert_eq!(table.size_of(&Ty::void()), Some(0));
        assert_eq!(table.size_of(&Ty::raw(Ty::i32_ty())), Some(4));
        assert_eq!(
            table.size_of(&Ty {
                kind: TyKind::Str,
                nullable: false,
            }),
            Some(8)
        );
        assert_eq!(table.size_of(&Ty::array(scalar(ScalarType::U16), vec![Some(3), Some(2)])), Some(12));
        // A slice carries one pointer and one length, whatever its element.
        assert_eq!(table.size_of(&Ty::array(scalar(ScalarType::U16), vec![None])), Some(8));
        assert_eq!(table.size_of(&Ty::unknown()), None);
    }

    #[test]
    fn a_slice_field_contributes_its_view_width_to_the_layout() {
        let table = table_from("struct Flexible { head: u8; body: u8[]; tail: i32; }\n");
        // The slice view is a pointer and a length, so the declared layout is
        // 1 + 8 + 4 bytes; the tail starts after the view.
        assert_eq!(table.size_of(&Ty::struct_("Flexible")), Some(13));
        assert_eq!(table.offset_of(&Ty::struct_("Flexible"), "head"), Some(0));
        assert_eq!(table.offset_of(&Ty::struct_("Flexible"), "tail"), Some(9));
    }

    #[test]
    fn array_duplicability_follows_nested_elements_and_the_pointer_boundary() {
        let table = TypeTable::default();
        let owner = || Ty::handle("String");
        assert!(table.duplicable(&Ty::array(Ty::i32_ty(), vec![Some(2)])));
        // A slice is a view: copying it copies a pointer and a length, so it is
        // duplicable even when its element owns a resource.
        assert!(table.duplicable(&Ty::array(owner(), vec![None])));
        // A fixed array is owned storage, so it follows its element.
        assert!(!table.duplicable(&Ty::array(owner(), vec![Some(2)])));
        // A nested array recurses to its innermost element. The shape is built
        // directly because the array constructor now folds a fixed element
        // under a fixed outer extent into one flat extent list.
        let nested = |element: Ty| Ty {
            kind: TyKind::Array {
                element: Box::new(element),
                extents: vec![Some(2)],
            },
            nullable: false,
        };
        assert!(table.duplicable(&Ty {
            kind: TyKind::Array {
                element: Box::new(nested(Ty::i32_ty())),
                extents: vec![Some(3)],
            },
            nullable: false,
        }));
        assert!(!table.duplicable(&Ty {
            kind: TyKind::Array {
                element: Box::new(nested(owner())),
                extents: vec![Some(3)],
            },
            nullable: false,
        }));
        // A raw pointer copies, so an array of pointers is duplicable even
        // when the pointee owns a resource.
        assert!(table.duplicable(&Ty::array(Ty::raw(owner()), vec![Some(1)])));
    }

    #[test]
    fn duplicability_follows_nested_arrays_past_any_depth() {
        let table = TypeTable::default();
        // The shape is built directly: the array constructor folds a fixed
        // element under a fixed outer extent, so repeated construction would
        // collapse into one flat extent list.
        let mut nested = Ty::handle("String");
        for _ in 0..40 {
            nested = Ty {
                kind: TyKind::Array {
                    element: Box::new(nested),
                    extents: vec![Some(1)],
                },
                nullable: false,
            };
        }
        // However deep, an array of owners owns them and moves.
        assert!(!table.duplicable(&nested));
    }
}
