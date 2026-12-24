//! What stands before the program in every unit: the header comment, the
//! fixed-width and ABI typedefs, and the text view with its helpers.

use clc_ir::profile::Profile;

use super::super::ctree::expr::{CExpr, ListForm};
use super::super::ctree::ident::{CIdent, CTypeName, Helper};
use super::super::ctree::item::{CItem, CMember, Storage};
use super::super::ctree::stmt::CStmt;
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::render::{builtin_cast, runtime_call};
use super::super::Emitter;

/// The fixed-width scalars, each after the C type it names.
const SCALARS: &[(&str, &str)] = &[
    ("signed char", "i8"),
    ("short", "i16"),
    ("int", "i32"),
    ("unsigned char", "u8"),
    ("unsigned short", "u16"),
    ("unsigned int", "u32"),
    ("unsigned int", "usize"),
    ("int", "isize"),
];

/// The scalars of the AmigaOS ABI, each after the C type it names.
const ABI_SCALARS: &[(&str, &str)] = &[
    ("signed char", "BYTE"),
    ("short", "WORD"),
    ("int", "LONG"),
    ("unsigned char", "UBYTE"),
    ("unsigned short", "UWORD"),
    ("unsigned int", "ULONG"),
    ("int", "BOOL"),
];

impl<'a> Emitter<'a> {
    /// Writes the comment header. No timestamp or host path appears.
    pub(in crate::codegen) fn emit_header(&mut self) {
        self.items([CItem::comment("clorraine generated C - do not edit"), CItem::blank()]);
    }

    /// Writes the fixed-width typedefs and the built-in view structs.
    ///
    /// The Clorraine fixed-width scalars are always declared because no target
    /// header provides them. The AmigaOS ABI typedefs (`BPTR`, `LONG`, and the
    /// rest) are declared for the host and freestanding profiles: the
    /// hosted-amiga shim includes `exec/types.h`, which already declares them,
    /// and re-declaring a typedef with a different underlying type is an error
    /// under `-std=c99`. The freestanding shim includes no header, so the
    /// emitted prototypes need these typedefs.
    pub(in crate::codegen) fn emit_typedefs(&mut self) {
        let scalars = |table: &[(&'static str, &'static str)]| -> Vec<CItem> {
            table.iter().map(|(ctype, name)| typedef(builtin(ctype), name)).collect()
        };
        self.items(scalars(SCALARS));
        self.item(&CItem::blank());
        if matches!(self.profile, Profile::Freestanding) {
            // The no-libc stance includes no header, so the boolean type the
            // emitted signatures spell is defined here: one byte, matching
            // the compiler's `bool`.
            self.items([typedef(builtin("unsigned char"), "bool"), CItem::blank()]);
        }
        if matches!(self.profile, Profile::Host | Profile::Freestanding) {
            let pointer = |target| CType::attached_pointer(builtin(target));
            self.items([typedef(pointer("void"), "BPTR"), typedef(pointer("void"), "APTR"), typedef(pointer("char"), "STRPTR")]);
            self.items(scalars(ABI_SCALARS));
            self.item(&CItem::blank());
        }
        self.items([typedef(CType::attached_pointer(builtin("void")), "ClString"), CItem::blank()]);

        let bytes = CDeclarator::named(CType::attached_pointer(builtin("const u8")), CIdent::runtime("ptr"));
        self.item(&view_typedef(CIdent::runtime("ClStr"), bytes));
        let text = || CExpr::name(CIdent::runtime("text"));
        let parameter = CDeclarator::named(CType::attached_pointer(builtin("const char")), CIdent::runtime("text"));
        self.items([text_view("cl_str", parameter, "value", text(), runtime_call("strlen", vec![text()])), CItem::blank()]);

        // The implicit `String`-to-`str` widening views an owned string's
        // bytes through the shim accessors. The emitter declares both here so
        // the helper is self-contained: a program can format a `String` with
        // the compiler-known `text` without importing the text module, and a
        // duplicate compatible prototype is legal C when it does import it.
        for (returns, name) in [("APTR", "cl_string_ptr"), ("ULONG", "cl_string_len")] {
            let parameters = vec![CDeclarator::unnamed(builtin("ClString"))];
            let signature = CDeclarator::named(CType::function(builtin(returns), parameters), CIdent::runtime(name));
            self.item(&CItem::prototype(Storage::External, signature));
        }
        let accessor = |name| runtime_call(name, vec![CExpr::name(CIdent::runtime("string"))]);
        let parameter = CDeclarator::named(builtin("ClString"), CIdent::runtime("string"));
        let view = text_view("cl_string_view", parameter, "view", accessor("cl_string_ptr"), accessor("cl_string_len"));
        self.items([view, CItem::blank()]);

        self.items([zero_view(CIdent::helper(Helper::ZeroText), CTypeName::builtin("ClStr")), CItem::blank()]);
        self.emit_handle_typedefs();
    }
}

/// The C type `name`, which C itself or the unit's prelude defines.
fn builtin(name: &'static str) -> CType {
    CType::name(CTypeName::builtin(name))
}

/// `typedef <ctype> <name>;`.
fn typedef(ctype: CType, name: &'static str) -> CItem {
    CItem::typedef(CDeclarator::named(ctype, CIdent::runtime(name)))
}

/// The struct of a view: the pointer to its first element and its length.
fn view_typedef(name: CIdent, pointer: CDeclarator) -> CItem {
    CItem::inline_typedef_structure(name, view_members(pointer))
}

/// The members of a view: `pointer` and the length.
pub(super) fn view_members(pointer: CDeclarator) -> Vec<CMember> {
    let length = CDeclarator::named(builtin("usize"), CIdent::runtime("len"));
    vec![CMember::new(pointer, false), CMember::new(length, false)]
}

/// The helper that returns the empty value of a view.
///
/// The value is returned by a helper rather than a compound literal, which the
/// C99-subset contract forbids.
pub(super) fn zero_view(helper: CIdent, view: CTypeName) -> CItem {
    let signature = CDeclarator::named(CType::function(CType::name(view.clone()), Vec::new()), helper);
    let value = CIdent::runtime("value");
    let empty = CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]);
    let body = vec![
        CStmt::declaration(4, CDeclarator::named(CType::name(view), value.clone()), Some(empty)),
        CStmt::ret(4, Some(CExpr::name(value))),
    ];
    CItem::function(Storage::StaticInline, signature, body)
}

/// The helper `name` that returns the text view of `pointer` and `length`,
/// built in the local `local`.
fn text_view(name: &'static str, parameter: CDeclarator, local: &'static str, pointer: CExpr, length: CExpr) -> CItem {
    let view = || CExpr::name(CIdent::runtime(local));
    let set = |field, value| CStmt::expression(4, CExpr::assign(CExpr::member(view(), CIdent::runtime(field)), value));
    let signature = CDeclarator::named(CType::function(builtin("ClStr"), vec![parameter]), CIdent::runtime(name));
    let body = vec![
        CStmt::declaration(4, CDeclarator::named(builtin("ClStr"), CIdent::runtime(local)), None),
        set("ptr", CExpr::cast(CType::pointer(builtin("const u8")), pointer)),
        set("len", builtin_cast("usize", length)),
        CStmt::ret(4, Some(view())),
    ];
    CItem::function(Storage::StaticInline, signature, body)
}
