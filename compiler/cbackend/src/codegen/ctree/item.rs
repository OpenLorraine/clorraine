//! File-scope C items: typedefs, structures, prototypes, functions, globals,
//! and the text lines between them.
//!
//! An item does not add a nesting level: a function body's statements start at
//! depth 1, and a global initializer keeps its expression depth. Every item
//! except [`CItem::runtime`] ends in a newline; runtime text is written
//! verbatim because it can hold a whole shim file.

use super::expr::CExpr;
use super::ident::{CIdent, CTypeName};
use super::stmt::{CStmt, LineNode};
use super::ty::{CDeclarator, Need};

/// The storage class prefix of a file-scope declaration or function.
///
/// # Example
///
/// ```ignore
/// let declaration = CItem::prototype(Storage::Static, declarator);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    /// No prefix: external linkage (or the implicit `extern` linkage of a
    /// declaration with no storage class).
    External,
    /// `static `.
    Static,
    /// `static inline `.
    StaticInline,
}

/// One member of a struct definition.
///
/// The object the member names is what `volatile` qualifies: `volatile u16 r;`,
/// and `u8 *volatile p;` for a pointer.
///
/// # Example
///
/// ```ignore
/// let member = CMember::new(declarator, true);
/// ```
#[derive(Clone, Debug)]
pub struct CMember {
    declarator: CDeclarator,
    volatile: bool,
}

impl CMember {
    /// A member declared by `declarator`, with or without `volatile`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let member = CMember::new(CDeclarator::named(ty, name), false);
    /// assert!(!member.is_volatile());
    /// ```
    pub fn new(declarator: CDeclarator, volatile: bool) -> Self {
        let (declarator, volatile) = if volatile { declarator.volatile_object() } else { (declarator, false) };
        CMember {
            declarator,
            volatile,
        }
    }

    /// The member's declarator.
    pub(super) fn declarator(&self) -> &CDeclarator {
        &self.declarator
    }

    /// Calls `visit` for every type name the member spells, with how much of the
    /// named type its struct needs.
    ///
    /// # Example
    ///
    /// ```ignore
    /// member.needs(&mut |name, need| println!("{} {need:?}", name.as_str()));
    /// ```
    pub fn needs(&self, visit: &mut impl FnMut(&CTypeName, Need)) {
        self.declarator.ctype().needs(visit);
    }

    /// Whether `volatile` stands in front of the member's declaration.
    pub(super) fn is_volatile(&self) -> bool {
        self.volatile
    }
}

