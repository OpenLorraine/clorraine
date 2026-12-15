//! Function-body emission from the typed control-flow IR.
//!
//! This module owns the function prologue, the hoisted local declarations, the
//! statements with a run-time effect, and the local-read analysis used to mark
//! an unused local. The cleanup ladder and the block walk live in the sibling
//! [`super::cleanup`] module, the drop lowering in [`super::drop`], and the
//! structured control-flow walk in [`super::control`].
//!
//! Locals are hoisted to the top of the function with their empty-state
//! initializer, so a cleanup path may reference any of them. The type of every
//! place and value is read from the typed IR rather than re-inferred, and every
//! statement is attributed to its source line with a `#line` directive.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ir::{self, Place, PlaceBase, Statement, Terminator, Value, ValueKind, ValuePiece};
use clc_front::backend::ast::UnaryOp;

/// A byte fill covering at least this many slots is emitted as one memset.
const FILL_COMPACT_THRESHOLD: usize = 16;
/// A non-byte fill covering at least this many slots is emitted as one loop.
/// The loop saves code size but is slower than unrolled stores, so the
/// threshold is higher than the memset threshold.
const FILL_LOOP_THRESHOLD: usize = 64;
use clc_front::backend::types::{resolve_ty, substitute_instance, Ty, TyKind};

use super::render::{element_type, escape_c_string};
use super::types::{declarator, function_declarator, is_struct_view};
use super::{
    is_pointer_param, sanitize_identifier, substitute_in, type_param_names, Emitter, FuncInfo,
    TakeCapture,
};

/// True when a fill chain is a uniform constant zero.
///
/// The chain is an `ArrayLit` with no explicit elements at every nested level
/// and a leaf whose width-correct constant value is zero. A top-level prefix
/// before the fill is outside this predicate; the caller passes the fill value
/// itself. `Materialize` wrappers are followed at every level. An explicit
/// element list rejects the chain because the row is not uniform.
fn uniform_zero_fill(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { value, .. } => uniform_zero_fill(value),
        ValueKind::ArrayLit { elements, fill } if elements.is_empty() => {
            fill.as_deref().is_some_and(|inner| {
                uniform_zero_fill(inner) || zero_fill_leaf(inner)
            })
        }
        _ => false,
    }
}

/// True when a leaf fill value is the width-correct constant zero.
///
/// A `Materialize` wrapper is followed before the constant test; the constant
/// helper itself does not unwrap one at the leaf.
fn zero_fill_leaf(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { value, .. } => zero_fill_leaf(value),
        _ => super::expr::constant_fill_integer(value) == Some(0),
    }
}

/// True when the leaf type can be zeroed byte-wise.
///
/// Floats are excluded: their constant folding has separate accepted limits
/// and the measured shape is an integer. Every admitted type has a non-zero
/// width and an all-zero representation for zero.
fn zero_fill_element(element: &Ty) -> bool {
    matches!(
        element.kind,
        TyKind::Scalar(
            clc_front::backend::ast::ScalarType::I8
                | clc_front::backend::ast::ScalarType::I16
                | clc_front::backend::ast::ScalarType::I32
                | clc_front::backend::ast::ScalarType::U8
                | clc_front::backend::ast::ScalarType::U16
                | clc_front::backend::ast::ScalarType::U32
                | clc_front::backend::ast::ScalarType::Usize
                | clc_front::backend::ast::ScalarType::Isize
                | clc_front::backend::ast::ScalarType::Bool
        )
    )
}

/// True when a nested fill can become one `memset`.
///
/// `covered_rows` is the number of rows after the explicit prefix. A uniform
/// zero fill with zero covered rows is still eligible: the caller emits
/// nothing and the 64-slot threshold applies only to a non-empty region. A
/// slice with a missing extent never compacts. The slot product uses
/// `checked_mul`; an overflow rejects.
fn nested_zero_fill(
    fill: &Value,
    element: &Ty,
    extents: &[Option<usize>],
    covered_rows: usize,
) -> bool {
    if extents.len() < 2
        || extents.iter().any(|size| size.is_none())
        || !zero_fill_element(element)
        || !uniform_zero_fill(fill)
    {
        return false;
    }
    if covered_rows == 0 {
        return true;
    }
    let mut row_slots = 1usize;
    for extent in &extents[1..] {
        let Some(size) = extent else {
            return false;
        };
        let Some(next) = row_slots.checked_mul(*size) else {
            return false;
        };
        row_slots = next;
    }
    covered_rows
        .checked_mul(row_slots)
        .is_some_and(|slots| slots >= FILL_LOOP_THRESHOLD)
}

impl<'a> Emitter<'a> {
    // -- function emission ---------------------------------------------------

