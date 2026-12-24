//! C types and declarators.
//!
//! A [`CType`] describes the shape of a C type: a base name, pointers, fixed
//! or open arrays, and function types. A [`CDeclarator`] puts a
//! [`CType`] around an optional name. The printer renders the type the way C
//! declarations read, nesting pointers, arrays and parameter lists around the
//! name; the pointer constructors keep the spacing form each placement uses,
//! because the emitted C separates a pointer star from a following name in
//! one place and attaches it in another.

use super::ident::{CIdent, CTypeName};
use super::print;

/// The shape of a [`CType`].
///
/// This enum is visible inside the tree module so the printer can walk it;
/// callers build types through [`CType`]'s constructors.
#[derive(Clone, Debug)]
pub(super) enum TypeKind {
    /// A base type name: `i32`, `ClStr`, `struct Library`.
    Name(CTypeName),
    /// A pointer to `target`; `attached` selects `T *x` instead of `T * x`, and
    /// `volatile` qualifies the pointer itself: `T *volatile x`.
    Pointer { target: CType, attached: bool, volatile: bool },
    /// A fixed array of `element` with the extents outermost first; `attached`
    /// selects `T[3]` instead of `T [3]` when no name stands between them.
    Array { element: CType, extents: Vec<usize>, attached: bool },
    /// An open array of `element`: `T[]`.
    OpenArray { element: CType },
    /// A function returning `returns` with the given named or unnamed parameters.
    Function { returns: CType, params: Vec<CDeclarator> },
}

/// A C type.
///
/// # Example
///
/// ```ignore
/// let ty = CType::pointer(CType::name(CTypeName::builtin("i32")));
/// assert_eq!(print::ty(&ty, "f"), "i32 *");
/// ```
#[derive(Clone, Debug)]
pub struct CType {
    kind: Box<TypeKind>,
}

impl CType {
    /// A type with the base name `name`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::name(CTypeName::builtin("u8"));
    /// assert_eq!(print::ty(&ty, "f"), "u8");
    /// ```
    pub fn name(name: CTypeName) -> Self {
        CType {
            kind: Box::new(TypeKind::Name(name)),
        }
    }

    /// A pointer to `target`, written `T *`.
    ///
    /// When a name follows the star, the star and the name are separated by a
    /// space (`u8 * f(void)`), the form a return type or an array element
    /// takes. Use [`CType::attached_pointer`] when the star must touch the
    /// name (`u8 *x`), as a parameter or member declarator does.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::pointer(CType::name(CTypeName::builtin("u8")));
    /// let declared = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
    /// assert_eq!(print::declarator(&declared, "f"), "u8 * x");
    /// ```
    pub fn pointer(target: CType) -> Self {
        CType {
            kind: Box::new(TypeKind::Pointer {
                target,
                attached: false,
                volatile: false,
            }),
        }
    }

    /// A pointer to `target` whose star touches what follows: `T *x`.
    ///
    /// A chain ending in an array or function writes no spaces around its
    /// stars, so plain and attached pointers then agree. Both forms become
    /// parenthesized around the name when the pointed-to type is an array or
    /// a function: `i32 (*x)[3]`, `i32 (*x)(i32)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::attached_pointer(CType::name(CTypeName::builtin("u8")));
    /// let declared = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
    /// assert_eq!(print::declarator(&declared, "f"), "u8 *x");
    /// ```
    pub fn attached_pointer(target: CType) -> Self {
        CType {
            kind: Box::new(TypeKind::Pointer { target, attached: true, volatile: false }),
        }
    }

    /// The same type, where the star of a pointer touches what follows it.
    /// The pointer is not `volatile`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::pointer(CType::name(CTypeName::builtin("u8"))).attached();
    /// let declared = CDeclarator::named(CType::attached_pointer(ty), CIdent::runtime("x"));
    /// assert_eq!(print::declarator(&declared, "f"), "u8 **x");
    /// ```
    pub fn attached(self) -> Self {
        match *self.kind {
            TypeKind::Pointer { target, .. } => CType::attached_pointer(target),
            kind => CType { kind: Box::new(kind) },
        }
    }

    /// The type of an object of this type that is `volatile`, and whether the
    /// declaration still needs the word in front.
    ///
    /// In front of a declaration C reads `volatile` as part of the base type, so
    /// for a pointer it would qualify what the pointer points at. A pointer, and
    /// each one of an array of pointers, takes the word behind its star instead.
    pub(super) fn volatile_object(self) -> (Self, bool) {
        let (kind, in_front) = match *self.kind {
            TypeKind::Pointer { target, .. } => (TypeKind::Pointer { target, attached: true, volatile: true }, false),
            TypeKind::Array { element, extents, attached } => {
                let (element, in_front) = element.volatile_object();
                (TypeKind::Array { element, extents, attached }, in_front)
            }
            kind => (kind, true),
        };
        (CType { kind: Box::new(kind) }, in_front)
    }

