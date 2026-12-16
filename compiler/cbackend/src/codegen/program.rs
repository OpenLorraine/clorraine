//! Program-level emission: typedefs, aggregates, prototypes, globals,
//! module initializers, function bodies, and the entry stub.
//!
//! These phases walk the whole program rather than one function body, so they
//! are split from the per-function statement emitter. Each method is a method
//! on [`super::Emitter`] and reads the same collected tables.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use clc_front::backend::ast::{
    BinaryOp, EnumDecl, Expr, ExprKind, IntrinsicArg, Item, ScalarType, StructDecl,
    TemplatePiece, UnaryOp,
};
use clc_front::backend::ir::{
    BodyPlan, ConcreteBody, GlobalId, Origin, Place, PlaceBase, Projection, RecipeId, RecipeKind, Statement, Terminator, Value, ValueKind, ValuePiece,
};
use clc_front::backend::load::Module;
use clc_front::backend::own::{pin_positions, HookCallback, HookWrapper, OperandClass};
use clc_front::backend::profile::Profile;
use clc_front::backend::types::{resolve_ty, resolve_ty_folded, substitute_instance, view_type, CaptureMode, Ty, TyKind};

use super::function::ArrayTarget;
use super::types::{
    c_type, collect_slice_types, declarator, function_declarator, innermost_is_struct,
    is_struct_view, mangle_module, pointer_to_array_declarator, scalar_of, type_key,
    zero_view_helper, Spelling,
};
use super::{Emitter, FuncInfo};

/// One constant step from a global initializer's literal root to the stored
/// view. A run-time index or a non-literal root produces no path at all.
#[derive(Clone, Debug)]
pub(super) enum InitStep {
    Field(String),
    Index(usize),
}

/// How much of a literal's view backing the current initializer stores.
///
/// `Whole` preserves the previous retention behavior: every backing stays
/// inline and is reachable through the destination. `Path` names the one
/// constant position the destination stores, so sibling positions can release
/// their backing. `Unselected` means nothing in the subtree is stored, so every
/// fresh fill root may be registered for release.
#[derive(Clone, Debug)]
pub(super) enum ViewSelect {
    Whole,
    Path(Vec<InitStep>),
    Unselected,
}

impl ViewSelect {
    /// The selection for a named field below the current position.
    fn field(&self, name: &str) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.split_first() {
                Some((InitStep::Field(field), rest)) if field.as_str() == name => {
                    Self::from_rest(rest)
                }
                _ => Self::Unselected,
            },
        }
    }

    /// The selection for one constant index below the current position.
    fn index(&self, index: usize) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.split_first() {
                Some((InitStep::Index(position), rest)) if *position == index => {
                    Self::from_rest(rest)
                }
                _ => Self::Unselected,
            },
        }
    }

    /// The selection for a fill value that covers every index at or above
    /// `prefix`.
    ///
    /// A fill repeats one value across the omitted tail, so a path that points
    /// into that tail stores the fill's backing; any other path does not.
    fn fill(&self, prefix: usize) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Unselected => Self::Unselected,
            Self::Path(steps) => match steps.first() {
                None => Self::Whole,
                Some(InitStep::Index(position)) if *position >= prefix => Self::Whole,
                _ => Self::Unselected,
            },
        }
    }

    /// The selection represented by the remaining path.
    fn from_rest(steps: &[InitStep]) -> Self {
        if steps.is_empty() {
            Self::Whole
        } else {
            Self::Path(steps.to_vec())
        }
    }
}

/// One step in a fresh projection chain.
///
/// A member read keeps its field name. An index keeps the exact IR value the
/// source evaluated, so a run-time index is shared by the read and the
/// post-store move-out instead of being evaluated twice.
#[derive(Clone, Debug)]
enum ProjectionAccessor {
    Member(String),
    Index(Value),
}

impl<'a> Emitter<'a> {
    // -- top-level sections --------------------------------------------------

    /// Reports a same-named generic function declared in more than one module.
    ///
    /// A generic instance is named `cl_<name>__<typekey>` without a module
    /// qualifier, so two modules that declare a generic of the same name would
    /// bind one emitted symbol and silently miscompile. The collision is not
    /// guessed away: it is reported as a duplicate declaration, which stops the
    /// build before any C is written. A name declared once is unaffected.
    pub(super) fn report_generic_collisions(&mut self) {
        let mut names: BTreeSet<String> = BTreeSet::new();
        for (_, name, _) in self.instance_bodies() {
            names.insert(name.to_owned());
        }
        for name in names {
            let mut matches: Vec<&FuncInfo<'a>> = self
                .functions
                .values()
                .filter(|info| info.decl.name == name)
                .collect();
            if matches.len() < 2 {
                continue;
            }
            // The function table is ordered by module name, so the second entry
            // is the later module; reporting on it is deterministic.
            let colliding = matches.remove(1);
            self.reports.push(
                clc_front::backend::diag::Diagnostic::error(
                    "E11101",
                    format!(
                        "duplicate declaration of '{name}' in module '{}'",
                        colliding.module
                    ),
                    colliding.decl.name_span,
                )
                .with_help("rename one declaration; generic instances share one symbol"),
            );
        }
    }

    /// Writes the comment header. No timestamp or host path appears.
    pub(super) fn emit_header(&mut self) {
        self.push("/* clorraine generated C - do not edit */");
        self.push("");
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
    pub(super) fn emit_typedefs(&mut self) {
        self.push("typedef signed char i8;");
        self.push("typedef short i16;");
        self.push("typedef int i32;");
        self.push("typedef unsigned char u8;");
        self.push("typedef unsigned short u16;");
        self.push("typedef unsigned int u32;");
        self.push("typedef unsigned int usize;");
        self.push("typedef int isize;");
        self.push("");
        if matches!(self.profile, Profile::Freestanding) {
            // The no-libc stance includes no header, so the boolean type the
            // emitted signatures spell is defined here: one byte, matching
            // the compiler's `bool`.
            self.push("typedef unsigned char bool;");
            self.push("");
        }
        if matches!(self.profile, Profile::Host | Profile::Freestanding) {
            self.push("typedef void *BPTR;");
            self.push("typedef void *APTR;");
            self.push("typedef char *STRPTR;");
            self.push("typedef signed char BYTE;");
            self.push("typedef short WORD;");
            self.push("typedef int LONG;");
            self.push("typedef unsigned char UBYTE;");
            self.push("typedef unsigned short UWORD;");
            self.push("typedef unsigned int ULONG;");
            self.push("typedef int BOOL;");
            self.push("");
        }
        self.push("typedef void *ClString;");
        self.push("");
        self.push("typedef struct { const u8 *ptr; usize len; } ClStr;");
        self.push("static inline ClStr cl_str(const char *text)");
        self.push("{");
        self.push("    ClStr value;");
        self.push("    value.ptr = (const u8 *)text;");
        self.push("    value.len = (usize)strlen(text);");
        self.push("    return value;");
        self.push("}");
        self.push("");
        // The implicit `String`-to-`str` widening views an owned string's
        // bytes through the shim accessors. The emitter declares both here so
        // the helper is self-contained: a program can format a `String` with
        // the compiler-known `text` without importing the text module, and a
        // duplicate compatible prototype is legal C when it does import it.
        self.push("APTR cl_string_ptr(ClString);");
        self.push("ULONG cl_string_len(ClString);");
        self.push("static inline ClStr cl_string_view(ClString string)");
        self.push("{");
        self.push("    ClStr view;");
        self.push("    view.ptr = (const u8 *)cl_string_ptr(string);");
        self.push("    view.len = (usize)cl_string_len(string);");
        self.push("    return view;");
        self.push("}");
        self.push("");
        // A view's empty state is returned by a helper rather than a compound
        // literal, which the C99-subset contract forbids.
        self.push("static inline ClStr cl_zero_ClStr(void)");
        self.push("{");
        self.push("    ClStr value = {0};");
        self.push("    return value;");
        self.push("}");
        self.push("");
        self.emit_handle_typedefs();
    }

    /// Writes one `ClSlice_<key>` typedef per slice element type used.
    ///
    /// The element pointer is mutable so a store through a writable view
    /// compiles. A read-only view is protected by the ownership checks, not by
    /// C `const`, because the same typedef is shared by both lend kinds. The
    /// pointer carries the row extents for a multi-extent element
    /// (`T (*ptr)[M]`), so an indexed access yields a whole row.
    pub(super) fn emit_slice_typedefs(&mut self) {
        let keys = self.slice_element_types();
        let early: Vec<(String, Ty)> = keys
            .into_iter()
            .filter(|(_, element)| !self.slice_row_needs_definition(element))
            .collect();
        self.emit_slice_typedef_group(&early);
    }

    /// Writes the slice typedefs whose row element needs a complete struct.
    ///
    /// A row-element slice spells `ClP (*ptr)[2]`, an array of the element, so
    /// the element type must be complete when the typedef is written. These
    /// typedefs are emitted after the struct definitions; the pointer-element
    /// ones only point at their element and keep their place before them.
    pub(super) fn emit_row_slice_typedefs(&mut self) {
        let keys = self.slice_element_types();
        let late: Vec<(String, Ty)> = keys
            .into_iter()
            .filter(|(_, element)| self.slice_row_needs_definition(element))
            .collect();
        self.emit_slice_typedef_group(&late);
    }

    /// Writes one slice-typedef group: the typedefs, then their zero helpers.
    fn emit_slice_typedef_group(&mut self, keys: &[(String, Ty)]) {
        if keys.is_empty() {
            return;
        }
        for (key, element) in keys {
            let pointer = declarator(&Ty::raw(element.clone()), "ptr", self.types);
            self.push(&format!(
                "typedef struct {{ {pointer}; usize len; }} ClSlice_{key};"
            ));
        }
        for (key, _) in keys {
            self.push(&format!(
                "static inline ClSlice_{key} cl_zero_ClSlice_{key}(void)"
            ));
            self.push("{");
            self.push(&format!("    ClSlice_{key} value = {{0}};"));
            self.push("    return value;");
            self.push("}");
        }
        self.push("");
    }

    /// True when a slice's row-element pointer needs the struct definition.
    ///
    /// The array form of the pointer declarator names the element by value, so
    /// the element must be complete; a plain pointer element is fine with the
    /// forward declaration.
    fn slice_row_needs_definition(&self, element: &Ty) -> bool {
        pointer_to_array_declarator(element, "ptr", self.types).is_some()
            && innermost_is_struct(element)
    }

    /// The distinct slice element types the program uses, ordered by key.
    pub(super) fn slice_element_types(&self) -> Vec<(String, Ty)> {
        let mut found: BTreeMap<String, Ty> = BTreeMap::new();
        for module in self.modules.modules().values() {
            for item in &module.items {
                match item {
                    Item::Func(decl) => {
                        let params: Vec<String> =
                            decl.type_params.iter().map(|p| p.name.clone()).collect();
                        for param in &decl.params {
                            let ty = resolve_ty_folded(
                                &param.ty,
                                &params,
                                self.types.table,
                                module,
                                self.modules,
                            );
                            collect_slice_types(&ty, &mut found);
                        }
                        let ty = resolve_ty_folded(
                            &decl.returns,
                            &params,
                            self.types.table,
                            module,
                            self.modules,
                        );
                        collect_slice_types(&ty, &mut found);
                    }
                    Item::GlobalLet(decl) => {
                        let ty = resolve_ty_folded(
                            &decl.ty,
                            &[],
                            self.types.table,
                            module,
                            self.modules,
                        );
                        collect_slice_types(&ty, &mut found);
                        self.collect_init_slice_types(&decl.value, &mut found);
                    }
                    Item::GlobalConst(decl) => {
                        let ty = resolve_ty_folded(
                            &decl.ty,
                            &[],
                            self.types.table,
                            module,
                            self.modules,
                        );
                        collect_slice_types(&ty, &mut found);
                        self.collect_init_slice_types(&decl.value, &mut found);
                    }
                    _ => {}
                }
            }
        }
        // A struct field can spell a slice inside a function-pointer type
        // that no signature or body names, so collect every emitted struct's
        // fields too, generic instances with their arguments substituted.
        for unit in self.struct_units() {
            for (_, ty, _) in &unit.fields {
                collect_slice_types(ty, &mut found);
            }
        }
        // A body can hold a slice local whose element type appears in no
        // signature, so collect from every lowered body too. A generic body's
        // element type is still a parameter here and is skipped; it becomes
        // concrete only where the body is instantiated, below.
        for function in self.ownership.functions() {
            for local in &function.locals {
                collect_slice_types(&local.ty, &mut found);
            }
            for temp in &function.temps {
                collect_slice_types(temp, &mut found);
            }
            // A written type argument such as `sizeof(i32[])` appears in no
            // local or signature, so the body's own values are the only
            // evidence of its element type. A generic body's argument is still
            // a parameter here and is skipped; the instance walk below
            // substitutes it.
            self.collect_body_slice_types(function, &BTreeMap::new(), &mut found);
        }
        // A generic body's slice types become concrete only where it is
        // instantiated, so collect the substituted parameter and return types
        // of every prepared instance, plus the substituted locals and
        // temporaries of its lowered body.
        for (body, _, _) in self.instance_bodies() {
            let Origin::Instance { module, name, .. } = body.origin() else {
                continue;
            };
            let Some(info) = self.functions.get(&(module.clone(), name.clone())) else {
                continue;
            };
            let subst = body.substitution();
            let params: Vec<String> = info
                .decl
                .type_params
                .iter()
                .map(|param| param.name.clone())
                .collect();
            for param in &info.decl.params {
                let ty = self.resolve_in_module(&info.module, &param.ty, &params);
                collect_slice_types(&super::substitute_in(&ty, subst), &mut found);
            }
            let ret = self.resolve_in_module(&info.module, &info.decl.returns, &params);
            collect_slice_types(&super::substitute_in(&ret, subst), &mut found);
            let graph = &self.ownership.functions()[body.function()];
            for local in &graph.locals {
                collect_slice_types(&super::substitute_in(&local.ty, subst), &mut found);
            }
            for temp in &graph.temps {
                collect_slice_types(&super::substitute_in(temp, subst), &mut found);
            }
            self.collect_body_slice_types(graph, subst, &mut found);
        }
        // A lifted lambda whose types mention an enclosing parameter is
        // emitted once per recorded specialization, so the specialization's
        // substitution decides the slice types its body spells.
        for emission in self.lifted_emissions() {
            if emission.body.key().is_none() {
                continue;
            }
            let subst = emission.body.substitution();
            for local in &emission.function.locals {
                collect_slice_types(&super::substitute_in(&local.ty, subst), &mut found);
            }
            for temp in &emission.function.temps {
                collect_slice_types(&super::substitute_in(temp, subst), &mut found);
            }
            self.collect_body_slice_types(emission.function, subst, &mut found);
        }
        found.into_iter().collect()
    }

    /// Records the slice element types a body's written type arguments need.
    ///
    /// The walk visits every value position a block can hold — statement
    /// operands, guard checks, call arguments and receivers, and the values a
    /// terminator reads — so an argument's typedef exists wherever the value
    /// lands. `subst` carries an instance's substitutions for a generic body
    /// and is empty for a plain one.
    fn collect_body_slice_types(
        &self,
        function: &clc_front::backend::ir::Function,
        subst: &BTreeMap<String, Ty>,
        found: &mut BTreeMap<String, Ty>,
    ) {
        for block in &function.blocks {
            for instr in &block.statements {
                match &instr.statement {
                    Statement::Assign { value, .. }
                    | Statement::Adopt { value, .. }
                    | Statement::Discard { value } => {
                        self.collect_value_slice_types(value, subst, found);
                    }
                    // A run-time store index (and its guards) lives in the
                    // pointer operand, so a written type argument there needs
                    // its typedef exactly like the stored value's would.
                    Statement::StorePointer { pointer, value } => {
                        self.collect_value_slice_types(pointer, subst, found);
                        self.collect_value_slice_types(value, subst, found);
                    }
                    Statement::Guards { checks } => {
                        for check in checks {
                            self.collect_value_slice_types(check, subst, found);
                        }
                    }
                    Statement::Call { args, receiver, .. } => {
                        for arg in args {
                            self.collect_value_slice_types(arg, subst, found);
                        }
                        if let Some(receiver) = receiver {
                            self.collect_value_slice_types(receiver, subst, found);
                        }
                    }
                    // The remaining statements hold places, scopes, or
                    // registrations and read no value; a value move-out reads
                    // the source's type, which contributes its own typedef.
                    Statement::MoveOutValue { value } => {
                        self.collect_value_slice_types(value, subst, found);
                    }
                    Statement::Move { .. }
                    | Statement::MoveOut { .. }
                    | Statement::Borrow { .. }
                    | Statement::Drop { .. }
                    | Statement::ReleaseTemp(_)
                    | Statement::Defer { .. }
                    | Statement::ScopeEnd { .. }
                    | Statement::ScopeExit { .. }
                    | Statement::Nop => {}
                }
            }
            match &block.terminator {
                Terminator::Branch { condition, .. } => {
                    self.collect_value_slice_types(condition, subst, found);
                }
                Terminator::Switch { value, arms, .. } => {
                    self.collect_value_slice_types(value, subst, found);
                    for (label, _) in arms {
                        self.collect_value_slice_types(label, subst, found);
                    }
                }
                Terminator::Return { value, .. } => {
                    if let Some(value) = value {
                        self.collect_value_slice_types(value, subst, found);
                    }
                }
                // No other terminator reads a value.
                Terminator::Goto(_) | Terminator::Unreachable => {}
            }
        }
    }

    /// Walks one IR value for written slice type arguments.
    ///
    /// A `sizeof`'s `type_arg` is the one position a written type reaches the
    /// body IR, so the walk descends every sub-value to find it; the
    /// substitution applies exactly as it does to locals and temporaries.
    fn collect_value_slice_types(
        &self,
        value: &Value,
        subst: &BTreeMap<String, Ty>,
        found: &mut BTreeMap<String, Ty>,
    ) {
        // A value's own type is evidence too: an inline `slice(...)` result is
        // built as a compound literal of its view type, so the typedef must
        // exist even though no written type argument names it.
        collect_slice_types(&super::substitute_in(&value.ty, subst), found);
        match &value.kind {
            ValueKind::Intrinsic { args, type_arg, .. } => {
                if let Some(ty) = type_arg {
                    collect_slice_types(&super::substitute_in(ty, subst), found);
                }
                for arg in args {
                    self.collect_value_slice_types(arg, subst, found);
                }
            }
            ValueKind::Call { args, receiver, .. } => {
                for arg in args {
                    self.collect_value_slice_types(arg, subst, found);
                }
                if let Some(receiver) = receiver {
                    self.collect_value_slice_types(receiver, subst, found);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.collect_value_slice_types(callable, subst, found);
                for arg in args {
                    self.collect_value_slice_types(arg, subst, found);
                }
            }
            ValueKind::Member { base, .. } => self.collect_value_slice_types(base, subst, found),
            ValueKind::Index { base, index } => {
                self.collect_value_slice_types(base, subst, found);
                self.collect_value_slice_types(index, subst, found);
            }
            ValueKind::Unary { operand, .. } => {
                self.collect_value_slice_types(operand, subst, found);
            }
            ValueKind::Binary { left, right, .. } => {
                self.collect_value_slice_types(left, subst, found);
                self.collect_value_slice_types(right, subst, found);
            }
            ValueKind::Cast { value, .. } => self.collect_value_slice_types(value, subst, found),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_value_slice_types(condition, subst, found);
                self.collect_value_slice_types(then_value, subst, found);
                self.collect_value_slice_types(else_value, subst, found);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.collect_value_slice_types(field, subst, found);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_value_slice_types(element, subst, found);
                }
                if let Some(fill) = fill {
                    self.collect_value_slice_types(fill, subst, found);
                }
            }
            ValueKind::Template(pieces) => {
                for piece in pieces {
                    if let ValuePiece::Placeholder { value: inner, .. } = piece {
                        self.collect_value_slice_types(inner, subst, found);
                    }
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.collect_value_slice_types(capture, subst, found);
                }
            }
            ValueKind::Materialize { value, .. } => {
                self.collect_value_slice_types(value, subst, found);
            }
            _ => {}
        }
    }