    /// Emits one function body from its lowered IR.
    ///
    /// `instance` carries the type substitution and symbol key of a generic
    /// instantiation; a non-generic body passes `None`.
    pub(super) fn emit_function(
        &mut self,
        info: &FuncInfo<'a>,
        instance: Option<(BTreeMap<String, Ty>, String)>,
    ) {
        self.subst = instance
            .as_ref()
            .map(|(subst, _)| subst.clone())
            .unwrap_or_default();
        self.instance_key = instance.as_ref().map(|(_, key)| key.clone());
        self.used_names.clear();
        self.local_names.clear();
        self.pointer_params.clear();
        self.scope_actions.clear();
        self.defer_sites.clear();
        self.deferred_at.clear();
        self.cleanup_at = None;
        self.scope_end_at = None;
        self.defer_contexts.clear();
        self.body_idoms.clear();
        self.rungs.clear();
        self.labels.clear();
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.result_var = None;
        self.reachable.clear();
        self.emitted.clear();
        self.pending_labels.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.cleanup_frames.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.loop_entry.clear();
        self.suppress_output = false;

        let Some(function) = self
            .bodies
            .get(&info.module)
            .and_then(|module| module.get(&info.decl.name))
            .copied()
        else {
            // Every clean compile lowers a body for each declared function; a
            // miss means an earlier stage rejected the program, so there is
            // nothing to emit.
            return;
        };
        self.seed_generated_names(function.temps.len());
        self.function = Some(function);
        self.resolve_temp_types(function);
        self.current_module = info.module.clone();
        self.return_ty = self.substitute(&function.ret);
        // A by-value fixed-array return is written into the hidden trailing
        // out-parameter, so the caller's destination is the result variable on
        // every path, with or without a cleanup ladder.
        if self.return_ty.is_fixed_array() {
            self.result_var = Some("__cl_ret".to_owned());
        }

        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        for (param, c_name) in function.params.iter().zip(param_names) {
            self.used_names.insert(c_name.clone());
            self.local_names.insert(param.name.clone(), c_name);
            let ty = self.substitute(&param.ty);
            if is_pointer_param(&ty, param.mode, self.types) {
                self.pointer_params.insert(param.name.clone());
            }
        }
        self.name_locals(function);

        self.collect_cleanup(function);
        let has_cleanup = self.scope_actions.values().any(|actions| !actions.is_empty());
        if has_cleanup && !self.return_ty.is_void() {
            self.result_var = Some("__cl_ret".to_owned());
        }
        self.check_stack_frame(function, info.decl.name_span);

        let symbol = match &instance {
            Some((_, key)) => self.instance_symbol(&info.decl.name, key),
            None => self.function_symbol(&info.module, &info.decl.name),
        };
        let signature = self.signature_with_symbol(&info.module, &info.decl, &self.subst, &symbol);
        // The header and the hoisted declarations belong to the `func` line;
        // the body's statements map their own lines.
        self.emit_line_directive(info.decl.span);
        self.push(&signature);
        self.push("{");
        self.emit_local_declarations(function);
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.begin(
                clc_front::backend::ir::BodyKey {
                    module: info.module.clone(),
                    name: info.decl.name.clone(),
                    key: self.instance_key.clone(),
                    lifted_site: None,
                },
                function,
            );
        }
        self.emit_structured_body(function, has_cleanup);
        self.emit_closing_return();
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.end();
        }
        self.push("}");
        self.push("");

        self.function = None;
    }

    /// Emits one lambda's lifted function body.
    ///
    /// A lifted function has no source declaration, so its symbol comes from the
    /// lambda site and its captures are read through the leading environment
    /// parameter. A capture-less lambda's function takes only the lambda's own
    /// parameters. A lifted function in a generic body carries the enclosing
    /// instance's substitution when specialized, so its parameter, local, and
    /// return types resolve to the instance's concrete types and its C name
    /// carries the instance key.
    pub(super) fn emit_lifted_function(
        &mut self,
        function: &'a ir::Function,
        instance: Option<(&BTreeMap<String, Ty>, &str)>,
    ) {
        let Some(site) = function.lambda_site else {
            return;
        };
        let capturing = self
            .sema
            .closures()
            .get(&site)
            .is_some_and(|closure| !closure.captures.is_empty());

        // The shared emission has neither a substitution nor an instance key;
        // a specialized emission installs both so every type and closure name
        // resolves to the instance.
        self.subst = instance
            .map(|(subst, _)| subst.clone())
            .unwrap_or_default();
        self.instance_key = instance.map(|(_, key)| key.to_owned());
        self.used_names.clear();
        self.seed_generated_names(function.temps.len());
        self.local_names.clear();
        self.pointer_params.clear();
        self.scope_actions.clear();
        self.defer_sites.clear();
        self.deferred_at.clear();
        self.cleanup_at = None;
        self.scope_end_at = None;
        self.defer_contexts.clear();
        self.body_idoms.clear();
        self.rungs.clear();
        self.labels.clear();
        self.used_rung_labels.clear();
        self.deferred_result_store = false;
        self.result_var = None;
        self.reachable.clear();
        self.emitted.clear();
        self.pending_labels.clear();
        self.defer_copies.clear();
        self.active_defers.clear();
        self.cleanup_frames.clear();
        self.label_copy = 0;
        self.copy_region = None;
        self.loop_entry.clear();
        self.suppress_output = false;

        self.function = Some(function);
        self.resolve_temp_types(function);
        self.current_module = function.module.clone();
        self.return_ty = self.substitute(&function.ret);
        // A by-value fixed-array return is written into the hidden trailing
        // out-parameter, so the caller's destination is the result on every
        // path, with or without a cleanup ladder.
        if self.return_ty.is_fixed_array() {
            self.result_var = Some("__cl_ret".to_owned());
        }

        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        for (param, c_name) in function.params.iter().zip(param_names) {
            self.used_names.insert(c_name.clone());
            self.local_names.insert(param.name.clone(), c_name);
        }
        self.name_locals(function);

        self.collect_cleanup(function);
        let has_cleanup = self.scope_actions.values().any(|actions| !actions.is_empty());
        if has_cleanup && !self.return_ty.is_void() {
            self.result_var = Some("__cl_ret".to_owned());
        }

        let symbol = match instance {
            Some((_, key)) => format!("cl_lambda_{site}__{key}"),
            None => format!("cl_lambda_{site}"),
        };
        let signature = self.lifted_signature(function, site, capturing, &symbol);
        // The lifted function carries its lambda's span: the ownership stage
        // numbers a capture-less lambda's site on its own, so the site number
        // does not name a semantic lambda site.
        if let Some(span) = function.lambda_span {
            self.emit_line_directive(span);
        }
        self.push(&signature);
        self.push("{");
        self.emit_local_declarations(function);
        if capturing {
            // The environment parameter is only read when the body touches a
            // capture, so name it to keep `-Wunused-parameter` quiet.
            self.push("    if (sizeof(&__env)) { }");
        }
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.begin(
                clc_front::backend::ir::BodyKey {
                    module: String::new(),
                    name: String::new(),
                    key: self.instance_key.clone(),
                    lifted_site: Some(site),
                },
                function,
            );
        }
        self.emit_structured_body(function, has_cleanup);
        self.emit_closing_return();
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.end();
        }
        self.push("}");
        self.push("");

        self.function = None;
    }

    /// Gives every local of `function` its C name in the local-name table.
    ///
    /// A source local takes its escaped source spelling and a generated local
    /// (a generated owner) keeps the compiler's spelling; the IR flag tells
    /// them apart, so a source local named like a generated one is still
    /// escaped. A name listed twice (a speculative pass can record one binding
    /// again) is named once. The parameters are named before this runs, so a
    /// local never takes a parameter's spelling.
    fn name_locals(&mut self, function: &ir::Function) {
        let mut declared: BTreeSet<String> = BTreeSet::new();
        for local in &function.locals {
            if !declared.insert(local.name.clone()) {
                continue;
            }
            let c_name = if local.generated {
                self.unique_local(&local.name)
            } else {
                self.unique_source_local(&local.name)
            };
            self.local_names.insert(local.name.clone(), c_name);
        }
    }

    /// The C signature of one lifted lambda function.
    ///
    /// A capturing lambda's function takes a leading environment pointer named
    /// `__env`; a capture-less one has only the lambda parameters. The function
    /// is always `static`, because a lifted lambda is reached only through its
    /// value, never by name from another translation unit. The shared
    /// declarator adds the hidden destination for a by-value fixed-array return
    /// and nests a func-typed return, so the lifted function's signature cannot
    /// drift from the value that calls it. The parameter and return types are
    /// substituted, so a specialization takes the instance's concrete types.
    pub(super) fn lifted_signature(
        &self,
        function: &ir::Function,
        site: usize,
        capturing: bool,
        symbol: &str,
    ) -> String {
        let param_names = self.unique_param_names(
            function.temps.len(),
            function.params.iter().map(|param| param.name.as_str()),
        );
        let params: Vec<String> = function
            .params
            .iter()
            .zip(param_names)
            .map(|(param, c_name)| {
                declarator(&self.substitute(&param.ty), &c_name, self.types)
            })
            .collect();
        let env = capturing.then(|| format!("{} *__env", self.env_struct_name(site)));
        let ret = self.substitute(&function.ret);
        let signature = function_declarator(&ret, params, symbol, env, self.types);
        format!("static {signature}")
    }

    /// The C name of a lifted lambda's environment struct.
    ///
    /// The instance spelling mirrors the callable and lifted names, so the
    /// environment a creation site builds is the one the specialized lifted
    /// function expects.
    pub(super) fn env_struct_name(&self, site: usize) -> String {
        match &self.instance_key {
            Some(key) => format!("struct ClEnv_{site}__{key}"),
            None => format!("struct ClEnv_{site}"),
        }
    }

    /// Resolves the recorded type of every opaque compiler temporary.
    ///
    /// A temporary created in a generic body from a value the declaration
    /// cannot type — the selected member of a conditional take, for example —
    /// records the opaque type. The instance's substitution gives the filling
    /// value its concrete type, so the fill identifies the temporary's own
    /// type: the declaration, its drop, and its move-outs then use the
    /// instance's shape instead of the generic fallback. A fill statement and
    /// a guard-filled materialization are both consulted; only a temporary
    /// whose recorded type is still opaque is resolved, and the first fill
    /// that resolves decides. A temporary with no resolvable fill keeps its
    /// recorded type.
    fn resolve_temp_types(&mut self, function: &ir::Function) {
        self.resolved_temp_types.clear();
        for block in &function.blocks {
            for instr in &block.statements {
                match &instr.statement {
                    Statement::Assign { target, value } => {
                        self.record_temp_fill(target, self.resolved_value_ty(value));
                        self.collect_materialized_temps(value);
                    }
                    Statement::Adopt { target, value } => {
                        self.record_temp_fill(target, self.resolved_value_ty(value));
                        self.collect_materialized_temps(value);
                    }
                    Statement::Move { target, source } => {
                        self.record_temp_fill(target, self.resolved_place_ty(source));
                    }
                    Statement::StorePointer { pointer, value } => {
                        self.collect_materialized_temps(pointer);
                        self.collect_materialized_temps(value);
                    }
                    Statement::Call { args, receiver, .. } => {
                        for arg in args {
                            self.collect_materialized_temps(arg);
                        }
                        if let Some(receiver) = receiver {
                            self.collect_materialized_temps(receiver);
                        }
                    }
                    Statement::Discard { value } => self.collect_materialized_temps(value),
                    Statement::Guards { checks } => {
                        for check in checks {
                            self.collect_materialized_temps(check);
                        }
                    }
                    _ => {}
                }
            }
            match &block.terminator {
                Terminator::Branch { condition, .. } => {
                    self.collect_materialized_temps(condition);
                }
                Terminator::Switch { value, arms, .. } => {
                    self.collect_materialized_temps(value);
                    for (label, _) in arms {
                        self.collect_materialized_temps(label);
                    }
                }
                Terminator::Return {
                    value: Some(value), ..
                } => self.collect_materialized_temps(value),
                _ => {}
            }
        }
    }

    /// Records one fill's resolved type for an opaque temporary.
    fn record_temp_fill(&mut self, target: &Place, filled: Ty) {
        let PlaceBase::Temp(id) = &target.base else {
            return;
        };
        if !target.projections.is_empty()
            || !self.substitute(&target.ty).is_unknown()
            || filled.is_unknown()
        {
            return;
        }
        self.resolved_temp_types.entry(*id).or_insert(filled);
    }

    /// Resolves the types of guard-filled temporaries from the values they
    /// carry.
    ///
    /// A deferred materialization is filled by the guard emitter rather than a
    /// statement of its own, so this walk collects the temporary's type from
    /// the value the fill carries — the selected member of an unresolved
    /// conditional, for example.
    fn collect_materialized_temps(&mut self, value: &Value) {
        if let ValueKind::Materialize {
            temp: Some(temp),
            destination: None,
            value: inner,
            ..
        } = &value.kind
        {
            if self.substitute(&inner.ty).is_unknown() {
                let resolved = self.resolved_value_ty(inner);
                if !resolved.is_unknown() {
                    self.resolved_temp_types.entry(*temp).or_insert(resolved);
                }
            }
        }
        match &value.kind {
            ValueKind::DiscardThen { effects, value } => {
                self.collect_materialized_temps(effects);
                self.collect_materialized_temps(value);
            }
            ValueKind::Member { base, .. } => self.collect_materialized_temps(base),
            ValueKind::Index { base, index } => {
                self.collect_materialized_temps(base);
                self.collect_materialized_temps(index);
            }
            ValueKind::Unary { operand, .. } => self.collect_materialized_temps(operand),
            ValueKind::Binary { left, right, .. } => {
                self.collect_materialized_temps(left);
                self.collect_materialized_temps(right);
            }
            ValueKind::Cast { value: inner, .. } => {
                self.collect_materialized_temps(inner)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_materialized_temps(condition);
                self.collect_materialized_temps(then_value);
                self.collect_materialized_temps(else_value);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.collect_materialized_temps(field);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.collect_materialized_temps(element);
                }
                if let Some(fill) = fill {
                    self.collect_materialized_temps(fill);
                }
            }
            ValueKind::Template(pieces) => {
                for piece in pieces {
                    if let ValuePiece::Placeholder { value: inner, .. } = piece {
                        self.collect_materialized_temps(inner);
                    }
                }
            }
            ValueKind::Call {
                args, receiver, ..
            } => {
                for arg in args {
                    self.collect_materialized_temps(arg);
                }
                if let Some(receiver) = receiver {
                    self.collect_materialized_temps(receiver);
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.collect_materialized_temps(capture);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.collect_materialized_temps(callable);
                for arg in args {
                    self.collect_materialized_temps(arg);
                }
            }
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.collect_materialized_temps(arg);
                }
            }
            ValueKind::Materialize { value: inner, .. } => {
                self.collect_materialized_temps(inner)
            }
            ValueKind::Place(_)
            | ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
            | ValueKind::Aggregate
            | ValueKind::Temp(_) => {}
        }
    }

    /// The declared type of one compiler temporary.
    ///
    /// A temporary's recorded type can still be opaque when a generic body
    /// created it for a value the instance resolves. The fill's resolved type
    /// then names the temporary's own type, so every use agrees with the
    /// instance's shape.
    pub(super) fn temp_type(&self, id: ir::TempId, recorded: &Ty) -> Ty {
        let substituted = self.substitute(recorded);
        if !substituted.is_unknown() {
            return substituted;
        }
        self.resolved_temp_types
            .get(&id)
            .cloned()
            .unwrap_or(substituted)
    }

    /// Writes the hoisted local declarations, the temporaries, and the result.
    fn emit_local_declarations(&mut self, function: &'a ir::Function) {
        let unread = unread_locals(
            function,
            |ty| self.needs_drop(&self.substitute(ty)),
            |ty| clc_front::backend::types::is_null_shaped(&self.substitute(ty)),
            |ty| self.carries_null_value(ty),
            |place| self.resolved_place_ty(place),
        );
        let mut written: BTreeSet<String> = BTreeSet::new();
        for local in &function.locals {
            if !written.insert(local.name.clone()) {
                continue;
            }
            let c_name = self
                .local_names
                .get(&local.name)
                .cloned()
                .unwrap_or_else(|| sanitize_identifier(&local.name));
            let ty = self.substitute(&local.ty);
            let empty = self.empty_state(&ty);
            self.push(&format!("    {} = {};", declarator(&ty, &c_name, self.types), empty));
            // A local the emitted code never reads would otherwise fail
            // `-Wunused-but-set-variable` under `-Werror`, because the hoisted
            // declaration initializes it. A `sizeof` test marks the value as
            // deliberately unused without an effect; a read local is
            // unaffected. The test is portable: both the host and m68k GCC
            // accept a bare `(void)` cast, but vbcc reports it as a
            // no-effect statement, so the standard cast is not used here.
            if unread.contains(&local.name) {
                self.push(&format!("    if (sizeof({c_name})) {{ }}"));
            }
        }
        for (index, ty) in function.temps.iter().enumerate() {
            let ty = self.temp_type(index as ir::TempId, ty);
            let empty = self.empty_state(&ty);
            self.push(&format!(
                "    {} = {};",
                declarator(&ty, &format!("__cl_tmp{index}"), self.types),
                empty
            ));
            // A compiler temporary may only be written on a path that never
            // reads it, so mark it deliberately used to keep the emitted C
            // free of `-Wunused-but-set-variable`. A `sizeof` test is used
            // instead of a `(void)` cast because vbcc flags the cast as a
            // no-effect statement.
            self.push(&format!("    if (sizeof(__cl_tmp{index})) {{ }}"));
        }
        if let Some(result) = self.result_var.clone() {
            // A fixed-array result is the hidden out-parameter the caller
            // passed in, so it already exists as a parameter and must not be
            // redeclared as a local. It may go unwritten when every path
            // panics, so it is marked used to keep the emitted C free of
            // `-Wunused-parameter`. Every other result is a hoisted local.
            if self.return_ty.is_fixed_array() {
                self.push("    if (sizeof(&__cl_ret)) { }");
            } else {
                let ret = self.return_ty.clone();
                let empty = self.empty_state(&ret);
                self.push(&format!("    {} = {};", declarator(&ret, &result, self.types), empty));
            }
        }
        // Reference every parameter so an unused one does not fail the
        // `-Wunused-parameter` check the emitted C must pass. A `sizeof` test
        // on the parameter's address names it without reading it, which
        // satisfies both the host and m68k GCC and vbcc; the address form also
        // avoids `-Wsizeof-array-argument` for an array parameter. A used
        // parameter is unaffected by the extra statement.
        for param in &function.params {
            let c_name = self
                .local_names
                .get(&param.name)
                .cloned()
                .unwrap_or_else(|| sanitize_identifier(&param.name));
            self.push(&format!("    if (sizeof(&{c_name})) {{ }}"));
        }
    }

    /// Reports W10004 when the summed frame of the function is too large.
    ///
    /// Every local, parameter, and temporary contributes its exact size; one
    /// whose size the type table does not model is left out rather than
    /// guessed, so it cannot hide the rest of the frame.
    fn check_stack_frame(&mut self, function: &'a ir::Function, span: clc_front::backend::span::Span) {
        let limit = self.profile.stack_frame_limit();
        let total = frame_bytes(
            function
                .params
                .iter()
                .map(|param| &param.ty)
                .chain(function.locals.iter().map(|local| &local.ty))
                .chain(function.temps.iter())
                .map(|ty| self.types.size_of(&self.substitute(ty))),
        );
        if total > limit {
            self.warn(
                "W10004",
                format!("stack frame of '{}' is {total} bytes", function.name),
                span,
            );
        }
    }

    // -- statements -----------------------------------------------------------

    /// Emits one IR statement that has a run-time effect.
    pub(super) fn emit_statement(&mut self, span: clc_front::backend::span::Span, statement: &Statement) {
        match statement {
            Statement::Adopt { target, value } => {
                self.emit_line_directive(span);
                // A struct value whose fields need stores (a fixed-array field,
                // an owned conditional, a deferred fill) fills the fresh
                // temporary field by field. The temporary is zeroed first, so
                // every fieldwise pre-drop sees the empty state on a loop
                // re-entry; the outer literal has already adopted the previous
                // iteration's values.
                let ty = self.substitute(&target.ty);
                if let ValueKind::StructLit { name, fields } = &value.kind {
                    if self.struct_literal_needs_stores(name, fields) {
                        let target_c = self.place(target);
                        self.push(&format!("    cl_zero(&{target_c});"));
                        self.emit_struct_literal_fields(&target_c, &ty, fields);
                        return;
                    }
                }
                // An adopted copy may carry an index, slice, division, or
                // float-cast guard; every other store emits its guards first.
                self.emit_guards(value);
                let target_c = self.place(target);
                let value_c = self.value(value);
                // A fixed-array instance has no C assignment form, so the
                // adopted bytes are copied; the previous contents are still
                // never released.
                if ty.is_fixed_array() {
                    let array = ArrayTarget::object(&target_c);
                    // A selection between arrays is not an lvalue; it already
                    // decays to the chosen array's first element.
                    let source = if matches!(value.kind, ValueKind::Conditional { .. }) {
                        value_c.clone()
                    } else {
                        self.array_source_address(value, &value_c)
                    };
                    self.push(&format!(
                        "    memcpy({}, {source}, {});",
                        array.address, array.bytes
                    ));
                    return;
                }
                self.push(&format!("    {target_c} = {value_c};"));
            }
            Statement::Assign { target, value } => {
                // A value-position integer update stores its result into a
                // fresh temporary at its own position; the place is read and
                // written once, through the unsigned form.
                if let Some(update) = self.integer_update(value) {
                    self.emit_line_directive(span);
                    self.emit_guards(update.place);
                    let target_c = self.place(target);
                    for statement in self.update_fill_statements(&target_c, &update) {
                        self.push(&format!("    {statement}"));
                    }
                    return;
                }
                if let ValueKind::ArrayLit { elements, fill } = &value.kind {
                    let ty = self.substitute(&target.ty);
                    if matches!(&ty.kind, TyKind::Array { extents, .. } if extents.iter().all(Option::is_some))
                    {
                        self.emit_line_directive(span);
                        // A complete constant list can copy from one read-only
                        // template instead of one store per element. This
                        // covers a function-local table as well as a global
                        // assignment; the template is emitted before the
                        // target is rendered, so an ineligible shape does not
                        // evaluate the place twice.
                        let volatile = self.fill_target_volatile(target);
                        // An element target with a run-time or unknown index
                        // keeps the stores. A `memcpy` of a known-size row into
                        // an element GCC can prove out of range makes
                        // `-Wstringop-overflow` reject the strict build before
                        // the guard can trap; the store form builds clean and
                        // traps at the same point. A constant in-range element
                        // stays eligible.
                        let runtime_indexed = target.projections.iter().any(|projection| {
                            matches!(
                                projection,
                                ir::Projection::ElementTemp(_) | ir::Projection::Element(None)
                            )
                        });
                        let local_taken: BTreeSet<String> =
                            self.local_names.values().cloned().collect();
                        if !runtime_indexed {
                            if let Some(name) = self.emit_constant_array_template_data(
                                &ty,
                                value,
                                volatile,
                                &local_taken,
                            ) {
                                let target_c = self.place(target);
                                let array_target = self.array_target(target, &target_c);
                                self.push(&format!(
                                    "    memcpy({}, {name}, {});",
                                    array_target.address, array_target.bytes
                                ));
                                return;
                            }
                        }
                        // A literal that reads the destination through a view or
                        // a loop alias keeps the old bytes alive until the fill
                        // has run; the shared fixed-array core saves them.
                        let reads_target = value_reads_base(value, target)
                            || value_reads_named_binding(value)
                            || value_reads_alias(value)
                            || value_reads_raw_deref(value);
                        if reads_target {
                            let target_c = self.place(target);
                            let array_target = self.array_target(target, &target_c);
                            let literal_self_read = value_reads_base(value, target)
                                || value_reads_alias(value)
                                || value_reads_raw_deref(value);
                            self.emit_fixed_array_assign_to(
                                &array_target,
                                &ty,
                                value,
                                true,
                                literal_self_read,
                            );
                        } else {
                            self.emit_reassigned_target_drop(target);
                            self.emit_array_assign(target, &ty, elements, fill);
                        }
                        return;
                    }
                }
                // A by-value fixed-array call is lowered through a hidden
                // out-parameter: the call names the caller's destination as its
                // trailing argument and the assignment itself is dropped. The
                // call writes into a fresh temporary first, because the callee
                // may read the target (`s = dup(borrow s)`), so the old target
                // is released only after the call has returned.
                if let ValueKind::Call {
                    callee,
                    type_args,
                    args,
                    receiver,
                } = &value.kind
                {
                    let ty = self.substitute(&target.ty);
                    if ty.is_fixed_array() {
                        self.emit_fixed_array_call_assign(
                            span,
                            target,
                            &ty,
                            callee,
                            type_args,
                            args,
                            receiver.as_deref(),
                        );
                        return;
                    }
                }
                self.emit_assign(span, target, value);
            }
            Statement::Move { target, source } => {
                self.emit_line_directive(span);
                // A store into a member the declaration saw through a type
                // parameter records the move shape because the declaration
                // assumed an owned destination. When the instance makes the
                // member a view, the store is a view write: widen the owned
                // source and leave it in place. The owned instance keeps the
                // move below.
                let recorded_target = &target.ty;
                let resolved_target = self.resolved_place_ty(target);
                let recorded_known = !recorded_target.is_unknown()
                    && !clc_front::backend::types::contains_param(recorded_target);
                if !recorded_known
                    && clc_front::backend::borrow::is_view_like(&resolved_target)
                    && !resolved_target.is_fixed_array()
                {
                    let target_c = self.place(target);
                    let source_value = Value::new(
                        self.resolved_place_ty(source),
                        ValueKind::Place(source.clone()),
                    );
                    self.emit_guards(&source_value);
                    let lowered = self.store_text(&source_value, &resolved_target);
                    self.push(&format!("    {target_c} = {lowered};"));
                    return;
                }
                let target_c = self.place(target);
                let source_c = self.place(source);
                // A source reached through a run-time element may name the
                // destination slot itself (`w.items[i].name = w.items[j].name`
                // with `i == j`). The move must not empty the source when it is
                // the destination, so an owning runtime source compares the two
                // addresses first and treats an equal pair as a self-copy. An
                // identical object text is already a self-copy and needs no
                // emitted comparison at all.
                let source_ty = self.resolved_place_ty(source);
                let runtime_source = self.needs_drop(&source_ty)
                    && source.projections.iter().any(|projection| {
                        matches!(projection, ir::Projection::ElementTemp(_))
                    });
                // An identical owning source and target is a self-copy: the
                // move would release the value and then zero the place that
                // already holds it. A duplicable instance copies instead, so
                // its plain assignment stays. A runtime element source compares
                // the addresses; the constant spelling is identical text.
                if self.needs_drop(&source_ty)
                    && target_object_text(&target_c) == target_object_text(&source_c)
                {
                    return;
                }
                if runtime_source {
                    self.push(&format!("    if (&({target_c}) != &({source_c})) {{"));
                    self.emit_move_place(target, source, &target_c, &source_c);
                    self.push("    }");
                } else {
                    self.emit_move_place(target, source, &target_c, &source_c);
                }
            }
            Statement::MoveOut { place } => {
                self.emit_line_directive(span);
                // The callee took the value; only an owning argument place is
                // emptied, because a duplicable instance leaves the caller its
                // copy. The place type is the resolved one, so an argument
                // recorded opaquely — the member of an element placeholder —
                // empties exactly as the top-level spelling does.
                let ty = self.resolved_place_ty(place);
                if self.needs_drop(&ty) {
                    let source = self.place(place);
                    self.emit_move_zero_place(place, &source, &ty);
                }
            }
            Statement::MoveOutValue { value } => {
                self.emit_line_directive(span);
                // A consumed value that names no place — a raw-deref take
                // argument — is emptied through its own address, exactly as
                // the raw store's value source is. A duplicable value copies
                // and the emptying is a no-op.
                let ty = self.resolved_value_ty(value);
                if self.needs_drop(&ty) {
                    self.emit_take_alias(value, &ty);
                    self.emit_arm_source_moves(value, &ty);
                }
            }
            Statement::StorePointer { pointer, value } => {
                self.emit_line_directive(span);
                // The pointer expression carries the element's run-time index,
                // so its guards (including the bounds check) must run first.
                self.emit_guards(pointer);
                let pointer_c = self.value(pointer);
                // The pointer records the pointee type; a target recorded in a
                // generic body resolves it through the address operand, so the
                // owning and fixed-array branches see the instance's shape.
                let pointer_ty = self.resolved_value_ty(pointer);
                // The source literal may read the element array it overwrites
                // through another projection. Compare its reads with the
                // pointer's root storage before choosing the direct store.
                let literal_self_read = match &pointer.kind {
                    ValueKind::Unary {
                        op: UnaryOp::AddressOf,
                        operand,
                    } => pointer_root_place(operand)
                        .is_some_and(|base| value_reads_base(value, base)),
                    // A raw pointer names its pointee storage; a literal that
                    // reads through the same pointer root must use the
                    // temporary, not the partly written destination.
                    _ => pointer_root_place(pointer)
                        .is_some_and(|base| value_reads_base(value, base)),
                } || value_reads_alias(value)
                    || value_reads_raw_deref(value);
                if pointer_ty.is_fixed_array() {
                    // A fixed-array element is not assignable in C, so the
                    // store goes through the byte-copy/branch-store core
                    // against the dereferenced pointer. The pointer may alias
                    // the value, so the old bytes are always saved. An
                    // identical source and target is a self-copy: the value's
                    // guards still run, but the aliasing copy and the clear
                    // are skipped.
                    let target_c = format!("(*({pointer_c}))");
                    // A run-time element target arrives as an address-of
                    // expression, not a `Place`; derive its storage qualifier
                    // from the addressed value so a volatile element still
                    // copies leaf by leaf.
                    let storage_volatile = matches!(
                        &pointer.kind,
                        ValueKind::Unary {
                            op: UnaryOp::AddressOf,
                            operand,
                        } if self.value_storage_volatile(operand)
                    );
                    if value_names_storage(value) && value_is_stable_alias_source(value) {
                        let value_c = self.value(value);
                        if target_object_text(&target_c) == target_object_text(&value_c) {
                            self.emit_guards(value);
                        } else {
                            // The source and target may name the same array
                            // through different pointer expressions. Compare
                            // the addresses first; a stable source has no
                            // guard to run twice, so the inner assignment can
                            // keep its own value handling.
                            self.emit_guards(value);
                            self.push(&format!(
                                "    if (((void *)&({target_c})) != ((void *)&({value_c}))) {{"
                            ));
                            let mut target = ArrayTarget::object(&target_c);
                            target.is_volatile = storage_volatile;
                            self.emit_fixed_array_assign_to(
                                &target,
                                &pointer_ty,
                                value,
                                true,
                                literal_self_read,
                            );
                            self.push("    }");
                        }
                    } else {
                        let mut target = ArrayTarget::object(&target_c);
                        target.is_volatile = storage_volatile;
                        self.emit_fixed_array_assign_to(&target, &pointer_ty, value, true, literal_self_read);
                    }
                } else if self.value_needs_struct_stores(value) {
                    // A struct literal with a fixed-array call field (or a
                    // source-order/owned-field shape) has no C initializer
                    // form: the call needs its hidden fixed-array destination.
                    // Build the literal in a statement temporary, then store
                    // the temporary and empty it so the destination owns it.
                    let ValueKind::StructLit { fields, .. } = &value.kind else {
                        unreachable!("value_needs_struct_stores accepted a non-literal");
                    };
                    let ty = self.substitute(&value.ty);
                    let dest = self.unique_local("__cl_store");
                    self.push("    {");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(&ty, &dest, self.types),
                        self.empty_state(&ty)
                    ));
                    self.emit_struct_literal_fields(&dest, &ty, fields);
                    if self.needs_drop(&pointer_ty) {
                        self.emit_drop_expr(&format!("*({pointer_c})"), &pointer_ty);
                    }
                    self.push(&format!("        *({pointer_c}) = {dest};"));
                    if self.needs_drop(&ty) {
                        self.emit_move_zero(&dest, &ty);
                    }
                    self.push("    }");
                } else if self.needs_drop(&pointer_ty) {
                    // An owned conditional moves the chosen arm into the
                    // element per path, exactly as it does for a named
                    // destination; a value expression would copy the handle and
                    // leave the arm owning the same storage.
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        let target_c = format!("*({pointer_c})");
                        self.emit_conditional_move_assign_for(
                            &target_c,
                            &pointer_ty,
                            condition,
                            then_value,
                            else_value,
                            true,
                        );
                    } else if value_reads_named_binding(value)
                        || value_reads_alias(value)
                        || value_moves_pointee(value)
                        || self.element_store_reads_old_value(pointer, value)
                    {
                        // The pointer addresses the container the element
                        // belongs to, so a right-hand side that reads a named
                        // binding can read the element itself through a
                        // different base; the replaced value must survive
                        // until the right-hand side has been evaluated. Save
                        // it, store the new value, then release the saved
                        // value. A projected source may name the destination
                        // slot itself (`w.items[i] = w.items[i]`), so the
                        // object texts are compared first and an identical
                        // pair is a self-copy.
                        let target_c = format!("*({pointer_c})");
                        let aliasable = value_names_storage(value);
                        let value_c = if aliasable {
                            Some(self.value(value))
                        } else {
                            None
                        };
                        let identical = value_c.as_deref().is_some_and(|value_c| {
                            target_object_text(&target_c)
                                == target_object_text(value_c)
                        });
                        if !identical {
                            if let Some(value_c) = &value_c {
                                // The address comparison reads the source index,
                                // so its bounds check runs first.
                                self.emit_guards(value);
                                self.push(&format!(
                                    "    if (&({target_c}) != &({value_c})) {{"
                                ));
                            }
                            let save = self.unique_local("__cl_save");
                            self.push("    {");
                            self.push(&format!(
                                "        {} = {target_c};",
                                declarator(&pointer_ty, &save, self.types)
                            ));
                            if !aliasable {
                                self.emit_guards(value);
                            }
                            let lowered = self.store_text(value, &pointer_ty);
                            self.push(&format!("        {target_c} = {lowered};"));
                            self.emit_arm_source_moves(value, &pointer_ty);
                            self.emit_drop_expr(&save, &pointer_ty);
                            self.push("    }");
                            if aliasable {
                                self.push("    }");
                            }
                        }
                    } else {
                        // The replaced element owns a value, so it is released
                        // (and its storage cleared) before the value is
                        // evaluated, exactly as a named destination is: a value
                        // that reads the element — including the element itself
                        // — then reads the emptied storage instead of the freed
                        // one. The value's own source is emptied once the
                        // element holds it.
                        self.emit_drop_expr(&format!("*({pointer_c})"), &pointer_ty);
                        self.emit_guards(value);
                        let lowered = self.store_text(value, &pointer_ty);
                        self.push(&format!("    *({pointer_c}) = {lowered};"));
                        self.emit_arm_source_moves(value, &pointer_ty);
                    }
                } else {
                    self.emit_guards(value);
                    let value_c = self.store_text(value, &pointer_ty);
                    self.push(&format!("    *({pointer_c}) = {value_c};"));
                }
            }
            Statement::Call {
                callee,
                type_args,
                args,
                receiver,
                result,
            } => {
                self.emit_call(
                    span,
                    callee,
                    type_args,
                    args,
                    receiver.as_deref(),
                    result.as_ref(),
                );
            }
            Statement::Discard { value } => {
                self.emit_line_directive(span);
                // A discarded literal with a fixed-array field that only a
                // store can fill has no C initializer form: the literal is
                // built in a statement-local destination and released.
                if let ValueKind::StructLit { fields, .. } = &value.kind {
                    if self.fixed_array_field_needs_stores(fields) {
                        let ty = self.substitute(&value.ty);
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        self.emit_struct_literal_fields(&dest, &ty, fields);
                        if self.needs_drop(&ty) {
                            self.emit_drop_expr(&dest, &ty);
                        }
                        self.push("    }");
                        return;
                    }
                }
                // A discarded fixed-array value with no C expression result
                // writes into a statement-local destination that the cleanup
                // releases when the elements own storage: a closure call
                // through its hidden out-parameter, and a conditional per
                // arm, because a `?:` cannot pass the hidden out-parameter a
                // fixed-array call arm needs.
                if value.ty.is_fixed_array() {
                    // A plain fixed-array call returns through a hidden
                    // trailing destination, so a discarded call needs a
                    // statement-local destination too. The `(void)` read keeps
                    // the destination from tripping the unused-variable
                    // warning when its elements are duplicable.
                    if let ValueKind::Call {
                        callee,
                        type_args,
                        args,
                        receiver,
                    } = &value.kind
                    {
                        self.emit_guards(value);
                        let ty = self.substitute(&value.ty);
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        let call = self.call_with_destination(
                            callee,
                            type_args,
                            args,
                            receiver.as_deref(),
                            &dest,
                        );
                        self.push(&format!("        {call};"));
                        self.push(&format!("        (void)({dest});"));
                        if self.needs_drop(&ty) {
                            self.emit_drop_expr(&dest, &ty);
                        }
                        self.push("    }");
                        return;
                    }
                    if let ValueKind::ClosureCall { callable, args } = &value.kind {
                        self.emit_guards(value);
                        let ty = self.substitute(&value.ty);
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        let call =
                            self.closure_call_with_destination(callable, args, Some(&dest));
                        self.push(&format!("        {call};"));
                        if self.needs_drop(&ty) {
                            self.emit_drop_expr(&dest, &ty);
                        }
                        self.push("    }");
                        return;
                    }
                    if let ValueKind::Conditional {
                        condition,
                        then_value,
                        else_value,
                    } = &value.kind
                    {
                        let ty = self.substitute(&value.ty);
                        self.emit_fixed_array_conditional_discard(
                            &ty,
                            condition,
                            then_value,
                            else_value,
                        );
                        return;
                    }
                }
                // A discarded struct conditional evaluates the selected arm.
                // An all-fresh literal pair stores through one discard
                // destination, so a call-filled fixed-array field receives its
                // hidden destination. A pair with an owning place field keeps
                // only the condition: copying the place into a discarded
                // destination would release the caller's storage.
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &value.kind
                {
                    let ty = self.substitute(&value.ty);
                    if matches!(ty.kind, TyKind::Struct(..)) {
                        if self.struct_conditional_discard_safe(then_value, else_value) {
                            let dest = self.unique_local("__cl_discard");
                            self.push("    {");
                            self.push(&format!(
                                "        {} = {};",
                                declarator(&ty, &dest, self.types),
                                self.empty_state(&ty)
                            ));
                            self.emit_struct_conditional_assign(
                                &dest,
                                &ty,
                                condition,
                                then_value,
                                else_value,
                            );
                            if self.needs_drop(&ty) {
                                self.emit_drop_expr(&dest, &ty);
                            } else {
                                self.push(&format!("        (void)({dest});"));
                            }
                            self.push("    }");
                        } else {
                            self.emit_guards(condition);
                            let condition_c = self.value(condition);
                            self.push(&format!("    if ({condition_c}) {{"));
                            self.emit_guards(then_value);
                            self.emit_place_use_marker(then_value);
                            self.push("    } else {");
                            self.emit_guards(else_value);
                            self.emit_place_use_marker(else_value);
                            self.push("    }");
                        }
                        return;
                    }
                }
                // A literal has no C expression form: its leaves materialize
                // into statement temporaries the statement's release frees, so
                // the guards that fill them run here and no value expression is
                // emitted.
                if matches!(
                    value.kind,
                    ValueKind::ArrayLit { .. } | ValueKind::StructLit { .. }
                ) {
                    self.emit_guards(value);
                    return;
                }
                self.emit_guards(value);
                let value_c = self.value(value);
                self.push(&format!("    (void)({value_c});"));
            }
            Statement::ReleaseTemp(release) => {
                self.emit_line_directive(span);
                self.emit_drop(&release.place());
            }
            Statement::Guards { checks } => {
                self.emit_line_directive(span);
                for check in checks {
                    self.emit_guards(check);
                }
            }
            Statement::Borrow { .. }
            | Statement::Drop { .. }
            | Statement::Defer { .. }
            | Statement::ScopeEnd { .. }
            | Statement::ScopeExit { .. } => {}
            Statement::Nop => self.emit_line_directive(span),
        }
    }

    /// Emits a call, a discarded expression statement, or a trap intrinsic.
    fn emit_call(
        &mut self,
        span: clc_front::backend::span::Span,
        callee: &str,
        type_args: &[Ty],
        args: &[ir::Value],
        receiver: Option<&ir::Value>,
        result: Option<&Place>,
    ) {
        // `assert` and `panic` are the intrinsics only as free calls; a call
        // with a receiver is a callable field of that name.
        match callee {
            "assert" if receiver.is_none() => {
                self.emit_line_directive(span);
                if let Some(condition) = args.first() {
                    self.emit_guards(condition);
                    let condition_c = self.value(condition);
                    self.push(&format!(
                        "    if (!({condition_c})) cl_trap(\"E11213\", \"assertion failed\");"
                    ));
                }
            }
            "panic" if receiver.is_none() => {
                self.emit_line_directive(span);
                self.emit_panic(args.first());
            }
            _ => {
                self.emit_line_directive(span);
                // A callable field's receiver may carry a runtime index, so
                // its guards run before the call exactly like an argument's.
                if let Some(receiver) = receiver {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
                // A by-value fixed-array result is C's hidden out-parameter:
                // the call writes through the caller's destination instead of
                // assigning the (unassignable) array result. A discarded result
                // still needs storage, so it writes into a statement-local
                // destination that the cleanup releases.
                let array_result = match result {
                    Some(place) => self.substitute(&place.ty).is_fixed_array(),
                    None => self
                        .callee_result_type(callee, receiver)
                        .is_some_and(|ty| ty.is_fixed_array()),
                };
                if array_result {
                    if let Some(place) = result {
                        let destination = self.place(place);
                        let call = self.call_with_destination(
                            callee,
                            type_args,
                            args,
                            receiver,
                            &destination,
                        );
                        self.push(&format!("    {call};"));
                    } else if let Some(ty) = self.callee_result_type(callee, receiver) {
                        let dest = self.unique_local("__cl_discard");
                        self.push("    {");
                        self.push(&format!(
                            "        {} = {};",
                            declarator(&ty, &dest, self.types),
                            self.empty_state(&ty)
                        ));
                        let call = self.call_with_destination(
                            callee,
                            type_args,
                            args,
                            receiver,
                            &dest,
                        );
                        self.push(&format!("        {call};"));
                        if self.needs_drop(&ty) {
                            self.emit_drop_expr(&dest, &ty);
                        }
                        self.push("    }");
                    }
                    return;
                }
                let call = self.call(callee, type_args, args, receiver);
                let prefix = match result {
                    Some(place) => format!("{} = ", self.place(place)),
                    None => String::new(),
                };
                self.push(&format!("    {prefix}{call};"));
            }
        }
    }

    /// Renders a `panic` message for the C runtime.
    ///
    /// The runtime takes a pointer and a length, so no NUL terminator is
    /// required. A string literal's bytes live in static storage and are
    /// passed directly. Every other form is evaluated once into a
    /// block-local of its own type, so the pointer and the length read the
    /// same value and a side-effecting message expression runs once: a `str`
    /// view passes its pointer and length, an owned `String` passes its
    /// handle through the string accessors, and any other type keeps today's
    /// behavior.
    fn emit_panic(&mut self, arg: Option<&Value>) {
        let Some(arg) = arg else {
            self.push("    cl_panic((const unsigned char *)\"panic\", (usize)5);");
            return;
        };
        // The message argument may carry runtime guards and a deferred
        // materialization (an element read or an index), so they run first,
        // exactly as they do for a call argument.
        self.emit_guards(arg);
        if let ValueKind::Str(text) = &arg.kind {
            let escaped = escape_c_string(text.as_bytes());
            self.push(&format!(
                "    cl_panic((const unsigned char *){escaped}, (usize){});",
                text.len()
            ));
            return;
        }
        let ty = self.substitute(&arg.ty);
        let local = self.unique_local("__cl_panic_msg");
        let decl = declarator(&ty, &local, self.types);
        let lowered = self.store_text(arg, &ty);
        self.push("    {");
        self.push(&format!("        {decl} = {lowered};"));
        match &ty.kind {
            TyKind::Handle(name) if name == "String" => {
                self.push(&format!(
                    "        cl_panic((const unsigned char *)cl_string_ptr({local}), (usize)cl_string_len({local}));"
                ));
            }
            TyKind::Str | TyKind::StaticStr => {
                self.push(&format!(
                    "        cl_panic((const unsigned char *)({local}).ptr, (usize)(({local}).len));"
                ));
            }
            TyKind::CString | TyKind::Raw(_) => {
                // A C string pointer is NUL-terminated, so its byte length is
                // measured at the call. This keeps the pointer forms printing
                // their text, as they did before the length-based runtime.
                self.push(&format!(
                    "        cl_panic((const unsigned char *)({local}), (usize)cl_cstring_len((const char *)({local})));"
                ));
            }
            _ => {
                self.push(&format!("        cl_panic({local}, (usize)0);"));
            }
        }
        self.push("    }");
    }

    /// The declared parameter modes of a known user or `ffi` function.
    pub(super) fn callee_modes(&self, callee: &str) -> Option<Vec<clc_front::backend::ast::Mode>> {
        if let Some(info) = self.resolve_function(callee) {
            return Some(info.decl.params.iter().map(|param| param.mode).collect());
        }
        self.ffi_callee_signature(callee)
            .map(|signature| signature.params.iter().map(|param| param.mode).collect())
    }

    /// The declared parameter types of a known user or `ffi` function.
    ///
    /// A user signature resolves through the emitter's current generic
    /// substitution, so a call inside a generic body sees the concrete
    /// parameter types. The call-site renderer uses this to widen a `String`
    /// argument to the `str` view a parameter expects.
    pub(super) fn callee_param_types(&self, callee: &str) -> Option<Vec<Ty>> {
        if let Some(info) = self.resolve_function(callee) {
            let names = type_param_names(info.decl);
            return Some(
                info.decl
                    .params
                    .iter()
                    .map(|param| {
                        let ty = self.resolve_in_module(&info.module, &param.ty, &names);
                        substitute_in(&ty, &self.subst)
                    })
                    .collect(),
            );
        }
        self.ffi_callee_signature(callee).map(|signature| {
            signature
                .params
                .iter()
                .map(|param| resolve_ty(&param.ty, &[], self.types))
                .collect()
        })
    }

    /// The parameter types of a known user function under the call's explicit
    /// type arguments.
    ///
    /// The call's own type arguments fix the callee's parameters, so the
    /// caller's substitution must not leak into them: the declared parameter
    /// types are resolved fresh and the instance substitution is applied. A
    /// type argument that mentions the caller's parameter is substituted first.
    /// Without type arguments the call is inferred and
    /// [`Self::callee_param_types`] already carries the caller's substitution;
    /// an `ffi` callee has no type parameters and keeps its own signature.
    pub(super) fn instance_param_types(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
    ) -> Option<Vec<Ty>> {
        if type_args.is_empty() {
            return self.callee_param_types(callee);
        }
        let info = self.resolve_function(callee)?;
        let names = type_param_names(info.decl);
        // A generic body's recorded type arguments can still be opaque: the
        // substituted argument values resolve them through the same matcher
        // the call symbol uses, so the rendered argument conversions match the
        // prototype the symbol names.
        let concrete = self.resolved_call_type_args(info, type_args, args);
        Some(
            info.decl
                .params
                .iter()
                .map(|param| {
                    let ty = self.resolve_in_module(&info.module, &param.ty, &names);
                    substitute_instance(&ty, &names, &concrete)
                })
                .collect(),
        )
    }

    /// The declared return type of a known user function, with the active
    /// generic substitution applied.
    ///
    /// `None` for an unknown callee or an intrinsic, whose result type the
    /// emitter does not need to name here. The call-site renderer uses this to
    /// learn whether a result is a by-value fixed array, which C lowers through
    /// a hidden destination argument.
    pub(super) fn callee_return_type(&self, callee: &str) -> Option<Ty> {
        self.resolve_function(callee).map(|info| {
            let names = type_param_names(info.decl);
            let ty = self.resolve_in_module(&info.module, &info.decl.returns, &names);
            self.substitute(&ty)
        })
    }

    /// The declared return type of a call whose callee is a value.
    ///
    /// A func-typed local or parameter wins over a same-named module function,
    /// because a binding shadows a module name; the local's signature then
    /// decides whether a fixed-array result needs the hidden destination. A
    /// callable field carries its signature on the receiver value, a lambda
    /// capture through the environment, a module-level func-typed global on
    /// its own symbol, and a callable-bound closure parameter on its two-word
    /// value. Every other callee resolves as a named function.
    pub(super) fn callee_result_type(
        &self,
        callee: &str,
        receiver: Option<&ir::Value>,
    ) -> Option<Ty> {
        if let Some(ty) = self.callee_func_type(callee, receiver) {
            if let TyKind::Func(signature) = &ty.kind {
                return Some((*signature.returns).clone());
            }
        }
        if let Some(ty) = self.closure_param_type(callee) {
            if let TyKind::Closure(closure) = &ty.kind {
                return Some((*closure.returns).clone());
            }
        }
        self.callee_return_type(callee)
    }

    /// The function type of a call whose callee is a func value.
    ///
    /// A callable receiver (a struct field or a call result), a func-typed
    /// local or parameter, a lambda capture, and a module-level func-typed
    /// global all carry the signature the argument renderer needs. A declared
    /// function, an `ffi` function, and an intrinsic yield `None`, so those
    /// calls keep the declared-signature path.
    pub(super) fn callee_func_type(&self, callee: &str, receiver: Option<&ir::Value>) -> Option<Ty> {
        if let Some(receiver) = receiver {
            let ty = self.substitute(&receiver.ty);
            if matches!(ty.kind, TyKind::Func(_)) {
                return Some(ty);
            }
        }
        if let Some(ty) = self.func_value_type(callee) {
            return Some(ty);
        }
        // A module-level func-typed global resolves through its own identity:
        // a qualified or imported spelling names the exact binding, and a
        // bare name is taken only when the current module declares it or a
        // single module does.
        self.func_global_binding(callee).map(|(_, ty)| ty)
    }

    /// The checked type of a func-typed local, parameter, or lambda capture.
    ///
    /// The declaration order mirrors the call-resolution order in the
    /// lowering: a local or parameter shadows a capture, which shadows a
    /// module name. `None` when the name is not a func-typed binding.
    pub(super) fn func_value_type(&self, name: &str) -> Option<Ty> {
        if let Some(function) = self.function {
            let declared = function
                .locals
                .iter()
                .map(|local| (&local.name, &local.ty))
                .chain(
                    function
                        .params
                        .iter()
                        .map(|param| (&param.name, &param.ty)),
                );
            for (local, ty) in declared {
                if local == name
                    || self
                        .local_names
                        .get(local)
                        .is_some_and(|c_name| c_name == name)
                {
                    let ty = self.substitute(ty);
                    return matches!(ty.kind, TyKind::Func(_)).then_some(ty);
                }
            }
        }
        let site = self.function?.lambda_site?;
        let closure = self.sema.closures().get(&site)?;
        let capture = closure
            .captures
            .iter()
            .find(|capture| capture.name == name)?;
        let ty = self.substitute(&capture.ty);
        matches!(ty.kind, TyKind::Func(_)).then_some(ty)
    }

    /// Drops the previous value of an assignment target before it is overwritten.
    ///
    /// An assignment to a live owned place must release the old value first, or
    /// it leaks. The drop is null-safe, so writing a fresh (empty) target is
    /// unaffected; a scalar target owns nothing and is skipped.
    fn emit_reassigned_target_drop(&mut self, target: &Place) {
        let ty = self.resolved_place_ty(target);
        if self.needs_drop(&ty) {
            self.emit_drop(target);
        }
    }

    /// Emits an assignment, releasing the old owned value without a use-after-free.
    ///
    /// The right-hand side may read the target, as in `f = dup(borrow f)`, so
    /// the old value cannot be released before the right-hand side is
    /// evaluated. An owned target is therefore handled through a scratch local:
    /// the old value is saved, the right-hand side is stored into the target,
    /// and only then is the saved value released. A target that owns nothing is
    /// overwritten directly.
    /// True when a value's evaluation carries a statement-only discard.
    ///
    /// A deferred `len` runs its operand's effects through a `DiscardThen`.
    /// A fresh growable container has no C expression-form drop, so the
    /// enclosing conditional must use the per-arm statement store instead of
    /// a `?:` expression that would drop the effects or leak the previous
    /// value.
    pub(super) fn needs_statement_discard(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::DiscardThen { .. } => true,
            ValueKind::Binary { left, right, .. } => {
                self.needs_statement_discard(left) || self.needs_statement_discard(right)
            }
            ValueKind::Unary { operand, .. } => self.needs_statement_discard(operand),
            ValueKind::Cast { value: inner, .. } => self.needs_statement_discard(inner),
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.needs_statement_discard(condition)
                    || self.needs_statement_discard(then_value)
                    || self.needs_statement_discard(else_value)
            }
            ValueKind::Member { base, .. } => self.needs_statement_discard(base),
            ValueKind::Index { base, index } => {
                self.needs_statement_discard(base) || self.needs_statement_discard(index)
            }
            ValueKind::Call { args, receiver, .. } => {
                receiver
                    .as_deref()
                    .is_some_and(|receiver| self.needs_statement_discard(receiver))
                    || args.iter().any(|arg| self.needs_statement_discard(arg))
            }
            ValueKind::Intrinsic { args, .. } => {
                args.iter().any(|arg| self.needs_statement_discard(arg))
            }
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.needs_statement_discard(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.needs_statement_discard(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.needs_statement_discard(fill))
            }
            ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                ValuePiece::Literal(_) => false,
                ValuePiece::Placeholder { value: inner, .. } => self.needs_statement_discard(inner),
            }),
            ValueKind::Materialize { value: inner, .. } => {
                self.needs_statement_discard(inner)
            }
            _ => false,
        }
    }

    /// Emits a scalar conditional store with per-arm statement effects.
    ///
    /// A scalar destination needs no save/drop dance, but a deferred `len`
    /// effect still has to run inside its selected arm. Each arm's guards and
    /// discard effects are emitted in the branch, then the arm's value is
    /// copied to the destination.
    fn emit_scalar_conditional_assign(
        &mut self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        self.emit_guards(condition);
        let condition_c = self.value(condition);
        self.push(&format!("    if ({condition_c}) {{"));
        self.emit_scalar_conditional_arm(target_c, ty, then_value);
        self.push("    } else {");
        self.emit_scalar_conditional_arm(target_c, ty, else_value);
        self.push("    }");
    }

    /// Emits one scalar arm, recursing through a nested conditional.
    fn emit_scalar_conditional_arm(&mut self, target_c: &str, ty: &Ty, arm: &Value) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("        if ({condition_c}) {{"));
            self.emit_scalar_conditional_arm(target_c, ty, then_value);
            self.push("        } else {");
            self.emit_scalar_conditional_arm(target_c, ty, else_value);
            self.push("        }");
            return;
        }
        self.emit_guards(arm);
        let lowered = self.store_text(arm, ty);
        self.push(&format!("        {target_c} = {lowered};"));
    }

    /// True when an owning store's value cannot observe the destination's
    /// old value, so the old value may be released before the value is
    /// evaluated (the language releases the old value, then stores the new
    /// one).
    ///
    /// The old value can only be reached through storage that holds a view, a
    /// pointer, or a handle into it, so a value that reads no such storage —
    /// a call over constants, a literal, a read of scalars — cannot observe
    /// the release. A global destination is visible to every call, so any
    /// value other than a bare constant is evaluated first there; every other
    /// destination is reachable only through what the value reads.
    fn store_value_is_stable(&self, target: &Place, value: &Value) -> bool {
        if store_value_is_constant(value) {
            return true;
        }
        // A local, a compiler temporary, a parameter (a lent slot is always a
        // caller's frame storage, because a global cannot be lent), a
        // captured binding, and a loop alias are reachable only through what
        // the value reads; a global is visible to any call.
        if matches!(target.base, PlaceBase::Global(_)) {
            return false;
        }
        // A string or array view can lead only to storage a view can be
        // taken of; an opaque handle such as a file has none, so reopening
        // one (`f = openFile(toCString(path), …)`) still closes it first.
        let views = self.type_viewable(&self.resolved_place_ty(target));
        // A parameter or a captured binding may be the same storage as
        // another argument the caller lent alongside it (`g(x, x.s)` passes
        // the old `x.s` handle as `c`), so a value that reads a parameter, a
        // capture, or a temporary copied from one, whose type could carry the
        // old value or reach it, is evaluated first there.
        let may_alias = |ty: &Ty| self.type_reaches_storage(ty, views) || self.type_holds_handle(ty);
        if matches!(target.base, PlaceBase::Param(_) | PlaceBase::EnvField { .. })
            && value_reads_with(
                value,
                &|place| {
                    matches!(place.base, PlaceBase::Param(_) | PlaceBase::EnvField { .. })
                        && may_alias(&self.resolved_place_ty(place))
                },
                &|temp| may_alias(&self.resolved_value_ty(temp)),
            )
        {
            return false;
        }
        !self.value_reads_reaching_storage(value, views)
    }

    /// True when a value of `ty` holds an owned handle or box (directly, in a
    /// fixed array, or in a struct field or type argument), so a copy of it
    /// may be the very handle another binding owns. A type parameter or an
    /// unknown type is assumed to hold one.
    fn type_holds_handle(&self, ty: &Ty) -> bool {
        self.types.holds_handle(&self.substitute(ty))
    }

    /// True when an owning store through `pointer` must evaluate `value`
    /// before it releases the element's old value.
    ///
    /// The rule matches [`Self::store_value_is_stable`]: an element of frame
    /// storage is reachable only through what the value reads, so only a
    /// value that reads storage able to reach it (a pinned view argument in a
    /// temporary, for example) waits; an element of a global or behind a
    /// `raw` pointer is visible to any call, so every value but a constant
    /// waits.
    fn element_store_reads_old_value(&self, pointer: &Value, value: &Value) -> bool {
        if store_value_is_constant(value) {
            return false;
        }
        if pointer_targets_local_storage(pointer) {
            self.value_reads_reaching_storage(value, true)
        } else {
            true
        }
    }

    /// True when `value` reads a place or compiler temporary (a pinned view
    /// argument, for example) whose type can reach other storage (see
    /// [`Self::type_reaches_storage`]); with `views` false, string and array
    /// views do not count.
    fn value_reads_reaching_storage(&self, value: &Value, views: bool) -> bool {
        value_reads_with(
            value,
            &|place| self.type_reaches_storage(&self.resolved_place_ty(place), views),
            &|temp| self.type_reaches_storage(&self.resolved_value_ty(temp), views),
        )
    }

    /// True when a view can be taken of storage a value of `ty` owns: a
    /// `String` or `Buffer`, a fixed array (a slice of it), a box, or an
    /// aggregate, closure, or type parameter that may hold one.
    ///
    /// Any other owned handle (a file, a window, a user handle) is opaque:
    /// safe code cannot derive a string or array view from it.
    fn type_viewable(&self, ty: &Ty) -> bool {
        self.types.viewable(&self.substitute(ty))
    }

    /// True when a value of `ty` can hold a view or a pointer, and so can
    /// lead to storage it does not own: a string or array view, a `cstring`,
    /// a `raw` pointer, a closure, or an aggregate that holds one.
    ///
    /// Scalars, enums, owned handles and boxes, function pointers, and fixed
    /// arrays and structs built only from them cannot. A type parameter or an
    /// unknown type is assumed to reach storage, and a generic instance counts
    /// its type arguments as well as its fields (a growable array of views
    /// stores them behind a handle).
    fn type_reaches_storage(&self, ty: &Ty, views: bool) -> bool {
        self.types.reaches_storage(&self.substitute(ty), views)
    }

    fn emit_assign(&mut self, span: clc_front::backend::span::Span, target: &Place, value: &Value) {
        let ty = self.resolved_place_ty(target);
        self.emit_line_directive(span);
        if ty.is_fixed_array() {
            self.emit_fixed_array_assign(target, &ty, value);
            return;
        }
        // A literal with a field that has no C initializer form stores its
        // fields through statements, whether or not the type owns anything;
        // a fixed-array field is such a field even for a duplicable type.
        if let ValueKind::StructLit { name, fields } = &value.kind {
            if self.struct_literal_needs_stores(name, fields) {
                self.emit_struct_literal_store(target, &ty, fields);
                return;
            }
        }
        // An element target is reached through storage a view or a loop alias
        // can read through another base, so a right-hand side that reads any
        // named binding or aliased element may read the value being released.
        let element_target = target.projections.iter().any(|projection| {
            matches!(
                projection,
                ir::Projection::Element(_) | ir::Projection::ElementTemp(_)
            )
        });
        if self.needs_drop(&ty) {
            // An owned conditional moves the chosen arm into the destination
            // per path: a value expression would copy the handle and leave the
            // arm owning the same storage.
            if let ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } = &value.kind
            {
                let target_c = self.place(target);
                // A literal arm may move part of a named destination out of
                // it while the save holds the old value.
                let destination = (!element_target).then(|| (target_c.clone(), target.clone()));
                let outer = std::mem::replace(&mut self.move_destination, destination);
                self.emit_conditional_move_assign_for(
                    &target_c,
                    &ty,
                    condition,
                    then_value,
                    else_value,
                    element_target,
                );
                self.move_destination = outer;
                return;
            }
        }
        // A conditional of structs stores its arms per field when an arm
        // cannot use a C aggregate initializer, even though the type owns
        // nothing (a fixed-array field makes a `?:` on two struct values
        // invalid C).
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            if self.conditional_struct_needs_stores(&ty, then_value, else_value) {
                let target_c = self.place(target);
                self.emit_struct_conditional_assign(
                    &target_c,
                    &ty,
                    condition,
                    then_value,
                    else_value,
                );
                return;
            }
        }
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            if self.needs_statement_discard(then_value)
                || self.needs_statement_discard(else_value)
            {
                let target_c = self.place(target);
                if self.emits_drop(&ty) {
                    self.emit_conditional_move_assign(
                        &target_c,
                        &ty,
                        condition,
                        then_value,
                        else_value,
                    );
                } else {
                    self.emit_scalar_conditional_assign(
                        &target_c,
                        &ty,
                        condition,
                        then_value,
                        else_value,
                    );
                }
                return;
            }
        }
        if !self.emits_drop(&ty) {
            if matches!(target.base, PlaceBase::Temp(temp) if Some(temp) == self.split_condition_temp)
                && target.projections.is_empty()
            {
                let target_c = self.place(target);
                if self.emit_split_condition_store(&target_c, value) {
                    return;
                }
            }
            self.emit_guards(value);
            let target_c = self.place(target);
            let lowered = self.store_text(value, &ty);
            self.push(&format!("    {target_c} = {lowered};"));
            return;
        }
        let target_c = self.place(target);
        // A raw-deref read used as an owned store value moves the pointee: the
        // source is emptied through its own address, exactly as the raw store's
        // value is emptied, so only the destination owns the moved value. A
        // projected member (`(*p).s`) moves the selected member, not the whole
        // pointee. A duplicable value copies and stays intact.
        let moves_pointee = self.needs_drop(&ty) && value_moves_pointee(value);
        let reads_target = value_reads_base(value, target)
            || self.raw_alias_store(target, value)
            || (element_target && moves_pointee)
            || (element_target
                && (value_reads_named_binding(value) || value_reads_alias(value)))
            || (matches!(target.base, PlaceBase::DerefTemp { .. })
                && (value_reads_named_binding(value) || value_reads_alias(value)));
        if !reads_target && self.store_value_is_stable(target, value) {
            // A value that cannot reach the old value through any storage it
            // reads may run after the release (`f = OpenFile()` closes the old
            // file first).
            self.emit_drop(target);
            self.emit_guards(value);
            let lowered = self.store_text(value, &ty);
            self.push(&format!("    {target_c} = {lowered};"));
        } else if !reads_target {
            // A right-hand side that may reach the old value is evaluated
            // before the release (`s = stringOf(v)` with `v` a view of `s`
            // must read `v` first): the new value waits in a scratch local,
            // the old value is released, and the scratch value is stored.
            let fresh = self.unique_local("__cl_new");
            self.push("    {");
            self.emit_guards(value);
            let lowered = self.store_text(value, &ty);
            self.push(&format!(
                "        {} = {lowered};",
                declarator(&ty, &fresh, self.types)
            ));
            self.emit_drop(target);
            self.push(&format!("        {target_c} = {fresh};"));
            self.push("    }");
        } else {
            // The right-hand side reads the target (`f = dup(borrow f)`), so the
            // old value must survive until the right-hand side has been
            // evaluated. Save it, store the new value, then release the saved
            // old value.
            let save = self.unique_local("__cl_save");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(&ty, &save, self.types),
                target_c
            ));
            self.emit_guards(value);
            let lowered = self.store_text(value, &ty);
            self.push(&format!("        {target_c} = {lowered};"));
            if moves_pointee {
                // The raw source may name the destination's own storage. The
                // source move then clears the saved duplicate instead of the
                // destination, so the moved value stays in place.
                self.emit_arm_source_moves_with_target(
                    value,
                    &ty,
                    Some(&target_c),
                    Some(&save),
                );
            }
            self.emit_drop_expr(&save, &ty);
            self.push("    }");
        }
        if moves_pointee && !reads_target {
            self.emit_arm_source_moves(value, &ty);
        }
        // A struct literal stores through a C compound initializer, which has
        // no statement position of its own, so a field that reads through a
        // raw pointer is emptied here once the literal holds its value.
        if let ValueKind::StructLit { fields, .. } = &value.kind {
            for (_, field) in fields {
                if value_moves_pointee(field) {
                    let field_ty = self.resolved_value_ty(field);
                    if self.needs_drop(&field_ty) {
                        self.emit_arm_source_moves(field, &field_ty);
                    }
                }
            }
        }
    }

    /// Emits the copy and source-empty of a place move.
    ///
    /// The caller has already rendered the two places and decided whether the
    /// move needs the runtime self-slot guard.
    fn emit_move_place(&mut self, target: &Place, source: &Place, target_c: &str, source_c: &str) {
        let source_value = Value::new(source.ty.clone(), ValueKind::Place(source.clone()));
        if self.needs_drop(&self.resolved_place_ty(target)) && self.raw_alias_store(target, &source_value) {
            self.emit_raw_alias_move(target, source, target_c, source_c);
            return;
        }
        self.emit_reassigned_target_drop(target);
        // C cannot assign an array, so a fixed-array move copies the
        // bytes instead; the zeroed source below empties the original.
        // A fixed-array parameter is adjusted to a pointer to its
        // first element, so the parameter name already is the array's
        // address and the byte count comes from the element type.
        if self.resolved_place_ty(target).is_fixed_array() {
            let target_param = self.is_array_param_place(target);
            let source_param = self.is_array_param_place(source);
            let target_value = if target_param {
                target_c.to_owned()
            } else {
                format!("&({target_c})")
            };
            let source_value = if source_param {
                source_c.to_owned()
            } else {
                format!("&({source_c})")
            };
            let bytes = if !target_param {
                format!("sizeof({target_c})")
            } else if !source_param {
                format!("sizeof({source_c})")
            } else {
                let target_ty = self.resolved_place_ty(target);
                self.array_param_bytes(target_c, &target_ty)
            };
            self.push(&format!(
                "    memcpy({target_value}, {source_value}, {bytes});"
            ));
        } else if clc_front::backend::types::is_null_shaped(&self.resolved_place_ty(source))
            && !clc_front::backend::types::is_null_shaped(&self.resolved_place_ty(target))
            && self.carries_null_value(&self.resolved_place_ty(target))
        {
            // A null-shaped source lowers to the target's own empty
            // value: a view target needs its zero view and a handle
            // target its null, not the shape's `void *`.
            let empty = self.null_value(&self.resolved_place_ty(target));
            self.push(&format!("    {target_c} = {empty};"));
        } else {
            self.push(&format!("    {target_c} = {source_c};"));
        }
        // A move whose source type does not own at this instantiation
        // is a plain copy: the source stays intact for a duplicable
        // instance, while an owning one empties it. The source type is
        // the resolved place type, so a source recorded opaquely — the
        // member of an element placeholder — empties exactly as the
        // concrete spelling does.
        let source_ty = self.resolved_place_ty(source);
        if self.needs_drop(&source_ty) {
            self.emit_move_zero_place(source, source_c, &source_ty);
        }
    }

    /// Emits a whole-array copy for a fixed-array assignment.
    ///
    /// The target place is rendered and delegated to
    /// [`Self::emit_fixed_array_assign_to`] together with whether the value
    /// reads it, so a value that reads the target survives until the copy has
    /// run.
    fn emit_fixed_array_assign(&mut self, target: &Place, ty: &Ty, value: &Value) {
        let target_c = self.place(target);
        // An array target is storage a view binding or a loop alias can read
        // through another base, so the release waits for any named or aliased
        // read the right-hand side carries.
        let raw_alias = self.needs_drop(ty) && self.raw_alias_store(target, value);
        let reads_target = value_reads_base(value, target)
            || value_reads_named_binding(value)
            || value_reads_alias(value)
            || value_reads_raw_deref(value)
            || raw_alias;
        // The duplicable path only needs an eager temporary when the literal
        // actually reads the destination storage; a named source that names
        // another object does not. An element reached through a loop alias can
        // still name the target, so that case keeps the conservative flag.
        let literal_self_read = value_reads_base(value, target)
            || value_reads_alias(value)
            || value_reads_raw_deref(value);
        let target = self.array_target(target, &target_c);
        self.raw_alias_order = raw_alias;
        self.emit_fixed_array_assign_to(
            &target,
            ty,
            value,
            reads_target,
            literal_self_read,
        );
        self.raw_alias_order = false;
    }

    /// Emits a whole-array store into a rendered C lvalue.
    ///
    /// C arrays are not assignable, so the bytes travel with `memcpy`. A
    /// literal stores element by element, a conditional branches per arm, and
    /// a by-value call writes into a temporary first, because the callee may
    /// read the target. A right-hand side that renders to the target itself
    /// (`a = a;`) already holds the value, so only its guards can have an
    /// effect. When the target owns elements and the value may read it
    /// (`reads_target`), the old bytes are saved into a zeroed local first and
    /// released once after the copy; otherwise the old value is released
    /// before the copy. `literal_self_read` is the precise subset of
    /// `reads_target` that names the destination storage: a duplicable literal
    /// uses it to decide between an eager temporary and the direct element
    /// stores, because an unrelated named source needs no temporary. The
    /// rendered form lets a run-time element target, a struct-literal field,
    /// and a plain place share one core.
    pub(super) fn emit_fixed_array_assign_to(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        value: &Value,
        reads_target: bool,
        literal_self_read: bool,
    ) {
        // Only the direct store that asked for it uses the compare-first
        // order; a nested store keeps its own form.
        let raw_alias = std::mem::take(&mut self.raw_alias_order);
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            self.emit_fixed_array_conditional_assign(
                target,
                ty,
                condition,
                then_value,
                else_value,
                literal_self_read,
            );
            return;
        }
        if let ValueKind::ArrayLit { elements, fill } = &value.kind {
            // An array literal has one initializer per element, so it is
            // stored element by element; a `memcpy` cannot name its braces.
            if self.needs_drop(ty) {
                if reads_target {
                    // The literal may read the destination, so its elements are
                    // evaluated into a zeroed temporary first: the reads see
                    // the old value in the frozen left-to-right order. The old
                    // bytes are then saved, the destination is cleared, the
                    // filled bytes are copied in, and the temporary is zeroed
                    // (its elements moved out) before the saved owners release.
                    let rhs = self.unique_local("__cl_rhs");
                    self.push("    {");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(ty, &rhs, self.types),
                        self.empty_state(ty)
                    ));
                    let rhs_target = ArrayTarget::object(&rhs);
                    self.emit_array_assign_to(&rhs_target, ty, elements, fill, false);
                    let save = self.unique_local("__cl_save");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(ty, &save, self.types),
                        self.empty_state(ty)
                    ));
                    self.push(&format!(
                        "        memcpy(&({save}), {}, {});",
                        target.address, target.bytes
                    ));
                    self.push(&format!(
                        "        memset({}, 0, {});",
                        target.address, target.bytes
                    ));
                    self.push(&format!(
                        "        memcpy({}, &({rhs}), {});",
                        target.address, target.bytes
                    ));
                    self.shadow_clear(&rhs);
                    self.push(&format!(
                        "        memset(&({rhs}), 0, {});",
                        target.bytes
                    ));
                    self.emit_drop_expr(&save, ty);
                    self.push("    }");
                } else {
                    self.emit_drop_expr(&target.text, ty);
                    self.emit_array_assign_to(target, ty, elements, fill, false);
                }
            } else {
                if literal_self_read {
                    // A duplicable literal may still read the destination it
                    // overwrites: the first element store would change the
                    // value the next element reads, and a fill expression
                    // would be re-evaluated against the partly stored array.
                    // Evaluate the literal into a temporary first, then copy
                    // it over the destination in one step.
                    let rhs = self.unique_local("__cl_rhs");
                    self.push("    {");
                    self.push(&format!(
                        "        {} = {};",
                        declarator(ty, &rhs, self.types),
                        self.empty_state(ty)
                    ));
                    let rhs_target = ArrayTarget::object(&rhs);
                    self.emit_array_assign_to(&rhs_target, ty, elements, fill, false);
                    self.push(&format!(
                        "        memcpy({}, &({rhs}), {});",
                        target.address, target.bytes
                    ));
                    self.push("    }");
                } else {
                    self.emit_array_assign_to(target, ty, elements, fill, false);
                }
            }
            return;
        }
        if let ValueKind::Call {
            callee,
            type_args,
            args,
            receiver,
        } = &value.kind
        {
            // A by-value fixed-array call writes through a hidden out-parameter,
            // so it needs storage before the target is released. The call runs
            // into a fresh temporary first, because the callee may read the
            // target.
            if let Some(receiver) = receiver.as_deref() {
                self.emit_guards(receiver);
            }
            for arg in args {
                self.emit_guards(arg);
            }
            let temp = self.unique_local("__cl_call");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(ty, &temp, self.types),
                self.empty_state(ty)
            ));
            let call =
                self.call_with_destination(callee, type_args, args, receiver.as_deref(), &temp);
            self.push(&format!("        {call};"));
            if self.needs_drop(ty) {
                self.emit_drop_expr(&target.text, ty);
            }
            self.push(&format!(
                "        memcpy({}, &({temp}), {});",
                target.address, target.bytes
            ));
            self.emit_move_zero(&temp, ty);
            self.push("    }");
            return;
        }
        if let ValueKind::ClosureCall { callable, args } = &value.kind {
            // A lifted closure with a by-value fixed-array return uses the same
            // hidden out-parameter ABI, with the destination after the
            // environment and the lambda's own arguments.
            self.emit_guards(callable);
            for arg in args {
                self.emit_guards(arg);
            }
            let temp = self.unique_local("__cl_call");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(ty, &temp, self.types),
                self.empty_state(ty)
            ));
            let call = self.closure_call_with_destination(callable, args, Some(&temp));
            self.push(&format!("        {call};"));
            if self.needs_drop(ty) {
                self.emit_drop_expr(&target.text, ty);
            }
            self.push(&format!(
                "        memcpy({}, &({temp}), {});",
                target.address, target.bytes
            ));
            self.emit_move_zero(&temp, ty);
            self.push("    }");
            return;
        }
        let value_c = self.value(value);
        if value_c == target.text {
            self.emit_guards(value);
            return;
        }
        if !self.needs_drop(ty) {
            self.emit_guards(value);
            let value_c = self.store_text(value, ty);
            let source = self.array_source_address(value, &value_c);
            self.push(&format!(
                "    memcpy({}, {source}, {});",
                target.address, target.bytes
            ));
            return;
        }
        if !reads_target {
            // The value does not read the target, so the old value is released
            // before the value is evaluated.
            self.emit_drop_expr(&target.text, ty);
            self.emit_guards(value);
            let value_c = self.store_text(value, ty);
            let source = self.array_source_address(value, &value_c);
            self.push(&format!(
                "    memcpy({}, {source}, {});",
                target.address, target.bytes
            ));
            self.emit_arm_source_moves(value, ty);
            return;
        }
        // The value reads the target, so the old value must survive until the
        // bytes have been copied. Save it by byte copy, copy the new value in,
        // then release the saved old value.
        let save = self.unique_local("__cl_save");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &save, self.types),
            self.empty_state(ty)
        ));
        self.push(&format!(
            "        memcpy(&({save}), {}, {});",
            target.address, target.bytes
        ));
        self.emit_guards(value);
        // The original source of a transfer materialization is the place it
        // copied; that place's adjusted address is the one the caller passed.
        // A source with no place address is compared through the stable
        // temporary the store materialized.
        let value_c = self.store_text(value, ty);
        let source = self.array_source_address(value, &value_c);
        let alias_source = self
            .array_alias_address(value)
            .unwrap_or_else(|| source.clone());
        self.push(&format!(
            "        memcpy({}, {source}, {});",
            target.address, target.bytes
        ));
        // A source read through a raw pointer may be the target itself: it is
        // compared before it is emptied, so a self-move keeps its value and
        // empties only the duplicate save.
        let raw_source = raw_alias;
        if !raw_source {
            self.emit_arm_source_moves(value, ty);
        }
        // The source may be the target's own storage. The saved bytes then
        // repeat the value the target still owns, so releasing the save would
        // free the same elements a second time. Compare the original source
        // address with the target address and clear the duplicate save on the
        // self-alias path. The address is taken from the source before the
        // stable copy, because an adjusted array parameter already names the
        // array's address.
        self.push(&format!(
            "        if (((void *)({alias_source})) == ((void *)({}))) {{",
            target.address
        ));
        self.shadow_clear(&save);
        self.push(&format!("            cl_zero(&({save}));"));
        self.push("        } else {");
        if raw_source {
            self.emit_arm_source_moves(value, ty);
        }
        self.emit_drop_expr(&save, ty);
        self.push("        }");
        self.push("    }");
    }

    /// Emits a fixed-array conditional into a rendered target.
    ///
    /// The condition is evaluated once and each arm runs inside its own
    /// branch, so an arm's guards and calls execute only when the arm is
    /// chosen. A duplicable destination takes a byte copy per arm. An owned
    /// destination saves its old value first: it stays alive while the chosen
    /// arm is stored, an arm that names the target copies the saved value
    /// back, and the saved value is released once afterwards.
    pub(super) fn emit_fixed_array_conditional_assign(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        literal_self_read: bool,
    ) {
        if !self.needs_drop(ty) {
            if !self.init_fill_guards_emitted {
                self.emit_guards(condition);
            }
            let condition_c = self.value(condition);
            self.push(&format!("    if ({condition_c}) {{"));
            let saved_fill_guards = self.init_fill_guards_emitted;
            self.init_fill_guards_emitted = false;
            // A module initializer never walks an arm eagerly, so the arm's
            // element stores run their own checks too.
            let saved_walked_guards = std::mem::replace(&mut self.init_walked_guards, false);
            let saved = self.shadow_enter_arms(then_value);
            self.shadow_push_arm(1);
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                then_value,
                None,
                literal_self_read,
            );
            self.shadow_pop_arm();
            self.push("    } else {");
            self.shadow_push_arm(2);
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                else_value,
                None,
                literal_self_read,
            );
            self.shadow_pop_arm();
            self.shadow_leave(saved);
            self.push("    }");
            self.init_fill_guards_emitted = saved_fill_guards;
            self.init_walked_guards = saved_walked_guards;
            return;
        }
        // The old target must survive until the chosen arm has been stored,
        // because an arm may name the target itself. The old bytes are saved
        // first and released after the branch; an arm that names the target
        // copies the saved value back, which empties the save so its release
        // is a no-op.
        let save = self.unique_local("__cl_save");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &save, self.types),
            self.empty_state(ty)
        ));
        self.push(&format!(
            "        memcpy(&({save}), {}, {});",
            target.address, target.bytes
        ));
        // A take of the destination inside the condition may transfer the
        // saved array to a callee before the arm stores the replacement. The
        // same runtime alias capture the scalar conditional store uses records
        // whether that take ran and named this array, so the saved bytes are
        // zeroed before the release instead of being freed again.
        let mut pointees = Vec::new();
        self.consumed_pointees(condition, &mut pointees);
        self.consumed_pointees(then_value, &mut pointees);
        self.consumed_pointees(else_value, &mut pointees);
        // A named-place take of the destination is a place move-out; it also
        // needs the capture. `arm_consumes_target` compares by containment, so
        // a subobject take creates the capture and the runtime range decides.
        let place_consumed = self.arm_consumes_target(condition, &target.text)
            || self.arm_consumes_target(then_value, &target.text)
            || self.arm_consumes_target(else_value, &target.text);
        let capture = (place_consumed
            || pointees
                .iter()
                .any(|pointee| self.needs_drop(&self.resolved_value_ty(pointee))))
            .then(|| TakeCapture {
                flag: self.unique_local("__cl_take_alias"),
                address: target.address.clone(),
                save_base: format!("&({save})"),
                save_bytes: format!("sizeof({save})"),
                offset: self.unique_local("__cl_take_off"),
                length: self.unique_local("__cl_take_len"),
            });
        let has_capture = capture.is_some();
        if let Some(capture) = &capture {
            self.push(&format!("        bool {} = 0;", capture.flag));
            self.push(&format!("        unsigned long {} = 0;", capture.offset));
            self.push(&format!("        unsigned long {} = 0;", capture.length));
        }
        let alias_capture = capture.clone();
        let mut live_captures = self.take_capture.clone();
        if let Some(capture) = capture {
            live_captures.push(capture);
        }
        let saved_capture = std::mem::replace(&mut self.take_capture, live_captures);
        if !self.init_fill_guards_emitted {
            self.emit_guards(condition);
        }
        let condition_c = self.value(condition);
        if has_capture {
            // Settle the take range before either arm runs, exactly as the
            // scalar conditional store does: the condition runs once into a
            // local, the range is read, and the branch uses the local.
            let cond_local = self.unique_local("__cl_cond");
            self.push(&format!("        bool {cond_local} = {condition_c};"));
            if let Some(capture) = &alias_capture {
                self.push(&format!("        if ({}) {{", capture.flag));
                self.push(&format!(
                    "            memset((char *)({}) + ({}), 0, ({}));",
                    capture.save_base, capture.offset, capture.length
                ));
                self.push("        }");
            }
            self.push(&format!("        if ({cond_local}) {{"));
        } else {
            self.push(&format!("        if ({condition_c}) {{"));
        }
        let saved_fill_guards = self.init_fill_guards_emitted;
        self.init_fill_guards_emitted = false;
        // A module initializer never walks an arm eagerly, so the arm's
        // element stores run their own checks too.
        let saved_walked_guards = std::mem::replace(&mut self.init_walked_guards, false);
        // Each arm's work is recorded under its arm, at the conditional's own
        // operand site.
        let saved = self.shadow_enter_arms(then_value);
        self.shadow_push_arm(1);
        self.emit_fixed_array_assign_arm(
            target,
            ty,
            then_value,
            Some(&save),
            literal_self_read,
        );
        self.shadow_pop_arm();
        self.push("        } else {");
        self.shadow_push_arm(2);
        self.emit_fixed_array_assign_arm(
            target,
            ty,
            else_value,
            Some(&save),
            literal_self_read,
        );
        self.shadow_pop_arm();
        self.shadow_leave(saved);
        self.push("        }");
        self.init_fill_guards_emitted = saved_fill_guards;
        self.init_walked_guards = saved_walked_guards;
        // An arm-time take records the flag only while the chosen arm runs;
        // clear the consumed save subrange after the branch as the scalar
        // conditional store does.
        if let Some(capture) = &alias_capture {
            self.push(&format!("        if ({}) {{", capture.flag));
            self.push(&format!(
                "            memset((char *)({}) + ({}), 0, ({}));",
                capture.save_base, capture.offset, capture.length
            ));
            self.push("        }");
        }
        self.take_capture = saved_capture;
        self.emit_drop_expr(&save, ty);
        self.push("    }");
    }

    /// Emits a discarded fixed-array conditional.
    ///
    /// The conditional's value is unused, so a place-rooted arm is a read, not
    /// a move: copying it into a discard temporary and zeroing the place would
    /// empty a binding the surrounding code still owns. Only a fresh arm is
    /// evaluated into a temporary and released, and a nested conditional
    /// recurses on the selected path.
    pub(super) fn emit_fixed_array_conditional_discard(
        &mut self,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        let needs_dest =
            self.discard_arm_needs_dest(then_value) || self.discard_arm_needs_dest(else_value);
        let mut target = None;
        if needs_dest {
            let dest = self.unique_local("__cl_discard");
            self.push("    {");
            self.push(&format!(
                "        {} = {};",
                declarator(ty, &dest, self.types),
                self.empty_state(ty)
            ));
            target = Some(ArrayTarget::object(&dest));
        }
        self.emit_guards(condition);
        let condition_c = self.value(condition);
        self.push(&format!("    if ({condition_c}) {{"));
        let saved = self.shadow_enter_arms(then_value);
        self.shadow_push_arm(1);
        self.emit_fixed_array_discard_arm(ty, then_value, target.as_ref());
        self.shadow_pop_arm();
        self.push("    } else {");
        self.shadow_push_arm(2);
        self.emit_fixed_array_discard_arm(ty, else_value, target.as_ref());
        self.shadow_pop_arm();
        self.shadow_leave(saved);
        self.push("    }");
        if let Some(target) = &target {
            if self.needs_drop(ty) {
                self.emit_drop_expr(&target.text, ty);
            }
        }
        if needs_dest {
            self.push("    }");
        }
    }

    /// True when a discarded arm reads an owning place.
    ///
    /// A duplicable place can be copied into the discard destination and
    /// dropped harmlessly; an owning place must stay a read, because the
    /// destination's release would free the caller's storage. Composite arms
    /// recurse, so a literal with one owning place leaf is skipped whole.
    fn arm_roots_at_place(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_) => self.needs_drop(&self.substitute(&value.ty)),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.arm_roots_at_place(base)
            }
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => self.arm_roots_at_place(operand),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.arm_roots_at_place(then_value) || self.arm_roots_at_place(else_value)
            }
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().any(|element| self.arm_roots_at_place(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.arm_roots_at_place(fill))
            }
            ValueKind::StructLit { fields, .. } => {
                fields.iter().any(|(_, field)| self.arm_roots_at_place(field))
            }
            ValueKind::Cast { value, .. } => self.arm_roots_at_place(value),
            _ => false,
        }
    }

    /// True when a discarded struct conditional can store both arms safely.
    ///
    /// A fresh call or a struct literal with only fresh or duplicable-place
    /// fields may be stored into the discard destination and released; an arm
    /// with an owning place field must not be copied there, because the
    /// destination's release would free storage the caller still owns. A
    /// nested conditional recurses through the per-arm store; only an
    /// already-materialized temporary or an owning place arm keeps the
    /// per-arm fallback.
    fn struct_conditional_discard_safe(&self, then_value: &Value, else_value: &Value) -> bool {
        self.struct_arm_discard_safe(then_value) && self.struct_arm_discard_safe(else_value)
    }

    /// True when one struct-conditional arm can be stored in the discard
    /// destination.
    ///
    /// A nested conditional recurses through the same per-arm store. An
    /// already-materialized temporary or an owning place arm keeps the
    /// per-arm fallback.
    fn struct_arm_discard_safe(&self, arm: &Value) -> bool {
        match &arm.kind {
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.struct_arm_discard_safe(then_value)
                    && self.struct_arm_discard_safe(else_value)
            }
            ValueKind::Materialize { .. } | ValueKind::Temp(_) => false,
            _ => !self.arm_roots_at_place(arm),
        }
    }

    /// True when a discarded arm needs a destination to evaluate its fresh
    /// value.
    fn discard_arm_needs_dest(&self, arm: &Value) -> bool {
        if let ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } = &arm.kind
        {
            return self.discard_arm_needs_dest(then_value)
                || self.discard_arm_needs_dest(else_value);
        }
        !self.arm_roots_at_place(arm)
    }

    /// Emits one arm of a discarded fixed-array conditional.
    fn emit_fixed_array_discard_arm(
        &mut self,
        ty: &Ty,
        arm: &Value,
        target: Option<&ArrayTarget>,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("        if ({condition_c}) {{"));
            self.shadow_push_arm(1);
            self.emit_fixed_array_discard_arm(ty, then_value, target);
            self.shadow_pop_arm();
            self.push("        } else {");
            self.shadow_push_arm(2);
            self.emit_fixed_array_discard_arm(ty, else_value, target);
            self.shadow_pop_arm();
            self.push("        }");
            return;
        }
        if self.arm_roots_at_place(arm) {
            // The selector and any index guards still run; the bytes stay with
            // the caller. The `sizeof` marker keeps the C build warning-free
            // when the arm's only source use is the skipped read.
            self.emit_guards(arm);
            self.emit_place_use_marker(arm);
            return;
        }
        let Some(target) = target else {
            return;
        };
        self.emit_fixed_array_assign_arm(target, ty, arm, None, false);
    }

    /// Marks the caller storage a discarded place arm reads as used.
    ///
    /// The discard never evaluates the place, so without a marker the C
    /// compiler can report the source binding as set but never used. A
    /// `sizeof` marker names the storage without reading it or running an
    /// index expression; the guards already ran separately. A fixed-array
    /// parameter is a pointer in C, where `sizeof` on it fails
    /// `-Wsizeof-array-argument`, so it is marked through its address, as the
    /// parameter markers are.
    fn emit_place_use_marker(&mut self, value: &Value) {
        match &value.kind {
            ValueKind::Place(place) => {
                let text = self.value(value);
                let array_param = matches!(
                    &place.base,
                    PlaceBase::Param(name) if !self.pointer_params.contains(name)
                ) && place.projections.is_empty()
                    && self.substitute(&value.ty).is_fixed_array();
                if array_param {
                    self.push(&format!("        if (sizeof(&{text})) {{ }}"));
                } else {
                    self.push(&format!("        if (sizeof({text})) {{ }}"));
                }
            }
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.emit_place_use_marker(base);
            }
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => self.emit_place_use_marker(operand),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.emit_place_use_marker(then_value);
                self.emit_place_use_marker(else_value);
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.emit_place_use_marker(element);
                }
                if let Some(fill) = fill {
                    self.emit_place_use_marker(fill);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.emit_place_use_marker(field);
                }
            }
            ValueKind::Cast { value, .. } => self.emit_place_use_marker(value),
            _ => {}
        }
    }

    /// Emits one arm of a fixed-array conditional assignment.
    ///
    /// The arm is stored into `target`; `save` holds the destination's old
    /// value while the branch runs, so an arm that names the destination can
    /// restore it. A nested conditional recurses, and a call writes into a
    /// fresh statement-local before its bytes are copied in, so a callee that
    /// reads the destination still sees the old value.
    fn emit_fixed_array_assign_arm(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        arm: &Value,
        save: Option<&str>,
        literal_self_read: bool,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("                if ({condition_c}) {{"));
            self.shadow_push_arm(1);
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                then_value,
                save,
                literal_self_read,
            );
            self.shadow_pop_arm();
            self.push("                } else {");
            self.shadow_push_arm(2);
            self.emit_fixed_array_assign_arm(
                target,
                ty,
                else_value,
                save,
                literal_self_read,
            );
            self.shadow_pop_arm();
            self.push("                }");
            return;
        }
        if self.value(arm) == target.text {
            // The arm names the destination. Without a save the destination
            // already holds its own value; with one, the old value is restored
            // and the save emptied so the later release is a no-op.
            if let Some(save) = save {
                self.push(&format!(
                    "                memcpy({}, &({save}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(save, ty);
            }
            return;
        }
        // An arm whose rendered lvalue is the destination object itself is a
        // self-copy even when it spells the object through a different
        // address form (`*(&(a[i]))` against `a[i]`). The arm's guards still
        // run, the saved value is restored, and no aliasing copy is emitted.
        let arm_text = self.value(arm);
        if target_object_text(&target.text) == target_object_text(&arm_text) {
            self.emit_guards(arm);
            if let Some(save) = save {
                self.push(&format!(
                    "                memcpy({}, &({save}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(save, ty);
            }
            return;
        }
        // Every storage arm gets the runtime self-alias guard: an arm that
        // names the destination through another pointer or parameter spelling
        // restores the save instead of moving the bytes onto themselves.
        if save.is_some() && arm_has_storage_root(arm) {
            // The arm may name the destination through another index spelling,
            // so the branch compares the storage addresses before copying.
            self.emit_guards(arm);
            let arm_c = self.value(arm);
            let arm_address = self.array_source_address(arm, &arm_c);
            self.push(&format!(
                // The arm may be an adjusted array parameter (a pointer) and
                // the target an array address; cast both to void for the
                // comparison so the strict C build stays warning-free.
                "                if (((void *)({arm_address})) == ((void *)({}))) {{",
                target.address
            ));
            if let Some(save) = save {
                self.push(&format!(
                    "                    memcpy({}, &({save}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(save, ty);
            }
            self.push("                } else {");
            self.push(&format!(
                "                    memcpy({}, {arm_address}, {});",
                target.address, target.bytes
            ));
            // A distinct arm is a move: the bytes travel to the destination
            // and the source is emptied, exactly as the general arm does.
            self.emit_fixed_array_arm_source_move(arm, &arm_c, ty);
            self.push("                }");
            return;
        }
        match &arm.kind {
            ValueKind::ArrayLit { elements, fill } => {
                if literal_self_read {
                    // Every element must read the old destination, so the
                    // literal is evaluated into a zeroed temporary before the
                    // bytes are copied in.
                    let rhs = self.unique_local("__cl_rhs");
                    self.push(&format!(
                        "                {} = {};",
                        declarator(ty, &rhs, self.types),
                        self.empty_state(ty)
                    ));
                    let rhs_target = ArrayTarget::object(&rhs);
                    self.emit_array_assign_to(&rhs_target, ty, elements, fill, false);
                    self.push(&format!(
                        "                memcpy({}, &({rhs}), {});",
                        target.address, target.bytes
                    ));
                    self.push(&format!(
                        "                memset(&({rhs}), 0, {});",
                        target.bytes
                    ));
                } else {
                    self.emit_array_assign_to(target, ty, elements, fill, false);
                }
            }
            ValueKind::Call {
                callee,
                type_args,
                args,
                receiver,
            } => {
                let temp = self.unique_local("__cl_arm");
                self.push(&format!(
                    "                {} = {};",
                    declarator(ty, &temp, self.types),
                    self.empty_state(ty)
                ));
                if let Some(receiver) = receiver.as_deref() {
                    self.emit_guards(receiver);
                }
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.call_with_destination(
                    callee,
                    type_args,
                    args,
                    receiver.as_deref(),
                    &temp,
                );
                self.push(&format!("                {call};"));
                self.push(&format!(
                    "                memcpy({}, &({temp}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(&temp, ty);
            }
            ValueKind::ClosureCall { callable, args } => {
                let temp = self.unique_local("__cl_arm");
                self.push(&format!(
                    "                {} = {};",
                    declarator(ty, &temp, self.types),
                    self.empty_state(ty)
                ));
                self.emit_guards(callable);
                for arg in args {
                    self.emit_guards(arg);
                }
                let call = self.closure_call_with_destination(callable, args, Some(&temp));
                self.push(&format!("                {call};"));
                self.push(&format!(
                    "                memcpy({}, &({temp}), {});",
                    target.address, target.bytes
                ));
                self.emit_move_zero(&temp, ty);
            }
            _ => {
                self.emit_guards(arm);
                let arm_c = self.store_text(arm, ty);
                let source = self.array_source_address(arm, &arm_c);
                self.push(&format!(
                    "                memcpy({}, {source}, {});",
                    target.address, target.bytes
                ));
                // An owned arm is a move: the bytes travel to the destination
                // and the source is emptied, so only the chosen arm is moved.
                self.emit_fixed_array_arm_source_move(arm, &arm_c, ty);
            }
        }
    }

    /// Empties the source of a fixed-array conditional arm after its bytes
    /// have moved to the destination.
    ///
    /// An owned arm is a move, so the destination and the arm must not both
    /// keep the same handles. The rendered arm is emptied after the copy, and
    /// a place arm empties through its own storage so the spelled slot is the
    /// one that is cleared.
    fn emit_fixed_array_arm_source_move(&mut self, arm: &Value, arm_c: &str, ty: &Ty) {
        if !self.needs_drop(ty) {
            return;
        }
        let source_ty = self.substitute(&arm.ty);
        if !self.needs_drop(&source_ty) {
            return;
        }
        self.emit_take_alias(arm, &source_ty);
        if let ValueKind::Place(place) = &arm.kind {
            self.emit_move_zero_place(place, arm_c, &source_ty);
        } else {
            self.emit_move_zero(arm_c, &source_ty);
        }
    }

    /// True when a conditional of structs needs per-arm store forms.
    ///
    /// A C `?:` on two struct values copies bytes, which cannot initialize a
    /// fixed-array field. The value must be stored per arm instead, with any
    /// arm that is a struct literal storing its fields. An owned struct takes
    /// the owned branch store, so this predicate is only consulted for a
    /// duplicable struct.
    pub(super) fn conditional_struct_needs_stores(
        &self,
        ty: &Ty,
        then_value: &Value,
        else_value: &Value,
    ) -> bool {
        if !matches!(&ty.kind, TyKind::Struct(..)) {
            return false;
        }
        [then_value, else_value].into_iter().any(|arm| match &arm.kind {
            ValueKind::StructLit { name, fields } => {
                self.struct_literal_needs_stores(name, fields)
            }
            // A conditional arm is stored by the same per-arm rule, so a
            // nested literal that needs stores makes the outer store a
            // per-arm store too.
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => self.conditional_struct_needs_stores(ty, then_value, else_value),
            _ => false,
        })
    }

    /// Emits a duplicable struct conditional through one branch per arm.
    ///
    /// The condition runs once. An arm that is a struct literal whose fields
    /// need stores is built in a fresh local and moved in; every other arm is
    /// a plain struct assignment, which C allows for a type with no ownership.
    pub(super) fn emit_struct_conditional_assign(
        &mut self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        if !self.init_fill_guards_emitted {
            self.emit_guards(condition);
        }
        let condition_c = self.value(condition);
        self.push(&format!("    if ({condition_c}) {{"));
        let saved_fill_guards = self.init_fill_guards_emitted;
        self.init_fill_guards_emitted = false;
        // A module initializer never walks an arm eagerly, so the arm's
        // element stores run their own checks too.
        let saved_walked_guards = std::mem::replace(&mut self.init_walked_guards, false);
        // Each arm's work is recorded under its arm, at the conditional's own
        // operand site.
        let saved = self.shadow_enter_arms(then_value);
        self.shadow_push_arm(1);
        self.emit_struct_value_store_arm(target_c, ty, then_value);
        self.shadow_pop_arm();
        self.push("    } else {");
        self.shadow_push_arm(2);
        self.emit_struct_value_store_arm(target_c, ty, else_value);
        self.shadow_pop_arm();
        self.push("    }");
        self.shadow_restore(saved);
        self.init_fill_guards_emitted = saved_fill_guards;
        self.init_walked_guards = saved_walked_guards;
    }

    /// Stores one arm of a duplicable struct conditional into the target.
    ///
    /// A struct literal that needs stores is built in a fresh local first, so
    /// a field that reads the target still sees the old value. Every other arm
    /// is a plain struct assignment.
    fn emit_struct_value_store_arm(&mut self, target_c: &str, ty: &Ty, arm: &Value) {
        // A nested conditional selects its own arm; emit the same branch and
        // per-arm store recursively, so a call-filled fixed-array field keeps
        // its hidden destination on the evaluated path.
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_struct_conditional_assign(target_c, ty, condition, then_value, else_value);
            return;
        }
        if let ValueKind::StructLit { name, fields } = &arm.kind {
            if self.struct_literal_needs_stores(name, fields) {
                let local = self.unique_local("__cl_arm");
                self.push("        {");
                self.push(&format!(
                    "            {} = {};",
                    declarator(ty, &local, self.types),
                    self.empty_state(ty)
                ));
                self.emit_struct_literal_fields(&local, ty, fields);
                self.push(&format!("            {target_c} = {local};"));
                self.push("        }");
                return;
            }
        }
        self.emit_guards(arm);
        let arm_c = self.store_text(arm, ty);
        self.push(&format!("        {target_c} = {arm_c};"));
    }

    /// True when a literal holds a fixed-array field with no C initializer form.
    ///
    /// A C aggregate initializer cannot name the result of a call that writes
    /// through the fixed-array hidden out-parameter, and a fixed-array
    /// conditional needs one store per path. A literal with such a field takes
    /// the per-field store form, exactly as the direct store spelling does. A
    /// nested literal renders inside the same initializer, so its own fields
    /// are searched too.
    /// True when a struct literal must be built with per-field stores.
    fn value_needs_struct_stores(&self, value: &Value) -> bool {
        if let ValueKind::StructLit { name, fields } = &value.kind {
            self.struct_literal_needs_stores(name, fields)
        } else {
            false
        }
    }

    fn fixed_array_field_needs_stores(&self, fields: &[(String, Value)]) -> bool {
        fields.iter().any(|(_, field)| {
            let field_ty = self.substitute(&field.ty);
            if field_ty.is_fixed_array()
                && matches!(
                    field.kind,
                    ValueKind::Call { .. }
                        | ValueKind::ClosureCall { .. }
                        | ValueKind::Conditional { .. }
                )
            {
                return true;
            }
            if let ValueKind::StructLit { fields, .. } = &field.kind {
                return self.fixed_array_field_needs_stores(fields);
            }
            // An array-literal element that carries a call-filled field takes
            // the same statement-form store route: the brace list would call
            // the function without its hidden fixed-array destination.
            if let ValueKind::ArrayLit { elements, fill } = &field.kind {
                return elements
                    .iter()
                    .any(|element| self.array_element_needs_stores(element))
                    || fill
                        .as_deref()
                        .is_some_and(|fill| self.array_element_needs_stores(fill));
            }
            false
        })
    }

    /// True when an array element carries a literal whose fields need stores.
    ///
    /// The element is judged as a literal at its own position, so a nested
    /// literal and each arm of an element conditional are searched the same
    /// way.
    fn array_element_needs_stores(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::StructLit { fields, .. } => self.fixed_array_field_needs_stores(fields),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.array_element_needs_stores(then_value)
                    || self.array_element_needs_stores(else_value)
            }
            _ => false,
        }
    }

    /// True when a struct literal needs the per-field store form.
    ///
    /// A C aggregate initializer cannot name a fixed-array field, and it
    /// cannot move an owned conditional's chosen arm; a nested literal that
    /// itself needs stores has no initializer form either. Any of those makes
    /// the whole literal store every field through statements, in source
    /// order, which a C initializer cannot mix with without reordering
    /// side-effecting fields.
    ///
    /// C99 6.7.8p23 leaves initializer-list evaluation order unspecified. The
    /// supported-toolchain contract is that GCC and vbcc evaluate the list in
    /// the written (declaration) order; a source order that differs is forced
    /// through this store form instead, so the language's source-order rule
    /// does not depend on the C order. The same-order case is pinned by
    /// `st22_same_order_aggregate_evaluates_in_order` (`12`) and the
    /// differing-order case by `st23_differing_order_aggregate_uses_stores`
    /// (`21`) in `template_placeholder_residuals_ii_spec_test`.
    pub(super) fn struct_literal_needs_stores(
        &self,
        name: &str,
        fields: &[(String, Value)],
    ) -> bool {
        // A C aggregate initializer evaluates its entries in declaration
        // order. A source order that differs would run side-effecting fields
        // out of order, so the literal takes the per-field store form.
        if self.struct_literal_order_differs(name, fields) {
            return true;
        }
        fields.iter().any(|(_, field)| {
            let field_ty = self.substitute(&field.ty);
            if field_ty.is_fixed_array()
                || (self.needs_drop(&field_ty)
                    && (matches!(field.kind, ValueKind::Conditional { .. })
                        || value_moves_pointee(field)))
            {
                return true;
            }
            // A consumed projection or a nested literal that carries one has
            // its fill and move-out deferred, so the field must store through
            // statements to emit them at its turn.
            if has_deferred_fill(field) {
                return true;
            }
            if let ValueKind::StructLit { name, fields } = &field.kind {
                return self.struct_literal_needs_stores(name, fields);
            }
            if let ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } = &field.kind
            {
                return self.conditional_struct_needs_stores(
                    &field_ty,
                    then_value,
                    else_value,
                );
            }
            false
        })
    }

    /// Emits a struct literal as per-field stores into an owned destination.
    ///
    /// Every field is stored in source order, because a C aggregate initializer
    /// cannot mix with later stores without reordering side-effecting fields.
    /// A target that no field reads is dropped first. When a field's value
    /// reads the target, the whole literal is built in a fresh local first, so
    /// every field still reads the old value; the old target is released after
    /// the fields have been evaluated, and the local is then moved in.
    fn emit_struct_literal_store(
        &mut self,
        target: &Place,
        ty: &Ty,
        fields: &[(String, Value)],
    ) {
        let target_c = self.place(target);
        // A field that reads the target, or (for an owning type) one that may
        // reach the old value through what it reads, is built before the old
        // value is released, as a whole-value store is.
        let reads_target = fields.iter().any(|(_, field)| {
            value_reads_base(field, target)
                || (self.needs_drop(ty) && !self.store_value_is_stable(target, field))
        });
        if !reads_target {
            self.emit_drop(target);
            self.emit_struct_literal_fields(&target_c, ty, fields);
            return;
        }
        let local = self.unique_local("__cl_lit");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &local, self.types),
            self.empty_state(ty)
        ));
        self.emit_struct_literal_fields(&local, ty, fields);
        self.emit_drop(target);
        self.push(&format!("        {target_c} = {local};"));
        self.push("    }");
    }

    /// Stores every field of a struct literal into a rendered C lvalue, in
    /// source order.
    ///
    /// A fixed-array field goes through the fixed-array store core, because C
    /// cannot assign an array field. A nested literal that needs stores is
    /// stored field by field into the field lvalue. An owned conditional field
    /// branches through [`Self::emit_conditional_move_assign`] so the chosen
    /// arm moves into the field; every other field is stored as a plain
    /// assignment, and a moved source is emptied.
    pub(super) fn emit_struct_literal_fields(
        &mut self,
        target_c: &str,
        _ty: &Ty,
        fields: &[(String, Value)],
    ) {
        for (name, field) in fields {
            let field_ty = self.substitute(&field.ty);
            let field_c = format!("{target_c}.{}", super::member_c_name(name));
            if field_ty.is_fixed_array() {
                let field_target = ArrayTarget::object(&field_c);
                self.emit_fixed_array_assign_to(&field_target, &field_ty, field, false, false);
                continue;
            }
            if let ValueKind::StructLit { name, fields: inner } = &field.kind {
                if self.struct_literal_needs_stores(name, inner) {
                    self.emit_struct_literal_fields(&field_c, &field_ty, inner);
                    continue;
                }
            }
            // The per-arm copy form below owns nothing: a place arm would be
            // copied while its source still owns the value. An owning field
            // keeps the save/move branch further down.
            if !self.needs_drop(&field_ty) {
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &field.kind
                {
                    if self.conditional_struct_needs_stores(&field_ty, then_value, else_value) {
                        self.emit_struct_conditional_assign(
                            &field_c,
                            &field_ty,
                            condition,
                            then_value,
                            else_value,
                        );
                        continue;
                    }
                }
            }
            if self.needs_drop(&field_ty) {
                if let ValueKind::Conditional {
                    condition,
                    then_value,
                    else_value,
                } = &field.kind
                {
                    self.emit_conditional_move_assign(
                        &field_c,
                        &field_ty,
                        condition,
                        then_value,
                        else_value,
                    );
                    continue;
                }
            }
            self.emit_guards(field);
            let lowered = self.store_text(field, &field_ty);
            self.push(&format!("    {field_c} = {lowered};"));
            if self.needs_drop(&field_ty) {
                self.emit_arm_source_moves(field, &field_ty);
            }
        }
    }

    /// Emits an owned conditional store through one branch per arm.
    ///
    /// The destination is saved first, because an arm may name it: that arm
    /// restores the saved value and empties the save, so the single release
    /// after the branch is a no-op. A fresh destination saves its empty state,
    /// which releases nothing. Only the chosen arm's source is evaluated and
    /// emptied, so the destination owns exactly one value.
    pub(super) fn emit_conditional_move_assign(
        &mut self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
    ) {
        self.emit_conditional_move_assign_for(
            target_c,
            ty,
            condition,
            then_value,
            else_value,
            false,
        );
    }

    /// Emits an owned conditional store whose destination is an element.
    ///
    /// A destination reached through an element projection may be named by an
    /// arm through a different index spelling (`a[i].f` while the target pins
    /// its index in a temporary). The arm is therefore matched by its storage
    /// address, so an arm that resolves to the destination restores the saved
    /// value instead of copying it onto itself and then emptying the slot.
    fn emit_conditional_move_assign_for(
        &mut self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        element_target: bool,
    ) {
        let save = self.unique_local("__cl_save");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &save, self.types),
            target_c
        ));
        self.emit_conditional_move_store(
            target_c,
            ty,
            condition,
            then_value,
            else_value,
            Some(&save),
            element_target,
        );
        self.emit_drop_expr(&save, ty);
        self.push("    }");
    }

    /// Emits the branch of an owned conditional store into a rendered lvalue.
    ///
    /// The condition is evaluated once before the branch. Each arm is emitted
    /// by [`Self::emit_conditional_move_arm`]; a nested conditional recurses
    /// through the same rule, so the arm that runs is the only one evaluated.
    fn emit_conditional_move_store(
        &mut self,
        target_c: &str,
        ty: &Ty,
        condition: &Value,
        then_value: &Value,
        else_value: &Value,
        save: Option<&str>,
        element_target: bool,
    ) {
        // A raw-deref `take` in the condition or either arm may consume the
        // value the store saved. The taken value records an alias flag in the
        // same comma sequence that empties its pointee, so the flag is set
        // only when that take actually ran and its address named the
        // destination. The store then zeroes the save before either arm runs,
        // exactly when the callee already freed the saved storage.
        let mut pointees = Vec::new();
        self.consumed_pointees(condition, &mut pointees);
        self.consumed_pointees(then_value, &mut pointees);
        self.consumed_pointees(else_value, &mut pointees);
        // A named-place take of the destination is a place move-out, not a
        // raw-deref value move-out. It may sit in a short-circuit right or an
        // arm, so its own runtime move-out records the flag; the save must not
        // be cleared statically.
        let place_consumed = save.is_some()
            && (self.arm_consumes_target(condition, target_c)
                || self.arm_consumes_target(then_value, target_c)
                || self.arm_consumes_target(else_value, target_c));
        let capture = save.and_then(|save| {
            let owns = place_consumed
                || pointees
                    .iter()
                    .any(|pointee| self.needs_drop(&self.resolved_value_ty(pointee)));
            owns.then(|| TakeCapture {
                flag: self.unique_local("__cl_take_alias"),
                address: format!("&({target_c})"),
                save_base: format!("&({save})"),
                save_bytes: format!("sizeof({save})"),
                offset: self.unique_local("__cl_take_off"),
                length: self.unique_local("__cl_take_len"),
            })
        });
        let has_capture = capture.is_some();
        if let Some(capture) = &capture {
            self.push(&format!("    bool {} = 0;", capture.flag));
            self.push(&format!("    unsigned long {} = 0;", capture.offset));
            self.push(&format!("    unsigned long {} = 0;", capture.length));
        }
        let alias_capture = capture.clone();
        let mut live_captures = self.take_capture.clone();
        if let Some(capture) = capture {
            live_captures.push(capture);
        }
        let saved_capture = std::mem::replace(&mut self.take_capture, live_captures);
        self.emit_guards(condition);
        let condition_c = self.value(condition);
        if has_capture {
            // The condition is evaluated once into a local so the alias range
            // is settled before the branches: the consumed subrange of the
            // save is cleared before an arm can restore or overwrite it. The
            // local is unique because a source binding may already use the
            // generated spelling.
            let cond_local = self.unique_local("__cl_cond");
            self.push(&format!("    bool {cond_local} = {condition_c};"));
            if let Some(capture) = &alias_capture {
                self.push(&format!("    if ({}) {{", capture.flag));
                self.push(&format!(
                    "        memset((char *)({}) + ({}), 0, ({}));",
                    capture.save_base, capture.offset, capture.length
                ));
                self.push("    }");
            }
            self.push(&format!("        if ({cond_local}) {{"));
        } else {
            self.push(&format!("        if ({condition_c}) {{"));
        }
        // Each arm's work is recorded under its arm, at the conditional's own
        // operand site.
        let saved = self.shadow_enter_arms(then_value);
        self.shadow_push_arm(1);
        self.emit_conditional_move_arm(target_c, ty, then_value, save, element_target);
        self.shadow_pop_arm();
        self.push("        } else {");
        self.shadow_push_arm(2);
        self.emit_conditional_move_arm(target_c, ty, else_value, save, element_target);
        self.shadow_pop_arm();
        self.shadow_leave(saved);
        self.push("        }");
        // An arm that consumes the destination through a raw pointer records
        // its alias only while the arm runs, so the saved subrange is checked
        // again after the branch. A condition take already settled it above;
        // the second clear is then a no-op.
        if let Some(capture) = &alias_capture {
            self.push(&format!("    if ({}) {{", capture.flag));
            self.push(&format!(
                "        memset((char *)({}) + ({}), 0, ({}));",
                capture.save_base, capture.offset, capture.length
            ));
            self.push("    }");
        }
        self.take_capture = saved_capture;
    }

    /// Emits one arm of an owned conditional store.
    ///
    /// A call arm assigns its result directly, because the call produces a
    /// fresh value. A deferred call temporary is moved into the destination and
    /// emptied, so the statement-end release is a no-op. A place arm is copied
    /// and then emptied, so only the chosen arm is moved. An arm that names the
    /// destination restores the saved value when a save exists; an element
    /// destination matches a projected arm by its storage address, so a
    /// different index spelling for the same slot is recognized too.
    fn emit_conditional_move_arm(
        &mut self,
        target_c: &str,
        ty: &Ty,
        arm: &Value,
        save: Option<&str>,
        element_target: bool,
    ) {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &arm.kind
        {
            self.emit_guards(condition);
            let condition_c = self.value(condition);
            self.push(&format!("            if ({condition_c}) {{"));
            self.shadow_push_arm(1);
            self.emit_conditional_move_arm(target_c, ty, then_value, save, element_target);
            self.shadow_pop_arm();
            self.push("            } else {");
            self.shadow_push_arm(2);
            self.emit_conditional_move_arm(target_c, ty, else_value, save, element_target);
            self.shadow_pop_arm();
            self.push("            }");
            return;
        }
        if self.value(arm) == target_c || self.value(arm) == target_object_text(target_c) {
            if let Some(save) = save {
                self.push(&format!("            {target_c} = {save};"));
                self.emit_move_zero(save, ty);
            }
            return;
        }
        if element_target && arm_is_projected_place(arm) {
            let arm_c = self.value(arm);
            self.emit_guards(arm);
            self.push(&format!(
                "            if ((&({arm_c})) == (&({target_c}))) {{"
            ));
            if let Some(save) = save {
                self.push(&format!("                {target_c} = {save};"));
                self.emit_move_zero(save, ty);
            }
            self.push("            } else {");
            self.push(&format!("                {target_c} = {arm_c};"));
            self.emit_arm_source_moves_with_target(arm, ty, Some(target_c), save);
            self.push("            }");
            return;
        }
        // A struct-literal arm is built in a fresh local through per-field
        // stores, so a conditional field evaluates its condition once and a
        // target-reading condition still sees the old destination. A
        // fixed-array field stores through the same core as an owned
        // conditional field, because a C aggregate initializer cannot name it.
        if let ValueKind::StructLit { fields, .. } = &arm.kind {
            let local = self.unique_local("__cl_arm");
            self.push("            {");
            self.push(&format!(
                "                {} = {};",
                declarator(ty, &local, self.types),
                self.empty_state(ty)
            ));
            self.emit_struct_literal_fields(&local, ty, fields);
            // An arm that moved part of the destination out leaves the save
            // holding that part too: the save is taken again from the
            // destination, so it releases only what the arm did not move.
            if let (Some(save), Some((destination_c, destination))) = (save, &self.move_destination) {
                if destination_c == target_c && self.literal_moves_from(arm, destination) {
                    self.push(&format!("                {save} = {target_c};"));
                }
            }
            self.push(&format!("                {target_c} = {local};"));
            self.push("            }");
            return;
        }
        match &arm.kind {
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {
                self.emit_guards(arm);
                let call = self.value(arm);
                self.push(&format!("            {target_c} = {call};"));
            }
            ValueKind::Materialize { .. } => {
                self.emit_guards(arm);
                let temp = self.value(arm);
                self.push(&format!("            {target_c} = {temp};"));
                self.emit_move_zero(&temp, ty);
            }
            _ => {
                self.emit_guards(arm);
                let arm_c = self.store_text(arm, ty);
                self.push(&format!("            {target_c} = {arm_c};"));
                self.emit_arm_source_moves_with_target(arm, ty, Some(target_c), save);
            }
        }
    }

    /// True when storing a literal arm moves part of `destination` out of it:
    /// an owned field, a field of a nested literal or an element of an array
    /// literal, or an arm of a conditional field, that names storage
    /// overlapping the destination.
    fn literal_moves_from(&self, value: &Value, destination: &Place) -> bool {
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.literal_moves_from(field, destination)),
            ValueKind::ArrayLit { elements, fill } => elements
                .iter()
                .chain(fill.as_deref())
                .any(|element| self.literal_moves_from(element, destination)),
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.literal_moves_from(then_value, destination)
                    || self.literal_moves_from(else_value, destination)
            }
            _ => {
                named_place(value).is_some_and(|place| {
                    place.base == destination.base
                        && (place.projections.starts_with(&destination.projections)
                            || destination.projections.starts_with(&place.projections))
                }) && self.needs_drop(&self.substitute(&value.ty))
            }
        }
    }

    /// True when evaluating a value consumes the destination lvalue through a
    /// deferred `take` move-out.
    ///
    /// The scan walks the whole subtree, because a `take` call inside a
    /// condition or a nested arm consumes the destination before the branch
    /// that stores the new value runs. The comparison is on the rendered C
    /// lvalue, so it matches the branch store's own target spelling.
    fn arm_consumes_target(&self, value: &Value, target_c: &str) -> bool {
        self.arm_consumes_target_in(value, target_c, false)
    }

    /// The recursive walk behind [`Self::arm_consumes_target`].
    ///
    /// `materialized` is true inside a materialization: a taken conditional's
    /// selected place arm is moved into the temporary, so it leaves the
    /// caller's slot empty. A bare place outside one is only a read.
    fn arm_consumes_target_in(
        &self,
        value: &Value,
        target_c: &str,
        materialized: bool,
    ) -> bool {
        match &value.kind {
            ValueKind::Materialize {
                value: inner,
                move_outs,
                value_move_outs,
                ..
            } => {
                // Any owning take in a guarded operand may name the
                // destination through another spelling (an array parameter, a
                // raw alias); create the capture and let the runtime range
                // comparison decide. A skipped take leaves the flag clear.
                if !move_outs.is_empty() || !value_move_outs.is_empty() {
                    return true;
                }
                self.arm_consumes_target_in(inner, target_c, true)
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.arm_consumes_target_in(condition, target_c, materialized)
                    || self.arm_consumes_target_in(then_value, target_c, materialized)
                    || self.arm_consumes_target_in(else_value, target_c, materialized)
            }
            ValueKind::Place(place) => {
                materialized && place_may_overlap(&self.place(place), target_c)
            }
            ValueKind::Member { base, .. } => {
                self.arm_consumes_target_in(base, target_c, materialized)
            }
            ValueKind::Index { base, index } => {
                self.arm_consumes_target_in(base, target_c, materialized)
                    || self.arm_consumes_target_in(index, target_c, materialized)
            }
            ValueKind::Unary { operand, .. } => {
                self.arm_consumes_target_in(operand, target_c, materialized)
            }
            ValueKind::Binary { left, right, .. } => {
                self.arm_consumes_target_in(left, target_c, materialized)
                    || self.arm_consumes_target_in(right, target_c, materialized)
            }
            ValueKind::Cast { value: inner, .. } => {
                self.arm_consumes_target_in(inner, target_c, materialized)
            }
            ValueKind::Call { args, receiver, .. } => {
                receiver.as_deref().is_some_and(|receiver| {
                    self.arm_consumes_target_in(receiver, target_c, materialized)
                }) || args
                    .iter()
                    .any(|arg| self.arm_consumes_target_in(arg, target_c, materialized))
            }
            ValueKind::Intrinsic { args, .. } => args
                .iter()
                .any(|arg| self.arm_consumes_target_in(arg, target_c, materialized)),
            ValueKind::StructLit { fields, .. } => fields
                .iter()
                .any(|(_, field)| self.arm_consumes_target_in(field, target_c, materialized)),
            ValueKind::ArrayLit { elements, fill } => {
                elements
                    .iter()
                    .any(|element| self.arm_consumes_target_in(element, target_c, materialized))
                    || fill.as_deref().is_some_and(|fill| {
                        self.arm_consumes_target_in(fill, target_c, materialized)
                    })
            }
            ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                ValuePiece::Literal(_) => false,
                ValuePiece::Placeholder { value: inner, .. } => {
                    self.arm_consumes_target_in(inner, target_c, materialized)
                }
            }),
            ValueKind::Closure { captures, .. } => captures
                .iter()
                .any(|capture| self.arm_consumes_target_in(capture, target_c, materialized)),
            ValueKind::ClosureCall { callable, args } => {
                self.arm_consumes_target_in(callable, target_c, materialized)
                    || args
                        .iter()
                        .any(|arg| self.arm_consumes_target_in(arg, target_c, materialized))
            }
            _ => false,
        }
    }

    /// Collects the raw-deref pointees a conditional store's values consume.
    ///
    /// A `take` argument through a raw pointer records its taken value on the
    /// call's deferred materialization. When that call sits in the store's
    /// condition or either arm, the taken value may name the store's own
    /// destination, so the store must know whether the call actually ran
    /// before it trusts the saved old value. The walk visits every child — the
    /// right operand of `||` and the arms of `?:` included — because the
    /// alias flag is recorded at the move-out itself, so a skipped path simply
    /// leaves the flag clear. The flag is never inferred from the condition's
    /// shape.
    fn consumed_pointees<'v>(&self, value: &'v Value, out: &mut Vec<&'v Value>) {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.consumed_pointees(condition, out);
                self.consumed_pointees(then_value, out);
                self.consumed_pointees(else_value, out);
            }
            ValueKind::Materialize {
                value: inner,
                value_move_outs,
                ..
            } => {
                out.extend(value_move_outs.iter());
                self.consumed_pointees(inner, out);
            }
            ValueKind::DiscardThen { value: inner, .. } => self.consumed_pointees(inner, out),
            ValueKind::Binary { left, right, .. } => {
                self.consumed_pointees(left, out);
                self.consumed_pointees(right, out);
            }
            ValueKind::Member { base, .. } => self.consumed_pointees(base, out),
            ValueKind::Index { base, index } => {
                self.consumed_pointees(base, out);
                self.consumed_pointees(index, out);
            }
            ValueKind::Unary { op, operand } => {
                if matches!(op, UnaryOp::Deref) {
                    out.push(value);
                } else {
                    self.consumed_pointees(operand, out);
                }
            }
            ValueKind::Cast { value: inner, .. } => self.consumed_pointees(inner, out),
            ValueKind::Call { args, receiver, .. } => {
                if let Some(receiver) = receiver {
                    self.consumed_pointees(receiver, out);
                }
                for arg in args {
                    self.consumed_pointees(arg, out);
                }
            }
            ValueKind::Intrinsic { args, .. } => {
                for arg in args {
                    self.consumed_pointees(arg, out);
                }
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    self.consumed_pointees(field, out);
                }
            }
            ValueKind::ArrayLit { elements, fill } => {
                for element in elements {
                    self.consumed_pointees(element, out);
                }
                if let Some(fill) = fill {
                    self.consumed_pointees(fill, out);
                }
            }
            ValueKind::Template(pieces) => {
                for piece in pieces {
                    if let ValuePiece::Placeholder { value: inner, .. } = piece {
                        self.consumed_pointees(inner, out);
                    }
                }
            }
            ValueKind::Closure { captures, .. } => {
                for capture in captures {
                    self.consumed_pointees(capture, out);
                }
            }
            ValueKind::ClosureCall { callable, args } => {
                self.consumed_pointees(callable, out);
                for arg in args {
                    self.consumed_pointees(arg, out);
                }
            }
            _ => {}
        }
    }

    /// The rendered address of a consumed raw-deref value.
    ///
    /// A bare `*p` names the whole pointee, whose address is the pointer
    /// value; a projected `(*p).name` or `(*p).items[i]` names one member or
    /// element, whose address is taken from the projection. The store compares
    /// this address with the saved destination, so only a value of the
    /// destination's own type is a candidate (the caller filters by type).
    pub(super) fn deref_value_address(&self, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => Some(self.value(operand)),
            ValueKind::Member { .. } | ValueKind::Index { .. } => {
                // A projection rooted in a call result has no storage the
                // guard could name: `&(<call>().field)` is not an lvalue, and
                // re-rendering the call in a guard would repeat its effects.
                if Self::value_is_addressable(value) {
                    Some(format!("&({})", self.value(value)))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// True when a value's projection has storage whose address is legal.
    ///
    /// A call result and a conditional whose arms are not both places are
    /// rvalues: `&(<fresh>.field)` is not a C lvalue, and re-rendering the
    /// expression in a guard would repeat its call effects. A place, a
    /// dereference, and a conditional of two places are addressable.
    fn value_is_addressable(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(_)
            | ValueKind::Temp(_)
            | ValueKind::Materialize { .. }
            | ValueKind::Aggregate => true,
            ValueKind::Unary {
                op: UnaryOp::Deref,
                ..
            } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                Self::value_is_addressable(base)
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                Self::value_is_addressable(then_value) && Self::value_is_addressable(else_value)
            }
            _ => false,
        }
    }

    /// The address of a consumed value for the take-alias capture.
    ///
    /// A raw-deref take names its pointee through the pointer; a named-place
    /// take names the place itself. A fixed-array parameter already is the
    /// array's address, so it takes no address-of operator.
    pub(super) fn take_alias_address(&self, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::Place(place) => {
                Some(self.array_source_address(value, &self.place(place)))
            }
            _ => self.deref_value_address(value),
        }
    }

    /// Records whether a consumed taken value names a conditional store's
    /// saved destination.
    ///
    /// Only the `take` move-out paths call this. A plain arm source move or a
    /// store's own source copy does not consume the save, so it must not set
    /// the flag. The comparison uses the taken value's address and every live
    /// capture's destination range through integer addresses, so a raw pointer
    /// cast that reaches a destination through a different nominal type is
    /// still recognized and an unrelated object simply compares unequal.
    pub(super) fn emit_take_alias(&mut self, value: &Value, ty: &Ty) {
        if !self.needs_drop(ty) {
            return;
        }
        let captures = self.take_capture.clone();
        if captures.is_empty() {
            return;
        }
        let Some(address) = self.take_alias_address(value) else {
            return;
        };
        let source = format!("((unsigned long)({address}))");
        // A C-adjusted array parameter's name is the array address, so
        // `sizeof(*address)` measures one element; use the whole array extent.
        let source_size = if ty.is_fixed_array() {
            match &value.kind {
                ValueKind::Place(place) if self.is_array_param_place(place) => {
                    self.array_param_bytes(&self.place(place), ty)
                }
                _ => format!("sizeof(*({address}))"),
            }
        } else {
            format!("sizeof(*({address}))")
        };
        let source_end = format!("({source} + (unsigned long)({source_size}))");
        for capture in &captures {
            if address == capture.address {
                // The named place is the destination itself; a runtime
                // comparison would compare the same expression and trip the
                // strict build's tautological-compare warning.
                self.push(&format!("    {} = 1;", capture.flag));
                self.push(&format!("    {} = 0;", capture.offset));
                self.push(&format!("    {} = {};", capture.length, capture.save_bytes));
                continue;
            }
            let destination = format!("((unsigned long)({}))", capture.address);
            let destination_end =
                format!("({destination} + (unsigned long)({}))", capture.save_bytes);
            let contains = format!(
                "((({source} >= {destination}) && ({source} < {destination_end})) || \
                 (({destination} >= {source}) && ({destination} < {source_end})))"
            );
            let start = format!("(({source} > {destination}) ? {source} : {destination})");
            let end =
                format!("(({source_end} < {destination_end}) ? {source_end} : {destination_end})");
            self.push(&format!("    if ({contains}) {{"));
            self.push(&format!("        {} = 1;", capture.flag));
            self.push(&format!(
                "        {} = ({start}) - ({destination});",
                capture.offset
            ));
            self.push(&format!(
                "        {} = ({end}) - ({start});",
                capture.length
            ));
            self.push("    }");
        }
    }

    /// Empties the storage an arm's rendered value copied into the destination.
    ///
    /// A place or compiler temporary is copied and then zeroed, so the
    /// destination is the only owner. A composite value is rendered as an
    /// initializer that copies every storage-reading field, so each such source
    /// is emptied after the store; a fresh call or literal field has no caller
    /// storage to empty. A nested conditional empties only the arm its
    /// condition selects. This is what makes the statement-end release of a
    /// copied transfer temporary a no-op.
    pub(super) fn emit_arm_source_moves(&mut self, arm: &Value, ty: &Ty) {
        self.emit_arm_source_moves_with_target(arm, ty, None, None);
    }

    /// Emits an arm source move, restoring the save on a raw self-alias.
    ///
    /// A raw-deref arm source may name the same storage as the destination
    /// (`v = g ? (*p) : y` with `p = &v`). The arm store is then a self-copy,
    /// and emptying the source would empty the destination itself. The save is
    /// the duplicate owner in that case, so it is cleared and the source stays
    /// intact; every other source is emptied normally.
    fn emit_arm_source_moves_with_target(
        &mut self,
        arm: &Value,
        ty: &Ty,
        target: Option<&str>,
        save: Option<&str>,
    ) {
        // A null-shaped arm lowers to the destination's own empty value, so it
        // read no storage the store must empty.
        if self.carries_null_shape(arm) && self.carries_null_value(ty) {
            return;
        }
        // A raw-deref source moves the pointee into the destination. Every
        // live conditional save whose storage contains that pointee is
        // consumed, even when the source move belongs to a nested store.
        if value_moves_pointee(arm) {
            self.emit_take_alias(arm, ty);
        }
        let self_alias = target.zip(save).and_then(|(target, save)| {
            self.deref_value_address(arm)
                .map(|address| (address, target.to_owned(), save.to_owned()))
        });
        if let Some((address, target, _)) = &self_alias {
            self.push(&format!(
                "    if (((void *)({address})) == ((void *)(&({target})))) {{"
            ));
            if let Some(save) = save {
                self.emit_move_zero(save, ty);
            }
            self.push("    } else {");
        }
        match &arm.kind {
            ValueKind::Place(place) => {
                let source = self.value(arm);
                self.emit_move_zero_place(place, &source, ty);
            }
            ValueKind::Temp(_) | ValueKind::Materialize { .. } => {
                let source = self.value(arm);
                self.emit_move_zero(&source, ty);
            }
            // A raw-deref read used as a store value moves the pointee: the
            // source is emptied through its own address, exactly as a named
            // place source is emptied, so only the destination owns the value.
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let source = format!("*({})", self.value(operand));
                self.emit_move_zero(&source, ty);
            }
            // A projection is a move source only when it roots at storage the
            // caller owns; a field of a fresh call result has no caller
            // storage to empty.
            ValueKind::Member { .. } | ValueKind::Index { .. }
                if arm_has_storage_root(arm) =>
            {
                let source = self.value(arm);
                self.emit_move_zero(&source, ty);
            }
            ValueKind::StructLit { fields, .. } => {
                for (_, field) in fields {
                    let field_ty = self.substitute(&field.ty);
                    if self.needs_drop(&field_ty) {
                        self.emit_arm_source_moves(field, &field_ty);
                    }
                }
            }
            _ => {}
        }
        if self_alias.is_some() {
            self.push("    }");
        }
    }

    /// Emits a fixed-array assignment whose right-hand side is a call.
    ///
    /// A by-value fixed-array call writes through a hidden trailing
    /// out-parameter, so the result needs storage before the target is
    /// released. The call runs into a fresh statement-local temporary first,
    /// because the callee may read the target (`s = dup(borrow s)`); the old
    /// target is then released and the temporary is moved into it by byte
    /// copy, mirroring a fixed-array [`Statement::Move`]. The temporary is
    /// zeroed afterwards so its handles are not released a second time.
    fn emit_fixed_array_call_assign(
        &mut self,
        span: clc_front::backend::span::Span,
        target: &Place,
        ty: &Ty,
        callee: &str,
        type_args: &[Ty],
        args: &[ir::Value],
        receiver: Option<&ir::Value>,
    ) {
        self.emit_line_directive(span);
        // An argument's guards (bounds, division, float, slice) run before the
        // call, exactly as they do on the ordinary call path; the call may only
        // execute once its arguments are known to be valid. A callable field's
        // receiver is guarded the same way, so a runtime receiver index traps
        // before the call.
        if let Some(receiver) = receiver {
            self.emit_guards(receiver);
        }
        for arg in args {
            self.emit_guards(arg);
        }
        let temp = self.unique_local("__cl_call");
        self.push("    {");
        self.push(&format!(
            "        {} = {};",
            declarator(ty, &temp, self.types),
            self.empty_state(ty)
        ));
        let call = self.call_with_destination(callee, type_args, args, receiver, &temp);
        self.push(&format!("        {call};"));
        self.emit_reassigned_target_drop(target);
        let target_c = self.place(target);
        let target = self.array_target(target, &target_c);
        self.push(&format!(
            "        memcpy({}, &({temp}), {});",
            target.address, target.bytes
        ));
        self.emit_move_zero(&temp, ty);
        self.push("    }");
    }

    /// True when a possibly-null owned handle reaches a view destination.
    ///
    /// The view constructor dereferences the handle, so a null one must select
    /// the destination's empty view instead of widening: the guard applies
    /// exactly where the value can be null and the destination is a view.
    pub(super) fn needs_view_guard(&self, value_ty: &Ty, target: &Ty) -> bool {
        let value_ty = self.substitute(value_ty);
        value_ty.nullable
            && is_struct_view(&self.substitute(target))
            && matches!(&value_ty.kind, TyKind::Handle(name) if name == "String")
    }

    /// True when re-reading a value reads storage that already exists.
    ///
    /// A place, a statement temporary, and a deferred materialization all name
    /// storage the program already holds, and a field or element of one reads
    /// that storage again. A field or element of a fresh call or closure
    /// result re-runs the call on every read, so a guard that reads it twice
    /// would evaluate the call twice and keep the first result; a conditional
    /// re-reads the arm it selected, so it is stable exactly when every
    /// reachable arm is.
    pub(super) fn reads_stable_storage(&self, value: &Value) -> bool {
        match &value.kind {
            // The null literal re-reads nothing, so testing it twice costs
            // nothing and cannot change its value.
            ValueKind::Null => true,
            ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } => true,
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
                self.reads_stable_storage(base)
            }
            ValueKind::Conditional {
                then_value,
                else_value,
                ..
            } => {
                self.reads_stable_storage(then_value) && self.reads_stable_storage(else_value)
            }
            _ => false,
        }
    }

    /// Renders a nullable owned handle at a view destination under its guard.
    ///
    /// The view constructor would dereference a null handle, so a source that
    /// can be null tests it first and selects the destination's empty view:
    /// `(handle ? cl_string_view(handle) : cl_zero_ClStr())`. The test reads
    /// the source twice, so only a stable source spells it; a source that
    /// reads a fresh value — a call, or a field of one — binds to a temporary
    /// before the store instead. Every other source keeps the plain widening.
    /// A flat store already emitted the source's operand guards as statements,
    /// so the test reads the plain place; a caller with no statement position
    /// for them calls [`Self::guarded_view_widening_inline`] instead.
    pub(super) fn guarded_view_widening(
        &self,
        value: &Value,
        value_ty: &Ty,
        target: &Ty,
    ) -> Option<String> {
        self.widening_with_guards(value, value_ty, target, false)
    }

    /// Renders the same guard with the source's operand guards inline.
    ///
    /// A conditional arm and a call argument are evaluated inside an
    /// expression, so they have no statement position for the source's
    /// materialize fill or traps: the guard carries them once, ahead of the
    /// test. A flat store's caller already emitted them as statements.
    pub(super) fn guarded_view_widening_inline(
        &self,
        value: &Value,
        value_ty: &Ty,
        target: &Ty,
    ) -> Option<String> {
        self.widening_with_guards(value, value_ty, target, true)
    }

    /// Renders the guarded view widening, optionally with the guards inline.
    ///
    /// `value_ty` is the source type after the active instance substitution:
    /// a generic body records the member read as opaque, so the caller
    /// resolves it before the nullness decision.
    fn widening_with_guards(
        &self,
        value: &Value,
        value_ty: &Ty,
        target: &Ty,
        inline_guards: bool,
    ) -> Option<String> {
        if !self.reads_stable_storage(value) || !self.needs_view_guard(value_ty, target) {
            return None;
        }
        let (text, guards) = self.guarded_parts(value);
        let guarded = format!(
            "({text} ? cl_string_view({text}) : {})",
            self.null_value(target)
        );
        Some(if inline_guards && !guards.is_empty() {
            format!("(({}), {guarded})", guards.join(", "))
        } else {
            guarded
        })
    }

    /// Renders a value for a store into a target of type `ty`.
    ///
    /// An owned `String` widens implicitly to the `str` view the target holds,
    /// through the same shim view the call-argument widening uses, and a
    /// view's pointer member converts to the `cstring` the target declares.
    /// Every other store renders the value directly.
    pub(super) fn store_text(&self, value: &Value, ty: &Ty) -> String {
        // A null literal is typed by its destination, and a struct-typed view
        // destination needs its zero struct rather than a null pointer.
        if matches!(value.kind, ValueKind::Null) {
            return self.null_value(ty);
        }
        // A conditional at a null-capable destination renders per arm: each
        // arm keeps its own nullness (an owned arm widens to the view, a null
        // arm carries the destination's empty value). A conditional whose
        // arms are all null carries the null literal's unknown type, so its
        // empty spelling must come from the destination; and rendering an
        // owned arm as one value and widening the whole conditional after
        // would construct a view over whichever arm ran, including the null
        // one.
        if matches!(value.kind, ValueKind::Conditional { .. })
            && self.carries_null_value(ty)
        {
            return self.conditional_arm(value, ty);
        }
        // A local inferred from `null` carries the null literal's shape, so it
        // lowers to the destination's empty value too. A conditional renders
        // per arm (its own path above), and a copy whose destination still is
        // the shape keeps the value's own rendering.
        if self.is_null_shaped(value)
            && !matches!(value.kind, ValueKind::Conditional { .. })
            && !clc_front::backend::types::is_null_shaped(&self.substitute(ty))
            && self.carries_null_value(ty)
        {
            let empty = self.null_value(ty);
            // A value that is not the literal's own carry — a lambda call
            // whose inferred return is the shape, for example — still
            // computes something: it runs first, and the result is the
            // destination's empty value. A conditional renders per arm
            // instead, so it keeps its own path.
            if self.carries_null_shape(value) {
                return empty;
            }
            return format!("({}, {empty})", self.value(value));
        }
        // The store's source type decides the view widening. A generic body
        // records an opaque member read, so the instance substitution resolves
        // the member through its base before the destination's conversion is
        // applied, exactly as the concrete spelling does.
        let value_ty = self.resolved_value_ty(value);
        // A possibly-null handle keeps its nullness through the widening: a
        // view constructed over the null handle would dereference it, so the
        // null guard selects the destination's empty view instead. The guard
        // reads the source twice, so only a place-rooted source spells it; a
        // fresh call root binds into an owner before a view store, and every
        // other value keeps the plain constructor.
        if let Some(guarded) = self.guarded_view_widening(value, &value_ty, ty) {
            return guarded;
        }
        let text = self.value(value);
        let text = self.widen_text_view(text, &value_ty, ty);
        // A view's pointer member is a `const u8 *` in the C while a
        // `cstring` destination is a `char *`: the store spells the
        // conversion the declaration expects. The member's own checked type
        // (a byte pointer) selects the conversion, so every byte pointer
        // reaching a `cstring` destination converts.
        if matches!(ty.kind, TyKind::CString)
            && matches!(self.resolved_value_ty(value).kind, TyKind::Raw(_))
        {
            return format!("(char *)({text})");
        }
        // A text view's pointer member is a `const u8 *` in the C while a
        // raw destination is a mutable byte pointer: the store spells the
        // sanctioned cast exactly as the `cstring` conversion does.
        if self.raw_text_view_pointer(value, ty) {
            return format!("(u8 *)({text})");
        }
        text
    }

    /// Wraps a rendered owned `String` in the shim view constructor.
    ///
    /// An owned `String` widens implicitly to the `str` view in a value
    /// position, and the C spells the widening through the shim view. A store
    /// and a conditional arm both need the wrapper: one C `?:` must carry one
    /// type in both arms, so the owned arm takes the same shape the store
    /// spells.
    pub(super) fn widen_text_view(&self, text: String, value_ty: &Ty, target: &Ty) -> String {
        if matches!(target.kind, TyKind::Str | TyKind::StaticStr)
            && matches!(&value_ty.kind, TyKind::Handle(name) if name == "String")
        {
            return format!("cl_string_view({text})");
        }
        text
    }

    /// Emits an array literal as element-by-element assignments to a place.
    fn emit_array_assign(
        &mut self,
        target: &Place,
        ty: &Ty,
        elements: &[ir::Value],
        fill: &Option<Box<ir::Value>>,
    ) {
        let compact = self.fill_target_compactable(target);
        let target_c = self.place(target);
        let target = self.array_target(target, &target_c);
        self.emit_array_assign_to(&target, ty, elements, fill, compact);
    }

    /// Copies a fixed array one leaf at a time through the destination lvalues.
    ///
    /// A `volatile` destination cannot be passed to `memcpy`: the call discards
    /// the qualifier. Writing every deepest element keeps each store a volatile
    /// access, in row-major order, and copies the same typed values for a
    /// scalar or struct leaf; struct padding after an assignment is
    /// unspecified, as it is for any C assignment. Only arrays recurse; a
    /// struct is one assignable value.
    fn emit_volatile_array_copy(&mut self, target: &ArrayTarget, ty: &Ty, source: &str) {
        let TyKind::Array { element, extents } = &ty.kind else {
            return;
        };
        let extent = extents.first().and_then(|size| *size).unwrap_or(0);
        if extents.len() <= 1 {
            for index in 0..extent {
                self.push(&format!(
                    "    {}[{index}] = {source}[{index}];",
                    target.text
                ));
            }
            return;
        }
        let inner = Ty::array((**element).clone(), extents[1..].to_vec());
        for index in 0..extent {
            let sub = target.element(index);
            self.emit_volatile_array_copy(&sub, &inner, &format!("{source}[{index}]"));
        }
    }

    /// Stores one explicit prefix row of a nested fill.
    ///
    /// A volatile row destination copies leaf by leaf; every other value and
    /// target keeps the shared fixed-array store core. A value that names
    /// existing storage is copied leaf by leaf directly. A value that could
    /// re-run a call or conditional is evaluated once into a row temporary
    /// first, because appending an element index to a call expression would
    /// evaluate the call once per leaf. An owning row falls back to the core;
    /// its volatile-copy class is a separate limitation.
    fn emit_prefix_row_assign_to(&mut self, target: &ArrayTarget, ty: &Ty, value: &Value) {
        if target.is_volatile && !self.needs_drop(ty) {
            if stable_storage_value(value) {
                self.emit_guards(value);
                let value_c = self.store_text(value, ty);
                if value_c == target.text {
                    return;
                }
                self.emit_volatile_array_copy(target, ty, &value_c);
                return;
            }
            let row = self.unique_local("__cl_fillrow");
            self.push(&format!(
                "    {} = {};",
                declarator(ty, &row, self.types),
                self.empty_state(ty)
            ));
            let row_target = ArrayTarget::object(&row);
            self.emit_fixed_array_assign_to(&row_target, ty, value, false, false);
            self.emit_volatile_array_copy(target, ty, &row);
            return;
        }
        self.emit_fixed_array_assign_to(target, ty, value, false, false);
    }

    /// True when a fill target can use the compact form.
    ///
    /// A field projection may name a `volatile` member, and a `volatile`
    /// module array cannot be passed to `memset`. Both keep the per-element
    /// spelling; a plain local, adjusted parameter, or return slot is compact.
    fn fill_target_compactable(&self, place: &Place) -> bool {
        if place
            .projections
            .iter()
            .any(|projection| matches!(projection, ir::Projection::Field(_)))
        {
            return false;
        }
        if matches!(place.base, PlaceBase::DerefTemp { .. }) {
            return false;
        }
        if let PlaceBase::Global(id) = &place.base {
            if self.globals.get(id).is_some_and(|global| global.volatile) {
                return false;
            }
        }
        true
    }

    /// True when a fill target's storage is `volatile`-qualified in C.
    ///
    /// Volatility is declared on a module-level `let` or on a struct field.
    /// A `memcpy` into either discards the qualifier, so a nested fill copies
    /// such a target one leaf at a time. A field reached through a raw pointer
    /// is tested through the pointee struct. `.len` is the structural length
    /// only on a fixed array; on a struct it is an ordinary field.
    fn fill_target_volatile(&self, place: &Place) -> bool {
        if let PlaceBase::Global(id) = &place.base {
            if self.globals.get(id).is_some_and(|global| global.volatile) {
                return true;
            }
        }
        let mut ty = self.substitute(&self.place_base_type(&place.base));
        for projection in &place.projections {
            match projection {
                ir::Projection::Field(field) => {
                    if field == "len"
                        && matches!(
                            &ty.kind,
                            TyKind::Array { extents, .. }
                                if extents.iter().all(Option::is_some)
                        )
                    {
                        ty = Ty::usize_ty();
                        continue;
                    }
                    // A volatile field is emitted as a C `volatile` member.
                    // A `volatile raw T` field spells `volatile T *`, so a
                    // member behind it is volatile too; the conservative
                    // walk matches the emitted C.
                    if self.struct_field_volatile(&ty, field) {
                        return true;
                    }
                    ty = self.field_type(&ty, field);
                }
                _ => ty = element_type(&ty),
            }
        }
        false
    }

    /// True when `field` is declared `volatile` on the struct behind `ty`.
    ///
    /// Raw pointer layers are stripped first: a field reached through a raw
    /// pointer is still the declared field. A non-struct type has no field
    /// declaration and is not volatile by this test.
    fn struct_field_volatile(&self, ty: &Ty, field: &str) -> bool {
        let mut pointee = ty;
        while let TyKind::Raw(inner) = &pointee.kind {
            pointee = inner.as_ref();
        }
        let TyKind::Struct(name, _) = &pointee.kind else {
            return false;
        };
        self.structs.get(name).is_some_and(|decl| {
            decl.fields
                .iter()
                .any(|declared| declared.name == field && declared.volatile)
        })
    }

    /// True when a value names storage that is `volatile`-qualified in C.
    ///
    /// The pointer form of a run-time element target carries the element
    /// expression, not a `Place`, so the nested fill derives volatility from
    /// the value tree: a volatile global place, a declared volatile field, or
    /// any element or member of one. A plain raw dereference does not add the
    /// qualifier. A `volatile raw T` field is different: the emitter spells it
    /// `volatile T *`, so the field predicate already marks the pointee.
    fn value_storage_volatile(&self, value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => self.fill_target_volatile(place),
            ValueKind::Member { base, name } => {
                self.struct_field_volatile(&base.ty, name)
                    || self.value_storage_volatile(base)
            }
            ValueKind::Index { base, .. } => self.value_storage_volatile(base),
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => self.value_storage_volatile(operand),
            ValueKind::Materialize { value, .. } => self.value_storage_volatile(value),
            _ => false,
        }
    }

    /// True when a covered scalar fill should use the compact form.
    fn should_compact_fill(
        &self,
        element: &Ty,
        covered: usize,
        constant: Option<i128>,
    ) -> bool {
        if !matches!(element.kind, TyKind::Scalar(_)) {
            return false;
        }
        // A byte constant is a memset and is cheap at 16 slots. A byte fill
        // that is not constant falls to the loop form, which is slower than
        // the unrolled stores until the loop threshold, so use 64 for it.
        let threshold = if constant.is_some()
            && matches!(
                element.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::U8 | clc_front::backend::ast::ScalarType::I8)
            )
        {
            FILL_COMPACT_THRESHOLD
        } else {
            FILL_LOOP_THRESHOLD
        };
        covered >= threshold
    }

    /// Emits an array literal as element-by-element assignments to a target.
    ///
    /// The target carries the C spelling of the array, so the same lowering
    /// can write a hoisted local, an adjusted array parameter, or the hidden
    /// out-parameter that carries a by-value fixed-array return. C cannot
    /// assign an array in one statement, so a multi-extent type is filled one
    /// dimension deeper: an element that is itself an array literal recurses
    /// against the indexed sub-target instead of writing a rejected brace
    /// list. `compact` selects the loop or `memset` form for a covered scalar
    /// fill; a field, volatile, alias, or materialized target passes `false`.
    pub(super) fn emit_array_assign_to(
        &mut self,
        target: &ArrayTarget,
        ty: &Ty,
        elements: &[ir::Value],
        fill: &Option<Box<ir::Value>>,
        compact: bool,
    ) {
        let TyKind::Array { element, extents } = &ty.kind else {
            return;
        };
        let extent = extents.first().and_then(|size| *size).unwrap_or(0);
        // A multi-extent type keeps its base element and every extent, so the
        // element type of the outer dimension is the array of the remaining
        // extents. A one-extent array has a scalar element.
        let nested_ty = (extents.len() > 1)
            .then(|| Ty::array((**element).clone(), extents[1..].to_vec()));
        for (index, value) in elements.iter().enumerate() {
            let sub = target.element(index);
            if let Some(element_ty) = &nested_ty {
                match &value.kind {
                    ValueKind::ArrayLit { elements, fill } => {
                        self.emit_array_assign_to(&sub, element_ty, elements, fill, compact);
                    }
                    // A whole row that is not a literal has no scalar form; it
                    // travels through the fixed-array store wrapper, one
                    // dimension in.
                    _ => self.emit_prefix_row_assign_to(&sub, element_ty, value),
                }
                continue;
            }
            // A struct-literal element whose fields need stores has no C
            // initializer form; it is stored per field into the element.
            if let ValueKind::StructLit { name, fields } = &value.kind {
                if self.struct_literal_needs_stores(name, fields) {
                    self.emit_struct_literal_fields(&sub.text, element, fields);
                    continue;
                }
            }
            // An owned conditional element moves the chosen arm into the
            // element per path; a plain copy would leave the chosen arm owning
            // the same storage, so the element and the arm would both release
            // it. The fill form cannot reach this: a non-duplicable fill value
            // is rejected when the literal is checked.
            if let ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } = &value.kind
            {
                if self.needs_drop(element) {
                    self.emit_conditional_move_assign(
                        &sub.text,
                        element,
                        condition,
                        then_value,
                        else_value,
                    );
                    continue;
                }
                // A duplicable element conditional whose arm is a literal that
                // needs stores takes the per-arm store form too: the C `?:`
                // would carry the literal whose fixed-array field has no
                // initializer form, so each arm stores on its own path.
                if self.conditional_struct_needs_stores(element, then_value, else_value) {
                    self.emit_struct_conditional_assign(
                        &sub.text,
                        element,
                        condition,
                        then_value,
                        else_value,
                    );
                    continue;
                }
            }
            // The module-initializer walk already emitted this operand's
            // guards where it evaluated the operand; the store core must not
            // emit the same division or bounds check a second time.
            if !self.init_walked_guards {
                self.emit_guards(value);
            }
            let lowered = self.store_text(value, element);
            self.push(&format!("    {} = {lowered};", sub.text));
            if self.needs_drop(element) {
                self.emit_arm_source_moves(value, element);
            }
        }
        let prefix = elements.len();
        let Some(fill) = fill else {
            return;
        };
        // A fill covers every index the prefix did not: `[a, b; fill]` fills
        // from the prefix length to the extent, and `[; fill]` fills them all.
        if let Some(element_ty) = &nested_ty {
            // A uniform constant-zero row writes the same zero bytes to every
            // covered slot, so one memset replaces the row temporary and its
            // per-row copies. A full prefix emits nothing: the constant fill
            // has no evaluation to preserve, even in a materialized caller
            // that cannot use the compact form for its stores.
            let nested_zero = nested_zero_fill(
                fill,
                element,
                extents,
                extent.saturating_sub(prefix),
            );
            if prefix >= extent && nested_zero {
                return;
            }
            if compact && !target.is_volatile && nested_zero {
                let first = target.element(prefix);
                self.push(&format!(
                    "    memset({}, 0, {} * {});",
                    first.address,
                    extent - prefix,
                    first.bytes
                ));
                return;
            }
            // The fill expression evaluates once; the row value is then copied
            // to every covered row. A row has no C assignment form, so it
            // fills a row temporary once and memcpy copies it.
            let row = self.unique_local("__cl_fillrow");
            self.push(&format!(
                "    {} = {};",
                declarator(element_ty, &row, self.types),
                self.empty_state(element_ty)
            ));
            let row_target = ArrayTarget::object(&row);
            match &fill.kind {
                ValueKind::ArrayLit { elements, fill } => {
                    self.emit_array_assign_to(&row_target, element_ty, elements, fill, compact);
                }
                _ => {
                    self.emit_fixed_array_assign_to(
                        &row_target,
                        element_ty,
                        fill,
                        false,
                        false,
                    );
                }
            }
            for index in prefix..extent {
                let sub = target.element(index);
                if target.is_volatile {
                    self.emit_volatile_array_copy(&sub, element_ty, &row);
                } else {
                    self.push(&format!(
                        "    memcpy({}, &({row}), {});",
                        sub.address, sub.bytes
                    ));
                }
            }
            if prefix >= extent {
                self.push(&format!("    if (sizeof({row})) {{ }}"));
            }
            return;
        }
        // A conditional fill whose arms are struct literals that need stores
        // cannot ride a C `?:`; each arm stores into one fill temporary, and
        // the temporary is copied to every covered element.
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &fill.kind
        {
            if self.types.duplicable(element)
                && self.conditional_struct_needs_stores(element, then_value, else_value)
            {
                let local = self.unique_local("__cl_fill");
                self.push(&format!(
                    "    {} = {};",
                    declarator(element, &local, self.types),
                    self.empty_state(element)
                ));
                self.emit_struct_conditional_assign(
                    &local,
                    element,
                    condition,
                    then_value,
                    else_value,
                );
                if prefix >= extent {
                    self.push(&format!("    if (sizeof({local})) {{ }}"));
                }
                for index in prefix..extent {
                    self.push(&format!("    {}[{index}] = {local};", target.text));
                }
                return;
            }
        }
        // A struct-literal fill whose fields need stores evaluates them once
        // into a temporary and copies the value to every covered element. The
        // direct expression form would render the compound literal once per
        // element and evaluate its fields out of source order.
        if let ValueKind::StructLit { name, fields } = &fill.kind {
            if self.types.duplicable(element)
                && self.struct_literal_needs_stores(name, fields)
            {
                let local = self.unique_local("__cl_fill");
                self.push(&format!(
                    "    {} = {};",
                    declarator(element, &local, self.types),
                    self.empty_state(element)
                ));
                self.emit_struct_literal_fields(&local, element, fields);
                // A fill that covers no slot still evaluates once; the marker
                // keeps the filled local read under the strict C build.
                if prefix >= extent {
                    self.push(&format!("    if (sizeof({local})) {{ }}"));
                }
                for index in prefix..extent {
                    self.push(&format!("    {}[{index}] = {local};", target.text));
                }
                return;
            }
        }
        // A pure fill has no effect to repeat, so its expression keeps the
        // direct per-element spelling and the existing emission pins. Its
        // operand guards still run once, before the first store: the pure
        // branch used to return before the guard step and dropped bounds,
        // division, and float-to-integer checks.
        if super::program::init_operand_is_pure(fill) {
            if !self.init_fill_guards_emitted {
                self.emit_guards(fill);
            }
            let lowered = self.store_text(fill, element);
            let constant = super::expr::constant_fill_integer(fill);
            if compact && self.should_compact_fill(element, extent.saturating_sub(prefix), constant) {
                self.emit_compact_scalar_fill(target, element, &lowered, prefix, extent, constant);
            } else {
                for index in prefix..extent {
                    self.push(&format!("    {}[{index}] = {lowered};", target.text));
                }
            }
            return;
        }
        // An impure fill evaluates once into a temporary and the temporary is
        // copied to each covered element. Rendering the expression per element
        // would re-run a call or conditional; the literal check already rejects
        // a non-duplicable fill value, so the copy is safe. The preparation
        // may have guarded this operand already on the module path.
        if !self.init_fill_guards_emitted {
            self.emit_guards(fill);
        }
        let local = self.unique_local("__cl_fill");
        self.push(&format!(
            "    {} = {};",
            declarator(element, &local, self.types),
            self.empty_state(element)
        ));
        let lowered = self.store_text(fill, element);
        self.push(&format!("    {local} = {lowered};"));
        if prefix >= extent {
            self.push(&format!("    if (sizeof({local})) {{ }}"));
        } else if compact
            && self.should_compact_fill(element, extent.saturating_sub(prefix), None)
        {
            self.emit_compact_scalar_fill(target, element, &local, prefix, extent, None);
        } else {
            for index in prefix..extent {
                self.push(&format!("    {}[{index}] = {local};", target.text));
            }
        }
    }

    /// Emits the compact form of a one-extent scalar fill.
    ///
    /// A `u8`/`i8` constant fill is one `memset` from the first covered slot.
    /// Every other scalar, including `bool`, uses one `for` loop with a
    /// unique index local. The caller has already evaluated an impure fill
    /// into `value`; a pure fill's `value` is safe to repeat.
    fn emit_compact_scalar_fill(
        &mut self,
        target: &ArrayTarget,
        element: &Ty,
        value: &str,
        prefix: usize,
        extent: usize,
        constant: Option<i128>,
    ) {
        let covered = extent - prefix;
        if let Some(constant) = constant {
            if matches!(
                element.kind,
                TyKind::Scalar(clc_front::backend::ast::ScalarType::U8 | clc_front::backend::ast::ScalarType::I8)
            ) {
                self.push(&format!(
                    "    memset(&({}[{prefix}]), {constant}, {covered});",
                    target.text
                ));
                return;
            }
        }
        let index = self.unique_local("__cl_fill");
        self.push("    {");
        self.push(&format!("        usize {index};"));
        self.push(&format!(
            "        for ({index} = {prefix}; {index} < {extent}; {index}++) {{"
        ));
        self.push(&format!("            {}[{index}] = {value};", target.text));
        self.push("        }");
        self.push("    }");
    }

    /// Zeroes a moved-out source: the null literal for a handle, `cl_zero`
    /// otherwise.
    pub(super) fn emit_move_zero(&mut self, source: &str, ty: &Ty) {
        self.shadow_clear(source);
        match &ty.kind {
            TyKind::Handle(_) | TyKind::Raw(_) | TyKind::CString => {
                let null = self.null_literal();
                self.push(&format!("    {source} = {null};"));
            }
            _ => self.push(&format!("    cl_zero(&{source});")),
        }
    }

    /// True when a place is the root of a fixed-array parameter.
    ///
    /// C adjusts an array parameter to a pointer to its first element, so the
    /// parameter name is the array's address: `&(name)` would address the
    /// pointer slot and `sizeof(name)` would be the pointer's size. A
    /// projection reaches a real element or row object, which needs no
    /// adjustment, so only the bare root counts.
    pub(super) fn is_array_param_place(&self, place: &Place) -> bool {
        place.projections.is_empty()
            && matches!(place.base, ir::PlaceBase::Param(_))
            && self.substitute(&place.ty).is_fixed_array()
    }

    /// The store target of a fixed-array place.
    ///
    /// A true array object is addressed with `&(name)` and measured with
    /// `sizeof(name)`. A fixed-array parameter is C-adjusted, so its name
    /// already is the array's address and the byte count comes from the
    /// element type instead.
    fn array_target(&self, place: &Place, c_name: &str) -> ArrayTarget {
        let is_volatile = self.fill_target_volatile(place);
        if self.is_array_param_place(place) {
            let ty = self.substitute(&place.ty);
            return ArrayTarget {
                text: c_name.to_owned(),
                address: c_name.to_owned(),
                bytes: self.array_param_bytes(c_name, &ty),
                is_volatile,
            };
        }
        ArrayTarget {
            is_volatile,
            ..ArrayTarget::object(c_name)
        }
    }

    /// The address of a fixed-array copy source.
    ///
    /// A place that roots at an adjusted array parameter already names the
    /// array's address; every other source needs the address-of operator.
    pub(super) fn array_source_address(&self, value: &Value, c_name: &str) -> String {
        if let ValueKind::Place(place) = &value.kind {
            if self.is_array_param_place(place) {
                return c_name.to_owned();
            }
        }
        format!("&({c_name})")
    }

    /// The original adjusted address of a fixed-array store source.
    ///
    /// A transfer materialization wraps the place it copied into a temporary;
    /// the place's address is the caller's array, while the temporary is a
    /// different object. A source with no place root has no original address.
    fn array_alias_address(&self, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::Place(_) => Some(self.array_source_address(value, &self.value(value))),
            ValueKind::Materialize { value: inner, .. } => self.array_alias_address(inner),
            _ => None,
        }
    }

    /// The byte count of a fixed array through its C-adjusted parameter name.
    ///
    /// `name[0]` has every extent but the first, so `sizeof(name[0])` times the
    /// first extent is the whole array's size without a `sizeof` on the
    /// adjusted pointer itself.
    pub(super) fn array_param_bytes(&self, c_name: &str, ty: &Ty) -> String {
        let TyKind::Array { extents, .. } = &ty.kind else {
            return format!("sizeof({c_name}[0])");
        };
        let first = extents.first().and_then(|extent| *extent).unwrap_or(1);
        format!("(sizeof({c_name}[0]) * {first})")
    }

    /// Zeroes a moved-out place, walking a parameter's elements when the place
    /// is a C-adjusted fixed-array parameter.
    ///
    /// A parameter name cannot be passed to `cl_zero`: the macro would take
    /// `sizeof` of the adjusted pointer. The element walk zeroes each deepest
    /// element instead, which empties every handle the move transferred.
    pub(super) fn emit_move_zero_place(&mut self, place: &Place, source: &str, ty: &Ty) {
        if self.is_array_param_place(place) {
            self.shadow_clear(source);
            let TyKind::Array { element, extents } = &ty.kind else {
                return;
            };
            let dims: Vec<usize> = extents.iter().filter_map(|extent| *extent).collect();
            self.emit_array_param_zero(source, element, &dims);
            return;
        }
        self.emit_move_zero(source, ty);
    }

    /// Emits one `cl_zero` per deepest element of a fixed array.
    fn emit_array_param_zero(&mut self, c_name: &str, element: &Ty, extents: &[usize]) {
        match extents.split_first() {
            None => self.push(&format!("    cl_zero(&{c_name});")),
            Some((head, tail)) => {
                for index in 0..*head {
                    self.emit_array_param_zero(
                        &format!("{c_name}[{index}]"),
                        element,
                        tail,
                    );
                }
            }
        }
    }
}