    /// A fixed array of `element` with `extents` outermost first.
    ///
    /// `extents` is written to the right of the name, or after the base with
    /// one space when the declarator is unnamed: `i32 x[2][3]`, `i32 [2][3]`.
    /// An array of pointers to rows or functions keeps each pointer's
    /// parentheses around the name and its own extents inside them:
    /// `i32 (*x[2])[3]`, `i32 (*x[2])(i32)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::array(CType::name(CTypeName::builtin("i32")), vec![2, 3]);
    /// let declared = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
    /// assert_eq!(print::declarator(&declared, "f"), "i32 x[2][3]");
    /// ```
    pub fn array(element: CType, extents: Vec<usize>) -> Self {
        CType {
            kind: Box::new(TypeKind::Array { element, extents, attached: false }),
        }
    }

    /// A fixed array whose extents touch an unnamed base: `T[3]`.
    ///
    /// `sizeof` of a written array type uses this form. With a name, or with
    /// a pointer as its element, it prints as [`CType::array`] does.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::attached_array(CType::name(CTypeName::builtin("i32")), vec![2, 3]);
    /// assert_eq!(print::ty(&ty, "f"), "i32[2][3]");
    /// ```
    pub fn attached_array(element: CType, extents: Vec<usize>) -> Self {
        CType {
            kind: Box::new(TypeKind::Array { element, extents, attached: true }),
        }
    }

    /// An array of `element` with no written extent, written `T[]`.
    ///
    /// The open form is used unnamed, in a compound literal such as
    /// `(ClStrPart[]){ "a", "b" }`; it keeps no space between the base name and
    /// the brackets: `ClStrPart[]`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::open_array(CType::name(CTypeName::builtin("ClStrPart")));
    /// assert_eq!(print::ty(&ty, "f"), "ClStrPart[]");
    /// ```
    pub fn open_array(element: CType) -> Self {
        CType {
            kind: Box::new(TypeKind::OpenArray { element }),
        }
    }

    /// A function type returning `returns` with the given parameters.
    ///
    /// The parameter list is written after the name (`x(params)`). An empty
    /// parameter list is written `void`, as C99 requires for a function with
    /// no parameters. A function returning a function pointer nests that
    /// pointer around the name and its own parameter list:
    /// `i32 (*x(void))(i32)`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let i32_ty = CType::name(CTypeName::builtin("i32"));
    /// let ty = CType::function(i32_ty.clone(), vec![CDeclarator::unnamed(i32_ty)]);
    /// let declared = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
    /// assert_eq!(print::declarator(&declared, "f"), "i32 x(i32)");
    /// ```
    pub fn function(returns: CType, params: Vec<CDeclarator>) -> Self {
        CType {
            kind: Box::new(TypeKind::Function { returns, params }),
        }
    }

    /// True when both types print the same text.
    ///
    /// Equality is defined on the printed declarator text, not on the node
    /// shapes: two `CType`s compare the same when the unnamed declarator each
    /// prints is identical. Types have no depth limit.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let i32_ty = CType::name(CTypeName::builtin("i32"));
    /// assert!(CType::pointer(i32_ty.clone()).same_c(&CType::attached_pointer(i32_ty)));
    /// ```
    pub fn same_c(&self, other: &CType) -> bool {
        print::ty(self, "same_c") == print::ty(other, "same_c")
    }

    /// The same type with the names that `stands_for` knows replaced, so two
    /// types that C takes for one compare equal whatever typedefs they use.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let void = CType::pointer(CType::name(CTypeName::builtin("void")));
    /// let aptr = CType::name(CTypeName::builtin("APTR"));
    /// assert!(aptr.without_typedefs(&|name| (name.as_str() == "APTR").then(|| void.clone())).same_c(&void));
    /// ```
    pub fn without_typedefs(&self, stands_for: &impl Fn(&CTypeName) -> Option<CType>) -> Self {
        let plain = |ty: &CType| ty.without_typedefs(stands_for);
        let kind = match &*self.kind {
            TypeKind::Name(name) => return stands_for(name).unwrap_or_else(|| self.clone()),
            TypeKind::Pointer { target, attached, volatile } => {
                TypeKind::Pointer { target: plain(target), attached: *attached, volatile: *volatile }
            }
            TypeKind::Array { element, extents, attached } => {
                TypeKind::Array { element: plain(element), extents: extents.clone(), attached: *attached }
            }
            TypeKind::OpenArray { element } => TypeKind::OpenArray { element: plain(element) },
            TypeKind::Function { returns, params } => TypeKind::Function {
                returns: plain(returns),
                params: params.iter().map(|param| CDeclarator { ctype: plain(&param.ctype), name: param.name.clone() }).collect(),
            },
        };
        CType { kind: Box::new(kind) }
    }