    /// Records the slice element types a module initializer spells.
    ///
    /// An initializer's own expression types appear in no signature, so an
    /// initializer that builds a view is the only evidence of its element
    /// type; the typedef must exist before the init function that uses it.
    /// A lambda body is lowered as its own function, so its slice types come
    /// from the body collection instead.
    fn collect_init_slice_types(&self, expr: &Expr, found: &mut BTreeMap<String, Ty>) {
        if let Some(ty) = self.expr_type(expr) {
            collect_slice_types(&ty, found);
        }
        match &expr.kind {
            ExprKind::Call { callee, args, .. } => {
                self.collect_init_slice_types(callee, found);
                for arg in args {
                    self.collect_init_slice_types(&arg.value, found);
                }
            }
            ExprKind::Index { base, index } => {
                self.collect_init_slice_types(base, found);
                self.collect_init_slice_types(index, found);
            }
            ExprKind::Member { base, .. } => self.collect_init_slice_types(base, found),
            ExprKind::Unary { operand, .. } => self.collect_init_slice_types(operand, found),
            ExprKind::Binary { left, right, .. } => {
                self.collect_init_slice_types(left, found);
                self.collect_init_slice_types(right, found);
            }
            ExprKind::Assign { target, value, .. } => {
                self.collect_init_slice_types(target, found);
                self.collect_init_slice_types(value, found);
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_init_slice_types(condition, found);
                self.collect_init_slice_types(then_value, found);
                self.collect_init_slice_types(else_value, found);
            }
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.collect_init_slice_types(value, found);
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.collect_init_slice_types(&field.value, found);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.collect_init_slice_types(element, found);
                }
                if let Some(fill) = fill {
                    self.collect_init_slice_types(fill, found);
                }
            }
            ExprKind::Unsafe(inner) => self.collect_init_slice_types(inner, found),
            ExprKind::IntrinsicCall { args, .. } => {
                for arg in args {
                    match arg {
                        IntrinsicArg::Expr(inner) => self.collect_init_slice_types(inner, found),
                        IntrinsicArg::Type(written) => {
                            // A written type argument such as `i32[]` needs its
                            // slice typedef exactly like a value position does.
                            let ty = self.resolve_written(written);
                            collect_slice_types(&ty, found);
                        }
                    }
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let TemplatePiece::Placeholder(inner) = piece {
                        self.collect_init_slice_types(inner, found);
                    }
                }
            }
            _ => {}
        }
    }

    /// Writes the environment and two-word callable structs of every capturing
    /// lambda.
    ///
    /// The environment holds one field per recorded capture: the copied value
    /// for a `Copy` capture, or a pointer to the captured place for a borrow.
    /// The callable pairs the lifted function pointer with an environment
    /// pointer. A lambda in a generic body gets one pair per enclosing
    /// instance, named with the instance key, so the environment a creation
    /// site builds matches the specialized function it passes to. Both are
    /// emitted before the prototypes, because a closure-typed parameter
    /// appears there.
    pub(super) fn emit_closure_declarations(&mut self) {
        // One environment and callable struct per capturing site, or per
        // specialization when the site's enclosing instance changes the
        // capture or parameter types.
        let mut units: Vec<(usize, Option<(BTreeMap<String, Ty>, String)>)> = Vec::new();
        for emission in self.lifted_emissions() {
            if !emission.capturing {
                continue;
            }
            let key = emission.body.key().map(str::to_owned);
            units.push((emission.site, key.map(|key| (emission.body.substitution().clone(), key))));
        }
        for (site, instance) in units {
            let Some(info) = self.sema.closures().get(&site) else {
                continue;
            };
            let subst = instance
                .as_ref()
                .map(|(subst, _)| subst.clone())
                .unwrap_or_default();
            let env_name = match &instance {
                Some((_, key)) => format!("ClEnv_{site}__{key}"),
                None => format!("ClEnv_{site}"),
            };
            let closure_name = match &instance {
                Some((_, key)) => format!("ClClosure_{site}__{key}"),
                None => format!("ClClosure_{site}"),
            };
            self.push(&format!("struct {env_name} {{"));
            for capture in &info.captures {
                let field = &capture.name;
                let captured = super::substitute_in(&capture.ty, &subst);
                let ty = match capture.mode {
                    CaptureMode::Copy => captured,
                    CaptureMode::ReadOnlyBorrow | CaptureMode::WriteBorrow => Ty::raw(captured),
                };
                let member = super::member_c_name(field);
                self.push(&format!("    {};", declarator(&ty, &member, self.types)));
            }
            self.push("};");
            // The field's declarator shares the lifted function's signature
            // builder, so the environment prefix, a by-value fixed-array
            // return's hidden destination, and a nested func-typed return all
            // spell the same way on both sides.
            let params: Vec<String> = info
                .params
                .iter()
                .map(|ty| {
                    declarator(&super::substitute_in(ty, &subst), "", self.types)
                        .trim()
                        .to_owned()
                })
                .collect();
            let returns = super::substitute_in(&info.returns, &subst);
            let field = function_declarator(
                &returns,
                params,
                "(*fn)",
                Some(format!("struct {env_name} *__env")),
                self.types,
            );
            self.push(&format!("typedef struct {closure_name} {{"));
            self.push(&format!("    {field};"));
            self.push(&format!("    struct {env_name} *env;"));
            self.push(&format!("}} {closure_name};"));
            self.push("");
        }
    }

    /// Writes the allocation and recursive drop helpers for `Box<T>`.
    ///
    /// One pair per concrete element type, sorted by the element key so the
    /// output is deterministic. The prototypes precede every definition, so
    /// two helpers that drop each other (an `A`/`B` boxed pair) are valid C99.
    /// `static inline` keeps an unused pair warning-free. The drop helper's
    /// parameter has the reserved spelling `__cl_box`, so a user or `ffi`
    /// function named `box` (a handle's deleter) stays callable in its body.
    pub(super) fn emit_box_helpers(&mut self) {
        // Each boxed element's box recipe names how its helper releases the
        // element.
        let mut elements: BTreeMap<String, (Ty, Option<RecipeId>)> = BTreeMap::new();
        for recipe in self.action.map(|plan| plan.box_helpers()).unwrap_or_default() {
            let RecipeKind::Box { element: element_recipe } = self.recipe(*recipe).kind() else {
                continue;
            };
            let TyKind::Box(element) = &self.recipe_type(*recipe).kind else {
                continue;
            };
            elements
                .entry(type_key(element))
                .or_insert_with(|| ((**element).clone(), *element_recipe));
        }
        let (struct_helpers, array_helpers) = self.planned_drop_helpers();
        if elements.is_empty() && struct_helpers.is_empty() && array_helpers.is_empty() {
            return;
        }
        // Every prototype comes first, so helpers that call each other (a
        // box helper, the struct helper of its element, and the box helper
        // that struct holds) are valid in any order.
        for key in elements.keys() {
            self.push(&format!("static inline void *cl_box_alloc__{key}(void);"));
            self.push(&format!("static inline void cl_box_drop__{key}(void *__cl_box);"));
        }
        for (key, recipe) in &struct_helpers {
            let ty = self.recipe_type(*recipe);
            self.push(&format!("static inline int cl_drop__{key}({} *__cl_p);", c_type(ty, self.types)));
        }
        for (key, recipe) in &array_helpers {
            let parameter = decayed_array_parameter(self.recipe_type(*recipe), "__cl_p", self.types);
            self.push(&format!("static inline int cl_drop_arr__{key}({parameter});"));
        }
        self.push("");
        for (key, (element, element_recipe)) in &elements {
            let pointer = c_type(&Ty::raw(element.clone()), self.types);
            let element_c = declarator(element, "", self.types).trim().to_owned();
            self.push(&format!("static inline void *cl_box_alloc__{key}(void)"));
            self.push("{");
            self.push(&format!("    return cl_box_alloc(sizeof({element_c}));"));
            self.push("}");
            self.push(&format!("static inline void cl_box_drop__{key}(void *__cl_box)"));
            self.push("{");
            self.push("    if (!__cl_box) { return; }");
            let place = format!("(*({pointer})__cl_box)");
            if let Some(recipe) = element_recipe {
                self.emit_release(&place, *recipe);
            }
            self.push("    cl_box_free(__cl_box);");
            self.push("}");
            self.push("");
        }
        for (key, recipe) in &struct_helpers {
            let ty = self.recipe_type(*recipe);
            self.push(&format!("static inline int cl_drop__{key}({} *__cl_p)", c_type(ty, self.types)));
            self.push("{");
            let outer = std::mem::replace(&mut self.used_names, BTreeSet::from(["__cl_p".to_owned()]));
            self.emit_struct_helper_body("(*__cl_p)", *recipe);
            self.used_names = outer;
            self.push("    return 0;");
            self.push("}");
            self.push("");
        }
        for (key, recipe) in &array_helpers {
            let Some((element, extents)) = self.array_helper_parts(*recipe) else {
                continue;
            };
            let parameter = decayed_array_parameter(self.recipe_type(*recipe), "__cl_p", self.types);
            self.push(&format!("static inline int cl_drop_arr__{key}({parameter})"));
            self.push("{");
            let outer = std::mem::replace(&mut self.used_names, BTreeSet::from(["__cl_p".to_owned()]));
            let indices: Vec<String> = extents.iter().map(|_| self.unique_local("__cl_i")).collect();
            for (level, (index, extent)) in indices.iter().zip(extents).enumerate() {
                let indent = "    ".repeat(level + 1);
                self.push(&format!("{indent}usize {index} = 0;"));
                self.push(&format!("{indent}while ({index} < {extent}) {{"));
            }
            let place: String = std::iter::once("__cl_p".to_owned()).chain(indices.iter().map(|index| format!("[{index}]"))).collect();
            self.emit_release(&place, element);
            for (level, index) in indices.iter().enumerate().rev() {
                let indent = "    ".repeat(level + 1);
                self.push(&format!("{indent}    {index} = {index} + 1;"));
                self.push(&format!("{indent}}}"));
            }
            self.used_names = outer;
            self.push("    return 0;");
            self.push("}");
            self.push("");
        }
    }

    /// Writes an opaque typedef for each user handle with no contract type.
    pub(super) fn emit_handle_typedefs(&mut self) {
        let mut names: BTreeSet<String> = BTreeSet::new();
        for module in self.modules.modules().values() {
            for item in &module.items {
                if let Item::Handle(decl) = item {
                    if crate::abi::contract_handle(&decl.name).is_none() {
                        names.insert(decl.name.clone());
                    }
                }
            }
        }
        if names.is_empty() {
            return;
        }
        for name in names {
            self.push(&format!("typedef void *Cl{};", clc_front::backend::types::type_component(&name)));
        }
        self.push("");
    }

    /// Writes the enum typedefs.
    ///
    /// An enum typedef precedes every struct definition (a field may name an
    /// enum), every slice typedef (an element may be an enum), and every
    /// function body that reads an enum value.
    pub(super) fn emit_enum_typedefs(&mut self) {
        let enums: Vec<&'a EnumDecl> = self.enums.values().map(|info| info.decl).collect();
        for decl in enums {
            self.emit_enum(decl);
        }
    }

    /// Writes the forward typedef of every emitted struct.
    ///
    /// A non-generic struct is emitted once under its bare name; a generic
    /// struct is emitted once per instantiation the program uses. The forward
    /// typedef declares the tag alone, so a pointer field can name a struct
    /// whose definition follows, and the slice typedefs can name struct
    /// elements whose definitions follow.
    pub(super) fn emit_struct_forward_typedefs(&mut self) {
        let lines: Vec<String> = self
            .struct_units()
            .iter()
            .map(|unit| format!("typedef struct {s} {s};", s = unit.symbol))
            .collect();
        if lines.is_empty() {
            return;
        }
        for line in &lines {
            self.push(line);
        }
        self.push("");
    }

    /// Writes one definition per emitted struct, dependencies first.
    ///
    /// A definition is ordered after every struct it embeds by value, and
    /// after the enum typedefs and slice typedefs it names.
    pub(super) fn emit_struct_definitions(&mut self) {
        let mut lines: Vec<String> = Vec::new();
        for unit in self.struct_units() {
            lines.push(format!("struct {} {{", unit.symbol));
            for (name, ty, volatile) in &unit.fields {
                let qualifier = if *volatile { "volatile " } else { "" };
                let member = super::member_c_name(name);
                lines.push(format!("    {qualifier}{};", declarator(ty, &member, self.types)));
            }
            lines.push("};".to_owned());
            // The empty value of a struct is a zeroed temporary returned
            // through a helper, exactly like the view helpers: the
            // C99-subset contract forbids the compound literal an empty
            // return would otherwise spell. The temporary is cleared with
            // the shim's `cl_zero` (a `memset`) rather than a `{0}`
            // initializer, which the C compiler would expand through every
            // nested member: on a deep chain of structs that expansion makes
            // the build time grow with the cube of the depth.
            lines.push(format!(
                "static inline {} cl_zero_{}(void)",
                unit.symbol, unit.symbol
            ));
            lines.push("{".to_owned());
            lines.push(format!("    {} value;", unit.symbol));
            lines.push("    cl_zero(&value);".to_owned());
            lines.push("    return value;".to_owned());
            lines.push("}".to_owned());
            lines.push(String::new());
        }
        for line in &lines {
            self.push(line);
        }
    }

    /// One [`StructUnit`] per emitted struct definition, in an order where a
    /// struct embedded by value is defined before its user; built once per
    /// emission.
    pub(super) fn struct_units(&self) -> &[StructUnit] {
        self.struct_unit_cache
            .get_or_init(|| order_struct_units(self.unordered_struct_units()))
    }

    /// One [`StructUnit`] per emitted struct definition, in declaration
    /// order with each generic's instances after its declaration.
    pub(super) fn unordered_struct_units(&self) -> Vec<StructUnit> {
        let mut units: Vec<StructUnit> = Vec::new();
        for &decl in self.structs.values() {
            if decl.type_params.is_empty() {
                units.push(self.struct_unit(decl, &[]));
                continue;
            }
            for instance in self
                .ownership
                .struct_instances()
                .iter()
                .filter(|instance| instance.name == decl.name)
            {
                units.push(self.struct_unit(decl, &instance.args));
            }
        }
        units
    }

    /// Builds the definition of one struct: a non-generic declaration or one
    /// generic instance with its parameters substituted.
    fn struct_unit(&self, decl: &'a StructDecl, args: &[Ty]) -> StructUnit {
        let params: Vec<String> = decl.type_params.iter().map(|p| p.name.clone()).collect();
        let mut fields = Vec::with_capacity(decl.fields.len());
        let symbol = if decl.type_params.is_empty() {
            format!("Cl{}", clc_front::backend::types::type_component(&decl.name))
        } else {
            format!(
                "Cl{}",
                type_key(&Ty::struct_with(decl.name.clone(), args.to_vec()))
            )
        };
        let mut deps: Vec<String> = Vec::new();
        let declared_fields = self.types.struct_fields(&decl.name);
        for (index, field) in decl.fields.iter().enumerate() {
            // The type table resolves imported type aliases in the declaring
            // module; the AST alone cannot recover the alias binding here.
            let ty = declared_fields
                .and_then(|fields| fields.get(index))
                .map(|(_, ty)| ty.clone())
                .unwrap_or_else(|| resolve_ty(&field.ty, &params, self.types.table));
            let ty = substitute_instance(&ty, &params, args);
            collect_value_deps(&ty, &mut deps, self.types);
            fields.push((field.name.clone(), ty, field.volatile));
        }
        StructUnit {
            symbol,
            fields,
            deps,
        }
    }

    /// Writes the typedef of one enum over its backing integer type.
    ///
    /// No member is written as a macro: each use is emitted as its folded
    /// value.
    pub(super) fn emit_enum(&mut self, decl: &EnumDecl) {
        let backing = resolve_ty(&decl.backing, &[], self.types.table);
        self.push(&format!(
            "typedef {} Cl{};",
            c_type(&backing, self.types),
            clc_front::backend::types::type_component(&decl.name)
        ));
        self.push("");
    }

    /// Writes a prototype for every emitted function and `ffi` declaration.
    pub(super) fn emit_prototypes(&mut self) {
        let mut lines: Vec<String> = Vec::new();
        for info in self.functions.values() {
            if !info.decl.type_params.is_empty() {
                continue;
            }
            lines.push(format!("{};", self.function_signature(&info.module, info.decl)));
        }
        for (body, name, key) in self.instance_bodies() {
            let Origin::Instance { module, .. } = body.origin() else {
                continue;
            };
            let Some(info) = self.functions.get(&(module.clone(), name.to_owned())) else {
                continue;
            };
            let symbol = self.instance_symbol(name, key);
            let forms = self.instance_plan(name, key).map(BodyPlan::parameter_forms);
            lines.push(format!(
                "{};",
                self.signature_with_symbol(&info.module, info.decl, body.substitution(), forms, &symbol)
            ));
        }
        // A lifted lambda is used from the body that writes it, which is
        // printed before the lifted function's own definition, so it needs a
        // prototype too. A specialized prototype takes the instance's
        // concrete types so they match the creation site's value.
        for emission in self.lifted_emissions() {
            let symbol = emission.symbol();
            lines.push(format!(
                "{};",
                self.lifted_signature(emission.body, emission.site, emission.capturing, &symbol)
            ));
        }
        // A synchronous hook's trampoline and wrapper are used from the body
        // that writes the call, so both need a prototype before the bodies.
        let mut hook_trampolines = BTreeSet::new();
        for wrapper in self.ownership.hook_wrappers() {
            for callback in &wrapper.callbacks {
                if hook_trampolines.insert(callback.hook_id) {
                    lines.push(format!(
                        "static {};",
                        self.hook_trampoline_signature(callback)
                    ));
                }
            }
        }
        for wrapper in self.ownership.hook_wrappers() {
            let signature = self.ffi_function_declarator(
                &wrapper.returns,
                self.hook_wrapper_params(wrapper),
                &wrapper.name,
            );
            lines.push(format!("static {signature};"));
        }
        for module in self.modules.modules().values() {
            for item in &module.items {
                if let Item::Ffi(block) = item {
                    for signature in &block.decls {
                        lines.push(format!("{};", self.ffi_signature(signature)));
                    }
                }
            }
        }
        if lines.is_empty() {
            return;
        }
        for line in lines {
            self.push(&line);
        }
        self.push("");
    }

    /// Builds the C prototype of one `ffi` declaration.
    ///
    /// An `ffi` signature lowers through the ABI mapping, so a parameter mode
    /// never shapes it: the declared type alone fixes the C type. The
    /// parameters are unnamed because the prototype only declares the ABI.
    pub(super) fn ffi_signature(&self, signature: &clc_front::backend::ast::FuncSignature) -> String {
        let ret = resolve_ty(&signature.returns, &[], self.types.table);
        let ret_c = self.ffi_c_type(&ret);
        let mut params: Vec<String> = Vec::new();
        for param in &signature.params {
            let ty = resolve_ty(&param.ty, &[], self.types.table);
            params.push(self.ffi_c_type(&ty));
        }
        if params.is_empty() {
            params.push("void".to_owned());
        }
        format!("{ret_c} {}({})", signature.name, params.join(", "))
    }

    /// The C ABI type of an `ffi` type, resolving an enum's backing scalar.
    ///
    /// A function-pointer type recurses so a nested enum or function pointer
    /// keeps the same spelling the trampoline and wrapper use.
    pub(super) fn ffi_c_type(&self, ty: &Ty) -> String {
        let ty = self.substitute(ty);
        if let TyKind::Func(signature) = &ty.kind {
            return self.ffi_function_pointer_type(signature);
        }
        let backing = match &ty.kind {
            TyKind::Enum(name) => self.types.enum_backing(name).and_then(scalar_of),
            _ => None,
        };
        crate::abi::ffi_type_with(&ty, backing)
    }

    /// The unnamed C function-pointer type of an `ffi` callback signature.
    fn ffi_function_pointer_type(&self, signature: &clc_front::backend::types::FuncTy) -> String {
        let returns = self.ffi_c_type(&signature.returns);
        let params: Vec<String> = signature
            .params
            .iter()
            .map(|param| self.ffi_c_type(&param.ty))
            .collect();
        if params.is_empty() {
            format!("{returns} (*)(void)")
        } else {
            format!("{returns} (*)({})", params.join(", "))
        }
    }

    /// Writes the module-level variables with empty-state initializers.
    ///
    /// A `volatile let` keeps its C `volatile` qualifier so the compiler does
    /// not fold, cache, or reorder accesses to memory another agent can change.
    pub(super) fn emit_globals(&mut self) {
        if self.globals.is_empty() {
            return;
        }
        let globals: Vec<(String, String, Ty, bool)> = self
            .globals
            .values()
            .map(|global| {
                (
                    global.name.clone(),
                    global.module.clone(),
                    global.ty.clone(),
                    global.volatile,
                )
            })
            .collect();
        for (name, module, ty, volatile) in globals {
            let symbol = self.global_symbol(&module, &name);
            let empty = self.empty_state(&ty);
            let qualifier = if volatile { "volatile " } else { "" };
            self.push(&format!(
                "static {qualifier}{} = {};",
                declarator(&ty, &symbol, self.types),
                empty
            ));
        }
        self.push("");
    }

    /// Writes the `cl_init_<module>` functions in topological order.
    pub(super) fn emit_init_functions(&mut self) {
        // A module initializer has no IR function body, so no prepared body's
        // temporary types, plan or sites apply.
        self.body = None;
        self.body_plan = None;
        self.sites = clc_front::backend::ir::SiteIndex::default();
        for module_name in self.init_order() {
            // The initializer belongs to the module's declaration line, so its
            // header and any statement before the first mapped one point there.
            if let Some(span) = self.modules.module(&module_name).map(|module| module.decl_span) {
                self.emit_line_directive(span);
            }
            self.push(&format!(
                "static void cl_init_{}(void)",
                mangle_module(&module_name)
            ));
            self.push("{");
            self.init_locals = 0;
            self.init_templates = 0;
            self.init_owners.clear();
            self.init_slot_owners.clear();
            self.init_move_outs.clear();
            self.init_local_occurrences.clear();
            self.init_literal_locals.clear();
            // An initializer resolves its names in its own module: a
            // same-named function elsewhere must not supply the callee's
            // symbol, signature, or parameter modes.
            self.current_module = module_name.clone();
            let globals = self.global_init_order(&module_name);
            for (name, value) in globals {
                let floor = self.init_owners.len();
                self.init_slot_base = floor;
                self.init_plan = self.action.and_then(|plan| {
                    plan.initializers().iter().find(|init| init.module == module_name && init.global == name)
                });
                self.emit_global_init(&module_name, &name, value);
                // The owners the initializer took over are its plan's
                // registered slots, in the order it registered their locals;
                // each holds the value of its slot's expression.
                let taken: Vec<(String, Option<u32>, Ty)> = self.init_owners[floor..].to_vec();
                if let Some(plan) = self.init_plan {
                    debug_assert_eq!(plan.registered().len(), taken.len(), "the initializer registers its plan's owners");
                    for (slot, (owner, occurrence, ty)) in plan.registered().iter().zip(&taken) {
                        debug_assert_eq!(
                            slot.occurrence,
                            occurrence.unwrap_or(u32::MAX),
                            "the init local {owner} holds the value of its slot's expression"
                        );
                        let recipe = plan.slots().iter().find(|known| known.id == *slot).and_then(|known| known.recipe);
                        self.init_slot_owners.push((slot.clone(), owner.clone(), recipe, ty.clone()));
                    }
                }
                // An initializer's temporaries live to the end of that
                // initializer, like those of any statement: the plan releases
                // them newest first right after its own store, before the
                // next initializer runs, unless the binding keeps its owners
                // to the function's end.
                if !self.init_keeps_owners() {
                    self.init_owners.truncate(floor);
                    let releases = self.init_plan.map(|plan| plan.releases()).unwrap_or_default();
                    for slot in releases {
                        if let Some((owner, recipe, ty)) = self.init_slot_owner(slot) {
                            self.emit_typed_release(&owner, recipe, &ty);
                        }
                    }
                }
            }
            // Release the kept owners, as the plan orders them: newest first
            // across the module. A local an untaken conditional path left
            // zero drops nothing.
            self.init_plan = None;
            self.init_owners.clear();
            let releases = self.action.map(|plan| plan.module_releases(&module_name)).unwrap_or_default();
            for slot in releases {
                if let Some((owner, recipe, ty)) = self.init_slot_owner(slot) {
                    self.emit_typed_release(&owner, recipe, &ty);
                }
            }
            self.push("}");
            self.push("");
        }
    }

    /// True when the initializer just emitted keeps its owners until the end
    /// of the init function, as its plan decides: a global that stores view
    /// storage or may keep a lend of what the owners hold (a view, a pointer
    /// or a handle), an unknown global, and every initializer of a program
    /// whose own code handles a pointer to view or pointer storage. Every
    /// other initializer releases its owners right after its own store.
    fn init_keeps_owners(&self) -> bool {
        self.planned_only(self.init_plan.map(|plan| plan.keeps_owners))
    }

    /// The init local holding the owned slot `slot`, with the recipe the
    /// plan releases the slot with and the local's type.
    fn init_slot_owner(&self, slot: &clc_front::backend::ir::SlotId) -> Option<(String, clc_front::backend::ir::RecipeId, Ty)> {
        self.init_slot_owners
            .iter()
            .find(|(known, _, _, _)| known == slot)
            .and_then(|(_, owner, recipe, ty)| Some((owner.clone(), (*recipe)?, ty.clone())))
    }

    /// Registers an init local whose owned value the release pass frees,
    /// with the expression whose value it holds.
    fn register_init_owner(&mut self, name: String, ty: Ty) {
        let occurrence = self.init_local_occurrences.get(&name).copied().flatten();
        self.init_owners.push((name, occurrence, ty));
    }

    /// Notes the init local and the position, spelled `.field` and `[index]`
    /// (`[?]` for a run-time index), a move-out statement empties.
    fn note_init_move_out(&mut self, statement: &str, local: &str, path: String) {
        self.init_move_outs.insert(statement.to_owned(), (local.to_owned(), path.clone()));
    }

    /// Writes a move-out statement that empties a read position after the
    /// initializer's store, where the plan empties it.
    fn push_init_move_out(&mut self, move_out: &str) {
        // The statement empties a position of an owned slot the plan clears
        // or keeps for the binding's view.
        let planned = self.init_move_outs.get(move_out).cloned().and_then(|(local, path)| {
            let plan = self.init_plan?;
            let position = self.init_owners.iter().position(|(owner, _, _)| *owner == local);
            let slot = position
                .and_then(|position| position.checked_sub(self.init_slot_base))
                .and_then(|index| plan.registered().get(index));
            Some(slot.is_some_and(|slot| {
                plan.clears().iter().chain(plan.kept()).any(|clear| clear.slot == *slot && clear.path == path)
            }))
        });
        if !self.planned_only(planned) {
            return;
        }
        self.push(&format!("    {move_out};"));
    }

    /// The constant projection steps from a literal root to a stored value.
    ///
    /// A run-time index or a root that is already a call or a bound local has
    /// no constant path; the caller then keeps the previous whole-retention
    /// behavior. The steps are outermost-first, matching the source spelling.
    fn init_projection_steps(value: &Value) -> Option<Vec<InitStep>> {
        let mut steps = Vec::new();
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, name } => {
                    steps.push(InitStep::Field(name.clone()));
                    cursor = base;
                }
                ValueKind::Index { base, index } => {
                    let ValueKind::Int(position) = index.kind else {
                        return None;
                    };
                    steps.push(InitStep::Index(usize::try_from(position).ok()?));
                    cursor = base;
                }
                _ => break,
            }
        }
        if !matches!(cursor.kind, ValueKind::StructLit { .. }) {
            return None;
        }
        steps.reverse();
        Some(steps)
    }

    /// The selection for a global view initializer.
    ///
    /// Only a literal root with at least one constant step can identify which
    /// backing is stored; anything else retains every backing.
    fn view_select(value: &Value) -> ViewSelect {
        match Self::init_projection_steps(value) {
            Some(steps) if !steps.is_empty() => ViewSelect::Path(steps),
            _ => ViewSelect::Whole,
        }
    }

    /// Writes one global's initializer assignment.
    ///
    /// A fixed array has no C assignment form, so its covered initializer
    /// forms fill the target element-wise; every other value takes one
    /// assignment after its guards. A fixed-array call result has no
    /// expression form either, so the initializer binds each one into an init
    /// local before either path uses it.
    pub(super) fn emit_global_init(&mut self, module_name: &str, name: &str, value: &'a Expr) {
        self.emit_line_directive(value.span);
        let target = self.global_symbol(module_name, name);
        let global = self
            .globals
            .values()
            .find(|global| global.module == module_name && global.name == name);
        let declared_ty = global.map(|global| global.ty.clone());
        let volatile = global.is_some_and(|global| global.volatile);
        // A view destination keeps the storage it points into for the
        // program's lifetime, so the plan retains this initializer's owned
        // values rather than releasing them; every other destination copies
        // its bytes.
        self.init_retain_owners = self.planned_only(self.init_plan.map(|plan| plan.retains));
        self.init_global_literals.clear();
        self.init_call_locals.clear();
        self.init_select = ViewSelect::Whole;
        let mut lowered = match self.modules.module(module_name) {
            Some(module) => self.lower_global(module, value),
            None => Value {
                ty: self.expr_type(value).unwrap_or_else(Ty::unknown),
                occurrence: None,
                kind: ValueKind::Aggregate,
            },
        };
        // A global is a file-scope object, so the place keeps its declared type.
        if lowered.ty.is_unknown() {
            if let Some(ty) = self.expr_type(value) {
                lowered.ty = ty;
            }
        }
        // A null initializer carries no type of its own, so the declared global
        // type supplies the empty state; a view needs its zero view.
        if matches!(lowered.kind, ValueKind::Null) {
            if let Some(declared) = &declared_ty {
                lowered.ty = declared.clone();
            }
        }
        // A call result and the other un-covered array forms keep the single
        // assignment; a value outside the fill forms still cannot spell a
        // fixed-array call result, so each one is bound into an init local
        // before the render.
        if let Some(declared) = &declared_ty {
            if self.emit_constant_array_template(&target, declared, &lowered, volatile) {
                return;
            }
            if declared.is_fixed_array() && fills_element_wise(&lowered) {
                self.emit_global_array_fill(&target, declared, &lowered);
                return;
            }
        }
        // One left-to-right walk binds every fixed-array call, stores every
        // impure operand at its position, and emits each guard where the
        // operand it checks is evaluated, so evaluation order and per-branch
        // laziness match the function path.
        self.init_select = Self::view_select(&lowered);
        let lowered = self.materialize_init_value(&lowered, None);
        self.init_select = ViewSelect::Whole;
        // A view destination retains the storage its view points into, but a
        // member projection of a fresh owned root reads only one position: the
        // root binds into an init local the release pass empties, so its other
        // fields free at the initializer's end, and the read member is emptied
        // right after the store — the view keeps the member's storage for the
        // program's lifetime while nothing frees it.
        let (lowered, member_move_out) = self.retain_view_member_root(&lowered, true, None);
        // A view destination takes an owned `String` value through the view
        // constructor, exactly as the function path's store does; without the
        // wrapper the handle cannot assign to the view.
        let declared_view = declared_ty
            .as_ref()
            .filter(|declared| matches!(declared.kind, TyKind::Str | TyKind::StaticStr));
        // A nullable owned source at a view destination needs the null guard:
        // the view constructor would dereference a null handle. The guard
        // reads its source twice, so a source whose read is not a place — a
        // call result or a conditional over one — binds into an init local
        // first and the guard reads the local; the view destination retains
        // the bound storage exactly as it retains one written directly.
        let lowered = match declared_view {
            Some(declared) => self.bind_guarded_view_source(&lowered, declared),
            None => lowered,
        };
        let rendered = match declared_view {
            // A conditional at a view destination keeps each arm's own
            // nullness: the owned arm widens to the view and the null arm
            // carries the destination's zero view. Wrapping the whole
            // conditional would construct a view over whichever arm ran —
            // including the null one, which dereferences the null handle.
            Some(declared) if matches!(lowered.kind, ValueKind::Conditional { .. }) => {
                self.conditional_arm(&lowered, declared)
            }
            Some(declared)
                if matches!(
                    &self.substitute(&lowered.ty).kind,
                    TyKind::Handle(handle) if handle == "String"
                ) =>
            {
                // A possibly-null handle keeps its nullness through the
                // widening: the guard selects the destination's zero view for
                // a null handle instead of dereferencing it.
                self.guarded_view_widening(&lowered, &self.resolved_value_ty(&lowered), declared)
                    .unwrap_or_else(|| format!("cl_string_view({})", self.value(&lowered)))
            }
            // A non-view destination still spells the member conversions a
            // function-path store does: a text view's pointer member at a
            // raw destination takes the sanctioned cast, and a byte pointer
            // at a `cstring` destination takes its own. Every other render
            // is unchanged.
            _ => match declared_ty.as_ref() {
                Some(declared)
                    if self.raw_text_view_pointer(&lowered, declared)
                        || (matches!(declared.kind, TyKind::CString)
                            && matches!(
                                self.resolved_value_ty(&lowered).kind,
                                TyKind::Raw(_)
                            )) =>
                {
                    self.store_text(&lowered, declared)
                }
                _ => self.value(&lowered),
            },
        };
        self.push(&format!("    {target} = {rendered};"));
        for move_out in &member_move_out {
            self.push_init_move_out(move_out);
        }
    }

    /// Binds the fresh owned roots a retained view projection reads.
    ///
    /// A view destination keeps the storage its view points into, so an
    /// initializer's owned results are otherwise left inline and retained
    /// whole. A member projection reads one position of a fresh root, though:
    /// binding the root registers it with the release pass, so its remaining
    /// fields free at the initializer's end, and the read member empties right
    /// after the store so the release leaves the view's storage alone. A
    /// conditional reads one arm, so each arm's root binds under its own
    /// branch guard. Returns the rebound value and the move-out statements to
    /// emit after the store.
    fn retain_view_member_root(
        &mut self,
        value: &Value,
        move_out: bool,
        guard: Option<&str>,
    ) -> (Value, Vec<String>) {
        if !self.init_retain_owners || self.init_skip_owner_binding {
            return (value.clone(), Vec::new());
        }
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.retain_conditional_projection_roots(value, guard, move_out);
        }
        // A containing literal whose field is a store-needing inner literal
        // must keep its other field initializers. Materialize the literal with
        // the store form first, so every field evaluates in source order, then
        // resolve the read member through the resulting init local.
        let prepared = self.materialize_containing_literal(value, guard);
        let value = prepared.as_ref().unwrap_or(value);
        let (value, move_out) = self.retain_fresh_projection_root(value, move_out, guard);
        (value, move_out.into_iter().collect())
    }

    /// Materializes the containing struct literal of a projection chain when
    /// one of its fields is a store-needing inner literal local.
    ///
    /// Resolving the projection straight to the inner local would drop the
    /// containing literal's other field initializers, including their effects;
    /// the store form evaluates every field at its own position and leaves the
    /// read member reachable through the resulting local.
    fn materialize_containing_literal(
        &mut self,
        value: &Value,
        guard: Option<&str>,
    ) -> Option<Value> {
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => cursor = base,
                _ => break,
            }
        }
        let ValueKind::StructLit { fields, .. } = &cursor.kind else {
            return None;
        };
        let has_inner_literal = fields.iter().any(|(_, field)| {
            matches!(
                &field.kind,
                ValueKind::Place(Place {
                    base: PlaceBase::Local(name),
                    ..
                }) if self.init_literal_locals.contains(name)
            )
        });
        if !has_inner_literal {
            return None;
        }
        let stored = self.materialize_init_literal(cursor, guard, Self::view_select(value));
        Some(Self::rebind_projection_root(value, stored))
    }

    /// The fresh owning root of a projection chain, with the chain's accessors.
    ///
    /// The chain walks down through members and constant-index elements to a
    /// call or closure result; the accessors read outermost-first, so they
    /// spell the read position over the root's place. `None` when the chain
    /// has no step, names no fresh call root, owns nothing to release, or ends
    /// in a fixed array the C cannot assign through.
    fn fresh_projection_chain<'v>(
        &self,
        value: &'v Value,
    ) -> Option<(&'v Value, Vec<ProjectionAccessor>)> {
        let mut accessors: Vec<ProjectionAccessor> = Vec::new();
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, name } => {
                    accessors.push(ProjectionAccessor::Member(name.clone()));
                    cursor = base;
                }
                ValueKind::Index { base, index } => {
                    // A constant index keeps the source spelling `[0]`; a
                    // `usize` literal would render its `u` suffix. A run-time
                    // index keeps the exact IR value the source evaluated, so
                    // the read and the move-out share one evaluation.
                    let index_value = match &index.kind {
                        ValueKind::Int(position) => {
                            Value::new(Ty::i32_ty(), ValueKind::Int(*position))
                        }
                        _ => (**index).clone(),
                    };
                    accessors.push(ProjectionAccessor::Index(index_value));
                    cursor = base;
                }
                _ => break,
            }
        }

        // A literal whose field is a store-needing inner literal keeps that
        // field as an init-local place. Resolve the first accessor through the
        // literal's fields so a nested projection roots at the inner local.
        if let ValueKind::StructLit { fields, .. } = &cursor.kind {
            if let Some(ProjectionAccessor::Member(field)) = accessors.last() {
                if let Some((_, field_value)) = fields.iter().find(|(name, _)| name == field) {
                    if let ValueKind::Place(Place {
                        base: PlaceBase::Local(name),
                        ..
                    }) = &field_value.kind
                    {
                        if self.init_literal_locals.contains(name) {
                            cursor = field_value;
                            accessors.pop();
                        }
                    }
                }
            }
        }
        let literal_root = matches!(
            &cursor.kind,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_literal_locals.contains(name)
        );
        let call_root = matches!(
            &cursor.kind,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_call_locals.contains(name)
        );
        if accessors.is_empty()
            || !(matches!(
                cursor.kind,
                ValueKind::Call { .. }
                    | ValueKind::ClosureCall { .. }
                    | ValueKind::StructLit { .. }
            ) || literal_root
                || call_root)
            || !self.init_takes_over(cursor)
            // The read position itself need not own storage: a view position
            // reads storage the root never owned, so the root still binds for
            // its remaining fields and the view position empties like the
            // owning ones.
            || value.ty.is_fixed_array()
        {
            return None;
        }
        accessors.reverse();
        Some((cursor, accessors))
    }

    /// Renders a projection chain over a bound root.
    ///
    /// A run-time index renders the same IR value the read uses, so the
    /// move-out cannot evaluate the index a second time.
    fn accessors_text(&self, accessors: &[ProjectionAccessor]) -> String {
        accessors
            .iter()
            .map(|accessor| match accessor {
                ProjectionAccessor::Member(name) => format!(".{}", super::member_c_name(name)),
                ProjectionAccessor::Index(index) => format!("[{}]", self.value(index)),
            })
            .collect()
    }

    /// Binds a fresh owning root under a projection chain and empties the read
    /// position after the store.
    ///
    /// A value with no projection step and a chain step that names no constant
    /// position keep their inline form: the first is the destination's own
    /// value, and the second has no position the move-out could empty ahead of
    /// the release.
    fn retain_fresh_projection_root(
        &mut self,
        value: &Value,
        move_out: bool,
        guard: Option<&str>,
    ) -> (Value, Option<String>) {
        let Some((root, accessors)) = self.fresh_projection_chain(value) else {
            return (value.clone(), None);
        };
        let local_root = match &root.kind {
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_literal_locals.contains(name) || self.init_call_locals.contains(name) => {
                Some(name.clone())
            }
            _ => None,
        };
        let (local, root_read) = if let Some(name) = local_root {
            // The literal already fills an init local of its own. Register
            // only the resolved root: a containing literal materialized by the
            // walk has already moved its inner fields into this root, while a
            // sibling literal whose member widened into a view stored elsewhere
            // must stay retained or the view backing is freed.
            if !self.init_owners.iter().any(|(owner, _, _)| owner == &name) {
                self.register_init_owner(name.clone(), root.ty.clone());
            }
            (name, root.clone())
        } else {
            let zero = self.empty_state(&root.ty);
            // The root's fields free at the initializer's end: the release
            // registration must see the local even under a retaining
            // destination.
            let retaining = std::mem::replace(&mut self.init_retain_owners, false);
            let (local, root_read) = self.materialize_init_local(root, guard, &zero);
            self.init_retain_owners = retaining;
            (local, root_read)
        };
        let read = self.rebuild_read_path(root_read, &accessors, &value.ty);
        let empty = match zero_view_helper(&value.ty) {
            // A struct-typed view position spells its empty state with the
            // zero view helper, exactly as a store into it would.
            Some(helper) => format!("{helper}()"),
            None => self.empty_state(&value.ty),
        };
        let move_out = move_out.then(|| format!("{local}{} = {empty}", self.accessors_text(&accessors)));
        if let Some(statement) = &move_out {
            self.note_init_move_out(statement, &local, Self::accessors_spelling(&accessors));
        }
        (read, move_out)
    }

    /// The IR spelling of a projection chain: `.field` per member, `[n]` per
    /// constant index and `[?]` per run-time one.
    fn accessors_spelling(accessors: &[ProjectionAccessor]) -> String {
        accessors
            .iter()
            .map(|accessor| match accessor {
                ProjectionAccessor::Member(name) => format!(".{name}"),
                ProjectionAccessor::Index(index) => match index.kind {
                    ValueKind::Int(position) => format!("[{position}]"),
                    _ => "[?]".to_owned(),
                },
            })
            .collect()
    }

    /// Binds each fresh projection root a conditional's arms read.
    ///
    /// Each arm is evaluated only when it is selected, so its root binds under
    /// the arm's own guard: the arm's call runs exactly once on its path, the
    /// root registers with the release pass, and the read position empties
    /// after the store so the retained view keeps the storage while the root's
    /// other fields free. The condition stores once, so both guards read the
    /// same decision, and an arm with no fresh projection keeps its form.
    fn retain_conditional_projection_roots(
        &mut self,
        value: &Value,
        outer_guard: Option<&str>,
        move_out: bool,
    ) -> (Value, Vec<String>) {
        let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        else {
            return (value.clone(), Vec::new());
        };
        if self.fresh_projection_chain(then_value).is_none()
            && self.fresh_projection_chain(else_value).is_none()
        {
            return (value.clone(), Vec::new());
        }
        // The arm roots bind before the store and the store re-reads the
        // condition. A condition that is a place or a fresh expression can be
        // changed by an arm's call, so store it once and let the guards and the
        // store all read the same local. A condition the walk already stored is
        // reused as is.
        let (condition, then_guard, else_guard) = match stored_init_read_name(condition) {
            Some(name) => ((**condition).clone(), name.clone(), format!("!{name}")),
            None => {
                let zero = self.empty_state(&condition.ty);
                let (name, read) = self.materialize_init_local(condition, outer_guard, &zero);
                (read, name.clone(), format!("!{name}"))
            }
        };
        let (then_guard, else_guard) = match outer_guard {
            Some(enclosing) => (
                format!("{enclosing} && {then_guard}"),
                format!("{enclosing} && {else_guard}"),
            ),
            None => (then_guard, else_guard),
        };
        let mut move_outs = Vec::new();
        let then_value = self.retain_guarded_projection_root(
            then_value,
            &then_guard,
            &mut move_outs,
            move_out,
        );
        let else_value = self.retain_guarded_projection_root(
            else_value,
            &else_guard,
            &mut move_outs,
            move_out,
        );
        (
            rebuilt(
                value,
                ValueKind::Conditional {
                    condition: Box::new(condition),
                    then_value: Box::new(then_value),
                    else_value: Box::new(else_value),
                },
            ),
            move_outs,
        )
    }

    /// Binds one conditional arm's fresh projection root under the arm's guard.
    ///
    /// The arm's root call runs only when the guard holds; the read then
    /// follows the root's bound place. An arm with no fresh projection chain
    /// keeps its value.
    fn retain_guarded_projection_root(
        &mut self,
        arm: &Value,
        guard: &str,
        move_outs: &mut Vec<String>,
        move_out: bool,
    ) -> Value {
        // A nested conditional has no single projection chain of its own. Its
        // arms still need retention under the composed outer guard.
        if matches!(arm.kind, ValueKind::Conditional { .. }) {
            let (value, mut nested) =
                self.retain_conditional_projection_roots(arm, Some(guard), move_out);
            move_outs.append(&mut nested);
            return value;
        }
        let Some((root, accessors)) = self.fresh_projection_chain(arm) else {
            return arm.clone();
        };
        let zero = self.empty_state(&root.ty);
        // The root's fields free at the initializer's end: the release
        // registration must see the local even under a retaining destination.
        let retaining = std::mem::replace(&mut self.init_retain_owners, false);
        let (local, root_read) = self.materialize_init_local(root, Some(guard), &zero);
        self.init_retain_owners = retaining;
        let read = self.rebuild_read_path(root_read, &accessors, &arm.ty);
        let empty = match zero_view_helper(&arm.ty) {
            Some(helper) => format!("{helper}()"),
            None => self.empty_state(&arm.ty),
        };
        if move_out {
            // The arm's root call and its read ran only under this guard, so
            // the move-out must run there too: an untaken arm still holds the
            // zero state, and indexing that zero array with the source's
            // run-time index would write out of bounds. An unselected element
            // keeps every root whole so the release pass frees it.
            let statement = format!(
                "if ({guard}) {{ {local}{} = {empty}; }}",
                self.accessors_text(&accessors)
            );
            self.note_init_move_out(&statement, &local, Self::accessors_spelling(&accessors));
            move_outs.push(statement);
        }
        read
    }

    /// Binds every fresh member root a retained view array reads.
    ///
    /// A view array stores one view per element, so each element that projects
    /// a member out of a fresh owning call binds its root and empties the read
    /// position after the fills; the roots' remaining fields then free at the
    /// initializer's end. Returns the rewritten array and the move-out
    /// statements to emit after the element stores.
    fn retain_view_array_roots(&mut self, value: &Value) -> (Value, Vec<String>) {
        if !self.init_retain_owners || self.init_skip_owner_binding {
            return (value.clone(), Vec::new());
        }
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return (value.clone(), Vec::new());
        };
        let mut move_outs = Vec::new();
        let elements = elements
            .iter()
            .map(|element| {
                let (element, move_out) = self.retain_fresh_projection_root(element, true, None);
                move_outs.extend(move_out);
                element
            })
            .collect();
        let fill = fill.as_ref().map(|fill| {
            let (fill, move_out) = self.retain_fresh_projection_root(fill, true, None);
            move_outs.extend(move_out);
            Box::new(fill)
        });
        (
            rebuilt(value, ValueKind::ArrayLit { elements, fill }),
            move_outs,
        )
    }

    /// Rebuilds a projection chain over a rebound root.
    ///
    /// The chain's own members and indexes stay, so the read reaches the same
    /// position the source expression named, but it now reads through the
    /// bound owner.
    fn rebind_projection_root(value: &Value, root: Value) -> Value {
        match &value.kind {
            ValueKind::Member { base, name } => rebuilt(
                value,
                ValueKind::Member {
                    base: Box::new(Self::rebind_projection_root(base, root)),
                    name: name.clone(),
                },
            ),
            ValueKind::Index { base, index } => rebuilt(
                value,
                ValueKind::Index {
                    base: Box::new(Self::rebind_projection_root(base, root)),
                    index: index.clone(),
                },
            ),
            _ => root,
        }
    }

    /// Rebuilds a projection read from a root and its accessor steps.
    ///
    /// The resolved chain may have dropped a step after a struct literal was
    /// replaced by one of its init-local fields, so the original spelling
    /// cannot simply be rebound at the root. Each step keeps the declared type
    /// for an intermediate projection and the final read type for the last.
    fn rebuild_read_path(
        &self,
        mut read: Value,
        accessors: &[ProjectionAccessor],
        final_ty: &Ty,
    ) -> Value {
        for (index, accessor) in accessors.iter().enumerate() {
            let last = index + 1 == accessors.len();
            match accessor {
                ProjectionAccessor::Member(field) => {
                    let ty = if last {
                        final_ty.clone()
                    } else {
                        self.types
                            .instance_field(&read.ty, field)
                            .unwrap_or_else(Ty::unknown)
                    };
                    read = Value::new(
                        ty,
                        ValueKind::Member {
                            base: Box::new(read),
                            name: field.clone(),
                        },
                    );
                }
                ProjectionAccessor::Index(index_value) => {
                    let ty = if last {
                        final_ty.clone()
                    } else {
                        read.ty.iterated_element()
                    };
                    read = Value::new(
                        ty,
                        ValueKind::Index {
                            base: Box::new(read),
                            // The index value is shared with the move-out, so
                            // a run-time index is evaluated exactly once.
                            index: Box::new(index_value.clone()),
                        },
                    );
                }
            }
        }
        read
    }

    /// Emits a module-level constant scalar array as one read-only template
    /// plus a copy, when the shape is eligible.
    ///
    /// The target remains the writable global; the copy runs at the same init
    /// position as the stores it replaces, so the init order and any later
    /// mutation are unchanged. Every other shape returns false and keeps the
    /// existing fill path.
    fn emit_constant_array_template(
        &mut self,
        target: &str,
        ty: &Ty,
        value: &Value,
        volatile: bool,
    ) -> bool {
        let Some(name) =
            self.emit_constant_array_template_data(ty, value, volatile, &BTreeSet::new())
        else {
            return false;
        };
        self.push(&format!("    memcpy({target}, {name}, sizeof({target}));"));
        true
    }

    /// Emits the read-only data for an eligible constant scalar array and
    /// returns its C name.
    ///
    /// The shape is deliberately narrow: one fixed extent, a 2- or 4-byte
    /// scalar leaf, a complete explicit list of guard-free constant values,
    /// at least 16 elements and 64 bytes, and a non-volatile binding on a
    /// non-freestanding profile. A 1-byte leaf keeps the stores because the
    /// measured template costs more instructions than GCC's packed byte
    /// stores. The declaration is a block-scope `static const`, so the same
    /// helper serves a module initializer and a function-local table; the
    /// caller copies the bytes into the writable destination.
    ///
    /// `local_taken` names the C spellings of the current function's locals
    /// and parameters. A function-local template shares their scope, so its
    /// name must also avoid them; the module path passes an empty set because
    /// no user local is in scope in an init function.
    ///
    /// Every other shape returns `None` and keeps the existing store path.
    pub(super) fn emit_constant_array_template_data(
        &mut self,
        ty: &Ty,
        value: &Value,
        volatile: bool,
        local_taken: &BTreeSet<String>,
    ) -> Option<String> {
        if volatile || matches!(self.profile, Profile::Freestanding) {
            return None;
        }
        let TyKind::Array { element, extents } = &ty.kind else {
            return None;
        };
        if extents.len() != 1 {
            return None;
        }
        let extent = extents[0]?;
        if extent < 16 {
            return None;
        }
        let element_ty = element.as_ref();
        if !matches!(
            element_ty.kind,
            TyKind::Scalar(
                ScalarType::I16
                    | ScalarType::I32
                    | ScalarType::U16
                    | ScalarType::U32
                    | ScalarType::Usize
                    | ScalarType::Isize
            )
        ) {
            return None;
        }
        let element_size = self.types.size_of(element_ty)?;
        let bytes = extent.checked_mul(element_size)?;
        if bytes < 64 {
            return None;
        }
        let ValueKind::ArrayLit {
            elements,
            fill: None,
        } = &value.kind
        else {
            return None;
        };
        if elements.len() != extent {
            return None;
        }
        if !elements.iter().all(|element| {
            guard_free_constant(element) && super::expr::constant_integer(element).is_some()
        }) {
            return None;
        }
        // A user `ffi` declaration is a literal C symbol, and a block-scope
        // template with the same spelling would shadow it inside a function.
        // Advance the counter until the reserved prefix is free.
        let mut name = format!("__cl_ctmpl_{}", self.init_templates);
        while self.is_taken_symbol(&name) || local_taken.contains(&name) {
            self.init_templates += 1;
            name = format!("__cl_ctmpl_{}", self.init_templates);
        }
        self.init_templates += 1;
        let array_ty = Ty::array(element.as_ref().clone(), vec![Some(extent)]);
        let declaration = declarator(&array_ty, &name, self.types);
        let values: Vec<String> = elements
            .iter()
            .map(|element| self.store_text(element, element_ty))
            .collect();
        self.push(&format!("    static const {declaration} = {{"));
        for row in values.chunks(8) {
            self.push(&format!("        {},", row.join(", ")));
        }
        self.push("    };");
        Some(name)
    }

    /// Fills a fixed-array global element-wise.
    ///
    /// An array value has no C assignment form, so the init function writes
    /// one element per statement, in declaration order. A nested array
    /// recurses one extent per level; a literal's fill covers the elements its
    /// list omits, and an omitted trailing element keeps the zero state the
    /// global declaration starts from. A place value is copied element-wise
    /// from its rendered base, and a conditional value reads its chosen arm
    /// per element from a condition the preparation stored exactly once.
    fn emit_global_array_fill(&mut self, target: &str, ty: &Ty, value: &Value) {
        // A view array of fresh members retains each member while its root's
        // remaining fields release: a projection over a fresh owning root
        // binds that root first, and every element's root binds into an init
        // local, with the read positions emptied after the fills.
        // Prepare the value first: every condition and run-time index becomes
        // an init local before retention records a move-out. Retaining first
        // would copy the raw index expression into the move-out and evaluate it
        // a second time there.
        let prepared = self.prepare_fill_value(value, None);
        let prepared = self.retain_view_array_fill_root(&prepared);
        let (prepared, move_outs) = self.retain_view_array_roots(&prepared);
        // The preparation emitted the fill operand guards at its source
        // position. The element stores must not repeat them once per element;
        // the flag is restored so a later statement fill still guards itself.
        let saved_fill_guards = self.init_fill_guards_emitted;
        self.init_fill_guards_emitted = true;
        self.emit_filled_array(target, ty, &prepared);
        self.init_fill_guards_emitted = saved_fill_guards;
        for move_out in move_outs {
            self.push_init_move_out(&move_out);
        }
    }

    /// Binds the fresh root under a retained fixed-array view fill.
    ///
    /// A fixed-array view destination keeps every element's storage, but the
    /// elements of a member projection read the root's own field: the root
    /// binds with its release registered, so its remaining owning fields free
    /// at the initializer's end while the element views keep reading what they
    /// name. Only a position whose elements own nothing binds this way — an
    /// owning element would be freed while the destination still reads it —
    /// and a value that is not a projection over a fresh owning call keeps its
    /// form.
    fn retain_view_array_fill_root(&mut self, value: &Value) -> Value {
        if !self.init_retain_owners {
            return value.clone();
        }
        let mut cursor = value;
        loop {
            match &cursor.kind {
                ValueKind::Member { base, .. } => cursor = base,
                ValueKind::Index { base, index } => {
                    if !matches!(index.kind, ValueKind::Int(_)) {
                        return value.clone();
                    }
                    cursor = base;
                }
                _ => break,
            }
        }
        // The preparation pass may already have bound the root call into an
        // init local. The retention must register that local; reading it as a
        // place and binding it again is impossible (C cannot assign an array),
        // and skipping it would free no residual owning fields.
        let prepared_root = match &cursor.kind {
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                ..
            }) if self.init_call_locals.contains(name) => Some(name.clone()),
            _ => None,
        };
        if prepared_root.is_none()
            && !matches!(cursor.kind, ValueKind::Call { .. } | ValueKind::ClosureCall { .. })
        {
            return value.clone();
        }
        if !self.init_takes_over(cursor) {
            return value.clone();
        }
        if let Some(name) = prepared_root {
            if !self.init_owners.iter().any(|(owner, _, _)| owner == &name) {
                self.register_init_owner(name, cursor.ty.clone());
            }
            return value.clone();
        }
        let zero = self.empty_state(&cursor.ty);
        let retaining = std::mem::replace(&mut self.init_retain_owners, false);
        let (_, root) = self.materialize_init_local(cursor, None, &zero);
        self.init_retain_owners = retaining;
        Self::rebind_projection_root(value, root)
    }

    /// Writes the prepared element stores of a filled array.
    fn emit_filled_array(&mut self, target: &str, ty: &Ty, value: &Value) {
        let TyKind::Array { element, extents } = &ty.kind else {
            return;
        };
        let Some(Some(extent)) = extents.first() else {
            return;
        };
        let row_ty = if extents.len() > 1 {
            Ty::array((**element).clone(), extents[1..].to_vec())
        } else {
            (**element).clone()
        };
        for index in 0..*extent {
            let sub_target = format!("{target}[{index}]");
            let Some(element_value) = fill_element_value(value, index, &row_ty) else {
                continue;
            };
            if row_ty.is_fixed_array() {
                self.emit_filled_array(&sub_target, &row_ty, &element_value);
                continue;
            }
            if !self.init_fill_guards_emitted {
                self.emit_guards(&element_value);
            }
            let text = self.store_text(&element_value, &row_ty);
            self.push(&format!("    {sub_target} = {text};"));
        }
    }

    /// Prepares a fill value so no sub-expression runs more than once.
    ///
    /// The materializing walk runs first, in source order: a call that needs a
    /// place is bound, an impure operand stores, and a lazily evaluated
    /// position keeps its stores under its own guard. Then a conditional's
    /// condition runs exactly once, before the element stores, and a nested
    /// condition or run-time index runs only when its enclosing arm is chosen,
    /// so the prepared value reads an init local per stored operand and each
    /// local's assignment carries its enclosing guard. Every other form is
    /// safe to render per element.
    fn prepare_fill_value(&mut self, value: &Value, guard: Option<&str>) -> Value {
        // The literals this fill binds element by element walk their elements
        // in source order with the bindings at their own positions.
        let outer = std::mem::take(&mut self.init_fill_rows);
        collect_fill_rows(value, &mut self.init_fill_rows);
        let walked = self.materialize_init_value(value, guard);
        self.init_fill_rows = outer;
        self.prepare_walked_fill_value(&walked, guard)
    }

    /// Applies the fill discipline to a value the walk already prepared.
    ///
    /// The walk owns the binds and the single-evaluation stores, so this pass
    /// only adds what the element stores need from an already-walked value:
    /// a conditional's condition stored once for all element reads, and a
    /// call bound into a place so no element re-evaluates it. A traversal
    /// that would re-run the walk would emit its guards a second time.
    fn prepare_walked_fill_value(&mut self, value: &Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                // The walk left the condition alone unless an arm needed it;
                // when it did store the condition, that read is the branch
                // guard, so the element stores and the arms share one
                // evaluation.
                let (local_name, local) = match stored_init_read_name(condition) {
                    Some(name) => (name, (**condition).clone()),
                    None => {
                        let zero = self.empty_state(&condition.ty);
                        self.materialize_init_local(condition, guard, &zero)
                    }
                };
                let then_guard = match guard {
                    Some(enclosing) => format!("{enclosing} && {local_name}"),
                    None => local_name.clone(),
                };
                let else_guard = match guard {
                    Some(enclosing) => format!("{enclosing} && !{local_name}"),
                    None => format!("!{local_name}"),
                };
                let then_value = self.prepare_walked_fill_value(then_value, Some(&then_guard));
                let else_value = self.prepare_walked_fill_value(else_value, Some(&else_guard));
                rebuilt(
                    value,
                    ValueKind::Conditional {
                        condition: Box::new(local),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let base = self.prepare_walked_fill_value(base, guard);
                // The walk stored an impure index; a form it left in place is
                // safe to read per element, so it keeps its spelling.
                let index = if init_operand_is_pure(index) {
                    (**index).clone()
                } else {
                    let (_, local) = self.materialize_init_local(index, guard, "0");
                    local
                };
                rebuilt(
                    value,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => rebuilt(
                value,
                ValueKind::Member {
                    base: Box::new(self.prepare_walked_fill_value(base, guard)),
                    name: name.clone(),
                },
            ),
            // A call has no place form, so the fill binds it into an init
            // local: a fixed-array result writes through the local as its
            // hidden destination, and any other result assigns into it.
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {
                let value = self.prepare_call_arguments(value, guard);
                let zero = self.empty_state(&value.ty);
                let (_, local) = self.materialize_init_local(&value, guard, &zero);
                local
            }
            // An element of a literal is read once per element store, so a
            // condition or run-time index inside it is prepared under the same
            // guard the stores carry; a nested row recurses.
            ValueKind::ArrayLit { elements, fill } => rebuilt(
                value,
                ValueKind::ArrayLit {
                    elements: elements
                        .iter()
                        .map(|element| self.prepare_walked_fill_value(element, guard))
                        .collect(),
                    fill: fill
                        .as_deref()
                        .map(|fill| Box::new(self.prepare_walked_fill_value(fill, guard))),
                },
            ),
            _ => value.clone(),
        }
    }

    /// Binds a fresh nullable owned source whose view store needs the guard.
    ///
    /// The guard reads its source twice, so a source that is not a place-rooted
    /// read — a call result or a conditional over one — binds into an init
    /// local first and the guard reads the local. The view destination retains
    /// the bound storage exactly as it retains one written directly. A
    /// place-rooted, non-nullable, or non-`String` source keeps its form.
    fn bind_guarded_view_source(&mut self, value: &Value, view: &Ty) -> Value {
        let fresh = match &value.kind {
            ValueKind::Conditional { .. } => self.conditional_arms_need_guard_binding(value),
            _ => {
                self.needs_view_guard(&self.resolved_value_ty(value), view)
                    && !self.reads_stable_storage(value)
            }
        };
        if !fresh {
            return value.clone();
        }
        let zero = self.empty_state(&value.ty);
        let (_, mut local) = self.materialize_init_local(value, None, &zero);
        // A conditional whose arm carries the nullness can hide it behind the
        // sibling arm's matching type; the bound local stands for a value that
        // can be null, so the store's guard has to fire.
        if value.selects_null() {
            local.ty.nullable = true;
        }
        local
    }

    /// The declared parameter types of a call's callee, when the emitter can
    /// name them.
    ///
    /// A user or `ffi` function keeps its declared signature; a call through a
    /// func value takes the parameter types from the value's own signature.
    /// Every other callee yields `None`, and its arguments keep their form.
    fn call_expected_types(&self, callee: &str, receiver: Option<&Value>) -> Option<Vec<Ty>> {
        if let Some(types) = self.callee_param_types(callee) {
            return Some(types);
        }
        let ty = self.callee_func_type(callee, receiver)?;
        let TyKind::Func(signature) = &ty.kind else {
            return None;
        };
        Some(signature.params.iter().map(|param| param.ty.clone()).collect())
    }

    /// True when an owned `String` argument widens to a text view formal.
    ///
    /// The callee then receives a view, not the String, so the caller still
    /// owns the storage even when the parameter is marked `take`.
    fn widens_owned_text(&self, arg: &Value, formal: &Ty) -> bool {
        matches!(&self.resolved_value_ty(arg).kind, TyKind::Handle(name) if name == "String")
            && matches!(self.substitute(formal).kind, TyKind::Str | TyKind::StaticStr)
    }

    /// True when an argument's widening at `expected` needs a bound source.
    ///
    /// The widening tests its source and selects the parameter's empty view
    /// for a null one, so an argument that reads a fresh value and can select
    /// null binds to a local that the guard reads twice. A stable source, a
    /// non-view parameter, and a source that cannot select null keep their
    /// form.
    fn nullable_view_argument_needs_binding(&self, arg: &Value, expected: &Ty) -> bool {
        is_struct_view(&self.substitute(expected))
            && arg.selects_null()
            && !self.reads_stable_storage(arg)
    }

    /// Binds an argument whose view widening needs a guard.
    ///
    /// The bound local is the argument's source, and the view destination
    /// retains it exactly as it retains one written directly: the storage the
    /// view points into lives as long as the program.
    fn bind_nullable_view_argument(&mut self, arg: &Value, guard: Option<&str>) -> Value {
        let zero = self.empty_state(&arg.ty);
        let (_, mut local) = self.materialize_init_local(arg, guard, &zero);
        // A conditional whose arm carries the nullness can hide it behind the
        // sibling arm's matching type; the bound local stands for a value that
        // can be null.
        if arg.selects_null() {
            local.ty.nullable = true;
        }
        local
    }

    /// True when a conditional's view store needs the guard on an arm that
    /// cannot spell it.
    ///
    /// The guard reads its source twice, so an arm that reads a fresh value
    /// and can select null — a call result, a field of one, or a nested
    /// conditional over either — binds with the whole conditional into an init
    /// local first. A null, stable, or non-null arm renders its own guard or
    /// its plain widening.
    fn conditional_arms_need_guard_binding(&self, value: &Value) -> bool {
        let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        else {
            return false;
        };
        self.conditional_arm_needs_guard_binding(then_value)
            || self.conditional_arm_needs_guard_binding(else_value)
    }

    /// True when one conditional arm needs the view guard but reads a fresh
    /// value.
    fn conditional_arm_needs_guard_binding(&self, value: &Value) -> bool {
        if matches!(value.kind, ValueKind::Null) || self.carries_null_shape(value) {
            return false;
        }
        if matches!(value.kind, ValueKind::Conditional { .. }) {
            return self.conditional_arms_need_guard_binding(value);
        }
        // The arm's own type is the owned handle the widening wraps, and the
        // arm can select null: the guard has to read a bound place.
        matches!(
            &self.substitute(&value.ty).kind,
            TyKind::Handle(name) if name == "String"
        ) && value.selects_null()
            && !self.reads_stable_storage(value)
    }

    /// Stores a walked value into a fresh init local and returns the local's
    /// name and its read value.
    ///
    /// The caller walks the value first, so every bind and operand store is
    /// already in source order. With a guard, the store runs only when the
    /// guard holds — a nested condition or a run-time index is evaluated only
    /// on the path that reaches it — and the local starts at `zero` so reads
    /// on the untaken path stay defined. A fixed-array call result has no C
    /// expression form, so the local is the call's hidden destination: it
    /// starts at the empty state and the call writes into it, with the call's
    /// own argument guards inside the same guard.
    fn materialize_init_local(
        &mut self,
        value: &Value,
        guard: Option<&str>,
        zero: &str,
    ) -> (String, Value) {
        let name = self.next_init_local();
        self.init_local_occurrences.insert(name.clone(), value.occurrence);
        if matches!(
            &value.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. }
        ) {
            self.init_call_locals.insert(name.clone());
        }
        if self.substitute(&value.ty).is_fixed_array()
            && matches!(
                value.kind,
                ValueKind::Call { .. } | ValueKind::ClosureCall { .. }
            )
        {
            let empty = self.empty_state(&value.ty);
            self.push(&format!(
                "    {} = {empty};",
                declarator(&value.ty, &name, self.types)
            ));
            let call = self.destination_call(value, &name);
            match guard {
                Some(enclosing) => {
                    // The walk left the guarded argument guards to this store,
                    // so they run only on the path that reaches the call.
                    self.push(&format!("    if ({enclosing}) {{"));
                    self.emit_guards(value);
                    self.push(&format!("        {call};"));
                    self.push("    }");
                }
                None => {
                    self.push(&format!("    {call};"));
                }
            }
        } else if self.substitute(&value.ty).is_fixed_array() {
            // A fixed-array value has no C assignment form: a brace list or
            // an arm-selected array cannot be assigned to the local. Declare
            // it zeroed and fill it element-wise at the value's own position,
            // so a later field's fill cannot hoist above its effects.
            let empty = self.empty_state(&value.ty);
            self.push(&format!(
                "    {} = {empty};",
                declarator(&value.ty, &name, self.types)
            ));
            let target = ArrayTarget::object(&name);
            let outer = self.bind_init_store(value);
            match guard {
                Some(enclosing) => {
                    self.push(&format!("    if ({enclosing}) {{"));
                    self.emit_fixed_array_assign_to(&target, &value.ty, value, false, false);
                    self.push("    }");
                }
                None => {
                    self.emit_fixed_array_assign_to(&target, &value.ty, value, false, false);
                }
            }
            self.init_store = outer;
        } else {
            match guard {
                Some(enclosing) => {
                    self.push(&format!(
                        "    {} = {zero};",
                        declarator(&value.ty, &name, self.types)
                    ));
                    // The operand's own guards ride the guarded assignment, so a
                    // bounds or division check runs only on the path that reaches
                    // the operand.
                    let rendered = self.guarded_value(value);
                    self.push(&format!("    if ({enclosing}) {{ {name} = {rendered}; }}"));
                }
                None => {
                    // The walk emitted the value's guards where its operands
                    // are evaluated, so the store only reads them.
                    let rendered = self.value(value);
                    self.push(&format!(
                        "    {} = {rendered};",
                        declarator(&value.ty, &name, self.types)
                    ));
                }
            }
        }
        if !self.init_retain_owners && !self.init_skip_owner_binding && self.init_takes_over(value) {
            // The local holds an owned value, so the release pass frees it at
            // the init function's end; a view destination retains it, and a
            // consumed argument's subtree records nothing.
            self.register_init_owner(name.clone(), value.ty.clone());
        }
        // The local holds the value of the expression it was bound from.
        let read = rebuilt(
            value,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name.clone()),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
        );
        (name, read)
    }

    /// Binds an owned conditional into an init local under `guard`, moving
    /// the chosen arm in.
    ///
    /// Each arm stores its value into the local on its own path and empties
    /// the init local it read, so only the local owns the chosen value
    /// (#329); a C selection would copy the arm's handle and leave both
    /// owning it.
    fn materialize_init_moved_conditional(&mut self, value: &Value, guard: &str, zero: &str) -> Value {
        let name = self.next_init_local();
        self.init_local_occurrences.insert(name.clone(), value.occurrence);
        self.push(&format!(
            "    {} = {zero};",
            declarator(&value.ty, &name, self.types)
        ));
        self.push(&format!("    if ({guard}) {{"));
        if let ValueKind::Conditional { .. } = &value.kind {
            self.emit_init_moved_arm(&name, &value.ty, value);
        }
        self.push("    }");
        if !self.init_retain_owners && !self.init_skip_owner_binding {
            self.register_init_owner(name.clone(), value.ty.clone());
        }
        rebuilt(
            value,
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                projections: Vec::new(),
                ty: value.ty.clone(),
            }),
        )
    }

    /// Moves `arm` into the init local `name`: a nested conditional on the
    /// path of each of its arms, a read of an init local by emptying it, a
    /// literal by emptying each owned field that reads one, at any depth.
    fn emit_init_moved_arm(&mut self, name: &str, ty: &Ty, arm: &Value) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            let condition_c = self.guarded_value(condition);
            self.push(&format!("        if ({condition_c}) {{"));
            self.emit_init_moved_arm(name, ty, then_value);
            self.push("        } else {");
            self.emit_init_moved_arm(name, ty, else_value);
            self.push("        }");
            return;
        }
        let arm_c = self.guarded_value(arm);
        self.push(&format!("            {name} = {arm_c};"));
        if is_init_read(arm) {
            if self.init_empties(arm) {
                self.emit_move_zero(&arm_c, ty);
            }
        } else {
            self.emit_init_moved_fields(arm);
        }
    }

    /// True when choosing an arm of `value` moves storage that must be
    /// emptied: an arm, at any depth of conditionals, reads storage or is a
    /// literal one of whose owned fields does.
    fn init_arm_moves(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.init_arm_moves(then_value) || self.init_arm_moves(else_value)
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| {
                    self.init_carries_owner(field)
                        && (is_init_read(field) || (matches!(field.kind, ValueKind::StructLit { .. }) && self.init_arm_moves(field)))
                }),
            _ => is_init_read(value),
        }
    }

    /// Empties the init locals each owned field of the literal `value` read
    /// once the literal has moved them on.
    fn emit_init_moved_fields(&mut self, value: &Value) {
        let ValueKind::StructLit { fields, .. } = &value.kind else {
            return;
        };
        for (_, field) in fields {
            let field_ty = self.substitute(&field.ty);
            if !self.init_carries_owner(field) {
                continue;
            }
            if is_init_read(field) {
                if self.init_empties(field) {
                    let field_c = self.value(field);
                    self.emit_move_zero(&field_c, &field_ty);
                }
            } else {
                self.emit_init_moved_fields(field);
            }
        }
    }

    /// Binds a struct literal whose fields need statements into an init local.
    ///
    /// A compound literal cannot carry an array member initialized from an
    /// expression, so the literal declares a local in the empty state and
    /// stores its fields in source order; the local reads where the literal
    /// stood. The walk already emitted every field operand's guards where the
    /// operand is evaluated, so this store only reads them — the body's field
    /// emitter would place the guards a second time. Under a branch guard the
    /// stores run only on the path that reaches the literal.
    fn materialize_init_literal(
        &mut self,
        value: &Value,
        guard: Option<&str>,
        select: ViewSelect,
    ) -> Value {
        let ty = value.ty.clone();
        let fields = match &value.kind {
            ValueKind::StructLit { fields, .. } => fields.clone(),
            _ => return value.clone(),
        };
        let name = self.next_init_local();
        self.init_local_occurrences.insert(name.clone(), value.occurrence);
        if !self.init_skip_owner_binding {
            self.init_literal_locals.insert(name.clone());
            self.init_global_literals.push((name.clone(), ty.clone()));
        }
        let empty = self.empty_state(&ty);
        self.push(&format!(
            "    {} = {empty};",
            declarator(&ty, &name, self.types)
        ));
        let target = Place {
            base: PlaceBase::Local(name.clone()),
            projections: Vec::new(),
            ty: ty.clone(),
        };
        let target_c = self.place(&target);
        let saved_walked_guards = self.init_walked_guards;
        let saved_fill_guards = self.init_fill_guards_emitted;
        // Under a branch guard the walk leaves operand guards to the store
        // core, which runs them inside the arm. Only the unguarded path has
        // already emitted them. The fill-guard flag follows the same rule so a
        // module struct literal's fixed-array field is guarded once, while a
        // conditional arm (never walked) still gets its own guard.
        self.init_walked_guards = guard.is_none();
        self.init_fill_guards_emitted = guard.is_none();
        let mut stored_fields = fields;
        let mut guarded_move_outs = Vec::new();
        if let Some(enclosing) = guard {
            // Retain the field roots before the store block opens. The local
            // declarations then live in the enclosing scope while the call and
            // the move-out stay under the arm guard; declaring them inside the
            // block would make the function-scope release name an undeclared
            // local.
            let (retained, mut move_outs) = self.retain_guarded_literal_fields(
                &stored_fields,
                select.clone(),
                enclosing,
            );
            stored_fields = retained;
            guarded_move_outs.append(&mut move_outs);
        }
        match guard {
            Some(enclosing) => {
                self.push(&format!("    if ({enclosing}) {{"));
                self.emit_init_literal_fields(
                    &target_c,
                    &stored_fields,
                    select,
                    guard,
                    guard.is_some(),
                );
                for move_out in guarded_move_outs {
                    self.push_init_move_out(&move_out);
                }
                self.push("    }");
            }
            None => {
                self.emit_init_literal_fields(&target_c, &stored_fields, select, guard, false)
            }
        }
        self.init_walked_guards = saved_walked_guards;
        self.init_fill_guards_emitted = saved_fill_guards;
        if !self.init_retain_owners && !self.init_skip_owner_binding && self.init_takes_over(value) {
            // The literal owns fields, so the release pass frees them at the
            // init function's end; a view destination registers the local
            // only when it moves the read member out.
            self.register_init_owner(name, ty.clone());
        }
        rebuilt(value, ValueKind::Place(target))
    }

    /// Retains the fresh roots of a literal's fields before a guarded store
    /// block opens.
    ///
    /// The guarded store path declares its root locals before the `if` and
    /// assigns them inside it. A nested literal recurses with the same field
    /// selection; a non-literal field keeps its value and is stored normally.
    fn retain_guarded_literal_fields(
        &mut self,
        fields: &[(String, Value)],
        select: ViewSelect,
        guard: &str,
    ) -> (Vec<(String, Value)>, Vec<String>) {
        let mut stored_fields = Vec::with_capacity(fields.len());
        let mut move_outs = Vec::new();
        for (field_name, field) in fields {
            let field_select = select.field(field_name);
            let field_ty = self.substitute(&field.ty);
            if field_ty.is_fixed_array() {
                let (stored, mut moves) = self.retain_view_array_field_elements(
                    field,
                    &field_ty,
                    field_select,
                    Some(guard),
                );
                stored_fields.push((field_name.clone(), stored));
                move_outs.append(&mut moves);
                continue;
            }
            if matches!(
                &field.kind,
                ValueKind::Call { .. }
                    | ValueKind::ClosureCall { .. }
                    | ValueKind::Conditional { .. }
            ) {
                // A field call or conditional before a fixed-array field must
                // run at its own position. Bind it here, before the array
                // retention below, so a later fill cannot hoist above it.
                let zero = self.empty_state(&field.ty);
                let read = if matches!(field.kind, ValueKind::Conditional { .. }) && self.init_carries_owner(field) && self.init_arm_moves(field) {
                    self.materialize_init_moved_conditional(field, guard, &zero)
                } else {
                    self.materialize_init_local(field, Some(guard), &zero).1
                };
                stored_fields.push((field_name.clone(), read));
                continue;
            }
            if let ValueKind::StructLit {
                name: inner_name,
                fields: inner,
            } = &field.kind
            {
                if self.struct_literal_needs_stores(inner_name, inner) {
                    let (stored_inner, mut moves) =
                        self.retain_guarded_literal_fields(inner, field_select, guard);
                    stored_fields.push((
                        field_name.clone(),
                        rebuilt(
                            field,
                            ValueKind::StructLit {
                                name: inner_name.clone(),
                                fields: stored_inner,
                            },
                        ),
                    ));
                    move_outs.append(&mut moves);
                    continue;
                }
            }
            stored_fields.push((field_name.clone(), field.clone()));
        }
        (stored_fields, move_outs)
    }

    /// Retains the fresh roots a view-array field's elements read.
    ///
    /// A module initializer's view destination keeps the storage its views
    /// point into. An element such as `mk().v` reads one member of a fresh
    /// owning root, so the root binds into an init local the release pass
    /// empties and the read member is emptied after the array store: the
    /// view keeps that member's bytes while the root's other fields free.
    fn retain_view_array_field_elements(
        &mut self,
        field: &Value,
        field_ty: &Ty,
        select: ViewSelect,
        guard: Option<&str>,
    ) -> (Value, Vec<String>) {
        if !self.init_retain_owners || self.init_skip_owner_binding {
            return (field.clone(), Vec::new());
        }
        let TyKind::Array { element, extents } = &field_ty.kind else {
            return (field.clone(), Vec::new());
        };
        let nested_ty = (extents.len() > 1)
            .then(|| Ty::array((**element).clone(), extents[1..].to_vec()));
        if nested_ty.is_none() && !clc_front::backend::borrow::is_view_like(element) {
            return (field.clone(), Vec::new());
        }
        let ValueKind::ArrayLit { elements, fill } = &field.kind else {
            return (field.clone(), Vec::new());
        };
        let bind_fills = !matches!(&select, ViewSelect::Whole);
        let mut stored_elements = Vec::with_capacity(elements.len());
        let mut move_outs = Vec::new();
        for (index, element_value) in elements.iter().enumerate() {
            let element_select = select.index(index);
            let (stored, mut moves) =
                if let (Some(row_ty), ValueKind::ArrayLit { .. }) = (&nested_ty, &element_value.kind)
                {
                    self.retain_view_array_field_elements(
                        element_value,
                        row_ty,
                        element_select,
                        guard,
                    )
                } else if bind_fills
                    && matches!(
                        &element_value.kind,
                        ValueKind::Call { .. } | ValueKind::ClosureCall { .. }
                    )
                {
                    // A bare call element has no projection to bind later. It
                    // must still run before a fill that follows it, so bind it
                    // here in the element loop instead of leaving the call for
                    // the store that runs after the fill.
                    let stored = self.bind_fill_root(
                        element_value,
                        matches!(element_select, ViewSelect::Unselected),
                        guard,
                    );
                    (stored, Vec::new())
                } else if bind_fills
                    && !self.init_carries_owner(element_value)
                    && !self.has_fresh_projection_root(element_value)
                    && !matches!(
                        &element_value.kind,
                        ValueKind::Int(_)
                            | ValueKind::Float(_)
                            | ValueKind::Char(_)
                            | ValueKind::Str(_)
                            | ValueKind::Bool(_)
                            | ValueKind::Null
                            | ValueKind::Aggregate
                    )
                {
                    // A place, member, or conditional view element with no
                    // owner still has to be read at its source position: a
                    // later fill can mutate the place or the condition, and
                    // the store runs after the fill. Bind the view copy here.
                    let zero = self.empty_state(&element_value.ty);
                    let (_, read) = self.materialize_init_local(element_value, guard, &zero);
                    (read, Vec::new())
                } else {
                    self.retain_view_member_root(
                        element_value,
                        !matches!(element_select, ViewSelect::Unselected),
                        guard,
                    )
                };
            stored_elements.push(stored);
            move_outs.append(&mut moves);
        }
        let fill = fill.as_deref().map(|fill| {
            let fill_select = select.fill(elements.len());
            if let (Some(row_ty), ValueKind::ArrayLit { .. }) = (&nested_ty, &fill.kind) {
                let (stored, mut moves) =
                    self.retain_view_array_field_elements(fill, row_ty, fill_select, guard);
                move_outs.append(&mut moves);
                Box::new(stored)
            } else if bind_fills {
                if matches!(fill.kind, ValueKind::Member { .. } | ValueKind::Index { .. }) {
                    // A fill that projects one member out of a fresh root has
                    // to bind that root; a bare call binder would leave the
                    // projection inline and leak the root's siblings.
                    let (stored, mut moves) = self.retain_view_member_root(
                        fill,
                        !matches!(fill_select, ViewSelect::Unselected),
                        guard,
                    );
                    move_outs.append(&mut moves);
                    Box::new(stored)
                } else {
                    Box::new(self.bind_fill_root(
                        fill,
                        matches!(fill_select, ViewSelect::Unselected),
                        guard,
                    ))
                }
            } else {
                Box::new(fill.clone())
            }
        });
        (
            rebuilt(
                field,
                ValueKind::ArrayLit {
                    elements: stored_elements,
                    fill,
                },
            ),
            move_outs,
        )
    }

    /// True when a view element roots at a fresh projection, either directly
    /// or through a conditional arm.
    ///
    /// Such an element must go through `retain_view_member_root` so the fresh
    /// root binds and its residual owning fields release; a plain view copy
    /// would strand the root.
    fn has_fresh_projection_root(&self, value: &Value) -> bool {
        if self.fresh_projection_chain(value).is_some() {
            return true;
        }
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &value.kind
        {
            return self.has_fresh_projection_root(then_value)
                || self.has_fresh_projection_root(else_value);
        }
        false
    }

    /// Binds a fill row's fresh owning root at its source position.
    ///
    /// A fill row under a constant selection binds both the selected and
    /// unselected roots so the calls keep source order. The selected root is
    /// not registered: the stored global view still reads its backing. The
    /// unselected root is registered in `init_owners`, so the init release pass
    /// frees it. A place or a conditional keeps its current form.
    fn bind_fill_root(&mut self, fill: &Value, register: bool, guard: Option<&str>) -> Value {
        // Bind every call, not only an owning one: a view-returning call has
        // no release of its own, but its effects still have to run at this
        // source position instead of being hoisted below a later fill.
        let fresh = matches!(
            &fill.kind,
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. }
        ) && !self.reads_stable_storage(fill);
        if !fresh {
            return fill.clone();
        }
        let zero = self.empty_state(&fill.ty);
        // A selected root stays retained; an unselected root is not stored
        // anywhere, so let `materialize_init_local` record it for release.
        let retaining = std::mem::replace(&mut self.init_retain_owners, !register);
        let (_, read) = self.materialize_init_local(fill, guard, &zero);
        self.init_retain_owners = retaining;
        read
    }

    /// Stores a walked literal's fields into a rendered C lvalue.
    ///
    /// The field rules mirror the body's literal store: a fixed-array field
    /// goes through the fixed-array store core because C cannot assign an
    /// array field, a nested literal that needs stores recurses field by
    /// field, an owned conditional branches through the conditional move, and
    /// every other field stores as one assignment with the view wrap its
    /// destination drives. An eagerly walked literal's operands already had
    /// their runtime checks placed where the walk evaluated them; under a
    /// branch guard the walk places none, so each field's checks run here,
    /// right before its own store inside the guarded block.
    fn emit_init_literal_fields(
        &mut self,
        target_c: &str,
        fields: &[(String, Value)],
        select: ViewSelect,
        guard: Option<&str>,
        already_retained: bool,
    ) {
        for (field_name, field) in fields {
            let field_ty = self.substitute(&field.ty);
            let field_c = format!("{target_c}.{}", super::member_c_name(field_name));
            let field_select = select.field(field_name);
            if field_ty.is_fixed_array() {
                // A view-array field in a module initializer reads fresh
                // members (`names: [mk().v]`). Retain each element's root and
                // empty the read member after the store, so the root's other
                // owning fields release while the view keeps its backing. A
                // guarded literal already ran this retention before its store
                // block; the field is then a rewritten value.
                let (stored_field, move_outs) = if already_retained {
                    (field.clone(), Vec::new())
                } else {
                    self.retain_view_array_field_elements(
                        field,
                        &field_ty,
                        field_select.clone(),
                        guard,
                    )
                };
                let field_target = ArrayTarget::object(&field_c);
                let outer = self.bind_init_store(field);
                self.emit_fixed_array_assign_to(
                    &field_target,
                    &field_ty,
                    &stored_field,
                    false,
                    false,
                );
                self.init_store = outer;
                for move_out in move_outs {
                    self.push_init_move_out(&move_out);
                }
                continue;
            }
            if let ValueKind::StructLit {
                name: inner_name,
                fields: inner,
            } = &field.kind
            {
                if self.struct_literal_needs_stores(inner_name, inner) || self.init_literal_moves_projected(inner) {
                    self.emit_init_literal_fields(
                        &field_c,
                        inner,
                        field_select,
                        guard,
                        already_retained,
                    );
                    continue;
                }
            }
            // The plan moves an owned conditional field in through a save of
            // the field's old value.
            if self.init_saves(field) {
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &field.kind
                {
                    let outer = self.bind_init_store(field);
                    self.emit_conditional_move_assign(
                        &field_c,
                        &field_ty,
                        condition,
                        then_value,
                        else_value,
                    );
                    self.init_store = outer;
                    continue;
                }
            }
            // A field of a conditional whose arms read init locals moves
            // that field out of the chosen arm, as an owned conditional
            // field does (#329): the plan saves it at the conditional.
            if projected_conditional_base(field).is_some_and(|base| self.init_saves(base)) {
                if let Some(ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                }) = projected_init_conditional(field).map(|pushed| pushed.kind)
                {
                    let outer = self.bind_init_store(field);
                    self.emit_conditional_move_assign(
                        &field_c,
                        &field_ty,
                        &condition,
                        &then_value,
                        &else_value,
                    );
                    self.init_store = outer;
                    continue;
                }
            }
            if !self.init_walked_guards {
                self.emit_guards(field);
            }
            let lowered = self.store_text(field, &field_ty);
            self.push(&format!("    {field_c} = {lowered};"));
            if self.init_carries_owner(field) {
                self.emit_arm_source_moves(field, &field_ty);
            }
        }
    }

    /// True when the plan moves an owned field chain over a conditional,
    /// at any depth of the nested literals among `fields`, out of the chosen
    /// arm through a save: the literal holding it is then stored field by
    /// field, so the field is moved rather than copied.
    fn init_literal_moves_projected(&self, fields: &[(String, Value)]) -> bool {
        fields.iter().any(|(_, field)| match &field.kind {
            ValueKind::StructLit { fields: inner, .. } => self.init_literal_moves_projected(inner),
            _ => projected_conditional_base(field).is_some_and(|base| self.init_saves(base)),
        })
    }

    /// Binds the recipes the initializer's plan records for `value` and the
    /// values stored inside it as the ones the shared store core's releases
    /// take while it stores `value`, and returns the binding it replaces.
    fn bind_init_store(&mut self, value: &Value) -> Option<Vec<RecipeId>> {
        let mut recipes = Vec::new();
        self.init_stored_recipes(value, &mut recipes);
        self.init_store.replace(recipes)
    }

    /// Collects the recipe the initializer's plan records for `value`, then
    /// those of the elements, fields and arms the store core stores in turn.
    fn init_stored_recipes(&self, value: &Value, recipes: &mut Vec<RecipeId>) {
        let recipe = self.init_plan.zip(value.occurrence).and_then(|(plan, occurrence)| plan.release_at(occurrence));
        if let Some(recipe) = recipe.filter(|recipe| !recipes.contains(recipe)) {
            recipes.push(recipe);
        }
        match &value.kind {
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements.iter().chain(fill.as_deref()) {
                    self.init_stored_recipes(element, recipes);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.init_stored_recipes(field, recipes);
                }
            }
            ValueKind::Conditional { then_value, else_value, .. } => {
                self.init_stored_recipes(then_value, recipes);
                self.init_stored_recipes(else_value, recipes);
            }
            _ => {}
        }
    }

    /// The formal modes the initializer's plan records for the call `call`,
    /// receiver first.
    fn init_call_modes(&self, call: &Value) -> Option<Vec<clc_front::backend::ast::Mode>> {
        let occurrence = call.occurrence?;
        self.init_plan?.calls().iter().find(|known| known.occurrence == occurrence).map(|known| known.modes.clone())
    }

    /// Renders a call whose result lands in `destination`.
    ///
    /// A fixed-array result passes the destination as the callee's trailing
    /// hidden argument; the lifted-closure spelling passes it after the
    /// environment and the lambda's own arguments. Any other value renders as
    /// the destination itself, so the renderer stays total.
    fn destination_call(&self, value: &Value, destination: &str) -> String {
        match &value.kind {
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => self.call_with_destination(
                callee,
                &self.value_call_type_args(value, type_args),
                args,
                receiver.as_deref(),
                destination,
            ),
            ValueKind::ClosureCall { callable, args } => {
                self.closure_call_with_destination(callable, args, Some(destination))
            }
            _ => destination.to_owned(),
        }
    }

    /// Materializes one module-initializer value for emission.
    ///
    /// The walk visits each sub-expression in source evaluation order and
    /// prepares it where it stands:
    ///
    /// - a fixed-array-returning call has no C expression form — the callee
    ///   writes through a hidden destination — so it binds into a fresh init
    ///   local and the local reads where the call stood;
    /// - an impure index, index base, dividend, divisor, or cast operand
    ///   stores once into an init local, and the guard that checks it is
    ///   emitted right there, so the guard and the read share one evaluation
    ///   and a later operand's effects cannot run before an earlier operand's
    ///   trap;
    /// - a conditional whose part binds or stores keeps the lazily evaluated
    ///   position lazy: the condition stores once and each part runs under its
    ///   branch guard;
    /// - a short-circuit operand whose right side binds or stores restructures
    ///   so the right side runs under the left operand's decision, with the
    ///   operator's left-decided result (`false` for `&&`, `true` for `||`)
    ///   when the left side already decides;
    /// - array-literal elements, struct-literal fields, template placeholders,
    ///   call arguments, and intrinsic arguments are walked too, because a
    ///   destination-less call or a double-evaluated operand can hide in any
    ///   of them.
    ///
    /// A part that needs nothing keeps its spelling, so a program the batch
    /// does not affect re-emits byte-identically.
    fn materialize_init_value(&mut self, value: &Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                // The parameter modes decide which arguments move into the
                // callee before the arguments are prepared: nothing in a
                // consumed argument's subtree records an owner, because the
                // callee frees the value. The parameter types let an owned
                // argument at a view parameter bind first: its widening tests
                // the value, so the guard has to read a place.
                // The plan records each formal's mode; an argument a `take`
                // formal consumes is the callee's, so its subtree registers
                // no owner.
                let modes = self.init_call_modes(&value);
                let expected = self.call_expected_types(callee, receiver.as_deref());
                // A declared callee's formals under the call's own type
                // arguments decide whether a `take` argument widens to a view.
                let formals = if self.callee_func_type(callee, receiver.as_deref()).is_some() {
                    expected.clone()
                } else {
                    self.instance_param_types(callee, type_args)
                };
                // Strict left-to-right order: the callable value, when the
                // call goes through one, and then each argument is pinned
                // where a later operand could observe or change it.
                let operands: Vec<&Value> = receiver.as_deref().into_iter().chain(args).collect();
                let classes = self.init_operand_classes(&operands);
                let receiver = receiver.as_deref().map(|inner| {
                    let walked = self.materialize_init_value(inner, guard);
                    Box::new(self.pin_init_operand(walked, &classes[1..], guard))
                });
                let first_arg = usize::from(receiver.is_some());
                let mut written: Vec<Value> = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    // A String passed to a `take` view parameter is only lent:
                    // the callee receives a view, so the initializer keeps and
                    // releases the String like any other lent temporary.
                    let widened = formals
                        .as_ref()
                        .and_then(|types| types.get(index))
                        .is_some_and(|formal| self.widens_owned_text(arg, formal));
                    let consumed = !widened
                        && modes.as_ref().and_then(|modes| modes.get(index))
                            == Some(&clc_front::backend::ast::Mode::Take);
                    let restore = self.init_skip_owner_binding;
                    if consumed {
                        self.init_skip_owner_binding = true;
                    }
                    let walked = self.materialize_init_value(arg, guard);
                    let prepared = match expected.as_ref().and_then(|types| types.get(index)) {
                        Some(expected)
                            if self.nullable_view_argument_needs_binding(&walked, expected) =>
                        {
                            self.bind_nullable_view_argument(&walked, guard)
                        }
                        _ => walked,
                    };
                    let later = &classes[first_arg + index + 1..];
                    written.push(self.pin_init_operand(prepared, later, guard));
                    self.init_skip_owner_binding = restore;
                }
                let args = written;
                let rewritten = rebuilt(
                    value,
                    ValueKind::Call {
                        callee: callee.clone(),
                        type_args: type_args.clone(),
                        args,
                        receiver,
                    },
                );
                if self.substitute(&value.ty).is_fixed_array() {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                // An owned result used by a larger expression binds into an
                // init local too, so the release pass frees it; a view
                // destination retains it instead.
                if self.init_result_needs_binding(&value) {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                rewritten
            }
            ValueKind::ClosureCall { callable, args } => {
                // A closure value carries its own parameter modes, exactly as
                // a func-typed global or field does.
                // The plan records each formal's mode; an argument a `take`
                // formal consumes is the callee's, so its subtree registers
                // no owner.
                let modes = self.init_call_modes(&value);
                let operands: Vec<&Value> = std::iter::once(&**callable).chain(args).collect();
                let classes = self.init_operand_classes(&operands);
                let walked = self.materialize_init_value(callable, guard);
                let callable = Box::new(self.pin_init_operand(walked, &classes[1..], guard));
                let mut written: Vec<Value> = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    let consumed = modes.as_ref().and_then(|modes| modes.get(index))
                        == Some(&clc_front::backend::ast::Mode::Take);
                    let restore = self.init_skip_owner_binding;
                    if consumed {
                        self.init_skip_owner_binding = true;
                    }
                    let walked = self.materialize_init_value(arg, guard);
                    written.push(self.pin_init_operand(walked, &classes[index + 2..], guard));
                    self.init_skip_owner_binding = restore;
                }
                let rewritten = rebuilt(
                    value,
                    ValueKind::ClosureCall {
                        callable,
                        args: written,
                    },
                );
                if self.substitute(&value.ty).is_fixed_array() {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                if self.init_result_needs_binding(&value) {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&rewritten, guard, &zero);
                    return local;
                }
                rewritten
            }
            ValueKind::Intrinsic {
                name,
                args,
                type_arg,
            } => {
                let operands: Vec<&Value> = args.iter().collect();
                let classes = self.init_operand_classes(&operands);
                let mut walked_args: Vec<Value> = Vec::with_capacity(args.len());
                for (index, arg) in args.iter().enumerate() {
                    let walked = self.materialize_init_value(arg, guard);
                    walked_args.push(self.pin_init_operand(walked, &classes[index + 1..], guard));
                }
                let mut args = walked_args;
                if name == "slice" {
                    // The rendered view builder reads its offset operands
                    // twice, so an operand with effects stores once, on the
                    // path that reaches the construction; a fixed-array
                    // operand keeps its form (the renderer uses its decay).
                    for arg in args.iter_mut() {
                        *arg = self.store_impure_intrinsic_arg(arg, guard);
                    }
                    // The view builder's slice guard checks the offsets
                    // against the source extent; it runs where the
                    // construction is evaluated, exactly as the function path
                    // emits it, and a lazily evaluated construction embeds it
                    // through the guarded renderer instead.
                    if guard.is_none() {
                        self.emit_slice_guard(&args);
                    }
                }
                rebuilt(
                    value,
                    ValueKind::Intrinsic {
                        name: name.clone(),
                        args,
                        type_arg: type_arg.clone(),
                    },
                )
            }
            ValueKind::Index { base, index } => {
                let index_class = [self.classify_value(index)];
                let base = self.materialize_init_value(base, guard);
                // The bounds guard and the access both render the base, so an
                // impure base (a call returning a view) stores once here and
                // both read the stored value. A fixed-array base keeps its
                // spelling: C cannot assign an array to a temporary, and the
                // element access reads it through the array's decay. A view
                // base that an effectful index could change is read here, at
                // its own position.
                let base = if base.ty.is_fixed_array() {
                    base
                } else {
                    let base = self.store_impure_init_operand(&base, guard);
                    self.pin_init_operand(base, &index_class, guard)
                };
                let index = self.materialize_init_value(index, guard);
                let index = self.store_impure_init_operand(&index, guard);
                if guard.is_none() {
                    self.emit_bounds_guard(&base, &index);
                }
                rebuilt(
                    value,
                    ValueKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                )
            }
            ValueKind::Member { base, name } => rebuilt(
                value,
                ValueKind::Member {
                    base: Box::new(self.materialize_init_value(base, guard)),
                    name: name.clone(),
                },
            ),
            ValueKind::Unary { op, operand } => {
                let walked = rebuilt(
                    value,
                    ValueKind::Unary {
                        op: *op,
                        operand: Box::new(self.materialize_init_value(operand, guard)),
                    },
                );
                // An integer update whose result is read stores through the
                // update fill, so the place is read and written once and the
                // arithmetic wraps in the unsigned type of the same width.
                if self.integer_update(&walked).is_some() {
                    return self.store_init_update(&walked, guard);
                }
                walked
            }
            ValueKind::Binary { op, left, right } => {
                if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                    && self.init_value_needs_materialization(right)
                {
                    // The right operand runs only when the left side decides,
                    // so its binds and stores live inside that decision and the
                    // operator's result reads a local. The left side always
                    // evaluates — under the enclosing guard when there is one
                    // — and the left-decided value stands when the right side
                    // is skipped.
                    let left = self.materialize_init_value(left, guard);
                    let left_c = self.guarded_value(&left);
                    // The enclosing guard stays a real conjunct, so a skipped
                    // enclosing choice never reaches the right side: `&&`
                    // decides on the left operand, `||` on its negation.
                    let (zero, decision) = match op {
                        BinaryOp::LogicalAnd => {
                            let decision = match guard {
                                Some(enclosing) => format!("{enclosing} && {left_c}"),
                                None => left_c,
                            };
                            ("0", decision)
                        }
                        _ => {
                            let decision = match guard {
                                Some(enclosing) => format!("{enclosing} && !({left_c})"),
                                None => format!("!({left_c})"),
                            };
                            ("1", decision)
                        }
                    };
                    let name = self.next_init_local();
                    self.push(&format!(
                        "    {} = {zero};",
                        declarator(&value.ty, &name, self.types)
                    ));
                    // The decision stores once, unless it reads only stable
                    // parts, so the right side's statements cannot change it.
                    // The right side then walks under it like a conditional's
                    // arm: its binds are declared where the initializer's
                    // other owners are, so they release with them, after the
                    // initializer's own store, and an untaken path leaves them
                    // empty.
                    let decision = if self.classify_value(&left) == OperandClass::Stable {
                        decision
                    } else {
                        let decided = self.next_init_local();
                        self.push(&format!(
                            "    {} = {decision};",
                            declarator(&Ty::boolean(), &decided, self.types)
                        ));
                        decided
                    };
                    let right = self.materialize_init_value(right, Some(&decision));
                    let rendered = self.guarded_value(&right);
                    self.push(&format!("    if ({decision}) {{ {name} = {rendered}; }}"));
                    return rebuilt(
                        value,
                        ValueKind::Place(Place {
                            base: PlaceBase::Local(name),
                            projections: Vec::new(),
                            ty: value.ty.clone(),
                        }),
                    );
                }
                let lazy = matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr);
                let right_class = [self.classify_value(right)];
                let left = self.materialize_init_value(left, guard);
                // The division guard renders the dividend too, so an impure
                // dividend stores once before the guard and the operation
                // read the same value.
                let left = if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                    self.store_impure_init_operand(&left, guard)
                } else {
                    left
                };
                // C leaves the order of a binary operator's operands
                // unspecified, so a left operand that the right one could
                // observe or change is read at its own position. A
                // short-circuit operator already orders its operands.
                let left = if lazy {
                    left
                } else {
                    self.pin_init_operand(left, &right_class, guard)
                };
                let right = if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
                    // Nothing in the right side needs preparing, so the lazy
                    // form keeps its spelling and its guards stay embedded.
                    (**right).clone()
                } else {
                    let right = self.materialize_init_value(right, guard);
                    let right = if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                        self.store_impure_init_operand(&right, guard)
                    } else {
                        right
                    };
                    if guard.is_none() && matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                        self.emit_division_guard(&left, &right);
                    }
                    right
                };
                rebuilt(
                    value,
                    ValueKind::Binary {
                        op: *op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            ValueKind::Cast { to, value: inner } => {
                let inner = self.materialize_init_value(inner, guard);
                let inner = self.store_impure_init_operand(&inner, guard);
                if guard.is_none() {
                    let target = self.substitute(&value.ty);
                    let source = self.substitute(&inner.ty);
                    if target.is_integer() && source.is_numeric() && !source.is_integer() {
                        self.emit_float_guard(&inner, &target);
                    }
                }
                rebuilt(
                    value,
                    ValueKind::Cast {
                        to: to.clone(),
                        value: Box::new(inner),
                    },
                )
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                // A conditional has no single constant path, but each arm is
                // read independently and may name its own stored position.
                // Carry the arm's selection into the arm walk; otherwise a
                // selected arm's unselected sibling fields are treated as if
                // they were stored too, and their move-outs leak the backing.
                let outer_select = std::mem::replace(&mut self.init_select, ViewSelect::Whole);
                let condition = self.materialize_init_value(condition, guard);
                let arms_need = self.init_value_needs_materialization(then_value)
                    || self.init_value_needs_materialization(else_value);
                if !arms_need {
                    return rebuilt(
                        value,
                        ValueKind::Conditional {
                            condition: Box::new(condition),
                            then_value: then_value.clone(),
                            else_value: else_value.clone(),
                        },
                    );
                }
                // A part binds or stores, so the condition stores once and
                // each part runs under its branch guard: the binds and stores
                // reach the parts only on the chosen path.
                // The guarded store starts from the type's empty state: the
                // freestanding profile declares no `false`.
                let zero = self.empty_state(&condition.ty);
                let (local_name, local) = self.materialize_init_local(&condition, guard, &zero);
                let (then_guard, else_guard) = match guard {
                    Some(enclosing) => (
                        format!("{enclosing} && {local_name}"),
                        format!("{enclosing} && !{local_name}"),
                    ),
                    None => (local_name.clone(), format!("!{local_name}")),
                };
                let then_select = match &outer_select {
                    ViewSelect::Whole => Self::view_select(then_value),
                    _ => outer_select.clone(),
                };
                let else_select = match &outer_select {
                    ViewSelect::Whole => Self::view_select(else_value),
                    _ => outer_select.clone(),
                };
                self.init_select = then_select;
                let then_value = self.materialize_init_value(then_value, Some(&then_guard));
                self.init_select = else_select;
                let else_value = self.materialize_init_value(else_value, Some(&else_guard));
                self.init_select = ViewSelect::Whole;
                rebuilt(
                    value,
                    ValueKind::Conditional {
                        condition: Box::new(local),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                )
            }
            ValueKind::ArrayLit { .. } if self.is_fixed_literal(value) => {
                self.materialize_init_fixed_literal(value, guard)
            }
            ValueKind::ArrayLit { elements, fill } => rebuilt(
                value,
                ValueKind::ArrayLit {
                    elements: elements
                        .iter()
                        .map(|element| self.materialize_init_value(element, guard))
                        .collect(),
                    fill: fill
                        .as_deref()
                        .map(|fill| Box::new(self.materialize_init_value(fill, guard))),
                },
            ),
            ValueKind::StructLit { name, fields } => {
                // The first literal on the constant projection chain consumes
                // the global initializer's selection. A nested field literal
                // receives its own field selection just below; every other
                // literal sees Whole and keeps the previous retention rule.
                let select = std::mem::replace(&mut self.init_select, ViewSelect::Whole);
                // A literal left as one C compound literal evaluates its
                // fields in an order C leaves unspecified, so a field that a
                // later field could observe or change is read at its own
                // position; a literal stored field by field already runs its
                // fields in order.
                let compound = self.init_literal_stays_compound(name, fields);
                let operands: Vec<&Value> = fields.iter().map(|(_, field)| field).collect();
                let classes = self.init_operand_classes(&operands);
                let mut walked_fields: Vec<(String, Value)> = Vec::with_capacity(fields.len());
                for (index, (field_name, field_value)) in fields.iter().enumerate() {
                    let field_select = select.field(field_name);
                    // A conditional field's arms are the field's value, so the
                    // field path applies to each arm exactly as a nested
                    // literal's path does. Without it the arms walk as Whole
                    // and an unselected element is moved out and leaked.
                    self.init_select = if matches!(
                        &field_value.kind,
                        ValueKind::StructLit { .. } | ValueKind::Conditional { .. }
                    ) {
                        field_select.clone()
                    } else {
                        ViewSelect::Whole
                    };
                    let walked = self.materialize_init_value(field_value, guard);
                    self.init_select = ViewSelect::Whole;
                    // An impure field evaluates at its own source position. A
                    // later field's statement fill must not hoist above that
                    // effect, so an earlier effectful field stores once into
                    // an init local here. Only a value whose copy carries no
                    // ownership is stored; an owned result was already bound
                    // by its own walk.
                    let later_effect = fields[index + 1..].iter().any(|(_, later)| {
                        !init_operand_is_pure(later)
                            || self.init_value_needs_materialization(later)
                    });
                    // An eager later field's runtime check is a statement its
                    // walk emits, so an earlier effect stores before it and a
                    // failing check cannot run first.
                    let later_check = guard.is_none()
                        && fields[index + 1..]
                            .iter()
                            .any(|(_, later)| self.init_value_emits_check(later));
                    let later_effect = later_effect
                        || (later_check && self.classify_value(&walked) == OperandClass::Effect);
                    let already_stored = stored_init_read_name(&walked).is_some();
                    let constant = matches!(
                        walked.kind,
                        ValueKind::Int(_)
                            | ValueKind::Float(_)
                            | ValueKind::Char(_)
                            | ValueKind::Str(_)
                            | ValueKind::Bool(_)
                            | ValueKind::Null
                            | ValueKind::Aggregate
                    );
                    // A later field's fill can mutate a place the earlier
                    // field reads, so every non-constant earlier value stores
                    // at its source position, not only an impure one. An owned
                    // value was already bound by its own walk.
                    let walked = if later_effect
                        && !already_stored
                        && !constant
                        && !self.init_carries_owner(&walked)
                    {
                        // A view-array field stored before a later effect can
                        // read fresh members (`names: [mk().v]`). Retain each
                        // element's root and empty the read member after the
                        // array local is filled, so the root's other owning
                        // fields release while the view keeps its backing.
                        let (walked, move_outs) = if self.init_retain_owners {
                            self.retain_view_array_field_elements(
                                &walked,
                                &walked.ty,
                                field_select.clone(),
                                guard,
                            )
                        } else {
                            (walked, Vec::new())
                        };
                        let zero = self.empty_state(&walked.ty);
                        let (_, local) = self.materialize_init_local(&walked, guard, &zero);
                        for move_out in move_outs {
                            self.push_init_move_out(&move_out);
                        }
                        local
                    } else {
                        walked
                    };
                    let walked = if compound {
                        self.pin_init_operand(walked, &classes[index + 1..], guard)
                    } else {
                        walked
                    };
                    walked_fields.push((field_name.clone(), walked));
                }
                let walked = rebuilt(
                    value,
                    ValueKind::StructLit {
                        name: name.clone(),
                        fields: walked_fields,
                    },
                );
                // A literal whose fields need statements (a fixed-array field,
                // a deferred fill, a nested literal) has no C expression form:
                // a compound literal cannot carry an array member initialized
                // from an expression. Bind it into an init local and store the
                // fields per statement, as the body's assignment path does.
                match &walked.kind {
                    ValueKind::StructLit { name, fields }
                        if self.struct_literal_needs_stores(name, fields) =>
                    {
                        self.materialize_init_literal(&walked, guard, select)
                    }
                    _ => walked,
                }
            }
            ValueKind::Template(pieces) => {
                // The source-order walk must decide later effects before it
                // stores an earlier value, so the flags come from the raw
                // lowered pieces. A String/str placeholder is copied at its own
                // position; a scalar is stored only when a later piece can
                // reorder it.
                let effectful: Vec<bool> = pieces
                    .iter()
                    .map(|piece| match piece {
                        ValuePiece::Placeholder { value, .. } => !init_operand_is_pure(value),
                        ValuePiece::Literal(_) => false,
                    })
                    .collect();
                let last_effect = effectful.iter().rposition(|&effect| effect);
                let walked_pieces: Vec<ValuePiece> = pieces
                    .iter()
                    .enumerate()
                    .map(|(index, piece)| match piece {
                        ValuePiece::Literal(text) => ValuePiece::Literal(text.clone()),
                        ValuePiece::Placeholder { value: inner, .. } => {
                            let walked = self.materialize_init_value(inner, guard);
                            let ty = self.substitute(&walked.ty);
                            if Self::init_template_is_string_like(&ty) {
                                let source = self.store_init_template_source(&walked, guard);
                                let copy = self.init_template_text_copy(source);
                                let copy = self.materialize_init_template_copy(&copy, guard);
                                ValuePiece::Placeholder {
                                    value: copy,
                                    owned: true,
                                }
                            } else if effectful[index]
                                || last_effect.is_some_and(|last| index < last)
                            {
                                let value = if init_operand_is_pure(&walked) {
                                    let zero = self.empty_state(&walked.ty);
                                    let (_, local) =
                                        self.materialize_init_local(&walked, guard, &zero);
                                    local
                                } else {
                                    self.store_impure_init_operand(&walked, guard)
                                };
                                ValuePiece::Placeholder {
                                    value,
                                    owned: false,
                                }
                            } else {
                                ValuePiece::Placeholder {
                                    value: walked,
                                    owned: false,
                                }
                            }
                        }
                    })
                    .collect();
                let walked = rebuilt(
                    value,
                    ValueKind::Template(walked_pieces),
                );
                // A formatted value owns its buffer; bind it so the release
                // pass frees it, unless a view destination retains it.
                if !self.init_retain_owners && self.init_carries_owner(value) {
                    let zero = self.empty_state(&value.ty);
                    let (_, local) = self.materialize_init_local(&walked, guard, &zero);
                    return local;
                }
                walked
            }
            _ => value.clone(),
        }
    }

    /// Stores an impure operand once into an init local.
    fn store_impure_init_operand(&mut self, value: &Value, guard: Option<&str>) -> Value {
        if init_operand_is_pure(value) {
            return value.clone();
        }
        let zero = self.empty_state(&value.ty);
        let (_, local) = self.materialize_init_local(value, guard, &zero);
        local
    }

    /// The order classes of a construct's operands, before the walk prepares
    /// them.
    ///
    /// Every statement a later operand's walk emits runs ahead of the
    /// construct itself, so a later operand is judged by its whole value.
    fn init_operand_classes(&self, operands: &[&Value]) -> Vec<OperandClass> {
        operands
            .iter()
            .map(|operand| self.classify_value(operand))
            .collect()
    }

    /// True when the walk could store an operand the order rule pins.
    ///
    /// A fixed-array value has no C assignment form, and its storage does not
    /// move; a value of unknown type has no declarator. An owned operand the
    /// initializer would take over stays in place where its plan leaves it
    /// unpinned: a copy could not take over everything it holds. A lazily
    /// evaluated position asks before anything is emitted; the pin itself is
    /// the plan's.
    fn init_pin_applies(&self, value: &Value) -> bool {
        let ty = self.substitute(&value.ty);
        let unregistered = self.init_retain_owners || self.init_skip_owner_binding;
        !ty.is_fixed_array()
            && !ty.is_unknown()
            && (unregistered || !self.init_plan.is_some_and(|plan| plan.unpinned().contains(&value.occurrence)))
    }

    /// Empties the storage an owning value's stored copy took over.
    ///
    /// The copy is the registered owner, so each init local or field of one
    /// that the value read is emptied right after the store, on the same
    /// path; a conditional empties only its chosen arm's sources. A consumer
    /// that later moves the copy then empties the only owner, and one that
    /// lends it leaves the copy's single release.
    fn emit_init_pin_moves(&mut self, value: &Value, guard: Option<&str>) {
        if !self.init_moves_sources(value) {
            return;
        }
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            let condition = self.value(condition);
            let (then_guard, else_guard) = match guard {
                Some(enclosing) => (
                    format!("{enclosing} && ({condition})"),
                    format!("{enclosing} && !({condition})"),
                ),
                None => (format!("({condition})"), format!("!({condition})")),
            };
            self.emit_init_pin_moves(then_value, Some(&then_guard));
            self.emit_init_pin_moves(else_value, Some(&else_guard));
            return;
        }
        let ty = self.substitute(&value.ty);
        match guard {
            Some(enclosing) => {
                self.push(&format!("    if ({enclosing}) {{"));
                self.emit_arm_source_moves(value, &ty);
                self.push("    }");
            }
            None => self.emit_arm_source_moves(value, &ty),
        }
    }

    /// Stores a walked operand the order rule pins, at its own position.
    ///
    /// The operand is judged by what its walk left inline: a part the walk
    /// already stored ran at its own position. `later` holds the classes of
    /// the construct's later operands. A pinned operand stores into a fresh
    /// init local; under a branch guard the store runs only on the guarded
    /// path, and an operand the walk cannot store keeps its form.
    fn pin_init_operand(
        &mut self,
        value: Value,
        later: &[OperandClass],
        guard: Option<&str>,
    ) -> Value {
        if !init_operand_pinned(self.classify_value(&value), later) {
            return value;
        }
        let Some(pin) = self.init_pin(&value) else {
            return self.pin_init_reads(value, guard);
        };
        let zero = self.empty_state(&value.ty);
        let (_, local) = self.materialize_init_local(&value, guard, &zero);
        // A copy that holds an owned slot of the plan is its value's owner,
        // so the storage the value read moves into the copy and has one
        // owner, whatever later consumes the copy.
        if pin.slot.is_some() {
            self.emit_init_pin_moves(&value, guard);
        }
        local
    }

    /// Stores each run-time index the plan pins in the field and element
    /// chain of an owned operand left in place, or of the arms of a
    /// conditional it is, as a function body stores the index of an element
    /// it reads.
    fn pin_init_reads(&mut self, value: Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Member { base, name } => {
                let base = Box::new(self.pin_init_reads((**base).clone(), guard));
                rebuilt(&value, ValueKind::Member { base, name: name.clone() })
            }
            ValueKind::Index { base, index } => {
                let base = Box::new(self.pin_init_reads((**base).clone(), guard));
                let index = if self.init_pin(index).is_some() {
                    let zero = self.empty_state(&index.ty);
                    Box::new(self.materialize_init_local(index, guard, &zero).1)
                } else {
                    index.clone()
                };
                rebuilt(&value, ValueKind::Index { base, index })
            }
            // An arm's index is stored on the arm's own path, so its checks
            // run only where the source evaluates it.
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition_c = self.value(condition);
                let (then_guard, else_guard) = match guard {
                    Some(enclosing) => (format!("{enclosing} && ({condition_c})"), format!("{enclosing} && !({condition_c})")),
                    None => (format!("({condition_c})"), format!("!({condition_c})")),
                };
                let then_value = Box::new(self.pin_init_reads((**then_value).clone(), Some(&then_guard)));
                let else_value = Box::new(self.pin_init_reads((**else_value).clone(), Some(&else_guard)));
                rebuilt(&value, ValueKind::Conditional { condition: condition.clone(), then_value, else_value })
            }
            _ => value,
        }
    }

    /// True when the walk would pin some operand of a construct.
    ///
    /// A lazily evaluated position asks before anything is emitted, so its
    /// guard is structured whenever a pin would have to run under it.
    fn init_operands_need_pins(&self, operands: &[&Value]) -> bool {
        let classes = self.init_operand_classes(operands);
        pin_positions(&classes)
            .into_iter()
            .zip(operands)
            .any(|(pinned, operand)| pinned && self.init_pin_applies(operand))
    }

    /// True when a struct literal stays one C compound literal after the walk.
    ///
    /// The walk binds a nested literal that needs statements into an init
    /// local of its own, so only the reasons that survive the walk count: a
    /// source order that differs from the declaration order, a fixed-array
    /// field, and an owned field that is a conditional or moves a raw pointee.
    fn init_literal_stays_compound(&self, name: &str, fields: &[(String, Value)]) -> bool {
        if self.struct_literal_order_differs(name, fields) {
            return false;
        }
        !fields.iter().any(|(_, field)| {
            let field_ty = self.substitute(&field.ty);
            field_ty.is_fixed_array()
                || (self.init_carries_owner(field)
                    && (matches!(field.kind, ValueKind::Conditional { .. })
                        || super::function::value_moves_pointee(field)))
        })
    }

    /// Stores a value-position integer update into a fresh init local.
    ///
    /// The update fill reads and writes the place once and computes the
    /// successor in the unsigned type of the same width, so an update at the
    /// limit wraps instead of overflowing a signed C type. Under a branch
    /// guard the fill runs only on the guarded path, after the place's own
    /// guards; on the eager path the walk already emitted them.
    fn store_init_update(&mut self, value: &Value, guard: Option<&str>) -> Value {
        let Some(update) = self.integer_update(value) else {
            return value.clone();
        };
        // The fill reads and writes the place, so a pointer an effect yields
        // is evaluated once, at the update's position, before the fill.
        let place = self.pin_init_update_place(update.place, guard);
        let update = super::updates::IntegerUpdate {
            place: &place,
            ..update
        };
        let ty = update.ty.clone();
        let name = self.next_init_local();
        let zero = self.empty_state(&ty);
        let fills = self.update_fill_statements(&name, &update);
        self.push(&format!(
            "    {} = {zero};",
            declarator(&ty, &name, self.types)
        ));
        match guard {
            Some(enclosing) => {
                self.push(&format!("    if ({enclosing}) {{"));
                self.emit_guards(update.place);
                for fill in fills {
                    self.push(&format!("        {fill}"));
                }
                self.push("    }");
            }
            None => {
                for fill in fills {
                    self.push(&format!("    {fill}"));
                }
            }
        }
        Value::new(
            ty.clone(),
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                projections: Vec::new(),
                ty,
            }),
        )
    }

    /// Stores the parts of an updated place that the update fill would
    /// otherwise evaluate twice.
    ///
    /// The fill spells the place once as a read and once as a write target,
    /// so a dereferenced pointer that an effect yields (`(*p())++`) stores into
    /// an init local first. The walk already stored an impure index or view
    /// base, so the rest of the place keeps its spelling.
    fn pin_init_update_place(&mut self, place: &Value, guard: Option<&str>) -> Value {
        match &place.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand = self.pin_init_update_place(operand, guard);
                let operand = if init_operand_is_pure(&operand) && self.classify_value(&operand) != OperandClass::Effect {
                    operand
                } else {
                    let zero = self.empty_state(&operand.ty);
                    let (_, local) = self.materialize_init_local(&operand, guard, &zero);
                    local
                };
                Value::new(
                    place.ty.clone(),
                    ValueKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Member { base, name } => Value::new(
                place.ty.clone(),
                ValueKind::Member {
                    base: Box::new(self.pin_init_update_place(base, guard)),
                    name: name.clone(),
                },
            ),
            ValueKind::Index { base, index } => Value::new(
                place.ty.clone(),
                ValueKind::Index {
                    base: Box::new(self.pin_init_update_place(base, guard)),
                    index: index.clone(),
                },
            ),
            _ => place.clone(),
        }
    }

    /// True when a value is a fixed-array literal.
    fn is_fixed_literal(&self, value: &Value) -> bool {
        matches!(value.kind, ValueKind::ArrayLit { .. }) && self.substitute(&value.ty).is_fixed_array()
    }

    /// The elements of a fixed-array literal in source order, with each
    /// nested row literal's elements in its place.
    ///
    /// A nested row is stored element by element with the rest of the
    /// literal, so its elements order against the outer ones directly.
    fn fixed_literal_leaves<'v>(&self, value: &'v Value, leaves: &mut Vec<&'v Value>) {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return;
        };
        for part in elements.iter().chain(fill.as_deref()) {
            if self.is_fixed_literal(part) {
                self.fixed_literal_leaves(part, leaves);
            } else {
                leaves.push(part);
            }
        }
    }

    /// For each element of a fixed-array literal, the classes of the later
    /// elements that emit statements before any element is stored.
    ///
    /// The walk's own statements (a binding, a stored operand, a pin, and,
    /// in an eager position, a runtime check) run where the element is
    /// walked; in a module array fill the fill also binds each call and
    /// conditional element ahead of the element stores. Either runs before
    /// an earlier element's inline read or effect. The order rule only asks
    /// whether some later class is not stable and whether some is an effect,
    /// so each list is that summary — a read for the first, an effect for
    /// the second — which keeps a long table linear.
    fn fixed_literal_binders(
        &self,
        leaves: &[&Value],
        fill_row: bool,
        eager: bool,
    ) -> Vec<Vec<OperandClass>> {
        let mut binders = vec![Vec::new(); leaves.len()];
        let (mut later_unstable, mut later_effect) = (false, false);
        for position in (0..leaves.len()).rev() {
            if later_unstable {
                binders[position].push(OperandClass::Read);
            }
            if later_effect {
                binders[position].push(OperandClass::Effect);
            }
            let leaf = leaves[position];
            if self.init_value_needs_materialization(leaf)
                || (fill_row && init_fill_binds(leaf))
                || (eager && self.init_value_emits_check(leaf))
            {
                let class = self.classify_value(leaf);
                later_unstable |= class != OperandClass::Stable;
                later_effect |= class == OperandClass::Effect;
            }
        }
        binders
    }

    /// Walks a fixed-array literal whose elements are stored one by one.
    ///
    /// An element that a later element's statements could observe or change
    /// is stored at its own position first, by the same order rule as every
    /// other construct. In a module array fill each element is also prepared
    /// where it stands, so the fill's bindings keep the elements' order
    /// instead of running before every element the walk stores.
    fn materialize_init_fixed_literal(&mut self, value: &Value, guard: Option<&str>) -> Value {
        let fill_row = self.init_fill_rows.contains(&value_address(value));
        let mut leaves = Vec::new();
        self.fixed_literal_leaves(value, &mut leaves);
        let binders = self.fixed_literal_binders(&leaves, fill_row, guard.is_none());
        let mut position = 0;
        self.walk_fixed_literal_row(value, guard, fill_row, &binders, &mut position)
    }

    /// Walks one row of a fixed-array literal; `position` counts the elements
    /// walked so far across the whole literal.
    fn walk_fixed_literal_row(
        &mut self,
        value: &Value,
        guard: Option<&str>,
        fill_row: bool,
        binders: &[Vec<OperandClass>],
        position: &mut usize,
    ) -> Value {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return self.materialize_init_value(value, guard);
        };
        let mut walked_elements = Vec::with_capacity(elements.len());
        for element in elements {
            walked_elements.push(self.walk_fixed_literal_part(element, guard, fill_row, binders, position));
        }
        let fill = fill
            .as_deref()
            .map(|fill| Box::new(self.walk_fixed_literal_part(fill, guard, fill_row, binders, position)));
        rebuilt(
            value,
            ValueKind::ArrayLit {
                elements: walked_elements,
                fill,
            },
        )
    }

    /// Walks one element or nested row of a fixed-array literal.
    fn walk_fixed_literal_part(
        &mut self,
        part: &Value,
        guard: Option<&str>,
        fill_row: bool,
        binders: &[Vec<OperandClass>],
        position: &mut usize,
    ) -> Value {
        if self.is_fixed_literal(part) {
            return self.walk_fixed_literal_row(part, guard, fill_row, binders, position);
        }
        let walked = self.materialize_init_value(part, guard);
        let walked = if fill_row {
            self.prepare_walked_fill_value(&walked, guard)
        } else {
            walked
        };
        let later = binders.get(*position).map(Vec::as_slice).unwrap_or(&[]);
        *position += 1;
        self.pin_init_operand(walked, later, guard)
    }

    /// True when the walk would store some element of a fixed-array literal
    /// in a module array fill ahead of a later element's binding.
    ///
    /// Outside a fill every later statement is the walk's own, which the
    /// elements' own answers already report.
    fn fixed_literal_needs_pins(&self, value: &Value) -> bool {
        if !self.is_fixed_literal(value) || !self.init_fill_rows.contains(&value_address(value)) {
            return false;
        }
        let mut leaves = Vec::new();
        self.fixed_literal_leaves(value, &mut leaves);
        // The answer structures a lazily evaluated position, whose walk runs
        // under a guard and embeds its checks.
        let binders = self.fixed_literal_binders(&leaves, true, false);
        leaves.iter().zip(&binders).any(|(leaf, later)| {
            init_operand_pinned(self.classify_value(leaf), later) && self.init_pin_applies(leaf)
        })
    }

    /// True when a module-initializer placeholder is copied into the builder.
    fn init_template_is_string_like(ty: &Ty) -> bool {
        ty.is_param()
            || ty.is_unknown()
            || matches!(ty.kind, TyKind::Str | TyKind::StaticStr)
            || matches!(&ty.kind, TyKind::Handle(name) if name == "String")
    }

    /// Stores a template source before the copy.
    ///
    /// The source is not the view's backing, so an owned String source is
    /// released at the end of the init function. The copy gets the part
    /// builder's ownership below.
    fn store_init_template_source(&mut self, value: &Value, guard: Option<&str>) -> Value {
        if init_operand_is_pure(value) {
            return value.clone();
        }
        let saved = std::mem::replace(&mut self.init_retain_owners, false);
        let stored = self.store_impure_init_operand(value, guard);
        self.init_retain_owners = saved;
        stored
    }

    /// Builds the internal text-conversion call a module copy uses.
    fn init_template_text_copy(&self, value: Value) -> Value {
        Value::new(
            Ty::handle("String"),
            ValueKind::Call {
                callee: "$text".to_owned(),
                type_args: Vec::new(),
                args: vec![value],
                receiver: None,
            },
        )
    }

    /// Binds a module copy into a retained init local.
    fn materialize_init_template_copy(
        &mut self,
        value: &Value,
        guard: Option<&str>,
    ) -> Value {
        let zero = self.empty_state(&value.ty);
        let saved = std::mem::replace(&mut self.init_retain_owners, true);
        let (_, local) = self.materialize_init_local(value, guard, &zero);
        self.init_retain_owners = saved;
        local
    }

    /// Stores one impure intrinsic operand into an init local.
    ///
    /// The view builder reads an offset operand twice, so an operand with
    /// effects must run once before the construction; a pure operand and a
    /// fixed-array operand keep their form, because C cannot assign an array
    /// to a temporary and the renderer uses the array's pointer decay.
    fn store_impure_intrinsic_arg(&mut self, value: &Value, guard: Option<&str>) -> Value {
        if init_operand_is_pure(value) || value.ty.is_fixed_array() {
            return value.clone();
        }
        let zero = self.empty_state(&value.ty);
        let (_, local) = self.materialize_init_local(value, guard, &zero);
        local
    }

    /// Rebuilds a call whose parts the walk already prepared.
    ///
    /// The walk visited the receiver and every argument in source order, so
    /// this pass only re-applies the fill discipline the arguments need; it
    /// never re-runs the walk, which would emit their guards a second time.
    fn prepare_call_arguments(&mut self, value: &Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                let receiver = receiver
                    .as_deref()
                    .map(|inner| Box::new(self.prepare_walked_fill_value(inner, guard)));
                let args = args
                    .iter()
                    .map(|arg| self.prepare_walked_fill_value(arg, guard))
                    .collect();
                rebuilt(
                    value,
                    ValueKind::Call {
                        callee: callee.clone(),
                        type_args: type_args.clone(),
                        args,
                        receiver,
                    },
                )
            }
            ValueKind::ClosureCall { callable, args } => {
                let callable = Box::new(self.prepare_walked_fill_value(callable, guard));
                let args = args
                    .iter()
                    .map(|arg| self.prepare_walked_fill_value(arg, guard))
                    .collect();
                rebuilt(value, ValueKind::ClosureCall { callable, args })
            }
            _ => value.clone(),
        }
    }

    /// True when the materializing walk would bind or store inside a value.
    ///
    /// The walk uses the answer to decide whether a lazily evaluated position
    /// — a conditional's arms or a short-circuit right operand — needs its
    /// guard structured, without emitting anything. The predicate mirrors the
    /// walk's own triggers: a fixed-array call result, an impure index, index
    /// base, dividend, divisor, or cast operand, an operand the order rule
    /// pins, an integer update whose result is read, and the same
    /// recursively. A part the walk would leave alone answers `false`, so its
    /// lazy form keeps its spelling.
    fn init_value_needs_materialization(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Call { args, receiver, .. } => {
                let operands: Vec<&Value> = receiver.as_deref().into_iter().chain(args).collect();
                self.substitute(&value.ty).is_fixed_array()
                    || self.init_result_needs_binding(&value)
                    || receiver
                        .as_deref()
                        .is_some_and(|receiver| self.init_value_needs_materialization(receiver))
                    || args.iter().any(|arg| self.init_value_needs_materialization(arg))
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::ClosureCall { callable, args } => {
                let operands: Vec<&Value> = std::iter::once(&**callable).chain(args).collect();
                self.substitute(&value.ty).is_fixed_array()
                    || self.init_result_needs_binding(&value)
                    || self.init_value_needs_materialization(callable)
                    || args.iter().any(|arg| self.init_value_needs_materialization(arg))
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::Intrinsic { name, args, .. } => {
                // The walk stores an impure slice operand at the construction
                // site, so a lazily evaluated view whose offset is impure
                // needs the same structured guard as any other store.
                let operands: Vec<&Value> = args.iter().collect();
                args.iter().any(|arg| self.init_value_needs_materialization(arg))
                    || (name == "slice"
                        && args
                            .iter()
                            .any(|arg| !init_operand_is_pure(arg) && !arg.ty.is_fixed_array()))
                    || self.init_operands_need_pins(&operands)
            }
            ValueKind::Index { base, index } => {
                self.init_value_needs_materialization(base)
                    || self.init_value_needs_materialization(index)
                    || !init_operand_is_pure(base) && !base.ty.is_fixed_array()
                    || !init_operand_is_pure(index)
                    || (!base.ty.is_fixed_array() && self.init_operands_need_pins(&[&**base, &**index]))
            }
            ValueKind::Member { base, .. } => self.init_value_needs_materialization(base),
            ValueKind::Unary { operand, .. } => {
                self.integer_update(value).is_some() || self.init_value_needs_materialization(operand)
            }
            ValueKind::Binary { op, left, right } => {
                self.init_value_needs_materialization(left)
                    || self.init_value_needs_materialization(right)
                    || (matches!(op, BinaryOp::Div | BinaryOp::Rem)
                        && (!init_operand_is_pure(left) || !init_operand_is_pure(right)))
                    || (!matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                        && self.init_operands_need_pins(&[&**left, &**right]))
            }
            ValueKind::Cast { value: inner, .. } => {
                self.init_value_needs_materialization(inner) || !init_operand_is_pure(inner)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.init_value_needs_materialization(condition)
                    || self.init_value_needs_materialization(then_value)
                    || self.init_value_needs_materialization(else_value)
            }
            ValueKind::StructLit { name, fields } => {
                // A literal whose fields need statements is bound into an init
                // local wherever it stands, so a lazily evaluated position
                // prepares it like a call that writes through a destination.
                let operands: Vec<&Value> = fields.iter().map(|(_, field)| field).collect();
                self.struct_literal_needs_stores(name, fields)
                    || fields
                        .iter()
                        .any(|(_, field)| self.init_value_needs_materialization(field))
                    || (self.init_literal_stays_compound(name, fields)
                        && self.init_operands_need_pins(&operands))
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.init_value_needs_materialization(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.init_value_needs_materialization(fill))
                    || self.fixed_literal_needs_pins(value)
            }
            ValueKind::Template(pieces) => {
                self.init_result_needs_binding(&value)
                    || pieces.iter().any(|piece| match piece {
                        ValuePiece::Literal(_) => false,
                        ValuePiece::Placeholder { value: inner, .. } => {
                            self.init_value_needs_materialization(inner)
                        }
                    })
            }
            _ => false,
        }
    }

    /// True when an owned call result must bind into an init local.
    ///
    /// The walk binds a result whose owner the plan takes over, so the
    /// release pass frees it, except when the destination retains the
    /// storage (a view destination) or the value moves into a consuming
    /// callee; a lazily evaluated position prepares the same way, so this
    /// predicate gates the structured conditional and logical paths too.
    fn init_result_needs_binding(&self, value: &Value) -> bool {
        !self.init_retain_owners && !self.init_skip_owner_binding && self.init_takes_over(value)
    }

    /// The C name of the next init-function local.
    fn next_init_local(&mut self) -> String {
        // A user `ffi` declaration is a literal C symbol, and a block-scope
        // init local with the same spelling would shadow it. Advance the
        // counter until the reserved prefix is free, exactly as the
        // `__cl_ctmpl` template name does.
        let mut name = format!("__cl_itmp{}", self.init_locals);
        while self.is_taken_symbol(&name) {
            self.init_locals += 1;
            name = format!("__cl_itmp{}", self.init_locals);
        }
        self.init_locals += 1;
        name
    }

    /// The lowered spelling of a module-initializer `text` call.
    ///
    /// A module initializer has its own AST walk, so it cannot rely on the
    /// body lowering's `$text` canonicalization. This mirrors the type stage:
    /// the bare and `std.fmt` alias spellings are the intrinsic unless a real
    /// declaration of the spelling wins; the exact `std.fmt.text` path is the
    /// intrinsic unless a real declaration wins. A module-level/imported value
    /// head does not shadow the module path (MOD-13).
    fn init_text_intrinsic_name(&self, module: &Module, callee: &Expr) -> Option<String> {
        let path: Vec<String> = match &callee.kind {
            ExprKind::Name(name) => {
                if module.decl(name).is_some_and(|decl| {
                    matches!(
                        decl.kind,
                        clc_front::backend::load::DeclKind::Global
                            | clc_front::backend::load::DeclKind::Const
                            | clc_front::backend::load::DeclKind::Func
                    )
                }) {
                    return None;
                }
                if module.items.iter().any(|item| {
                    matches!(
                        item,
                        Item::Ffi(block)
                            if block.decls.iter().any(|signature| signature.name == *name)
                    )
                }) {
                    return None;
                }
                if let Some(binding) = module.import(name) {
                    if !binding.poisoned
                        && binding.module == "std.fmt"
                        && binding.original == "text"
                    {
                        let target = self.modules.module("std.fmt")?;
                        if Self::declares_text(target) {
                            return None;
                        }
                        return Some("$text".to_owned());
                    }
                    return None;
                }
                if name == "text" {
                    vec!["std".to_owned(), "fmt".to_owned(), "text".to_owned()]
                } else {
                    return None;
                }
            }
            ExprKind::Qualified(path) => path.segments.clone(),
            _ => return None,
        };
        if path.len() != 3 || path[0] != "std" || path[1] != "fmt" || path[2] != "text" {
            return None;
        }
        let target = self.modules.module("std.fmt")?;
        if Self::declares_text(target) {
            return None;
        }
        Some("$text".to_owned())
    }

    /// True when a module declares `text` in any form.
    ///
    /// A function, global, type, or `ffi` signature of the spelling is a real
    /// declaration; the intrinsic must not displace it. This mirrors the type
    /// and ownership stages, which decline the intrinsic for any declaration.
    /// The loader records `ffi` signatures in the declaration table, so one
    /// lookup covers every form.
    fn declares_text(module: &Module) -> bool {
        module.decl("text").is_some()
    }

    /// Lowers a module-initializer call the checker resolved as a conversion.
    ///
    /// The body lowering reads the checker's recorded cast set; a module
    /// initializer has its own AST walk, so it reads the same set. A module
    /// function, global, or import with the same written name was not recorded
    /// as a cast and keeps the call path.
    fn lower_global_type_cast(
        &mut self,
        site: usize,
        module: &Module,
        args: &[clc_front::backend::ast::Arg],
        ty: &Ty,
    ) -> Option<ValueKind> {
        if !self.sema.type_casts().contains(&site) || ty.is_unknown() {
            return None;
        }
        if args.len() != 1 {
            return None;
        }
        let inner = self.lower_global(module, &args[0].value);
        Some(ValueKind::Cast {
            to: ty.display(),
            value: Box::new(inner),
        })
    }

    /// Lowers a module-level initializer expression to a typed IR value.
    ///
    /// Module initialization is a program-level phase, so it reuses the IR
    /// value renderer instead of the per-function body emitter. Only the forms
    /// an initializer can spell are built here; a global name, whether bare,
    /// field-projected, or written as a full module path, becomes a global
    /// place so the renderer spells its mangled symbol, and an enum member
    /// keeps its dotted path.
    fn lower_global(&mut self, module: &Module, expr: &Expr) -> Value {
        let mut lowered = self.lower_global_node(module, expr);
        if lowered.occurrence.is_none() {
            lowered.occurrence = self.init_occurrence(expr);
        }
        lowered
    }

    /// The number in source pre-order of an expression of the module
    /// initializer being written.
    fn init_occurrence(&self, expr: &Expr) -> Option<u32> {
        self.init_plan.and_then(|plan| plan.occurrence_number(expr as *const Expr as usize))
    }

    /// The value of one initializer expression, before its occurrence is
    /// recorded.
    fn lower_global_node(&mut self, module: &Module, expr: &Expr) -> Value {
        let ty = self.expr_type(expr).unwrap_or_else(Ty::unknown);
        let kind = match &expr.kind {
            ExprKind::Int(value, _) => ValueKind::Int(*value as i128),
            ExprKind::Float(value) => ValueKind::Float(*value),
            ExprKind::Char(byte) => ValueKind::Char(*byte),
            ExprKind::Bool(value) => ValueKind::Bool(*value),
            ExprKind::Null => ValueKind::Null,
            ExprKind::Str(bytes) => ValueKind::Str(String::from_utf8_lossy(bytes).into_owned()),
            ExprKind::Name(name) => {
                match clc_front::backend::init_graph::resolve_name_global(self.modules, module, name) {
                    Some(global) => ValueKind::Place(
                        Place::global(GlobalId::new(global.module, global.name))
                            .with_type(ty.clone()),
                    ),
                    None => ValueKind::Path(vec![name.clone()]),
                }
            }
            ExprKind::Qualified(name) => {
                // A module function value names the function symbol, even
                // when an imported value shares the head's spelling. The
                // module path wins in a module initializer exactly as it does
                // in a function body.
                if let Some(info) = self.resolve_function(&name.segments.join(".")) {
                    if info.decl.type_params.is_empty() {
                        return Value::new(ty, ValueKind::Path(name.segments.clone()));
                    }
                }
                match clc_front::backend::init_graph::resolve_global(self.modules, module, name) {
                    Some(global) => {
                        let identity = GlobalId::new(global.module, global.name);
                        let projections =
                            global.fields.into_iter().map(Projection::Field).collect();
                        ValueKind::Place(Place {
                            base: PlaceBase::Global(identity),
                            projections,
                            ty: ty.clone(),
                        })
                    }
                    None => ValueKind::Path(name.segments.clone()),
                }
            }
            ExprKind::Member { base, name } => ValueKind::Member {
                base: Box::new(self.lower_global(module, base)),
                name: name.clone(),
            },
            ExprKind::Index { base, index } => ValueKind::Index {
                base: Box::new(self.lower_global(module, base)),
                index: Box::new(self.lower_global(module, index)),
            },
            ExprKind::Unary { op, operand } => ValueKind::Unary {
                op: *op,
                operand: Box::new(self.lower_global(module, operand)),
            },
            ExprKind::Binary { op, left, right } => ValueKind::Binary {
                op: *op,
                left: Box::new(self.lower_global(module, left)),
                right: Box::new(self.lower_global(module, right)),
            },
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => ValueKind::Cast {
                to: ty.display(),
                value: Box::new(self.lower_global(module, value)),
            },
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => ValueKind::Conditional {
                condition: Box::new(self.lower_global(module, condition)),
                then_value: Box::new(self.lower_global(module, then_value)),
                else_value: Box::new(self.lower_global(module, else_value)),
            },
            ExprKind::StructLiteral { name, fields, .. } => ValueKind::StructLit {
                name: name.segments.last().cloned().unwrap_or_default(),
                fields: fields
                    .iter()
                    .map(|field| (field.name.clone(), self.lower_global(module, &field.value)))
                    .collect(),
            },
            ExprKind::ArrayLiteral { elements, fill } => ValueKind::ArrayLit {
                elements: elements
                    .iter()
                    .map(|element| self.lower_global(module, element))
                    .collect(),
                fill: fill
                    .as_ref()
                    .map(|fill| Box::new(self.lower_global(module, fill))),
            },
            ExprKind::Unsafe(inner) => return self.lower_global(module, inner),
            ExprKind::IntrinsicCall { name, args } => {
                let mut values = Vec::new();
                let mut type_arg = None;
                for arg in args {
                    match arg {
                        IntrinsicArg::Expr(inner) => {
                            // `offsetof`'s field spelling is not a value read.
                            // A module binding of the same name must not turn
                            // it into a place whose name the C macro cannot
                            // spell.
                            if name == "offsetof" {
                                if let ExprKind::Name(field) = &inner.kind {
                                    values.push(Value::new(
                                        Ty::unknown(),
                                        ValueKind::Path(vec![field.clone()]),
                                    ));
                                    continue;
                                }
                            }
                            values.push(self.lower_global(module, inner));
                        }
                        IntrinsicArg::Type(written) => type_arg = Some(self.resolve_written(written)),
                    }
                }
                // The free `len` spelling folds a fixed-array operand exactly
                // as the dot spelling does: the extent is a structural
                // property, so the operand never materializes and its own
                // operands are never evaluated.
                if name == "len" && type_arg.is_none() {
                    if let [receiver] = values.as_slice() {
                        if let Some(extent) = self.fixed_array_len_extent(receiver) {
                            return Value::new(Ty::usize_ty(), ValueKind::Int(extent as i128));
                        }
                    }
                }
                ValueKind::Intrinsic {
                    name: name.clone(),
                    args: values,
                    type_arg,
                }
            }
            ExprKind::Template(pieces) => ValueKind::Template(
                pieces
                    .iter()
                    .map(|piece| match piece {
                        TemplatePiece::Literal(bytes) => {
                            ValuePiece::Literal(String::from_utf8_lossy(bytes).into_owned())
                        }
                        TemplatePiece::Placeholder(inner) => {
                            ValuePiece::Placeholder {
                                value: self.lower_global(module, inner),
                                owned: false,
                            }
                        }
                    })
                    .collect(),
            ),
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                if let Some(cast) =
                    self.lower_global_type_cast(expr as *const Expr as usize, module, args, &ty)
                {
                    return Value::new(ty, cast);
                }
                if let Some(intrinsic) =
                    self.lower_global_intrinsic(module, callee, type_args, args)
                {
                    return intrinsic;
                }
                // A lambda-literal callee resolves to the lifted function the
                // ownership stage recorded for the node (a module initializer
                // has no enclosing body to lift it).
                if let ExprKind::Lambda { .. } = &callee.kind {
                    if let Some(&site) = self
                        .ownership
                        .init_lambdas()
                        .get(&(callee.as_ref() as *const Expr as usize))
                    {
                        let lambda_ty = self.expr_type(callee).unwrap_or_else(Ty::unknown);
                        let mut callable = Value::new(
                            lambda_ty,
                            ValueKind::Closure {
                                site,
                                captures: Vec::new(),
                            },
                        );
                        callable.occurrence = self.init_occurrence(callee);
                        return Value::new(
                            ty,
                            ValueKind::ClosureCall {
                                callable: Box::new(callable),
                                args: args
                                    .iter()
                                    .map(|arg| self.lower_global(module, &arg.value))
                                    .collect(),
                            },
                        );
                    }
                }
                // A func-typed global or field names the callable itself; the
                // callable carries its own signature, so the argument
                // conversions run exactly as a body call's.
                // A func-typed global or field names the callable itself; the
                // callable carries its own signature, so the argument
                // conversions run exactly as a body call's. Every other dot
                // call passes its receiver as the first argument, exactly as
                // the body's call lowering builds its list, and the inferred
                // instance key below must align with that list.
                // A real `std.fmt.text` ffi declaration wins over the
                // value-head field fallback in an initializer, exactly as it
                // does in a body.
                if let Some(ffi_name) = self.init_text_ffi_name(module, callee) {
                    let values: Vec<Value> = args
                        .iter()
                        .map(|arg| self.lower_global(module, &arg.value))
                        .collect();
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: ffi_name,
                            type_args: Vec::new(),
                            args: values,
                            receiver: None,
                        },
                    );
                }
                // Decide the compiler-known text conversion before the
                // callable fallback: a module-level `std` value must not turn
                // the module path into a field call (MOD-13). A real
                // std.fmt.text function/ffi/global makes the helper return
                // None and keeps the ordinary callable path.
                if let Some(text_name) = self.init_text_intrinsic_name(module, callee) {
                    let values: Vec<Value> = args
                        .iter()
                        .map(|arg| self.lower_global(module, &arg.value))
                        .collect();
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: text_name,
                            type_args: Vec::new(),
                            args: values,
                            receiver: None,
                        },
                    );
                }
                let callable = self.init_callable_value(module, callee);
                let receiver = match callable {
                    Some(_) => None,
                    None => self.global_dot_receiver(module, callee),
                };
                // A callee carrying its own callable, or a dot call's receiver,
                // keeps the simple member name; a module-qualified free
                // function keeps its whole path so the exact declaration is
                // reached.
                let name = if callable.is_some() || receiver.is_some() {
                    callee_name(callee).unwrap_or_default()
                } else {
                    qualified_callee_name(callee)
                };
                let resolved_type_args: Vec<Ty> = if callable.is_some() {
                    type_args
                        .iter()
                        .map(|ty| self.resolve_written(ty))
                        .collect()
                } else if !type_args.is_empty() {
                    type_args
                        .iter()
                        .map(|ty| self.resolve_written(ty))
                        .collect()
                } else {
                    // A call that writes no type arguments instantiates its
                    // generic callee with the ones the initializer's plan
                    // inferred.
                    self.init_plan
                        .map(|plan| plan.call_type_args(expr.span).to_vec())
                        .unwrap_or_default()
                };
                if let Some(callable) = callable {
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: callee_name(callee).unwrap_or_default(),
                            type_args: resolved_type_args,
                            args: args
                                .iter()
                                .map(|arg| self.lower_global(module, &arg.value))
                                .collect(),
                            receiver: Some(Box::new(callable)),
                        },
                    );
                }
                // An expression callee — a call result or a conditional over
                // func values — is the callable itself. Lower it as a value
                // and attach it as the call's receiver, so the emitted C calls
                // the value the callee produced instead of collapsing the
                // call into its arguments.
                if callee_name(callee).is_none() {
                    let callable = self.lower_global(module, callee);
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: String::new(),
                            type_args: resolved_type_args,
                            args: args
                                .iter()
                                .map(|arg| self.lower_global(module, &arg.value))
                                .collect(),
                            receiver: Some(Box::new(callable)),
                        },
                    );
                }
                // Any other dot call passes its receiver as the first
                // argument, like the body's dot-call path; a path that names a
                // module or a declared function has no receiver.
                let mut written_args: Vec<Value> = Vec::new();
                if let Some(receiver) = receiver {
                    written_args.push(receiver);
                }
                for arg in args {
                    written_args.push(self.lower_global(module, &arg.value));
                }
                ValueKind::Call {
                    callee: name,
                    type_args: resolved_type_args,
                    args: written_args,
                    receiver: None,
                }
            }
            ExprKind::Lambda { .. } => {
                // A lifted initializer lambda renders its function identity,
                // exactly as a body lambda's capture-less value does.
                match self
                    .ownership
                    .init_lambdas()
                    .get(&(expr as *const Expr as usize))
                {
                    Some(site) => ValueKind::Closure {
                        site: *site,
                        captures: Vec::new(),
                    },
                    None => ValueKind::Aggregate,
                }
            }
            _ => ValueKind::Aggregate,
        };
        Value::new(ty, kind)
    }

    /// The `std.fmt.text` ffi signature a module-initializer callee names.
    ///
    /// A real `ffi` declaration wins over the value-head field fallback,
    /// exactly as it does in a body. Only the exact `std.fmt.text` path and
    /// its imported aliases resolve.
    fn init_text_ffi_name(&self, module: &Module, callee: &Expr) -> Option<String> {
        let (module_name, simple) = match &callee.kind {
            ExprKind::Name(name) => {
                let binding = module.import(name)?;
                if binding.poisoned {
                    return None;
                }
                (binding.module.clone(), binding.original.clone())
            }
            ExprKind::Qualified(path) if path.segments.len() >= 2 => {
                let simple = path.segments.last()?.clone();
                let module_name = path.segments[..path.segments.len() - 1].join(".");
                (module_name, simple)
            }
            _ => return None,
        };
        if module_name != "std.fmt" || simple != "text" {
            return None;
        }
        self.ffi_functions
            .get(&(module_name.clone(), simple.clone()))?;
        // Keep the qualified spelling so the emitter resolves this ffi, not a
        // same-named function of the initializing module.
        Some(format!("{module_name}.{simple}"))
    }

    /// The callable value a func-typed callee names, carrying its signature.
    ///
    /// Mirrors the body's call resolution: a bare or qualified name resolving
    /// to a func-typed module global, or a value projection resolving to a
    /// func-typed field, is the callable; the value's type is the resolved
    /// func signature, so the call renders through the callable and the
    /// argument conversions apply. A declared function path and a module path
    /// are not callables — they keep the named-call lowering.
    fn init_callable_value(&mut self, module: &Module, callee: &Expr) -> Option<Value> {
        let global = match &callee.kind {
            ExprKind::Name(name) => {
                clc_front::backend::init_graph::resolve_name_global(self.modules, module, name)
            }
            ExprKind::Qualified(name) => {
                clc_front::backend::init_graph::resolve_global(self.modules, module, name)
            }
            _ => None,
        };
        if let Some(global) = global {
            let identity = GlobalId::new(global.module, global.name);
            if let Some(info) = self.globals.get(&identity) {
                let func_ty = self.substitute(&info.ty);
                if matches!(func_ty.kind, TyKind::Func(_)) {
                    let mut callable = Value::new(
                        func_ty.clone(),
                        ValueKind::Place(Place::global(identity).with_type(func_ty)),
                    );
                    callable.occurrence = self.init_occurrence(callee);
                    return Some(callable);
                }
            }
        }
        // A projection (a member or element read) resolving to a func-typed
        // field is the callable; a path or literal is not.
        let read = self.lower_global(module, callee);
        if !matches!(
            read.kind,
            ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Index { .. }
        ) {
            return None;
        }
        let resolved = self.resolved_value_ty(&read);
        if matches!(resolved.kind, TyKind::Func(_)) {
            let mut callable = read;
            callable.ty = resolved;
            Some(callable)
        } else {
            None
        }
    }

    /// The receiver value of a module-level dot callee.
    ///
    /// The receiver is the callee's base for a member spelling and the
    /// segments before the called name for a qualified spelling. Both the
    /// dot-call receiver argument and the structural `len` fold read this
    /// value, and the read carries the projected field's type: the fold
    /// reports the field's extent and the call's argument conversions see the
    /// receiver's own signature.
    fn global_dot_receiver(&mut self, module: &Module, callee: &Expr) -> Option<Value> {
        match &callee.kind {
            ExprKind::Member { base, .. } => Some(self.lower_global(module, base)),
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                self.global_projected_read(module, &name.segments[..name.segments.len() - 1])
            }
            _ => None,
        }
    }

    /// The projected read a module-level qualified receiver path names.
    ///
    /// The path resolves like a read: a leading module path first, then a
    /// same-module or imported head, and the segments after the binding are
    /// field projections. The read carries the projected field's type, so a
    /// receiver that is a module-path binding is not mistaken for a callee. A
    /// path that names no binding has no read.
    fn global_projected_read(&mut self, module: &Module, segments: &[String]) -> Option<Value> {
        // A receiver path that names a loaded module is a module qualifier,
        // not a binding: a parent module's same-spelled export must not
        // become the receiver of the qualified call.
        if segments.len() >= 2 && self.modules.has_module(&segments.join(".")) {
            return None;
        }
        let path = clc_front::backend::ast::QualifiedName {
            segments: segments.to_vec(),
            span: clc_front::backend::span::Span::default(),
        };
        let global = clc_front::backend::init_graph::resolve_global(self.modules, module, &path)?;
        let identity = GlobalId::new(global.module, global.name);
        let mut ty = self
            .globals
            .get(&identity)
            .map(|info| info.ty.clone())
            .unwrap_or_else(Ty::unknown);
        let mut projections: Vec<Projection> = Vec::new();
        for segment in &global.fields {
            projections.push(Projection::Field(segment.clone()));
            ty = self.field_type(&ty, segment);
        }
        Some(Value::new(
            ty.clone(),
            ValueKind::Place(Place {
                base: PlaceBase::Global(identity),
                projections,
                ty,
            }),
        ))
    }

    /// The extent a fixed-array `len` operand folds to, when it folds.
    ///
    /// A fixed-array length is a structural property: the fold reads no
    /// runtime value, so the operand's stores never emit and its operands
    /// are never evaluated, exactly as the function path's structural fold
    /// drops them. A slice or an owned `Array` yields `None`, because their
    /// length is a runtime field. Both the dot spelling and the free `len`
    /// spelling fold through this rule.
    fn fixed_array_len_extent(&self, receiver: &Value) -> Option<usize> {
        let ty = self.resolved_value_ty(receiver);
        match &ty.kind {
            TyKind::Array { extents, .. } => extents.first().and_then(|size| *size),
            _ => None,
        }
    }

    /// Lowers a module-level call that names a compiler intrinsic.
    ///
    /// Mirrors the function path's rule: a user or `ffi` declaration of the
    /// name keeps its own symbol, and only the receiver-taking `len` spelling
    /// and the three view builders lower as intrinsics. The emission walk
    /// stores an impure operand once where the construction is evaluated, so
    /// no operand binds here, where the enclosing choice is not yet known.
    fn lower_global_intrinsic(
        &mut self,
        module: &Module,
        callee: &Expr,
        type_args: &[clc_front::backend::ast::Type],
        args: &[clc_front::backend::ast::Arg],
    ) -> Option<Value> {
        let name = self.global_intrinsic_call(module, callee)?;
        if name == "len" {
            // The dot spelling takes the receiver; the module-qualified free
            // spelling takes its first argument.
            let dot = self.global_dot_callee(module, callee);
            let operand = if dot {
                self.global_dot_receiver(module, callee)?
            } else {
                let argument = args.first()?;
                self.lower_global(module, &argument.value)
            };
            // A fixed-array place folds to its extent before any
            // materialization: the fold reads no runtime value, so the
            // receiver's stores never emit and its operands are never
            // evaluated, exactly as the function path's structural fold drops
            // them. A slice or an owned `Array` keeps its operand, because
            // their length is a runtime field. A call or literal keeps its
            // evaluation because it may have effects.
            let foldable = dot
                || matches!(
                    args.first().map(|argument| &argument.value.kind),
                    Some(ExprKind::Name(_) | ExprKind::Qualified(_))
                );
            if foldable {
                if let Some(extent) = self.fixed_array_len_extent(&operand) {
                    return Some(Value::new(Ty::usize_ty(), ValueKind::Int(extent as i128)));
                }
            }
            return Some(Value::new(
                Ty::usize_ty(),
                ValueKind::Intrinsic {
                    name: "len".to_owned(),
                    args: vec![operand],
                    type_arg: None,
                },
            ));
        }
        let explicit: Vec<Ty> = type_args.iter().map(|ty| self.resolve_written(ty)).collect();
        let lowered: Vec<Value> = args
            .iter()
            .map(|arg| self.lower_global(module, &arg.value))
            .collect();
        // The view's element is one step of iteration over the source: whole
        // rows for a multi-extent source, the scalar for a single-extent one.
        let source_element = lowered
            .first()
            .map(|value| self.substitute(&value.ty).iterated_element());
        // An explicit type argument fixes the view's element, so it must name
        // the source's element exactly, exactly as the function path requires.
        if name == "slice" {
            if let (Some(explicit_ty), Some(source_element)) =
                (explicit.first(), source_element.as_ref())
            {
                if !source_element.is_unknown() && explicit_ty != source_element {
                    if let Some(source) = lowered.first() {
                        self.reports.push(
                            clc_front::backend::diag::Diagnostic::error(
                                "E10200",
                                format!(
                                    "cannot convert '{}' to '{}' implicitly",
                                    self.substitute(&source.ty).display(),
                                    view_type(explicit_ty.clone()).display()
                                ),
                                type_args[0].span,
                            )
                            .with_help("use an explicit cast `T(expr)`"),
                        );
                    }
                }
            }
        }
        let type_arg = explicit
            .first()
            .cloned()
            .or_else(|| source_element.filter(|element| !element.is_unknown()));
        let is_raw_str = name == "rawStr";
        let result = if is_raw_str {
            Ty {
                kind: TyKind::Str,
                nullable: false,
            }
        } else {
            view_type(type_arg.clone().unwrap_or_else(Ty::unknown))
        };
        Some(Value::new(
            result,
            ValueKind::Intrinsic {
                name,
                args: lowered,
                type_arg: if is_raw_str { None } else { type_arg },
            },
        ))
    }

    /// The compiler intrinsic a module-level call names, when it names one.
    ///
    /// A user or `ffi` declaration of the name keeps its own symbol, exactly
    /// as the function path resolves the call; the view builders and the
    /// receiver-taking `len` are the intrinsics a module initializer can
    /// spell.
    fn global_intrinsic_call(&mut self, module: &Module, callee: &Expr) -> Option<String> {
        let written = qualified_callee_name(callee);
        let name = written.rsplit('.').next().unwrap_or(&written);
        if !matches!(name, "len" | "rawSlice" | "rawStr" | "slice") {
            return None;
        }
        // A module path that ends at the final segment names that module's
        // declaration. Only the compiler intrinsic there lowers as the
        // built-in helper; a user or `ffi` declaration of the same simple
        // name keeps its own symbol. A path that ends earlier is a dot call on
        // a module binding, so the simple-name shadow checks below apply.
        let module_path = match &callee.kind {
            ExprKind::Qualified(target) if target.segments.len() >= 2 => {
                self.global_module_prefix(&target.segments)
                    .filter(|split| split + 1 == target.segments.len())
                    .map(|split| target.segments[..split].join("."))
            }
            _ => None,
        };
        if let Some(module_path) = module_path {
            let intrinsic = self
                .modules
                .module(&module_path)
                .and_then(|target| target.decl(name))
                .is_some_and(|decl| matches!(decl.kind, clc_front::backend::load::DeclKind::Intrinsic));
            if !intrinsic {
                return None;
            }
        } else if self.ffi_callee_signature(name).is_some()
            || self
                .functions
                .keys()
                .any(|(_, simple)| simple.as_str() == name)
        {
            return None;
        }
        if self.init_callable_value(module, callee).is_some() {
            return None;
        }
        Some(name.to_owned())
    }

    /// The length of the longest leading module path in a qualified name.
    ///
    /// The search runs from the longest candidate down so a nested module wins
    /// over its parent's prefix. A single-segment module counts as a path.
    fn global_module_prefix(&self, segments: &[String]) -> Option<usize> {
        (1..segments.len())
            .rev()
            .find(|split| self.modules.has_module(&segments[..*split].join(".")))
    }

    /// True when a module-initializer callee is a dot call.
    ///
    /// The leading segments must name a module and the final segment a
    /// declaration in it for the callee to be a module-qualified free call.
    /// When the module prefix ends earlier, the next segment is a module
    /// binding and the rest are its members, so the callee is a dot call on
    /// that binding. A `Member` callee always has a receiver.
    fn global_dot_callee(&self, module: &Module, callee: &Expr) -> bool {
        match &callee.kind {
            ExprKind::Member { .. } => true,
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                if let Some(split) = self.global_module_prefix(&name.segments) {
                    return split + 1 < name.segments.len();
                }
                // No module path: a module-level binding head followed by its
                // members is a dot call on that binding.
                let receiver = clc_front::backend::ast::QualifiedName {
                    segments: name.segments[..name.segments.len() - 1].to_vec(),
                    span: name.span,
                };
                clc_front::backend::init_graph::resolve_global(self.modules, module, &receiver).is_some()
            }
            _ => false,
        }
    }

    /// Writes every prepared body in the front end's order: user functions
    /// in module and source order, then one body per generic instance, then
    /// the lifted lambdas (once when shared, once per enclosing instance when
    /// the body mentions a parameter).
    pub(super) fn emit_bodies(&mut self) {
        for (body, plan) in self.concrete.iter().zip(self.plans) {
            match body.origin() {
                Origin::Declared { module, name } | Origin::Instance { module, name, .. } => {
                    let Some(decl) = self.functions.get(&(module.clone(), name.clone())).map(|info| info.decl) else {
                        continue;
                    };
                    self.emit_function(&FuncInfo { module: module.clone(), decl }, body, plan);
                }
                Origin::Lifted { .. } => self.emit_lifted_function(body, plan),
            }
        }
    }

    /// Writes the callback environment stack, trampolines, and wrappers.
    ///
    /// The stack is a linked list of caller-frame nodes; no heap allocation is
    /// involved. One trampoline is emitted per capturing callback and one
    /// wrapper per hook call site. Both are `static`: they are reached only
    /// through the generated call, never by name from another unit.
    pub(super) fn emit_hook_support(&mut self) {
        let wrappers = self.ownership.hook_wrappers();
        if wrappers.is_empty() {
            return;
        }
        // The environment-stack support exists for the program's hook
        // lambdas, so each of its items is mapped to the first one's line.
        let first_site = wrappers
            .first()
            .and_then(|wrapper| wrapper.callbacks.first())
            .map(|callback| callback.closure.id);
        let support_line = |emitter: &mut Self| {
            if let Some(site) = first_site {
                emitter.emit_lambda_line_directive(site);
            }
        };
        support_line(self);
        self.push("struct ClHookEnvNode {");
        self.push("    unsigned long id;");
        self.push("    void *env;");
        self.push("    struct ClHookEnvNode *prev;");
        self.push("};");
        support_line(self);
        self.push("static struct ClHookEnvNode *cl_hook_env_top;");
        support_line(self);
        self.push(
            "static void cl_hook_env_push(struct ClHookEnvNode *node, unsigned long id, void *env)",
        );
        self.push("{");
        self.push("    node->id = id;");
        self.push("    node->env = env;");
        self.push("    node->prev = cl_hook_env_top;");
        self.push("    cl_hook_env_top = node;");
        self.push("}");
        support_line(self);
        self.push("static void cl_hook_env_pop(struct ClHookEnvNode *node)");
        self.push("{");
        self.push("    cl_hook_env_top = node->prev;");
        self.push("}");
        support_line(self);
        self.push("static void *cl_hook_env_find(unsigned long id)");
        self.push("{");
        self.push("    struct ClHookEnvNode *node = cl_hook_env_top;");
        self.push("    while (node) {");
        self.push("        if (node->id == id) { return node->env; }");
        self.push("        node = node->prev;");
        self.push("    }");
        self.push("    return 0;");
        self.push("}");
        self.push("");
        let mut emitted_trampolines = BTreeSet::new();
        for wrapper in wrappers {
            for callback in &wrapper.callbacks {
                if !emitted_trampolines.insert(callback.hook_id) {
                    continue;
                }
                self.emit_hook_trampoline(callback);
            }
        }
        for wrapper in wrappers {
            self.emit_hook_wrapper(wrapper);
        }
    }

    /// The C symbol of one callback trampoline.
    fn hook_trampoline_symbol(&self, callback: &HookCallback) -> String {
        format!("cl_hooktramp_{}", callback.hook_id)
    }

    /// The exact declared signature of one callback trampoline.
    ///
    /// The trampoline is the function pointer the C hook receives, so its
    /// parameters and return use the `ffi` ABI spelling. The accepted
    /// signature set guarantees the lifted lambda's language spelling is
    /// ABI-compatible; on m68k `LONG` and `i32` are distinct C spellings of
    /// the same width, and only the ABI spelling converts to the hook's
    /// function-pointer type without a warning.
    fn hook_trampoline_signature(&self, callback: &HookCallback) -> String {
        let closure = &callback.closure;
        let params: Vec<String> = closure
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| self.ffi_c_declarator(ty, &format!("a{index}")))
            .collect();
        self.ffi_function_declarator(
            &closure.returns,
            params,
            &self.hook_trampoline_symbol(callback),
        )
    }

    /// Writes the trampoline that finds its environment and calls the lambda.
    fn emit_hook_trampoline(&mut self, callback: &HookCallback) {
        let signature = self.hook_trampoline_signature(callback);
        self.emit_lambda_line_directive(callback.closure.id);
        self.push(&format!("static {signature}"));
        self.push("{");
        self.push(&format!(
            "    struct ClEnv_{} *__env = (struct ClEnv_{} *)cl_hook_env_find({});",
            callback.hook_id, callback.hook_id, callback.hook_id
        ));
        self.push("    if (!__env) {");
        self.push(
            "        cl_trap(\"E11215\", \"callback invoked after its C hook returned\");",
        );
        self.push("    }");
        let arguments: Vec<String> = callback
            .closure
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                let name = format!("a{index}");
                let language = c_type(&self.substitute(ty), self.types);
                let abi = self.ffi_c_type(ty);
                if language == abi {
                    name
                } else if matches!(ty.kind, TyKind::Func(_)) {
                    // A function-pointer parameter uses the same
                    // `void (*)(void)` intermediate the call boundary uses,
                    // so the strict `-Wcast-function-type` warning stays off.
                    format!("({language})(void (*)(void))({name})")
                } else {
                    format!("({language})({name})")
                }
            })
            .collect();
        let arguments = if arguments.is_empty() {
            "__env".to_owned()
        } else {
            format!("__env, {}", arguments.join(", "))
        };
        if callback.closure.returns.is_void() {
            self.push(&format!("    cl_lambda_{}({arguments});", callback.hook_id));
        } else {
            let language = c_type(
                &self.substitute(&callback.closure.returns),
                self.types,
            );
            let abi = self.ffi_c_type(&callback.closure.returns);
            let cast = if language == abi {
                String::new()
            } else {
                format!("({abi})")
            };
            self.push(&format!(
                "    return {cast}cl_lambda_{}({arguments});",
                callback.hook_id
            ));
        }
        self.push("}");
        self.push("");
    }

    /// The parameter declarations of a hook wrapper.
    ///
    /// The original `ffi` parameters keep their ABI spelling, so the wrapper
    /// forwards exactly what the C prototype expects. Each callback adds one
    /// pointer to its generated environment struct.
    fn hook_wrapper_params(&self, wrapper: &HookWrapper) -> Vec<String> {
        let mut params: Vec<String> = wrapper
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| self.ffi_c_declarator(ty, &format!("p{index}")))
            .collect();
        for (index, callback) in wrapper.callbacks.iter().enumerate() {
            params.push(format!(
                "struct ClEnv_{} *env{index}",
                callback.hook_id
            ));
        }
        params
    }

    /// Writes one wrapper that installs the callback environments and forwards.
    fn emit_hook_wrapper(&mut self, wrapper: &HookWrapper) {
        let signature =
            self.ffi_function_declarator(&wrapper.returns, self.hook_wrapper_params(wrapper), &wrapper.name);
        if let Some(callback) = wrapper.callbacks.first() {
            self.emit_lambda_line_directive(callback.closure.id);
        }
        self.push(&format!("static {signature}"));
        self.push("{");
        if !wrapper.returns.is_void() {
            self.push(&format!(
                "    {};",
                self.ffi_c_declarator(&wrapper.returns, "__cl_hook_result")
            ));
        }
        for (index, callback) in wrapper.callbacks.iter().enumerate() {
            self.push(&format!("    struct ClHookEnvNode n{index};"));
            self.push(&format!(
                "    cl_hook_env_push(&n{index}, {}, env{index});",
                callback.hook_id
            ));
        }
        let args: Vec<String> = (0..wrapper.params.len())
            .map(|index| format!("p{index}"))
            .collect();
        let call = format!("{}({})", wrapper.callee, args.join(", "));
        if wrapper.returns.is_void() {
            self.push(&format!("    {call};"));
        } else {
            self.push(&format!("    __cl_hook_result = {call};"));
        }
        for index in (0..wrapper.callbacks.len()).rev() {
            self.push(&format!("    cl_hook_env_pop(&n{index});"));
        }
        if !wrapper.returns.is_void() {
            self.push("    return __cl_hook_result;");
        }
        self.push("}");
        self.push("");
    }

    /// The declaration of a name with an `ffi` ABI return type.
    ///
    /// A function-pointer return nests inside the declarator, exactly as the
    /// language declarator does, so an accepted callback or wrapper signature
    /// cannot produce `ret (*)(args) name(...)`.
    fn ffi_function_declarator(&self, returns: &Ty, params: Vec<String>, name: &str) -> String {
        let params = if params.is_empty() {
            vec!["void".to_owned()]
        } else {
            params
        };
        if let TyKind::Func(signature) = &self.substitute(returns).kind {
            let pointer = format!("(*{name}({}))", params.join(", "));
            let nested: Vec<String> = signature
                .params
                .iter()
                .enumerate()
                .map(|(index, param)| self.ffi_c_declarator(&param.ty, &format!("a{index}")))
                .collect();
            return self.ffi_function_declarator(&signature.returns, nested, &pointer);
        }
        format!("{} {name}({})", self.ffi_c_type(returns), params.join(", "))
    }

    /// The declaration of a name with an `ffi` ABI type.
    fn ffi_c_declarator(&self, ty: &Ty, name: &str) -> String {
        if let TyKind::Func(signature) = &self.substitute(ty).kind {
            let nested: Vec<String> = signature
                .params
                .iter()
                .enumerate()
                .map(|(index, param)| self.ffi_c_declarator(&param.ty, &format!("a{index}")))
                .collect();
            return self.ffi_function_declarator(
                &signature.returns,
                nested,
                &format!("(*{name})"),
            );
        }
        format!("{} {name}", self.ffi_c_type(ty))
    }

    /// Writes the `int main(void)` stub that runs inits then the user `main`.
    pub(super) fn emit_entry_stub(&mut self) {        let inits: Vec<String> = self
            .init_order()
            .into_iter()
            .map(|module| format!("    cl_init_{}();", mangle_module(&module)))
            .collect();
        let main = self
            .resolve_function("main")
            .map(|info| self.function_symbol(&info.module, "main"));
        // A module-private function is emitted `static`, so a helper no caller
        // reaches would fail `-Wunused-function`. Referencing each private
        // function once from the entry stub keeps the definition used without
        // a compiler extension. The reference is an address read inside a
        // `sizeof`, which is portable: both GCC and vbcc accept it, whereas a
        // bare `(void)fn;` cast is flagged by vbcc as a no-effect statement.
        let references = self.private_function_references();
        // The entry stub stands for the program's `main` declaration.
        if let Some(span) = self.resolve_function("main").map(|info| info.decl.span) {
            self.emit_line_directive(span);
        }
        self.push("int main(void)");
        self.push("{");
        for line in inits {
            self.push(&line);
        }
        for symbol in references {
            self.push(&format!("    if (sizeof(&{symbol})) {{ }}"));
        }
        match main {
            Some(symbol) => self.push(&format!("    return {symbol}();")),
            None => self.push("    return 0;"),
        }
        self.push("}");
        self.push("");
    }

    /// The C symbols of every module-private function and generic instance.
    ///
    /// A generic template is not defined on its own, so only its concrete
    /// instances are referenced. An exported function already has external
    /// linkage and never triggers the unused-function warning.
    fn private_function_references(&self) -> Vec<String> {
        let mut symbols: Vec<String> = Vec::new();
        for info in self.functions.values() {
            if info.decl.exported || !info.decl.type_params.is_empty() {
                continue;
            }
            symbols.push(self.function_symbol(&info.module, &info.decl.name));
        }
        for (_, name, key) in self.instance_bodies() {
            symbols.push(self.instance_symbol(name, key));
        }
        for emission in self.lifted_emissions() {
            symbols.push(emission.symbol());
        }
        symbols
    }

    /// Every helper symbol this program's unit will define, computed before
    /// emission from the same sources the emission phases read: the Box helper
    /// pair of each boxed element key, the zero helper of every struct unit
    /// and slice element, every lifted lambda and specialization, and, when
    /// any hook wrapper exists, the environment-stack support, each
    /// trampoline, and each wrapper.
    pub(super) fn generated_helper_symbols(&self) -> BTreeSet<String> {
        let mut symbols: BTreeSet<String> = BTreeSet::new();
        for element in self.ownership.boxes() {
            let key = type_key(element);
            symbols.insert(format!("cl_box_alloc__{key}"));
            symbols.insert(format!("cl_box_drop__{key}"));
        }
        for unit in self.struct_units() {
            symbols.insert(format!("cl_zero_{}", unit.symbol));
        }
        let (struct_helpers, array_helpers) = self.planned_drop_helpers();
        for (key, _) in struct_helpers {
            symbols.insert(format!("cl_drop__{key}"));
        }
        for (key, _) in array_helpers {
            symbols.insert(format!("cl_drop_arr__{key}"));
        }
        for (key, _) in self.slice_element_types() {
            symbols.insert(format!("cl_zero_ClSlice_{key}"));
        }
        for emission in self.lifted_emissions() {
            symbols.insert(emission.symbol());
        }
        let wrappers = self.ownership.hook_wrappers();
        if !wrappers.is_empty() {
            for name in ["cl_hook_env_top", "cl_hook_env_push", "cl_hook_env_pop", "cl_hook_env_find"] {
                symbols.insert(name.to_owned());
            }
            for wrapper in wrappers {
                symbols.insert(wrapper.name.clone());
                for callback in &wrapper.callbacks {
                    symbols.insert(self.hook_trampoline_symbol(callback));
                }
            }
        }
        symbols
    }

    /// The lifted lambda emissions this program needs, in the front end's
    /// order.
    ///
    /// A lifted function in a non-generic declaration, or one whose types never
    /// mention an enclosing parameter, keeps the single shared emission. A
    /// lifted function that mentions a parameter is emitted once per recorded
    /// enclosing specialization; with no recorded instance it is not emitted at
    /// all, because its body cannot be spelled with an unresolved parameter.
    /// The prepared program lists each (site, instance) once, so a site the
    /// loop's speculative pass lowered twice never redefines the environment
    /// struct, the closure typedef, or the lifted function.
    pub(super) fn lifted_emissions(&self) -> Vec<LiftedEmission<'a>> {
        self.concrete
            .iter()
            .filter_map(|body| {
                let Origin::Lifted { site, .. } = body.origin() else {
                    return None;
                };
                let capturing = self
                    .sema
                    .closures()
                    .get(site)
                    .is_some_and(|closure| !closure.captures.is_empty());
                Some(LiftedEmission {
                    function: &self.ownership.functions()[body.function()],
                    body,
                    site: *site,
                    capturing,
                })
            })
            .collect()
    }

}