/// The shape of a [`CItem`], visible inside the tree module so the printer can
/// walk it.
#[derive(Clone, Debug)]
pub(super) enum ItemKind {
    /// `typedef <declarator>;`.
    Typedef(CDeclarator),
    /// `typedef struct <tag> <tag>;`.
    ForwardTypedef(CIdent),
    /// `struct <tag> {` block `};`.
    Structure { tag: CIdent, members: Vec<CMember> },
    /// `struct <tag> { <members> };` on one line.
    InlineStructure { tag: CIdent, members: Vec<CMember> },
    /// `typedef struct <tag> {` block `} <tag>;`.
    TypedefStructure { tag: CIdent, members: Vec<CMember> },
    /// `typedef struct { <members> } <name>;` on one line.
    InlineTypedefStructure { name: CIdent, members: Vec<CMember> },
    /// A prototype: `<storage><declarator>;`.
    Prototype { storage: Storage, declarator: CDeclarator },
    /// A function definition: signature, `{`, body, `}`.
    Function {
        storage: Storage,
        declarator: CDeclarator,
        body: Vec<CStmt>,
    },
    /// A global variable: `<storage>[volatile ]<declarator>[ = <initializer>];`.
    Global {
        storage: Storage,
        declarator: CDeclarator,
        volatile: bool,
        initializer: Option<CExpr>,
    },
    /// An empty line.
    Blank,
    /// A `/* text */` comment line.
    Comment(&'static str),
    /// A `#line` directive line.
    Line(LineNode),
    /// Verbatim runtime text, with no newline added.
    Runtime(&'static str),
}

/// A file-scope C item.
///
/// # Example
///
/// ```ignore
/// let item = CItem::blank();
/// assert_eq!(print::item(&item, "unit"), "\n");
/// ```
#[derive(Clone, Debug)]
pub struct CItem {
    kind: Box<ItemKind>,
}

impl CItem {
    /// Builds an item from its kind.
    fn node(kind: ItemKind) -> Self {
        CItem {
            kind: Box::new(kind),
        }
    }

    /// A typedef: `typedef <declarator>;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ty = CType::attached_pointer(CType::name(CTypeName::builtin("void")));
    /// let declarator = CDeclarator::named(ty, CIdent::runtime("BPTR"));
    /// assert_eq!(print::item(&CItem::typedef(declarator), "unit"), "typedef void *BPTR;\n");
    /// ```
    pub fn typedef(declarator: CDeclarator) -> Self {
        CItem::node(ItemKind::Typedef(declarator))
    }

    /// A forward struct typedef: `typedef struct <tag> <tag>;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let tag = CIdent::type_tag(&CTypeName::nominal("S"));
    /// assert_eq!(print::item(&CItem::forward_typedef(tag), "unit"), "typedef struct ClS ClS;\n");
    /// ```
    pub fn forward_typedef(tag: CIdent) -> Self {
        CItem::node(ItemKind::ForwardTypedef(tag))
    }

    /// A struct definition in block form, with each member indented four
    /// columns.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let tag = CIdent::type_tag(&CTypeName::nominal("S"));
    /// let member = CMember::new(declarator, false);
    /// assert_eq!(print::item(&CItem::structure(tag, vec![member]), "unit"), "struct ClS {\n    i32 x;\n};\n");
    /// ```
    pub fn structure(tag: CIdent, members: Vec<CMember>) -> Self {
        CItem::node(ItemKind::Structure { tag, members })
    }

    /// A struct definition on one line: `struct T { A a; B b; };`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let item = CItem::inline_structure(CIdent::runtime("T"), vec![member]);
    /// assert_eq!(print::item(&item, "unit"), "struct T { A a; };\n");
    /// ```
    pub fn inline_structure(tag: CIdent, members: Vec<CMember>) -> Self {
        CItem::node(ItemKind::InlineStructure { tag, members })
    }

    /// A typedef of a struct in block form: `typedef struct T {` members
    /// `} T;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let item = CItem::typedef_structure(CIdent::runtime("T"), vec![member]);
    /// assert_eq!(print::item(&item, "unit"), "typedef struct T {\n    A a;\n} T;\n");
    /// ```
    pub fn typedef_structure(tag: CIdent, members: Vec<CMember>) -> Self {
        CItem::node(ItemKind::TypedefStructure { tag, members })
    }

    /// A typedef of an anonymous struct on one line:
    /// `typedef struct { A a; B b; } T;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let item = CItem::inline_typedef_structure(CIdent::runtime("T"), vec![member]);
    /// assert_eq!(print::item(&item, "unit"), "typedef struct { A a; } T;\n");
    /// ```
    pub fn inline_typedef_structure(name: CIdent, members: Vec<CMember>) -> Self {
        CItem::node(ItemKind::InlineTypedefStructure { name, members })
    }

    /// A function prototype: `<storage><declarator>;`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let returns = CType::name(CTypeName::builtin("void"));
    /// let declarator = CDeclarator::named(CType::function(returns, Vec::new()), CIdent::runtime("f"));
    /// assert_eq!(print::item(&CItem::prototype(Storage::Static, declarator), "unit"), "static void f(void);\n");
    /// ```
    pub fn prototype(storage: Storage, declarator: CDeclarator) -> Self {
        CItem::node(ItemKind::Prototype { storage, declarator })
    }

    /// A function definition: the signature on one line, `{` on the next, the
    /// body statements with their stored indents, and `}`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let returns = CType::name(CTypeName::builtin("void"));
    /// let declarator = CDeclarator::named(CType::function(returns, Vec::new()), CIdent::runtime("f"));
    /// let body = vec![CStmt::ret(4, None)];
    /// assert_eq!(print::item(&CItem::function(Storage::Static, declarator, body), "f"), "static void f(void)\n{\n    return;\n}\n");
    /// ```
    pub fn function(storage: Storage, declarator: CDeclarator, body: Vec<CStmt>) -> Self {
        CItem::node(ItemKind::Function {
            storage,
            declarator,
            body,
        })
    }

    /// A global variable, `volatile` or not, with an optional initializer.
    ///
    /// As for a [`CMember`], a pointer is qualified behind its star.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let declarator = CDeclarator::named(CType::name(CTypeName::builtin("i32")), CIdent::runtime("g"));
    /// let item = CItem::global(Storage::Static, declarator, true, Some(CExpr::integer(0)));
    /// assert_eq!(print::item(&item, "unit"), "static volatile i32 g = 0;\n");
    /// ```
    pub fn global(
        storage: Storage,
        declarator: CDeclarator,
        volatile: bool,
        initializer: Option<CExpr>,
    ) -> Self {
        let (declarator, volatile) = if volatile { declarator.volatile_object() } else { (declarator, false) };
        CItem::node(ItemKind::Global {
            storage,
            declarator,
            volatile,
            initializer,
        })
    }

    /// An empty line.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::item(&CItem::blank(), "unit"), "\n");
    /// ```
    pub fn blank() -> Self {
        CItem::node(ItemKind::Blank)
    }

    /// A single-line `/* text */` comment.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::item(&CItem::comment("generated"), "unit"), "/* generated */\n");
    /// ```
    pub fn comment(text: &'static str) -> Self {
        CItem::node(ItemKind::Comment(text))
    }

    /// A `#line` directive line at column 0.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let line = Line::new("main.clo", 7);
    /// assert_eq!(print::item(&CItem::line(LineNode::Item(line)), "unit"), "#line 7 \"main.clo\"\n");
    /// ```
    pub fn line(node: LineNode) -> Self {
        CItem::node(ItemKind::Line(node))
    }

    /// Verbatim runtime text, written exactly as given with no newline added.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(print::item(&CItem::runtime("raw text"), "unit"), "raw text");
    /// ```
    pub fn runtime(text: &'static str) -> Self {
        CItem::node(ItemKind::Runtime(text))
    }

    /// The kind this item holds, for the printer.
    pub(super) fn kind(&self) -> &ItemKind {
        &self.kind
    }

    /// The name of the function or variable the item declares, for the
    /// printer's errors; the other items hold nothing that nests.
    pub(super) fn name(&self) -> Option<&CIdent> {
        match self.kind.as_ref() {
            ItemKind::Function { declarator, .. } | ItemKind::Prototype { declarator, .. } | ItemKind::Global { declarator, .. } => {
                declarator.name()
            }
            _ => None,
        }
    }

    /// The largest root depth inside the item, or 0 when it holds none.
    ///
    /// An item adds no level: a function item holds its body statements'
    /// depths and a global holds its initializer's depth. The printer checks
    /// this value against the nesting bound before it recurses.
    pub(super) fn root_depth(&self) -> u32 {
        match self.kind.as_ref() {
            ItemKind::Function { body, .. } => {
                let mut depth = 0;
                for statement in body {
                    depth = depth.max(statement.depth());
                }
                depth
            }
            ItemKind::Global {
                initializer: Some(initializer),
                ..
            } => initializer.depth(),
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::ctree::ident::CTypeName;
    use crate::codegen::ctree::print;
    use crate::codegen::ctree::stmt::Line;
    use crate::codegen::ctree::ty::CType;

    /// What the items of these cases belong to; only a depth error would name
    /// it.
    const OWNER: &str = "unit";

    /// A builtin type name.
    fn builtin(name: &'static str) -> CType {
        CType::name(CTypeName::builtin(name))
    }

    /// A struct member `A a;`.
    fn member_a() -> CMember {
        CMember::new(
            CDeclarator::named(builtin("A"), CIdent::source_local("a", |_| false)),
            false,
        )
    }

    /// A struct member `B b;`.
    fn member_b() -> CMember {
        CMember::new(
            CDeclarator::named(builtin("B"), CIdent::source_local("b", |_| false)),
            false,
        )
    }

    /// The printed text of one item.
    fn text(item: &CItem) -> String {
        print::item(item, OWNER)
    }

    #[test]
    fn should_print_typedefs_and_forward_typedefs() {
        let ty = CType::attached_pointer(builtin("void"));
        let declarator = CDeclarator::named(ty, CIdent::runtime("BPTR"));
        assert_eq!(text(&CItem::typedef(declarator)), "typedef void *BPTR;\n");
        let tag = CIdent::type_tag(&CTypeName::nominal("S"));
        assert_eq!(text(&CItem::forward_typedef(tag)), "typedef struct ClS ClS;\n");
    }

    #[test]
    fn should_print_structure_items_in_block_and_inline_forms() {
        let tag = CIdent::type_tag(&CTypeName::nominal("S"));
        let pointer_ty = CType::attached_pointer(builtin("u8"));
        let pointer_member = CMember::new(
            CDeclarator::named(pointer_ty, CIdent::source_local("p", |_| false)),
            true,
        );
        let structure = CItem::structure(tag, vec![member_a(), pointer_member]);
        assert_eq!(
            text(&structure),
            "struct ClS {\n    A a;\n    u8 *volatile p;\n};\n"
        );

        let inline = CItem::inline_structure(CIdent::runtime("T"), vec![member_a(), member_b()]);
        assert_eq!(text(&inline), "struct T { A a; B b; };\n");
        let empty_inline = CItem::inline_structure(CIdent::runtime("T"), Vec::new());
        assert_eq!(text(&empty_inline), "struct T { };\n");

        let typedef_structure = CItem::typedef_structure(CIdent::runtime("T"), vec![member_a(), member_b()]);
        assert_eq!(
            text(&typedef_structure),
            "typedef struct T {\n    A a;\n    B b;\n} T;\n"
        );
        let inline_typedef = CItem::inline_typedef_structure(CIdent::runtime("T"), vec![member_a(), member_b()]);
        assert_eq!(text(&inline_typedef), "typedef struct { A a; B b; } T;\n");
        let empty_typedef = CItem::inline_typedef_structure(CIdent::runtime("T"), Vec::new());
        assert_eq!(text(&empty_typedef), "typedef struct { } T;\n");
    }

    #[test]
    fn should_print_every_storage_class_on_prototypes_and_functions() {
        let declarator = || {
            CDeclarator::named(
                CType::function(builtin("void"), Vec::new()),
                CIdent::source_local("f", |_| false),
            )
        };
        let prototypes = [
            (Storage::External, "void f(void);\n"),
            (Storage::Static, "static void f(void);\n"),
            (Storage::StaticInline, "static inline void f(void);\n"),
        ];
        for (storage, expected) in prototypes {
            assert_eq!(text(&CItem::prototype(storage, declarator())), expected);
        }
        let body = vec![CStmt::ret(4, Some(CExpr::integer(0)))];
        let functions = [
            (Storage::External, "void f(void)\n{\n    return 0;\n}\n"),
            (Storage::Static, "static void f(void)\n{\n    return 0;\n}\n"),
            (
                Storage::StaticInline,
                "static inline void f(void)\n{\n    return 0;\n}\n",
            ),
        ];
        for (storage, expected) in functions {
            assert_eq!(text(&CItem::function(storage, declarator(), body.clone())), expected);
        }
        assert_eq!(
            text(&CItem::function(Storage::Static, declarator(), Vec::new())),
            "static void f(void)\n{\n}\n"
        );
    }

    #[test]
    fn should_print_globals_with_storage_volatile_and_initializer() {
        let declarator = || {
            CDeclarator::named(
                builtin("i32"),
                CIdent::source_local("g", |_| false),
            )
        };
        let cases = [
            (Storage::External, false, None, "i32 g;\n"),
            (Storage::Static, false, Some(0), "static i32 g = 0;\n"),
            (Storage::Static, true, Some(0), "static volatile i32 g = 0;\n"),
            (Storage::External, true, Some(0), "volatile i32 g = 0;\n"),
        ];
        for (storage, volatile, initializer, expected) in cases {
            let item = CItem::global(storage, declarator(), volatile, initializer.map(CExpr::integer));
            assert_eq!(text(&item), expected);
        }
    }

    /// In front of a pointer's declaration C takes `volatile` for a part of what
    /// it points at, so the word stands behind the star next to the name.
    #[test]
    fn should_qualify_a_volatile_pointer_and_not_its_target() {
        let i32_ty = || builtin("i32");
        let function = || CType::function(i32_ty(), vec![CDeclarator::unnamed(i32_ty())]);
        let cases = [
            (CType::attached_pointer(i32_ty()), "i32 *volatile g;\n"),
            (CType::pointer(i32_ty()), "i32 *volatile g;\n"),
            (CType::attached_pointer(CType::attached_pointer(i32_ty())), "i32 **volatile g;\n"),
            (CType::array(CType::pointer(i32_ty()), vec![2]), "i32 *volatile g[2];\n"),
            (CType::pointer(function()), "i32 (*volatile g)(i32);\n"),
            (CType::pointer(CType::pointer(function())), "i32 (**volatile g)(i32);\n"),
            (CType::array(CType::pointer(function()), vec![2]), "i32 (*volatile g[2])(i32);\n"),
            (CType::attached_pointer(CType::array(i32_ty(), vec![3])), "i32 (*volatile g)[3];\n"),
            (CType::array(i32_ty(), vec![2]), "volatile i32 g[2];\n"),
        ];
        for (ty, expected) in cases {
            let declarator = CDeclarator::named(ty, CIdent::source_local("g", |_| false));
            assert_eq!(text(&CItem::global(Storage::External, declarator.clone(), true, None)), expected);
            let member = text(&CItem::structure(CIdent::runtime("S"), vec![CMember::new(declarator, true)]));
            assert_eq!(member, format!("struct S {{\n    {expected}}};\n"));
        }
    }

    #[test]
    fn should_print_blank_comment_line_and_runtime_items() {
        assert_eq!(text(&CItem::blank()), "\n");
        assert_eq!(text(&CItem::comment("clorraine generated C")), "/* clorraine generated C */\n");
        let line = Line::new("m.clo", 7);
        assert_eq!(text(&CItem::line(LineNode::Item(line.clone()))), "#line 7 \"m.clo\"\n");
        assert_eq!(
            text(&CItem::line(LineNode::Statement(line.clone()))),
            "#line 7 \"m.clo\"\n"
        );
        assert_eq!(text(&CItem::line(LineNode::Close(line))), "#line 7 \"m.clo\"\n");
        assert_eq!(
            text(&CItem::line(LineNode::Runtime("shim_host.c"))),
            "#line 1 \"compiler/runtime/shim_host.c\"\n"
        );
        assert_eq!(text(&CItem::runtime("runtime")), "runtime");
        assert_eq!(text(&CItem::runtime("with newline\n")), "with newline\n");
    }

    #[test]
    fn should_name_the_function_or_variable_an_item_declares() {
        let declared = || CDeclarator::named(builtin("i32"), CIdent::source_local("g", |_| false));
        let name = |item: CItem| item.name().map(|name| name.as_str().to_owned());
        assert_eq!(name(CItem::global(Storage::Static, declared(), false, None)).as_deref(), Some("g"));
        assert_eq!(name(CItem::function(Storage::Static, declared(), Vec::new())).as_deref(), Some("g"));
        assert_eq!(name(CItem::prototype(Storage::Static, declared())).as_deref(), Some("g"));
        assert_eq!(name(CItem::blank()), None);
    }

    #[test]
    fn should_report_the_largest_root_depth_inside_an_item() {
        assert_eq!(CItem::blank().root_depth(), 0);
        assert_eq!(CItem::comment("x").root_depth(), 0);
        let declarator = CDeclarator::named(
            builtin("i32"),
            CIdent::source_local("g", |_| false),
        );
        assert_eq!(
            CItem::global(Storage::Static, declarator.clone(), false, Some(CExpr::integer(0))).root_depth(),
            1
        );
        let body = vec![CStmt::expression(8, CExpr::group(CExpr::integer(1)))];
        assert_eq!(
            CItem::function(Storage::Static, declarator, body).root_depth(),
            3
        );
    }
}