    /// The kind this type holds, for the printer and the tree's tests.
    pub(super) fn kind(&self) -> &TypeKind {
        &self.kind
    }

    /// Calls `visit` for every type name in the declaration of an object of this
    /// type, with how much of the named type the declaration needs.
    ///
    /// C needs the type of an object complete, and the element of an array
    /// wherever the array is spelled: behind a pointer and in a parameter list
    /// too. What a pointer points at, and a parameter or result of a function
    /// type, needs only its name.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let row = CType::array(CType::name(CTypeName::nominal("P")), vec![2]);
    /// CType::pointer(row).needs(&mut |name, need| assert_eq!((name.as_str(), need), ("ClP", Need::Complete)));
    /// ```
    pub fn needs(&self, visit: &mut impl FnMut(&CTypeName, Need)) {
        self.visit_needs(Need::Complete, visit);
    }

    /// [`Self::needs`] for a type at a position that needs `here` of it.
    fn visit_needs(&self, here: Need, visit: &mut impl FnMut(&CTypeName, Need)) {
        match &*self.kind {
            TypeKind::Name(name) => visit(name, here),
            TypeKind::Pointer { target, .. } => target.visit_needs(Need::Name, visit),
            TypeKind::Array { element, .. } | TypeKind::OpenArray { element } => element.visit_needs(Need::Complete, visit),
            TypeKind::Function { returns, params } => {
                returns.visit_needs(Need::Name, visit);
                for param in params {
                    param.ctype.visit_needs(Need::Name, visit);
                }
            }
        }
    }
}

/// How much of a named type a declaration needs before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Its name: a typedef, also of a type that is defined later.
    Name,
    /// Its definition.
    Complete,
}

/// A C type around an optional name.
///
/// # Example
///
/// ```ignore
/// let ty = CType::name(CTypeName::builtin("i32"));
/// assert_eq!(print::declarator(&CDeclarator::unnamed(ty), "f"), "i32");
/// ```
#[derive(Clone, Debug)]
pub struct CDeclarator {
    ctype: CType,
    name: Option<CIdent>,
}

impl CDeclarator {
    /// A declarator that declares `name` with type `ctype`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::name(CTypeName::builtin("i32"));
    /// let decl = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
    /// assert_eq!(print::declarator(&decl, "f"), "i32 x");
    /// ```
    pub fn named(ctype: CType, name: CIdent) -> Self {
        CDeclarator {
            ctype,
            name: Some(name),
        }
    }

    /// A declarator with no name, as a cast, `sizeof` or parameter type uses.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::name(CTypeName::builtin("i32"));
    /// assert_eq!(print::declarator(&CDeclarator::unnamed(ty), "f"), "i32");
    /// ```
    pub fn unnamed(ctype: CType) -> Self {
        CDeclarator { ctype, name: None }
    }

    /// The declarator of a `volatile` object, and whether the declaration still
    /// needs the word in front of it.
    pub(super) fn volatile_object(self) -> (Self, bool) {
        let (ctype, in_front) = self.ctype.volatile_object();
        (CDeclarator { ctype, ..self }, in_front)
    }

    /// The declared type, for the printer.
    pub(super) fn ctype(&self) -> &CType {
        &self.ctype
    }