/// One lifted lambda emission: the lifted function, its prepared body, its
/// site and whether it captures.
pub(super) struct LiftedEmission<'a> {
    /// The lifted function to write.
    pub(super) function: &'a clc_front::backend::ir::Function,
    /// The prepared body: the enclosing instance's key and substitution for
    /// a specialization (none for a shared emission) and the concrete types.
    pub(super) body: &'a ConcreteBody,
    /// The lambda site the lifted function came from.
    site: usize,
    /// True when the lambda captures at least one binding.
    capturing: bool,
}

impl LiftedEmission<'_> {
    /// The C symbol of the lifted function.
    fn symbol(&self) -> String {
        match self.body.key() {
            Some(key) => format!("cl_lambda_{}__{key}", self.site),
            None => format!("cl_lambda_{}", self.site),
        }
    }
}

/// The parameter of an array drop helper: a pointer to the array's first
/// element (`E *name`), or to its first row (`E (*name)[M]...`) for an array
/// of more than one extent, the type an array argument converts to.
fn decayed_array_parameter(ty: &Ty, name: &str, table: Spelling<'_>) -> String {
    let TyKind::Array { element, extents } = &ty.kind else {
        return String::new();
    };
    if extents.len() > 1 {
        let row = Ty::array((**element).clone(), extents[1..].to_vec());
        return pointer_to_array_declarator(&row, name, table).unwrap_or_default();
    }
    let base = c_type(element, table);
    if base.ends_with('*') {
        format!("{base}*{name}")
    } else {
        format!("{base} *{name}")
    }
}