/// The rendered sides of a fixed-array store.
///
/// `text` names the array for indexing and drops, `address` is the array's
/// address for a `memcpy`, and `bytes` is its byte count. A true array object
/// spells `&(name)` and `sizeof(name)`; a C-adjusted array parameter spells
/// only its name and takes the byte count from the element type, because
/// `sizeof` would measure the adjusted pointer.
pub(super) struct ArrayTarget {
    /// The C expression that names the array.
    text: String,
    /// The C expression that is the array's address.
    pub(super) address: String,
    /// The C expression for the array's byte count.
    pub(super) bytes: String,
    /// True when the C storage is `volatile`-qualified.
    ///
    /// A `memcpy` into a volatile object discards the qualifier, so the
    /// nested fill copies such a target one leaf at a time. A local, a
    /// temporary, a parameter, and a return slot are never volatile.
    is_volatile: bool,
}

impl ArrayTarget {
    /// The target of an array object named by `text`.
    pub(super) fn object(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            address: format!("&({text})"),
            bytes: format!("sizeof({text})"),
            is_volatile: false,
        }
    }

    /// The target of a C-adjusted array parameter named by `text`.
    ///
    /// The parameter is a pointer to the array's first element, so its name
    /// is already the address; `bytes` comes from the element type, because
    /// `sizeof` would measure the adjusted pointer.
    pub(super) fn parameter(text: &str, bytes: String) -> Self {
        Self {
            text: text.to_owned(),
            address: text.to_owned(),
            bytes,
            is_volatile: false,
        }
    }

    /// The target of one element or row inside this array object.
    fn element(&self, index: usize) -> Self {
        Self {
            is_volatile: self.is_volatile,
            ..Self::object(&format!("{}[{}]", self.text, index))
        }
    }
}