    /// The declared name, when the declarator has one; for the printer.
    pub(super) fn name(&self) -> Option<&CIdent> {
        self.name.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::ctree::ident::CIdent;

    /// What the declarators of these cases belong to; only a depth error
    /// would name it.
    const OWNER: &str = "f";

    /// The fixed-width type `i32`.
    fn i32_ty() -> CType {
        CType::name(CTypeName::builtin("i32"))
    }

    /// The fixed-width type `u8`.
    fn u8_ty() -> CType {
        CType::name(CTypeName::builtin("u8"))
    }

    /// A type named by a builtin spelling.
    fn builtin(name: &'static str) -> CType {
        CType::name(CTypeName::builtin(name))
    }

    /// The declarator printing `ty` as `x`.
    fn named_x(ty: CType) -> String {
        let declarator = CDeclarator::named(ty, CIdent::source_local("x", |_| false));
        print::declarator(&declarator, OWNER)
    }

    /// The declarator printing `ty` with no name.
    fn unnamed(ty: CType) -> String {
        print::declarator(&CDeclarator::unnamed(ty), OWNER)
    }

    /// A function from `i32` to `i32`.
    fn unary_function() -> CType {
        CType::function(i32_ty(), vec![CDeclarator::unnamed(i32_ty())])
    }

    #[test]
    fn should_nest_pointer_spacing_around_a_name() {
        let cases = [
            (i32_ty(), "i32 x"),
            (CType::pointer(i32_ty()), "i32 * x"),
            (CType::attached_pointer(i32_ty()), "i32 *x"),
            (CType::attached_pointer(CType::pointer(i32_ty())), "i32 * *x"),
            (CType::pointer(CType::attached_pointer(i32_ty())), "i32 ** x"),
            (CType::attached_pointer(CType::attached_pointer(i32_ty())), "i32 **x"),
            (CType::pointer(builtin("void")), "void * x"),
            (CType::pointer(builtin("const u8")), "const u8 * x"),
            (CType::attached_pointer(builtin("struct Library")), "struct Library *x"),
            (
                CType::attached_pointer(CType::attached_pointer(builtin("struct Library"))),
                "struct Library **x",
            ),
        ];
        for (ty, expected) in cases {
            assert_eq!(named_x(ty), expected);
        }
    }

    #[test]
    fn should_print_unnamed_pointer_forms_without_a_trailing_space() {
        let cases = [
            (i32_ty(), "i32"),
            (CType::pointer(i32_ty()), "i32 *"),
            (CType::attached_pointer(i32_ty()), "i32 *"),
            (CType::attached_pointer(CType::pointer(i32_ty())), "i32 * *"),
            (CType::attached_pointer(CType::attached_pointer(i32_ty())), "i32 **"),
            (CType::pointer(builtin("void")), "void *"),
            (CType::attached_pointer(builtin("struct Library")), "struct Library *"),
        ];
        for (ty, expected) in cases {
            assert_eq!(unnamed(ty), expected);
        }
    }

    #[test]
    fn should_parenthesize_pointers_around_arrays_and_functions() {
        let row = CType::array(i32_ty(), vec![3]);
        let pointer_to_function = CType::pointer(unary_function());
        let pointer_to_pointer_to_function = CType::pointer(pointer_to_function.clone());
        let cases = [
            (CType::pointer(row.clone()), "i32 (*x)[3]", "i32 (*)[3]"),
            (
                pointer_to_function.clone(),
                "i32 (*x)(i32)",
                "i32 (*)(i32)",
            ),
            (
                pointer_to_pointer_to_function.clone(),
                "i32 (**x)(i32)",
                "i32 (**)(i32)",
            ),
        ];
        for (ty, named, unnamed_text) in cases {
            assert_eq!(named_x(ty.clone()), named);
            assert_eq!(unnamed(ty), unnamed_text);
        }
    }

    #[test]
    fn should_nest_arrays_around_their_element_declarator() {
        let cases = [
            (CType::array(i32_ty(), vec![2, 3]), "i32 x[2][3]", "i32 [2][3]"),
            (
                CType::array(CType::pointer(i32_ty()), vec![3]),
                "i32 * x[3]",
                "i32 * [3]",
            ),
            (
                CType::array(CType::attached_pointer(i32_ty()), vec![3]),
                "i32 *x[3]",
                "i32 *[3]",
            ),
            (
                CType::array(CType::pointer(unary_function()), vec![2]),
                "i32 (*x[2])(i32)",
                "i32 (*[2])(i32)",
            ),
            (
                CType::array(CType::pointer(CType::array(i32_ty(), vec![3])), vec![2]),
                "i32 (*x[2])[3]",
                "i32 (*[2])[3]",
            ),
        ];
        for (ty, named, unnamed_text) in cases {
            assert_eq!(named_x(ty.clone()), named);
            assert_eq!(unnamed(ty), unnamed_text);
        }
    }

    #[test]
    fn should_attach_the_extents_of_an_attached_array_to_an_unnamed_base() {
        let row = CType::array(i32_ty(), vec![3]);
        let cases = [
            (CType::attached_array(i32_ty(), vec![3]), "i32[3]", "i32 x[3]"),
            (CType::attached_array(u8_ty(), vec![2, 3]), "u8[2][3]", "u8 x[2][3]"),
            (
                CType::attached_array(CType::attached_pointer(u8_ty()), vec![4]),
                "u8 *[4]",
                "u8 *x[4]",
            ),
            (
                CType::attached_array(CType::pointer(u8_ty()), vec![4]),
                "u8 *[4]",
                "u8 * x[4]",
            ),
            (
                CType::attached_array(CType::pointer(row), vec![2]),
                "i32 (*[2])[3]",
                "i32 (*x[2])[3]",
            ),
        ];
        for (ty, unnamed_text, named) in cases {
            assert_eq!(unnamed(ty.clone()), unnamed_text);
            assert_eq!(named_x(ty), named);
        }
    }

    #[test]
    fn should_print_an_open_array_without_a_space_before_its_brackets() {
        let part = builtin("ClStrPart");
        assert_eq!(unnamed(CType::open_array(part.clone())), "ClStrPart[]");
        assert_eq!(named_x(CType::open_array(part)), "ClStrPart x[]");
    }

    #[test]
    fn should_nest_function_parameters_and_return_declarators() {
        let cases = [
            (CType::function(i32_ty(), Vec::new()), "i32 x(void)"),
            (
                CType::function(i32_ty(), vec![CDeclarator::unnamed(i32_ty())]),
                "i32 x(i32)",
            ),
            (
                CType::function(
                    i32_ty(),
                    vec![CDeclarator::named(i32_ty(), CIdent::source_local("y", |_| false))],
                ),
                "i32 x(i32 y)",
            ),
            (
                CType::function(CType::pointer(u8_ty()), Vec::new()),
                "u8 * x(void)",
            ),
            (
                CType::function(CType::attached_pointer(u8_ty()), Vec::new()),
                "u8 *x(void)",
            ),
            (
                CType::function(CType::pointer(unary_function()), Vec::new()),
                "i32 (*x(void))(i32)",
            ),
            (
                CType::function(CType::pointer(CType::array(i32_ty(), vec![3])), Vec::new()),
                "i32 (*x(void))[3]",
            ),
            (
                CType::function(CType::pointer(CType::pointer(unary_function())), Vec::new()),
                "i32 (**x(void))(i32)",
            ),
        ];
        for (ty, expected) in cases {
            assert_eq!(named_x(ty), expected);
        }
        assert_eq!(unnamed(CType::function(i32_ty(), Vec::new())), "i32 (void)");
    }

    #[test]
    fn should_let_the_star_of_a_pointer_touch_the_star_outside_it() {
        let named = |ty: CType| print::declarator(&CDeclarator::named(ty, CIdent::runtime("x")), OWNER);
        let library = || CType::pointer(CType::name(CTypeName::builtin("struct Library")));
        assert_eq!(named(CType::attached_pointer(library())), "struct Library * *x");
        assert_eq!(named(CType::attached_pointer(library().attached())), "struct Library **x");
        assert_eq!(named(i32_ty().attached()), "i32 x");
    }

    #[test]
    fn should_need_an_array_element_complete_wherever_the_array_stands() {
        let p = || CType::name(CTypeName::nominal("P"));
        let row = || CType::array(p(), vec![2]);
        let takes = |param: CType| CType::pointer(CType::function(i32_ty(), vec![CDeclarator::unnamed(param)]));
        let need = |ty: CType| {
            let mut found = Vec::new();
            ty.needs(&mut |name, need| {
                if name.as_str() == "ClP" {
                    found.push(need);
                }
            });
            found
        };
        for complete in [p(), row(), CType::pointer(row()), takes(row()), takes(CType::pointer(row())), CType::array(row(), vec![3])] {
            assert_eq!(need(complete.clone()), [Need::Complete], "{}", unnamed(complete));
        }
        for named in [CType::pointer(p()), takes(p()), takes(CType::pointer(p())), CType::pointer(CType::function(p(), Vec::new()))] {
            assert_eq!(need(named.clone()), [Need::Name], "{}", unnamed(named));
        }
        assert_eq!(need(CType::array(takes(p()), vec![2])), [Need::Name]);
        assert_eq!(need(i32_ty()), []);
    }

    #[test]
    fn should_compare_types_by_their_printed_text() {
        assert!(i32_ty().same_c(&i32_ty()));
        assert!(!i32_ty().same_c(&u8_ty()));
        assert!(CType::pointer(i32_ty()).same_c(&CType::attached_pointer(i32_ty())));
        assert!(CType::array(i32_ty(), vec![2]).same_c(&CType::array(i32_ty(), vec![2])));
        assert!(!CType::array(i32_ty(), vec![2]).same_c(&CType::array(i32_ty(), vec![3])));
        assert!(CType::function(i32_ty(), vec![CDeclarator::unnamed(i32_ty())]).same_c(&unary_function()));
    }
}