/// One struct definition to emit: a non-generic struct or a generic instance.
pub(super) struct StructUnit {
    /// The C symbol of the struct.
    pub(super) symbol: String,
    /// The fields in declaration order, with any instance substitution applied.
    fields: Vec<(String, Ty, bool)>,
    /// Symbols of the structs this definition embeds by value, which must be
    /// defined first.
    pub(super) deps: Vec<String>,
}

/// Adds the symbol of every aggregate type `ty` embeds by value.
///
/// A pointer, handle, function pointer, or slice does not embed its referent,
/// so only a struct and a fixed array contribute.
fn collect_value_deps(ty: &Ty, deps: &mut Vec<String>, table: Spelling<'_>) {
    match &ty.kind {
        TyKind::Struct(..) => deps.push(c_type(ty, table)),
        TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
            collect_value_deps(element, deps, table);
        }
        _ => {}
    }
}

/// Orders struct definitions so a by-value dependency precedes its user.
///
/// The order is the one a repeated scan gives: each pass defines, in input
/// order, every unit whose dependencies are all defined, counting those
/// defined earlier in the same pass. A unit's pass is therefore one more
/// than the latest pass among the dependencies that follow it in the input,
/// and the same as the latest among those that precede it:
/// `pass(u) = max(1, max over d of pass(d) + [d follows u])`. The passes are
/// computed in one traversal of the dependency graph in dependency order and
/// the units sorted by `(pass, input index)`, so the cost is linear in the
/// units and their dependencies. A unit that depends on itself through other
/// units (a cycle the checker rejects, so a valid program has none), or on
/// such a unit, never becomes ready; those keep their input order at the
/// end, as the repeated scan left them.
pub(super) fn order_struct_units(units: Vec<StructUnit>) -> Vec<StructUnit> {
    let index: HashMap<&str, usize> = units.iter().enumerate().map(|(at, unit)| (unit.symbol.as_str(), at)).collect();
    let mut graph = clc_front::backend::types::Graph::new(units.len());
    for (at, unit) in units.iter().enumerate() {
        for dep in &unit.deps {
            if let Some(&target) = index.get(dep.as_str()) {
                if target != at {
                    graph.add_edge(at, target);
                }
            }
        }
    }
    // Components come out with every component a unit depends on before
    // it, so each unit's dependencies have their passes when it is reached.
    let mut pass: Vec<Option<usize>> = vec![None; units.len()];
    for component in graph.components() {
        if graph.is_cyclic(&component) {
            continue;
        }
        let at = component[0];
        let mut own = Some(1usize);
        for &dep in graph.successors(at) {
            own = match (own, pass[dep]) {
                (Some(current), Some(theirs)) => Some(current.max(theirs + usize::from(dep > at))),
                _ => None,
            };
        }
        pass[at] = own;
    }
    let mut ready: Vec<(usize, usize)> = Vec::new();
    let mut never: Vec<usize> = Vec::new();
    for (at, slot) in pass.iter().enumerate() {
        match slot {
            Some(p) => ready.push((*p, at)),
            None => never.push(at),
        }
    }
    ready.sort_unstable();
    let order: Vec<usize> = ready.into_iter().map(|(_, at)| at).chain(never).collect();
    let mut slots: Vec<Option<StructUnit>> = units.into_iter().map(Some).collect();
    order.into_iter().filter_map(|at| slots[at].take()).collect()
}