/// The declared locals the emitted C never reads as a value.
///
/// A declaration target and a `sizeof` unused marker already use a local, so
/// only the value positions count: a right-hand side, a call argument, a store,
/// a move source, a dropped place, and a terminator's condition or return. A
/// local reached only from a write is absent from the result, so the emitter
/// can mark it unused and keep the generated C free of
/// `-Wunused-but-set-variable`. `drop_reads` decides whether a drop actually
/// reads its place at this instance: a maybe-owning type that substitutes to a
/// duplicable one emits no drop, so the local stays unread.
fn unread_locals(
    function: &ir::Function,
    drop_reads: impl Fn(&Ty) -> bool,
    null_shape: impl Fn(&Ty) -> bool,
    null_capable: impl Fn(&Ty) -> bool,
    place_ty: impl Fn(&Place) -> Ty,
) -> BTreeSet<String> {
    let mut read: BTreeSet<String> = BTreeSet::new();
    for block in &function.blocks {
        for instr in &block.statements {
            match &instr.statement {
                Statement::Assign { target, value } => {
                    note_store_value(value, &target.ty, &mut read, &null_shape, &null_capable);
                }
                Statement::Adopt { target, value } => {
                    note_store_value(value, &target.ty, &mut read, &null_shape, &null_capable);
                }
                Statement::Move { target, source } => {
                    // A null-shaped source lowers to the target's own empty
                    // value, so the move does not read it.
                    if !(null_shape(&place_ty(source))
                        && !null_shape(&place_ty(target))
                        && null_capable(&place_ty(target)))
                    {
                        note_place(source, &mut read);
                    }
                }
                Statement::StorePointer { pointer, value } => {
                    note_value(pointer, &mut read, &null_shape);
                    note_value(value, &mut read, &null_shape);
                }
                Statement::Call { args, receiver, .. } => {
                    if let Some(receiver) = receiver {
                        note_value(receiver, &mut read, &null_shape);
                    }
                    for arg in args {
                        // A null-shaped argument lowers to its parameter's own
                        // null value, so the call does not read it.
                        if !null_shape(&arg.ty) {
                            note_value(arg, &mut read, &null_shape);
                        }
                    }
                }
                Statement::Discard { value } => note_value(value, &mut read, &null_shape),
                Statement::Guards { checks } => {
                    for check in checks {
                        note_value(check, &mut read, &null_shape);
                    }
                }
                Statement::Drop { place, .. } => {
                    if drop_reads(&place.ty) {
                        note_place(place, &mut read);
                    }
                }
                // A generated owner released at its statement's end is read by
                // that release, exactly as a scope drop reads it.
                Statement::ReleaseTemp(release) => {
                    let place = release.place();
                    if drop_reads(&place.ty) {
                        note_place(&place, &mut read);
                    }
                }
                _ => {}
            }
        }
        if let Terminator::Return { releases, .. } = &block.terminator {
            for release in releases {
                let place = release.place();
                if drop_reads(&place.ty) {
                    note_place(&place, &mut read);
                }
            }
        }
        match &block.terminator {
            Terminator::Branch { condition, .. } => note_value(condition, &mut read, &null_shape),
            Terminator::Switch { value, arms, .. } => {
                note_value(value, &mut read, &null_shape);
                for (label, _) in arms {
                    note_value(label, &mut read, &null_shape);
                }
            }
            Terminator::Return {
                value: Some(value), ..
            } => {
                note_store_value(value, &function.ret, &mut read, &null_shape, &null_capable);
            }
            _ => {}
        }
    }
    function
        .locals
        .iter()
        .map(|local| local.name.clone())
        .filter(|name| !read.contains(name))
        .collect()
}

