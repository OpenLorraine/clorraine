//! The typed C tree and its printer.
//!
//! Nodes describe C structure: identifiers, types and declarators,
//! expressions, statements and file-scope items. The tree stores the layout
//! the emitter chooses — indentation columns, pointer spacing forms, and the
//! shape of initializer lists — as data, so the single printer in [`print`]
//! only writes text; it never decides how the C should look. Grouping is
//! likewise data: parentheses come from [`expr::CExpr::group`] and from the
//! fixed syntax of calls, casts, `sizeof` and declarators, never from the
//! printer's guess about precedence.

/// C expressions with stored depth, initializer list forms and text equality.
pub mod expr;
/// C identifiers and type names with their escaping and collision rules.
pub mod ident;
/// File-scope C items: typedefs, structures, prototypes, functions, globals
/// and text lines.
pub mod item;
/// The printer, its escapers, the `#line` memory and the nesting bound.
pub mod print;
/// The unit's text and the statement lists the emitter is filling.
pub(in crate::codegen) mod sink;
/// C statements with stored indentation and layout forms.
pub mod stmt;
/// C types and declarators with their spacing forms.
pub mod ty;