/// The simple name a callee expression carries, for a program-level call.
fn callee_name(callee: &Expr) -> Option<String> {
    match &callee.kind {
        ExprKind::Name(name) => Some(name.clone()),
        ExprKind::Qualified(name) => name.segments.last().cloned(),
        ExprKind::Member { name, .. } => Some(name.clone()),
        _ => None,
    }
}

/// The callee name of a program-level call, keeping a module path whole.
///
/// A module-qualified free-function call names the loaded module's declaration,
/// so every segment is kept and a same-named function of the caller's module
/// never displaces it. A member callee carries its receiver separately, so it
/// keeps the simple member name.
fn qualified_callee_name(callee: &Expr) -> String {
    match &callee.kind {
        ExprKind::Qualified(name) if name.segments.len() >= 2 => name.segments.join("."),
        _ => callee_name(callee).unwrap_or_default(),
    }
}

/// True when a value is a guard-free, effect-free constant shape.
///
/// The constant evaluator alone also folds division/remainder (including the
/// `MIN / -1` trap), float-to-integer casts, conditionals, materialized
/// temporaries, and short-circuit operands whose current emission carries a
/// guard or an evaluated side effect. The data-template path removes the
/// per-element statements, so it accepts only a literal, a non-float
/// scalar-to-scalar cast, and `Neg`/`BitNot`/`Not` over another accepted
/// value. Everything else keeps the existing guard-bearing path.
fn guard_free_constant(value: &Value) -> bool {
    fn non_float_scalar(ty: &Ty) -> bool {
        matches!(
            ty.kind,
            TyKind::Scalar(scalar)
                if !matches!(scalar, ScalarType::F32 | ScalarType::F64)
        )
    }
    match &value.kind {
        ValueKind::Int(_) | ValueKind::Bool(_) | ValueKind::Char(_) => true,
        ValueKind::Cast { value: inner, .. } => {
            non_float_scalar(&value.ty)
                && non_float_scalar(&inner.ty)
                && guard_free_constant(inner)
        }
        ValueKind::Unary {
            op: UnaryOp::Neg | UnaryOp::BitNot | UnaryOp::Not,
            operand,
        } => guard_free_constant(operand),
        _ => false,
    }
}