/// True when a value is a projection chain rooted at a raw dereference.
///
/// A `(*p).field` or `(*p).items[i].field` read consumes the caller's pointee
/// exactly as the bare `*p` read does, so the store, return, and literal field
/// handlers must empty the selected member through the pointer. A place or a
/// fresh call result roots elsewhere and needs no pointee move.
pub(super) fn value_moves_pointee(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
            value_moves_pointee(base)
        }
        _ => false,
    }
}

/// True when a lowered value reads caller-owned storage a move must empty.
///
/// A place or compiler temporary is storage; a member or element whose base
/// chain roots at one is a projection of that storage. A fresh call result or
/// literal owns no caller storage, so a field of a call result is copied
/// without being emptied.
pub(super) fn arm_has_storage_root(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) | ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
            arm_has_storage_root(base)
        }
        // A raw-deref read names the caller's pointee: a move copies it and
        // empties the storage through the same pointer.
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        _ => false,
    }
}

/// True when a value reads a deferred fill anywhere in its projection chain.
///
/// A [`ValueKind::Materialize`] is filled by a statement before the construct
/// that reads it, so a C aggregate initializer would hoist the fill ahead of
/// the fields it is written between; the per-field store form keeps the
/// source order. The walk descends projections and nested literals, because a
/// field that projects through a literal (`(Box { v: mk().a }).v`) carries
/// the inner field's deferred fill.
fn has_deferred_fill(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } => has_deferred_fill(base),
        ValueKind::Index { base, index } => {
            has_deferred_fill(base) || has_deferred_fill(index)
        }
        // A unary operator over a deferred fill — a raw-deref read's pointer
        // fill lives in its operand — stores its value at its own turn.
        ValueKind::Unary { operand, .. } => has_deferred_fill(operand),
        ValueKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, field)| has_deferred_fill(field))
        }
        _ => false,
    }
}