/// True when a module array value has an element-wise fill form.
///
/// A literal, a place (or a member or index projection over one), and a
/// conditional whose arms are fillable all have an element-wise form. A call
/// result has one too, because the fill binds it into an init local first:
/// a fixed-array-returning call writes through a hidden destination, and a
/// call that a projection reads through is bound for the same reason, so no
/// element store re-evaluates it.
fn fills_element_wise(value: &Value) -> bool {
    match &value.kind {
        ValueKind::ArrayLit { .. } | ValueKind::Place(_) => true,
        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => fills_element_wise(base),
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => fills_element_wise(then_value) && fills_element_wise(else_value),
        _ => false,
    }
}

/// One element value of a filled array.
///
/// A literal contributes its listed element, else its fill; an omitted
/// element keeps the zero state the global declaration starts from (`None`).
/// A conditional selects each element from its chosen arm, and any other form
/// is place-rooted, so the element reads the base at the constant index.
fn fill_element_value(value: &Value, index: usize, element_ty: &Ty) -> Option<Value> {
    match &value.kind {
        ValueKind::ArrayLit { elements, fill } => {
            elements.get(index).cloned().or_else(|| fill.as_deref().cloned())
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => Some(Value::new(
            element_ty.clone(),
            ValueKind::Conditional {
                condition: condition.clone(),
                then_value: Box::new(fill_element_value(then_value, index, element_ty)?),
                else_value: Box::new(fill_element_value(else_value, index, element_ty)?),
            },
        )),
        _ => Some(Value::new(
            element_ty.clone(),
            ValueKind::Index {
                base: Box::new(value.clone()),
                index: Box::new(Value::new(Ty::usize_ty(), ValueKind::Int(index as i128))),
            },
        )),
    }
}

/// The local name a stored init read names, when the value is one.
///
/// The materializing walk spells the read of an init local it stored as a
/// bare place. Only the walk and the fill preparation create those locals — a
/// module initializer has no source locals — so a place over an `__cl_itmp`
/// name is exactly a value some step already stored, and a caller can reuse
/// the stored read instead of storing a second copy.
fn stored_init_read_name(value: &Value) -> Option<String> {
    let ValueKind::Place(place) = &value.kind else {
        return None;
    };
    if !place.projections.is_empty() {
        return None;
    }
    match &place.base {
        PlaceBase::Local(name) if name.starts_with("__cl_itmp") => Some(name.clone()),
        _ => None,
    }
}

impl<'a> Emitter<'a> {
    /// The class of an initializer operand, from its lowered value.
    ///
    /// The walk orders an initializer's operands with the same rule as a
    /// function body ([`clc_front::backend::own::pin_positions`]), but it reads lowered
    /// values instead of source expressions:
    ///
    /// - an **effect** is a call, a closure call, a template, an update, an
    ///   intrinsic other than `sizeof`, `offsetof`, `len`, and `embed`, or a
    ///   volatile access (a `volatile` global or an overlay field);
    /// - a **trap** is a run-time index, a `/` or `%` whose divisor is not a
    ///   constant other than `0` and `-1`, or a float-to-integer conversion;
    /// - a **stable** value is a literal, a `const` global, a function or enum
    ///   member, a capture-less lambda, or an init local some step already
    ///   stored (or a field or constant element of one), and any pure,
    ///   non-trapping operator or cast over stable parts;
    /// - every other value, a global's read included, is a **read**: the
    ///   initializer runs once, so the cautious class costs little.
    ///
    /// An effect anywhere makes the whole value one, then a trap; the value is
    /// stable only when every part is.
    fn classify_value(&self, value: &Value) -> OperandClass {
        use OperandClass::*;
        match &value.kind {
            ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_) => Stable,
            ValueKind::Place(place) => self.classify_init_place(place),
            // A field or constant element of an init local is as stable as
            // the local: no other operand can name or lend it.
            ValueKind::Member { base, .. } if self.init_local_projection(value) => self.classify_value(base),
            ValueKind::Member { base, .. } => {
                if self.init_reaches_overlay(&self.substitute(&base.ty)) {
                    Effect
                } else {
                    self.classify_value(base).join(Read)
                }
            }
            ValueKind::Index { base, index } => {
                let parts = self.classify_value(base).join(self.classify_value(index));
                match (self.init_index_in_range(base, index), self.init_local_projection(value)) {
                    (true, true) => parts,
                    (true, false) => parts.join(Read),
                    (false, _) => parts.join(Trap),
                }
            }
            ValueKind::Unary { op, operand } => match op {
                _ if op.is_update() => Effect,
                UnaryOp::Not | UnaryOp::BitNot | UnaryOp::Neg => self.classify_value(operand),
                _ => self.classify_value(operand).join(Read),
            },
            ValueKind::Binary { op, left, right } => {
                let parts = self.classify_value(left).join(self.classify_value(right));
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) && !safe_init_divisor(right) {
                    parts.join(Trap)
                } else {
                    parts
                }
            }
            ValueKind::Cast { value: inner, .. } => {
                let class = self.classify_value(inner);
                let target = self.substitute(&value.ty);
                let source = self.substitute(&inner.ty);
                if target.is_integer() && source.is_numeric() && !source.is_integer() {
                    class.join(Trap)
                } else {
                    class
                }
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => self
                .classify_value(condition)
                .join(self.classify_value(then_value))
                .join(self.classify_value(else_value)),
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .fold(Stable, |class, (_, field)| class.join(self.classify_value(field))),
            ValueKind::ArrayLit { elements, fill } => elements
                .iter()
                .chain(fill.as_deref())
                .fold(Stable, |class, element| class.join(self.classify_value(element))),
            ValueKind::Intrinsic { name, args, .. } => match name.as_str() {
                "sizeof" | "offsetof" | "embed" => Stable,
                "len" => args.first().map_or(Stable, |arg| self.classify_value(arg)),
                _ => Effect,
            },
            // A module initializer's lambda captures nothing, so its value is
            // the lifted function's identity.
            ValueKind::Closure { captures, .. } => captures
                .iter()
                .fold(Stable, |class, capture| class.join(self.classify_value(capture))),
            ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Template(_)
            | ValueKind::Materialize { .. }
            | ValueKind::DiscardThen { .. } => Effect,
            ValueKind::Temp(_) | ValueKind::Aggregate => Read,
        }
    }

    /// The class of a place an initializer reads.
    ///
    /// An init local the walk stored is written once, before any operand
    /// reads it, and a `const` global never changes, so both are stable; a
    /// `volatile` global or a path through an overlay struct is an access in
    /// its own right; any other place is a read.
    fn classify_init_place(&self, place: &Place) -> OperandClass {
        match &place.base {
            PlaceBase::Local(_) if place_reads_init_local(place) => OperandClass::Stable,
            PlaceBase::Global(id) => {
                let Some(global) = self.globals.get(id) else {
                    return OperandClass::Read;
                };
                if global.volatile || self.init_path_reaches_overlay(&global.ty, &place.projections) {
                    return OperandClass::Effect;
                }
                let constant = self
                    .modules
                    .module(&id.module)
                    .and_then(|module| module.decl(&id.name))
                    .is_some_and(|decl| decl.kind == clc_front::backend::load::DeclKind::Const);
                if constant && place.projections.is_empty() {
                    OperandClass::Stable
                } else {
                    OperandClass::Read
                }
            }
            _ => OperandClass::Read,
        }
    }

    /// True when a value reads a field or constant element of an init local
    /// without stepping through a pointer.
    ///
    /// A `raw` pointer or a box the local holds points at storage another
    /// operand can change, so a read through one is an ordinary read.
    fn init_local_projection(&self, value: &Value) -> bool {
        let through_pointer =
            |base: &Value| matches!(self.substitute(&base.ty).kind, TyKind::Raw(_) | TyKind::Box(_));
        match &value.kind {
            ValueKind::Place(place) => place_reads_init_local(place),
            ValueKind::Member { base, .. } => !through_pointer(base) && self.init_local_projection(base),
            ValueKind::Index { base, index } => {
                matches!(index.kind, ValueKind::Int(_)) && !through_pointer(base) && self.init_local_projection(base)
            }
            _ => false,
        }
    }

    /// True when an index is a constant inside a fixed array's extent, so the
    /// access needs no bounds check.
    fn init_index_in_range(&self, base: &Value, index: &Value) -> bool {
        match (&index.kind, &self.substitute(&base.ty).kind) {
            (ValueKind::Int(position), TyKind::Array { extents, .. }) => extents
                .first()
                .copied()
                .flatten()
                .is_some_and(|extent| u128::try_from(*position).is_ok_and(|at| at < extent as u128)),
            _ => false,
        }
    }

    /// True when walking a value in an eager position emits a runtime check
    /// as a statement of its own: a bounds check of a run-time index, a
    /// division check of a divisor that can fault, a float-to-integer range
    /// check, or a view-construction check. A lazily evaluated part (a
    /// short-circuit right side, a conditional's arms) embeds its checks and
    /// is not examined.
    fn init_value_emits_check(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Index { base, index } => {
                !self.init_index_in_range(base, index)
                    || self.init_value_emits_check(base)
                    || self.init_value_emits_check(index)
            }
            ValueKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                ..
            } => self.init_value_emits_check(left),
            ValueKind::Binary { op, left, right } => {
                (matches!(op, BinaryOp::Div | BinaryOp::Rem) && !safe_init_divisor(right))
                    || self.init_value_emits_check(left)
                    || self.init_value_emits_check(right)
            }
            ValueKind::Cast { value: inner, .. } => {
                let target = self.substitute(&value.ty);
                let source = self.substitute(&inner.ty);
                (target.is_integer() && source.is_numeric() && !source.is_integer())
                    || self.init_value_emits_check(inner)
            }
            ValueKind::Intrinsic { name, args, .. } => {
                name == "slice" || args.iter().any(|arg| self.init_value_emits_check(arg))
            }
            ValueKind::Conditional { condition, .. } => self.init_value_emits_check(condition),
            ValueKind::Call { args, receiver, .. } => receiver
                .as_deref()
                .into_iter()
                .chain(args)
                .any(|part| self.init_value_emits_check(part)),
            ValueKind::ClosureCall { callable, args } => std::iter::once(&**callable)
                .chain(args)
                .any(|part| self.init_value_emits_check(part)),
            ValueKind::Member { base, .. } => self.init_value_emits_check(base),
            ValueKind::Unary { operand, .. } => self.init_value_emits_check(operand),
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| self.init_value_emits_check(field)),
            ValueKind::ArrayLit { elements, fill } => elements
                .iter()
                .chain(fill.as_deref())
                .any(|element| self.init_value_emits_check(element)),
            ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                ValuePiece::Placeholder { value, .. } => self.init_value_emits_check(value),
                ValuePiece::Literal(_) => false,
            }),
            _ => false,
        }
    }

    /// True when a global path steps through an overlay struct, whose fields
    /// may be hardware registers that every access can change.
    fn init_path_reaches_overlay(&self, root: &Ty, projections: &[Projection]) -> bool {
        let mut ty = self.substitute(root);
        for projection in projections {
            if self.init_reaches_overlay(&ty) {
                return true;
            }
            let base = match &ty.kind {
                TyKind::Raw(inner) => (**inner).clone(),
                _ => ty.clone(),
            };
            ty = match projection {
                Projection::Field(field) => match self.types.instance_field(&base, field) {
                    Some(next) => self.substitute(&next),
                    None => return false,
                },
                Projection::Element(_) | Projection::ElementTemp(_) => base.iterated_element(),
            };
        }
        false
    }

    /// True when a member read's base is an overlay struct or a pointer to
    /// one.
    fn init_reaches_overlay(&self, base: &Ty) -> bool {
        match &base.kind {
            TyKind::Struct(name, _) => self.types.is_overlay(name),
            TyKind::Raw(inner) => self.init_reaches_overlay(inner),
            _ => false,
        }
    }
}