/// True when a value reads any part of the place rooted at `target`'s base.
///
/// The check is deliberately broad: any projection of the same base counts,
/// because releasing the target would invalidate every projection of it.
fn value_reads_base(value: &Value, target: &Place) -> bool {
    value_reads_place(value, &|place| place.base == target.base)
}

/// True when a value reads through a raw pointer anywhere.
///
/// A raw pointer may name the same storage as the fixed-array destination even
/// when the spelling differs (an alias binding or a call-rooted pointer), so a
/// literal that contains a raw read is conservatively treated as self-reading.
fn value_reads_raw_deref(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } => value_reads_raw_deref(base),
        ValueKind::Index { base, index } => {
            value_reads_raw_deref(base) || value_reads_raw_deref(index)
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            value_reads_raw_deref(condition)
                || value_reads_raw_deref(then_value)
                || value_reads_raw_deref(else_value)
        }
        ValueKind::Binary { left, right, .. } => {
            value_reads_raw_deref(left) || value_reads_raw_deref(right)
        }
        ValueKind::Cast { value, .. } => value_reads_raw_deref(value),
        ValueKind::StructLit { fields, .. } => {
            fields.iter().any(|(_, field)| value_reads_raw_deref(field))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().any(value_reads_raw_deref)
                || fill.as_deref().is_some_and(value_reads_raw_deref)
        }
        ValueKind::Call { args, receiver, .. } => {
            receiver.as_deref().is_some_and(value_reads_raw_deref)
                || args.iter().any(value_reads_raw_deref)
        }
        ValueKind::Intrinsic { args, .. } => args.iter().any(value_reads_raw_deref),
        ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            ValuePiece::Literal(_) => false,
            ValuePiece::Placeholder { value: inner, .. } => value_reads_raw_deref(inner),
        }),
        ValueKind::Materialize { value, .. } => value_reads_raw_deref(value),
        ValueKind::ClosureCall { callable, args } => {
            value_reads_raw_deref(callable) || args.iter().any(value_reads_raw_deref)
        }
        ValueKind::Closure { captures, .. } => captures.iter().any(value_reads_raw_deref),
        _ => false,
    }
}