/// True when the order rule pins an operand of class `earlier` ahead of
/// later operands of the classes `later` (see [`pin_positions`]).
fn init_operand_pinned(earlier: OperandClass, later: &[OperandClass]) -> bool {
    let mut classes = Vec::with_capacity(later.len() + 1);
    classes.push(earlier);
    classes.extend_from_slice(later);
    pin_positions(&classes)[0]
}

/// True when a place is an init local the walk stored.
///
/// A projection recorded on the place carries no step types, so it could
/// step through a pointer; only the bare local counts.
fn place_reads_init_local(place: &Place) -> bool {
    place.projections.is_empty() && matches!(&place.base, PlaceBase::Local(name) if name.starts_with("__cl_itmp"))
}

/// The address that identifies one node of a value being walked.
fn value_address(value: &Value) -> usize {
    value as *const Value as usize
}

/// Records the array literals a module array fill prepares element by
/// element: the literals the fill preparation descends into, through
/// conditional arms, projection bases, and call operands, exactly as
/// `prepare_walked_fill_value` does.
fn collect_fill_rows(value: &Value, rows: &mut BTreeSet<usize>) {
    match &value.kind {
        ValueKind::ArrayLit { elements, fill } => {
            rows.insert(value_address(value));
            for part in elements.iter().chain(fill.as_deref()) {
                collect_fill_rows(part, rows);
            }
        }
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => {
            collect_fill_rows(then_value, rows);
            collect_fill_rows(else_value, rows);
        }
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => collect_fill_rows(base, rows),
        ValueKind::Call { args, receiver, .. } => {
            for part in receiver.as_deref().into_iter().chain(args) {
                collect_fill_rows(part, rows);
            }
        }
        ValueKind::ClosureCall { callable, args } => {
            for part in std::iter::once(&**callable).chain(args) {
                collect_fill_rows(part, rows);
            }
        }
        _ => {}
    }
}

/// True when a module array fill's preparation binds part of an element by a
/// statement before the elements are stored: a call or closure call, a
/// conditional's condition, and a run-time index, here or in a projection
/// base or nested row.
fn init_fill_binds(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. } | ValueKind::ClosureCall { .. } | ValueKind::Conditional { .. } => true,
        ValueKind::Index { base, index } => init_fill_binds(base) || !init_operand_is_pure(index),
        ValueKind::Member { base, .. } => init_fill_binds(base),
        ValueKind::ArrayLit { elements, fill } => elements.iter().chain(fill.as_deref()).any(init_fill_binds),
        _ => false,
    }
}

/// A field chain over a conditional whose every arm reads an init local,
/// as the conditional of those fields: `(c ? a : b).p` is `c ? a.p : b.p`.
fn projected_init_conditional(value: &Value) -> Option<Value> {
    let mut steps = Vec::new();
    let mut node = value;
    while let ValueKind::Member { base, name } = &node.kind {
        steps.push((name.clone(), node.ty.clone()));
        node = base;
    }
    if steps.is_empty() || !matches!(node.kind, ValueKind::Conditional { .. }) {
        return None;
    }
    steps.reverse();
    push_init_projection(node, &steps)
}

fn push_init_projection(value: &Value, steps: &[(String, Ty)]) -> Option<Value> {
    match &value.kind {
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => Some(Value::new(
            steps.last()?.1.clone(),
            ValueKind::Conditional {
                condition: condition.clone(),
                then_value: Box::new(push_init_projection(then_value, steps)?),
                else_value: Box::new(push_init_projection(else_value, steps)?),
            },
        )),
        _ if is_init_read(value) => Some(steps.iter().fold(value.clone(), |base, (name, ty)| {
            Value::new(
                ty.clone(),
                ValueKind::Member {
                    base: Box::new(base),
                    name: name.clone(),
                },
            )
        })),
        _ => None,
    }
}

/// True when an init function's value reads storage: an init local or a
/// position of one. A field or element of a call's result reads no
/// storage: the call made the value, and nothing else owns it.
fn is_init_read(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => is_init_read(base),
        _ => false,
    }
}

/// True when a lowered divisor is a constant that cannot fault: not `0`, and
/// not `-1`, which overflows a signed minimum.
fn safe_init_divisor(divisor: &Value) -> bool {
    match &divisor.kind {
        ValueKind::Int(value) => *value != 0 && *value != -1,
        ValueKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => matches!(operand.kind, ValueKind::Int(value) if value != 0 && value != 1),
        _ => false,
    }
}

/// True when an initializer operand can be rendered where it is used.
///
/// Mirrors the checker's purity predicate: a call, template, closure call, or
/// stored temporary runs effects or reads a name this phase cannot spell, so
/// the init lowering stores it into an init local first; every other form is
/// safe to render in place.
pub(super) fn init_operand_is_pure(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. }
        | ValueKind::Intrinsic { .. }
        | ValueKind::Template(_)
        | ValueKind::ClosureCall { .. }
        | ValueKind::Materialize { .. } => false,
        ValueKind::Closure { captures, .. } => captures.iter().all(init_operand_is_pure),
        ValueKind::Unary { op, operand } => !op.is_update() && init_operand_is_pure(operand),
        ValueKind::Binary { left, right, .. } => {
            init_operand_is_pure(left) && init_operand_is_pure(right)
        }
        ValueKind::Cast { value, .. } => init_operand_is_pure(value),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            init_operand_is_pure(condition)
                && init_operand_is_pure(then_value)
                && init_operand_is_pure(else_value)
        }
        ValueKind::Member { base, .. } => init_operand_is_pure(base),
        ValueKind::Index { base, index } => {
            init_operand_is_pure(base) && init_operand_is_pure(index)
        }
        ValueKind::StructLit { fields, .. } => {
            fields.iter().all(|(_, field)| init_operand_is_pure(field))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().all(init_operand_is_pure)
                && fill.as_deref().map_or(true, init_operand_is_pure)
        }
        _ => true,
    }
}

#[cfg(test)]
mod guard_free_constant_tests {
    use super::*;

    fn int() -> Value {
        Value::new(Ty::i32_ty(), ValueKind::Int(1))
    }

    fn f32_ty() -> Ty {
        Ty {
            kind: TyKind::Scalar(ScalarType::F32),
            nullable: false,
        }
    }

    #[test]
    fn accepts_literals_casts_and_unaries() {
        assert!(guard_free_constant(&int()));
        assert!(guard_free_constant(&Value::new(
            Ty::boolean(),
            ValueKind::Bool(true)
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(int()),
            }
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(int()),
            }
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Unary {
                op: UnaryOp::BitNot,
                operand: Box::new(int()),
            }
        )));
        assert!(guard_free_constant(&Value::new(
            Ty::boolean(),
            ValueKind::Unary {
                op: UnaryOp::Not,
                operand: Box::new(Value::new(Ty::boolean(), ValueKind::Bool(true))),
            }
        )));
    }

    #[test]
    fn rejects_binary_float_conditional_and_place() {
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Binary {
                op: BinaryOp::Add,
                left: Box::new(int()),
                right: Box::new(int()),
            }
        )));
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(Value::new(f32_ty(), ValueKind::Float(1.5))),
            }
        )));
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Conditional {
                condition: Box::new(Value::new(Ty::boolean(), ValueKind::Bool(true))),
                then_value: Box::new(int()),
                else_value: Box::new(int()),
            }
        )));
        let place = Place::local("x");
        assert!(!guard_free_constant(&Value::place(place)));
    }
}

#[cfg(test)]
mod guard_free_constant_call_tests {
    use super::*;

    #[test]
    fn rejects_calls_and_intrinsics() {
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Call {
                callee: "f".to_owned(),
                type_args: Vec::new(),
                args: Vec::new(),
                receiver: None,
            }
        )));
        assert!(!guard_free_constant(&Value::new(
            Ty::i32_ty(),
            ValueKind::Intrinsic {
                name: "len".to_owned(),
                args: Vec::new(),
                type_arg: None,
            }
        )));
    }
}

#[cfg(test)]
mod struct_order_tests {
    use super::*;

    /// A unit with no fields and the given dependencies.
    fn unit(symbol: &str, deps: &[&str]) -> StructUnit {
        StructUnit {
            symbol: symbol.to_owned(),
            fields: Vec::new(),
            deps: deps.iter().map(|dep| (*dep).to_owned()).collect(),
        }
    }

    /// The symbols of `units` in the order the pass gives.
    fn ordered(units: Vec<StructUnit>) -> Vec<String> {
        order_struct_units(units).into_iter().map(|unit| unit.symbol).collect()
    }

    /// Asserts that, in the order the pass gives an acyclic set of units,
    /// every unit comes after each other unit it depends on.
    fn assert_dependencies_first(label: &str, units: Vec<StructUnit>) {
        let deps: HashMap<String, Vec<String>> = units.iter().map(|unit| (unit.symbol.clone(), unit.deps.clone())).collect();
        let order = ordered(units);
        let position: HashMap<&str, usize> = order.iter().enumerate().map(|(at, symbol)| (symbol.as_str(), at)).collect();
        for symbol in &order {
            for dep in &deps[symbol] {
                if let Some(&at) = position.get(dep.as_str()).filter(|_| dep != symbol) {
                    assert!(at < position[symbol.as_str()], "{label}: {dep} must be defined before {symbol}");
                }
            }
        }
    }

    #[test]
    fn the_order_follows_passes_and_keeps_input_order_within_one() {
        // A chain named against its dependency order comes out reversed; one
        // named with it keeps its order.
        let reverse: Vec<StructUnit> = (0..300).map(|i| unit(&format!("N{i:04}"), &[&format!("N{:04}", i + 1)])).collect();
        let expected: Vec<String> = (0..300).rev().map(|i| format!("N{i:04}")).collect();
        assert_eq!(ordered(reverse), expected);
        let forward: Vec<StructUnit> = (0..300)
            .map(|i| {
                let dep = format!("S{:04}", i.max(1) - 1);
                let deps: Vec<&str> = if i == 0 { Vec::new() } else { vec![dep.as_str()] };
                unit(&format!("S{i:04}"), &deps)
            })
            .collect();
        let expected: Vec<String> = (0..300).map(|i| format!("S{i:04}")).collect();
        assert_eq!(ordered(forward), expected);
        // A self dependency and a symbol that is not a unit are skipped; a
        // unit waits a pass for a dependency that follows it; a cycle and
        // every unit that depends on it never become ready and keep their
        // input order at the end.
        let mixed = vec![
            unit("A", &["A", "ClSlice_u8"]),
            unit("B", &["C"]),
            unit("C", &["B"]),
            unit("D", &["B", "A"]),
            unit("E", &["A", "A", "F"]),
            unit("F", &[]),
        ];
        assert_eq!(ordered(mixed), ["A", "F", "E", "B", "C", "D"]);
        // A unit whose dependency precedes it is defined in the same pass,
        // right after it: the order is not a layering by dependency depth.
        let same_pass = vec![unit("X", &[]), unit("Y", &["X"]), unit("Z", &[])];
        assert_eq!(ordered(same_pass), ["X", "Y", "Z"]);
    }

    #[test]
    fn every_unit_of_a_generated_acyclic_graph_follows_its_dependencies() {
        // Each graph ranks its units at random and lets a unit depend only on
        // units of a lower rank, wherever they stand in the input.
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move |bound: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % bound
        };
        for case in 0..400 {
            let len = 1 + next(40) as usize;
            let rank: Vec<u64> = (0..len).map(|_| next(1_000_000)).collect();
            let per_mille = next(200);
            let units: Vec<StructUnit> = (0..len)
                .map(|from| {
                    let deps: Vec<String> = (0..len)
                        .filter(|&to| rank[to] < rank[from] && next(1000) < per_mille)
                        .map(|to| format!("U{to}"))
                        .collect();
                    let deps: Vec<&str> = deps.iter().map(String::as_str).collect();
                    unit(&format!("U{from}"), &deps)
                })
                .collect();
            assert_dependencies_first(&format!("generated graph {case}"), units);
        }
    }
}

/// The init local a value reads and the position below it, spelled `.field`
/// and `[index]` (`[?]` for a run-time index), when it reads one.
pub(super) fn init_source_position(value: &Value) -> Option<(String, String)> {
    match &value.kind {
        ValueKind::Place(Place { base: PlaceBase::Local(name), projections, .. }) => {
            let path = projections
                .iter()
                .map(|projection| match projection {
                    Projection::Field(field) => format!(".{field}"),
                    Projection::Element(Some(index)) => format!("[{index}]"),
                    Projection::Element(None) | Projection::ElementTemp(_) => "[?]".to_owned(),
                })
                .collect();
            Some((name.clone(), path))
        }
        ValueKind::Member { base, name } => init_source_position(base).map(|(local, path)| (local, format!("{path}.{name}"))),
        ValueKind::Index { base, index } => {
            let step = match index.kind {
                ValueKind::Int(position) => format!("[{position}]"),
                _ => "[?]".to_owned(),
            };
            init_source_position(base).map(|(local, path)| (local, format!("{path}{step}")))
        }
        _ => None,
    }
}

/// A value rebuilt from `value` with a new shape: the same type and the
/// same initializer occurrence.
fn rebuilt(value: &Value, kind: ValueKind) -> Value {
    let mut rebuilt = Value::new(value.ty.clone(), kind);
    rebuilt.occurrence = value.occurrence;
    rebuilt
}

/// The conditional a field chain reads its fields of: `(c ? a : b).p` reads
/// `p` of the conditional `c ? a : b`.
fn projected_conditional_base(value: &Value) -> Option<&Value> {
    let mut node = value;
    let mut steps = 0;
    while let ValueKind::Member { base, .. } = &node.kind {
        node = base;
        steps += 1;
    }
    (steps > 0 && matches!(node.kind, ValueKind::Conditional { .. })).then_some(node)
}