/// True when one rendered place may name the same storage as another.
///
/// An exact place is the obvious case; a projection of either place may also
/// overlap it. The runtime range capture decides the taken subrange, so this
/// only has to be conservative about containment.
fn place_may_overlap(place: &str, target: &str) -> bool {
    place == target
        || place
            .strip_prefix(target)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
        || target
            .strip_prefix(place)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

/// The root place a pointer's addressed projection reads.
///
/// A store pointer is `&(place)` or `&(place.projection)`, so walking the
/// member and element bases reaches the storage whose element array the
/// source literal may also read.
fn pointer_root_place(value: &Value) -> Option<&Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place),
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
            pointer_root_place(base)
        }
        // A raw-deref operand projects through the pointer, so its root place
        // is the pointer binding itself.
        ValueKind::Unary {
            op: UnaryOp::Deref,
            operand,
        } => pointer_root_place(operand),
        _ => None,
    }
}

/// True when a value names existing storage without re-running an effect.
///
/// A place, a temporary, a member or element of a stable value with a stable
/// index, an effect-free scalar expression (a literal, a cast, or a pure
/// unary/binary over stable operands), and an address-of of one are stable:
/// appending an element index re-reads the same storage or the same value. A
/// call, a conditional, an update, or a member/element of a by-value rvalue is
/// not stable; re-reading it could re-run an effect or take an address of a
/// value with no address. A materialization names the temporary the earlier
/// lowering filled, so it is stable when it records a temp or a destination.
fn stable_storage_value(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        // Literal scalars have no effect to repeat. They are the common
        // constant index in a volatile-source row such as `h[0]`; rejecting
        // them would route the row through a temporary and copy from the
        // volatile source with `memcpy`.
        ValueKind::Int(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Float(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_) => true,
        ValueKind::Materialize {
            temp, destination, ..
        } => temp.is_some() || destination.is_some(),
        ValueKind::Member { base, .. } => stable_storage_value(base),
        ValueKind::Index { base, index } => {
            stable_storage_value(base) && stable_storage_value(index)
        }
        ValueKind::Unary { op, operand } => !op.is_update() && stable_storage_value(operand),
        ValueKind::Binary { left, right, .. } => {
            stable_storage_value(left) && stable_storage_value(right)
        }
        ValueKind::Cast { value, .. } => stable_storage_value(value),
        _ => false,
    }
}

/// True when a value reads any named binding.
///
/// An element target is reached through a pointer into the container it
/// belongs to — a borrow-loop binding, for example — so a right-hand side
/// that reads a local, a parameter, or a module-level binding can read the
/// very storage the target occupies through a different base. The release
/// must wait for the right-hand side in every such case; the save costs one
/// local and is always safe.
fn value_reads_named_binding(value: &Value) -> bool {
    value_reads_place(value, &|place| {
        matches!(
            place.base,
            PlaceBase::Local(_) | PlaceBase::Param(_) | PlaceBase::Global(_)
        )
    })
}

/// True when a value reads an element reached through a loop alias.
///
/// A `for (borrow e in xs)` binding has no storage of its own: it holds the
/// addressed element of the iterable. A store into that iterable can overwrite
/// the element the alias reads, so the release must wait for the right-hand
/// side exactly as it does for a named view.
fn value_reads_alias(value: &Value) -> bool {
    value_reads_place(value, &|place| {
        matches!(place.base, PlaceBase::DerefTemp { .. })
    })
}

/// True when an owned conditional arm names projected storage.
///
/// A projected arm may reach the destination through another index or alias
/// spelling, so the branch compares the two storage addresses instead of the
/// rendered text.
fn arm_is_projected_place(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Member { .. } | ValueKind::Index { .. } => true,
        ValueKind::Place(place) => {
            !place.projections.is_empty()
                || matches!(place.base, PlaceBase::DerefTemp { .. })
        }
        _ => false,
    }
}

/// True when a value renders as a pure projection over existing storage.
///
/// Such a value can be named twice — once for an address comparison and once
/// for the move — without running a side effect or filling a deferred
/// temporary. A call, literal, or deferred operand returns false.
/// True when a value's storage address is a stable, side-effect-free place.
///
/// A runtime alias guard may re-read the source address after the value's
/// guards; a pointer operand that is a place or a temporary is stable, while a
/// call or a materialized expression may run again.
fn value_is_stable_alias_source(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        ValueKind::Unary {
            op: UnaryOp::Deref,
            operand,
        } => match &operand.kind {
            ValueKind::Place(_) | ValueKind::Temp(_) => true,
            // `*(&a.items)` names the same storage through an address-of; the
            // address is stable when the inner place is.
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => value_is_stable_alias_source(operand),
            _ => false,
        },
        ValueKind::Member { base, .. } => value_is_stable_alias_source(base),
        ValueKind::Index { base, index } => {
            value_is_stable_alias_source(base)
                && matches!(
                    index.kind,
                    ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_)
                )
        }
        _ => false,
    }
}

fn value_names_storage(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        // A raw-deref read names the caller's pointee: the store may alias it
        // through a different pointer expression.
        ValueKind::Unary {
            op: UnaryOp::Deref,
            ..
        } => true,
        ValueKind::Member { base, .. } => value_names_storage(base),
        ValueKind::Index { base, index } => {
            value_names_storage(base)
                && matches!(
                    index.kind,
                    ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_)
                )
        }
        _ => false,
    }
}

/// The object a rendered target addresses when the target spells its address.
///
/// An element target rendered from its address (`*(&(a[i]))`) names the same
/// object as the bare lvalue (`a[i]`), so the branch compares against the
/// object instead of emitting an address comparison the C compiler folds to a
/// tautology.
fn target_object_text(target_c: &str) -> &str {
    let mut text = target_c;
    loop {
        if let Some(inner) = text
            .strip_prefix("*(&(")
            .and_then(|rest| rest.strip_suffix("))"))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix("&(")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix('(')
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        return text;
    }
}

/// True when a stored value is a constant or a function name, which reads
/// no storage at all.
fn store_value_is_constant(value: &Value) -> bool {
    matches!(
        value.kind,
        ValueKind::Int(_)
            | ValueKind::Float(_)
            | ValueKind::Char(_)
            | ValueKind::Bool(_)
            | ValueKind::Null
            | ValueKind::Str(_)
            | ValueKind::Path(_)
    )
}

/// True when a store pointer is the address of a member or element chain
/// rooted in storage no global names: a local, a temporary, a parameter, a
/// capture, a loop alias, or the pointee of a lent parameter — not a global
/// and not the pointee of a `raw` pointer.
fn pointer_targets_local_storage(pointer: &Value) -> bool {
    fn rooted_locally(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => !matches!(place.base, PlaceBase::Global(_)),
            ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => rooted_locally(base),
            ValueKind::Temp(_) => true,
            // A lent parameter's storage is a caller's frame (a global cannot
            // be lent); a `raw` pointer may point anywhere.
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                !matches!(operand.ty.kind, TyKind::Raw(_))
                    && matches!(&operand.kind, ValueKind::Place(place) if matches!(place.base, PlaceBase::Param(_)))
            }
            _ => false,
        }
    }
    match &pointer.kind {
        ValueKind::Unary {
            op: UnaryOp::AddressOf,
            operand,
        } => rooted_locally(operand),
        _ => false,
    }
}

/// Walks a value and reports whether any place it reads matches `matches`.
fn value_reads_place(value: &Value, matches: &dyn Fn(&Place) -> bool) -> bool {
    value_reads_with(value, matches, &|_| false)
}

/// The walk behind [`value_reads_place`]: true when some place in `value`
/// satisfies `matches`, or some compiler temporary it reads satisfies
/// `temps`.
fn value_reads_with(
    value: &Value,
    matches: &dyn Fn(&Place) -> bool,
    temps: &dyn Fn(&Value) -> bool,
) -> bool {
    match &value.kind {
        ValueKind::Place(place) => matches(place),
        ValueKind::DiscardThen { effects, value } => {
            value_reads_with(effects, matches, temps) || value_reads_with(value, matches, temps)
        }
        ValueKind::Member { base, .. } => value_reads_with(base, matches, temps),
        ValueKind::Index { base, index } => {
            value_reads_with(base, matches, temps) || value_reads_with(index, matches, temps)
        }
        ValueKind::Unary { operand, .. } => value_reads_with(operand, matches, temps),
        ValueKind::Binary { left, right, .. } => {
            value_reads_with(left, matches, temps) || value_reads_with(right, matches, temps)
        }
        ValueKind::Cast { value: inner, .. } => value_reads_with(inner, matches, temps),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            value_reads_with(condition, matches, temps)
                || value_reads_with(then_value, matches, temps)
                || value_reads_with(else_value, matches, temps)
        }
        ValueKind::StructLit { fields, .. } => fields
            .iter()
            .any(|(_, field)| value_reads_with(field, matches, temps)),
        ValueKind::ArrayLit { elements, fill } => {
            elements
                .iter()
                .any(|element| value_reads_with(element, matches, temps))
                || fill
                    .as_deref()
                    .is_some_and(|fill| value_reads_with(fill, matches, temps))
        }
        ValueKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            ValuePiece::Literal(_) => false,
            ValuePiece::Placeholder { value: inner, .. } => value_reads_with(inner, matches, temps),
        }),
        ValueKind::Call {
            args, receiver, ..
        } => {
            receiver
                .as_deref()
                .is_some_and(|receiver| value_reads_with(receiver, matches, temps))
                || args.iter().any(|arg| value_reads_with(arg, matches, temps))
        }
        ValueKind::Intrinsic { args, .. } => args.iter().any(|arg| value_reads_with(arg, matches, temps)),
        ValueKind::Materialize { value: inner, .. } => value_reads_with(inner, matches, temps),
        ValueKind::Closure { captures, .. } => {
            captures.iter().any(|capture| value_reads_with(capture, matches, temps))
        }
        ValueKind::ClosureCall { callable, args } => {
            value_reads_with(callable, matches, temps)
                || args.iter().any(|arg| value_reads_with(arg, matches, temps))
        }
        ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate => false,
        ValueKind::Temp(_) => temps(value),
    }
}

/// Records the local a place names, if any.
fn note_place(place: &Place, read: &mut BTreeSet<String>) {
    if let ir::PlaceBase::Local(name) = &place.base {
        read.insert(name.clone());
    }
}

/// Records the locals a store or return value reads.
///
/// A conditional renders per arm, so the destination distributes over the
/// arms: a null-shaped arm at a null-capable destination lowers to the
/// destination's own empty value and is not read, while the condition and
/// every other arm keep the ordinary walk. A null-shaped value outside a
/// conditional is skipped the same way.
fn note_store_value(
    value: &Value,
    dest: &Ty,
    read: &mut BTreeSet<String>,
    null_shape: &impl Fn(&Ty) -> bool,
    null_capable: &impl Fn(&Ty) -> bool,
) {
    if let ValueKind::Conditional {
        condition,
        then_value,
        else_value,
    } = &value.kind
    {
        note_value(condition, read, null_shape);
        for arm in [then_value, else_value] {
            note_store_value(arm, dest, read, null_shape, null_capable);
        }
        return;
    }
    if null_shape(&value.ty) && !null_shape(dest) && null_capable(dest) {
        return;
    }
    note_value(value, read, null_shape);
}

/// Records every local named anywhere inside a value.
///
/// `null_shape` marks the null literal's shape: a value that lowers to its
/// destination's own empty value is not read by the emitted code, so it is
/// skipped everywhere the destination is not that shape itself.
fn note_value(value: &Value, read: &mut BTreeSet<String>, null_shape: &impl Fn(&Ty) -> bool) {
    match &value.kind {
        ValueKind::Place(place) => note_place(place, read),
        ValueKind::DiscardThen { effects, value } => {
            note_value(effects, read, null_shape);
            note_value(value, read, null_shape);
        }
        ValueKind::Member { base, .. } => note_value(base, read, null_shape),
        ValueKind::Index { base, index } => {
            note_value(base, read, null_shape);
            note_value(index, read, null_shape);
        }
        ValueKind::Unary { operand, .. } => note_value(operand, read, null_shape),
        ValueKind::Binary { left, right, .. } => {
            note_value(left, read, null_shape);
            note_value(right, read, null_shape);
        }
        ValueKind::Cast { value: inner, .. } => note_value(inner, read, null_shape),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            note_value(condition, read, null_shape);
            // A null-shaped arm lowers to the destination's own empty value,
            // so the arm is not read.
            for arm in [then_value, else_value] {
                if !null_shape(&arm.ty) {
                    note_value(arm, read, null_shape);
                }
            }
        }
        ValueKind::StructLit { fields, .. } => {
            for (_, field) in fields {
                // A null-shaped field stores the destination's own empty
                // value, so it is not read.
                if !null_shape(&field.ty) {
                    note_value(field, read, null_shape);
                }
            }
        }
        ValueKind::ArrayLit { elements, fill } => {
            for element in elements {
                // A null-shaped element stores the destination's own empty
                // value, so it is not read.
                if !null_shape(&element.ty) {
                    note_value(element, read, null_shape);
                }
            }
            if let Some(fill) = fill {
                if !null_shape(&fill.ty) {
                    note_value(fill, read, null_shape);
                }
            }
        }
        ValueKind::Template(pieces) => {
            for piece in pieces {
                if let ValuePiece::Placeholder { value: inner, .. } = piece {
                    note_value(inner, read, null_shape);
                }
            }
        }
        ValueKind::Call {
            args, receiver, ..
        } => {
            if let Some(receiver) = receiver {
                note_value(receiver, read, null_shape);
            }
            for arg in args {
                // A null-shaped argument lowers to its parameter's own null
                // value, exactly as the call emission renders it; a
                // conditional keeps its own path.
                // The emission renders the argument through the parameter's
                // type, which the walk does not carry here: a null-shaped
                // argument is skipped, and an unnecessary marker only uses
                // the local harmlessly.
                if !(null_shape(&arg.ty)
                    && !matches!(arg.kind, ValueKind::Conditional { .. }))
                {
                    note_value(arg, read, null_shape);
                }
            }
        }
        ValueKind::Intrinsic { args, .. } => {
            for arg in args {
                note_value(arg, read, null_shape);
            }
        }
        ValueKind::Materialize { value: inner, .. } => note_value(inner, read, null_shape),
        ValueKind::Closure { captures, .. } => {
            for capture in captures {
                note_value(capture, read, null_shape);
            }
        }
        ValueKind::ClosureCall { callable, args } => {
            note_value(callable, read, null_shape);
            for arg in args {
                note_value(arg, read, null_shape);
            }
        }
        ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate
        | ValueKind::Temp(_) => {}
    }
}

/// The bytes a stack frame needs for values of these sizes.
///
/// A value whose size is unknown is left out rather than guessed, so it
/// cannot hide the size of the others.
fn frame_bytes(sizes: impl IntoIterator<Item = Option<usize>>) -> usize {
    sizes
        .into_iter()
        .flatten()
        .fold(0usize, |total, size| total.saturating_add(size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clc_front::backend::ast::ScalarType;
    use clc_front::backend::ir::Value;

    #[test]
    fn a_frame_with_one_unknown_value_still_counts_the_others() {
        assert_eq!(frame_bytes([Some(2048), None, Some(4)]), 2052);
        assert_eq!(frame_bytes([None, None]), 0);
        assert_eq!(frame_bytes([Some(usize::MAX), Some(1)]), usize::MAX);
    }

    /// An `i32` literal value.
    fn int(value: i128) -> Value {
        Value::new(Ty::scalar(ScalarType::I32), ValueKind::Int(value))
    }

    /// An `f32` literal value.
    fn float(value: f64) -> Value {
        Value::new(Ty::scalar(ScalarType::F32), ValueKind::Float(value))
    }

    /// A one-extent row fill with an optional inner value.
    fn array_fill(inner: Option<Value>) -> Value {
        Value::new(
            Ty::array(Ty::scalar(ScalarType::I32), vec![Some(9)]),
            ValueKind::ArrayLit {
                elements: Vec::new(),
                fill: inner.map(Box::new),
            },
        )
    }

    /// A one-extent row filled with zero.
    fn row_zero() -> Value {
        array_fill(Some(int(0)))
    }

    /// A materialized wrapper around a value.
    fn materialize(value: Value) -> Value {
        Value::new(
            value.ty.clone(),
            ValueKind::Materialize {
                temp: None,
                destination: None,
                value: Box::new(value),
                move_outs: Vec::new(),
                value_move_outs: Vec::new(),
                adopting: true,
            },
        )
    }

    #[test]
    fn uniform_zero_accepts_zero_forms() {
        assert!(uniform_zero_fill(&array_fill(Some(int(0)))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::boolean(),
            ValueKind::Bool(false),
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::U8),
            ValueKind::Char(0),
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::U32),
            ValueKind::Int(0),
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::I32),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(int(0)),
            },
        )))));
        assert!(uniform_zero_fill(&array_fill(Some(Value::new(
            Ty::scalar(ScalarType::I32),
            ValueKind::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(int(0)),
            },
        )))));
    }

    #[test]
    fn uniform_zero_rejects_a_float_to_integer_cast() {
        let cast = Value::new(
            Ty::scalar(ScalarType::I32),
            ValueKind::Cast {
                to: "i32".to_owned(),
                value: Box::new(float(0.0)),
            },
        );
        assert!(!uniform_zero_fill(&array_fill(Some(cast))));
    }

    #[test]
    fn uniform_zero_rejects_non_zero_and_non_uniform() {
        assert!(!uniform_zero_fill(&array_fill(Some(int(7)))));
        assert!(!uniform_zero_fill(&array_fill(Some(float(0.0)))));
        let explicit = Value::new(
            Ty::array(Ty::scalar(ScalarType::I32), vec![Some(9)]),
            ValueKind::ArrayLit {
                elements: vec![int(0)],
                fill: None,
            },
        );
        assert!(!uniform_zero_fill(&explicit));
        assert!(!uniform_zero_fill(&int(0)));
    }

    #[test]
    fn uniform_zero_follows_materialize_at_every_level() {
        assert!(uniform_zero_fill(&array_fill(Some(materialize(int(0))))));
        assert!(uniform_zero_fill(&materialize(row_zero())));
    }

    #[test]
    fn nested_zero_fill_checks_the_extents_and_threshold() {
        let element = Ty::scalar(ScalarType::I32);
        let fill = row_zero();
        assert!(nested_zero_fill(&fill, &element, &[Some(8), Some(8)], 8));
        assert!(nested_zero_fill(&fill, &element, &[Some(8), Some(9)], 8));
        assert!(!nested_zero_fill(&fill, &element, &[Some(7), Some(9)], 7));
        assert!(!nested_zero_fill(&fill, &element, &[Some(8), None], 8));
        assert!(!nested_zero_fill(&fill, &element, &[Some(8)], 8));
        assert!(!nested_zero_fill(
            &fill,
            &Ty::scalar(ScalarType::F32),
            &[Some(8), Some(8)],
            8
        ));
        assert!(nested_zero_fill(&fill, &element, &[Some(8), Some(8)], 0));
        assert!(!nested_zero_fill(
            &fill,
            &element,
            &[Some(2), Some(2)],
            usize::MAX
        ));
    }
}

impl Emitter<'_> {
    /// True when a store into `target` may read its old value through a raw
    /// pointer: `value` reads a projection through a raw binding (`p.s`, or
    /// `(*p).s`), and the destination is reachable through one — its root's
    /// address is taken in the body, it is itself reached through a raw
    /// binding, or it is a global.
    pub(super) fn raw_alias_store(&self, target: &Place, value: &Value) -> bool {
        let reachable = matches!(target.base, PlaceBase::Global(_))
            || self.address_taken.contains(&target.base)
            || matches!(self.substitute(&self.place_base_type(&target.base)).kind, TyKind::Raw(_));
        let raw_projection =
            value_moves_pointee(value) && matches!(value.kind, ValueKind::Member { .. } | ValueKind::Index { .. });
        reachable && (self.value_reads_raw_root(value) || raw_projection)
    }

    /// True when `value` reads a projection through a binding of raw pointer
    /// type.
    pub(super) fn value_reads_raw_root(&self, value: &Value) -> bool {
        value_reads_place(value, &|place| {
            !place.projections.is_empty()
                && matches!(self.substitute(&self.place_base_type(&place.base)).kind, TyKind::Raw(_))
        })
    }

    /// Moves `source` into `target` when the source, read through a raw
    /// pointer, may be the target itself: the old value is saved, the source
    /// is copied in, and the addresses decide whether the source is emptied
    /// and the save released, or the duplicate save emptied.
    fn emit_raw_alias_move(&mut self, target: &Place, source: &Place, target_c: &str, source_c: &str) {
        let ty = self.resolved_place_ty(target);
        let save = self.unique_local("__cl_save");
        self.push("    {");
        if ty.is_fixed_array() {
            self.push(&format!("        {} = {};", declarator(&ty, &save, self.types), self.empty_state(&ty)));
            self.push(&format!("        memcpy(&({save}), &({target_c}), sizeof({save}));"));
            self.push(&format!("        memcpy(&({target_c}), &({source_c}), sizeof({save}));"));
        } else {
            self.push(&format!("        {} = {target_c};", declarator(&ty, &save, self.types)));
            self.push(&format!("        {target_c} = {source_c};"));
        }
        self.push(&format!(
            "        if (((void *)(&({source_c}))) == ((void *)(&({target_c})))) {{"
        ));
        self.emit_move_zero(&save, &ty);
        self.push("        } else {");
        let source_ty = self.resolved_place_ty(source);
        self.emit_move_zero_place(source, source_c, &source_ty);
        self.emit_drop_expr(&save, &ty);
        self.push("        }");
        self.push("    }");
    }
}

/// The place a plain place read or a field chain over one names.
fn named_place(value: &Value) -> Option<Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.clone()),
        ValueKind::Member { base, name } => {
            let mut place = named_place(base)?;
            place.projections.push(ir::Projection::Field(name.clone()));
            Some(place)
        }
        _ => None,
    }
}
