//! Purity, update, template and constant stability analysis for lowering.

use super::*;

/// True when a type mentions a generic type parameter anywhere.
///
/// Such a type has no C spelling until its instantiation substitutes the
/// parameter, so it cannot be declared as a temporary in the uninstantiated
/// body that produced it.
pub(in crate::own) fn mentions_type_param(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Param(_) => true,
        TyKind::Raw(inner) => mentions_type_param(inner),
        TyKind::Array { element, .. } => mentions_type_param(element),
        TyKind::Box(inner) => mentions_type_param(inner),
        TyKind::Struct(_, args) => args.iter().any(mentions_type_param),
        TyKind::Func(signature) => {
            signature
                .params
                .iter()
                .any(|param| mentions_type_param(&param.ty))
                || mentions_type_param(&signature.returns)
        }
        TyKind::Closure(closure) => {
            closure.params.iter().any(mentions_type_param)
                || mentions_type_param(&closure.returns)
        }
        _ => false,
    }
}

/// One projection segment between a consumed value and its conditional root.
///
/// The steps are recorded from the source's outermost segment inward, together
/// with the type each segment selects, so an arm can rebuild the same chain
/// over its own value without consulting the type table again.
pub(super) enum ConditionalProjectionStep {
    /// A field selection and the selected field's type.
    Field { name: String, ty: Ty },
    /// An element selection with its index value and element type.
    Index { index: Value, ty: Ty },
}

/// Rebuilds a value by applying projection steps from the innermost outward.
///
/// The steps were recorded outermost first, so applying them in reverse order
/// reconstructs the source's own chain shape over the given value.
pub(super) fn apply_conditional_steps(mut value: Value, steps: &[ConditionalProjectionStep]) -> Value {
    for step in steps.iter().rev() {
        value = match step {
            ConditionalProjectionStep::Field { name, ty } => Value::new(
                ty.clone(),
                ValueKind::Member {
                    base: Box::new(value),
                    name: name.clone(),
                },
            ),
            ConditionalProjectionStep::Index { index, ty } => Value::new(
                ty.clone(),
                ValueKind::Index {
                    base: Box::new(value),
                    index: Box::new(index.clone()),
                },
            ),
        };
    }
    value
}

/// Rebuilds a value by applying projection steps to every conditional level.
///
/// A nested conditional arm carries the same chain as its siblings, and the
/// steps must reach each inner leaf: wrapping the whole inner conditional in
/// one projection yields a chain the emitter can only copy, so the chosen
/// inner arm would keep its member and release it again. Distributing the
/// steps into each inner arm keeps every level's projection a movable leaf,
/// so each arm empties the member it moves out exactly once.
pub(super) fn apply_conditional_steps_deep(value: Value, steps: &[ConditionalProjectionStep]) -> Value {
    match value.kind {
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            let then_value = apply_conditional_steps_deep(*then_value, steps);
            let else_value = apply_conditional_steps_deep(*else_value, steps);
            let projected_ty = steps
                .first()
                .map(|step| match step {
                    ConditionalProjectionStep::Field { ty, .. }
                    | ConditionalProjectionStep::Index { ty, .. } => ty.clone(),
                })
                .unwrap_or(value.ty);
            Value::new(
                projected_ty,
                ValueKind::Conditional {
                    condition,
                    then_value: Box::new(then_value),
                    else_value: Box::new(else_value),
                },
            )
        }
        other => apply_conditional_steps(Value::new(value.ty, other), steps),
    }
}

/// True when an expression contains an update of a place.
///
/// A lambda body is a function of its own, so an update inside it belongs to
/// that body's statements and is not counted here.
pub(in crate::own) fn contains_update(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Unary { op, operand } => op.is_update() || contains_update(operand),
        ExprKind::Index { base, index } => contains_update(base) || contains_update(index),
        ExprKind::Member { base, .. } => contains_update(base),
        ExprKind::Binary { left, right, .. } => contains_update(left) || contains_update(right),
        ExprKind::Assign { target, value, .. } => contains_update(target) || contains_update(value),
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => contains_update(condition) || contains_update(then_value) || contains_update(else_value),
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => contains_update(value),
        ExprKind::Unsafe(inner) => contains_update(inner),
        ExprKind::Call { callee, args, .. } => {
            contains_update(callee) || args.iter().any(|arg| contains_update(&arg.value))
        }
        ExprKind::StructLiteral { fields, .. } => {
            fields.iter().any(|field| contains_update(&field.value))
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(contains_update) || fill.as_deref().is_some_and(contains_update)
        }
        ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
            crate::ast::IntrinsicArg::Expr(inner) => contains_update(inner),
            crate::ast::IntrinsicArg::Type(_) => false,
        }),
        ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
            crate::ast::TemplatePiece::Placeholder(inner) => contains_update(inner),
            crate::ast::TemplatePiece::Literal(_) => false,
        }),
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_)
        | ExprKind::Qualified(_)
        | ExprKind::Lambda { .. }
        | ExprKind::Error => false,
    }
}

/// True when evaluating an expression contains a template placeholder.
///
/// A template placeholder can emit a statement at its source position (the
/// string-like copy), so a literal field or element after it must not be
/// evaluated earlier by a hoisted statement. The literal lowering pins every
/// earlier operand when this predicate holds.
pub(super) fn contains_template_placeholder(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Template(pieces) => pieces
            .iter()
            .any(|piece| matches!(piece, crate::ast::TemplatePiece::Placeholder(_))),
        ExprKind::Unary { operand, .. } => contains_template_placeholder(operand),
        ExprKind::Index { base, index } => {
            contains_template_placeholder(base) || contains_template_placeholder(index)
        }
        ExprKind::Member { base, .. } => contains_template_placeholder(base),
        ExprKind::Binary { left, right, .. } => {
            contains_template_placeholder(left) || contains_template_placeholder(right)
        }
        ExprKind::Assign { target, value, .. } => {
            contains_template_placeholder(target) || contains_template_placeholder(value)
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            contains_template_placeholder(condition)
                || contains_template_placeholder(then_value)
                || contains_template_placeholder(else_value)
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
            contains_template_placeholder(value)
        }
        ExprKind::Unsafe(inner) => contains_template_placeholder(inner),
        ExprKind::Call { callee, args, .. } => {
            contains_template_placeholder(callee)
                || args
                    .iter()
                    .any(|arg| contains_template_placeholder(&arg.value))
        }
        ExprKind::StructLiteral { fields, .. } => fields
            .iter()
            .any(|field| contains_template_placeholder(&field.value)),
        ExprKind::ArrayLiteral { elements, fill } => {
            elements.iter().any(contains_template_placeholder)
                || fill.as_deref().is_some_and(contains_template_placeholder)
        }
        ExprKind::IntrinsicCall { args, .. } => args.iter().any(|arg| match arg {
            crate::ast::IntrinsicArg::Expr(inner) => contains_template_placeholder(inner),
            crate::ast::IntrinsicArg::Type(_) => false,
        }),
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_)
        | ExprKind::Qualified(_)
        | ExprKind::Lambda { .. }
        | ExprKind::Error => false,
    }
}

/// True when a conditional arm's field and element chain, or a nested
/// conditional's arm, reads an element at a run-time index.
pub(super) fn arm_reads_run_time_index(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Member { base, .. } => arm_reads_run_time_index(base),
        ValueKind::Index { base, index } => !matches!(index.kind, ValueKind::Int(_)) || arm_reads_run_time_index(base),
        ValueKind::Conditional { then_value, else_value, .. } => {
            arm_reads_run_time_index(then_value) || arm_reads_run_time_index(else_value)
        }
        _ => false,
    }
}

/// True when evaluating a value has no side effect and may be rendered twice.
///
/// A call, an intrinsic, or a template can allocate, read, or write, so it is
/// not safe to re-evaluate; every other shape is a read of a place or a pure
/// operator over pure operands. A discarded expression statement with a pure
/// value has nothing to run and lowers to nothing.
pub(in crate::own) fn is_pure_value(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Call { .. }
        | ValueKind::Intrinsic { .. }
        | ValueKind::Len { .. }
        | ValueKind::RawView { .. }
        | ValueKind::SliceView { .. }
        | ValueKind::TemplateBuild(_)
        | ValueKind::ClosureCall { .. }
        | ValueKind::Materialize { .. } => false,
        ValueKind::Closure { captures, .. } => captures.iter().all(is_pure_value),
        ValueKind::Unary { op, operand } => !op.is_update() && is_pure_value(operand),
        ValueKind::Binary { left, right, .. } => is_pure_value(left) && is_pure_value(right),
        ValueKind::Cast { value: inner, .. } => is_pure_value(inner),
        // The carried effects must be materialized once, so the value is not
        // pure even when both parts are.
        ValueKind::DiscardThen { effects, value } => {
            is_pure_value(effects) && is_pure_value(value)
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            is_pure_value(condition) && is_pure_value(then_value) && is_pure_value(else_value)
        }
        ValueKind::Member { base, .. } => is_pure_value(base),
        ValueKind::Index { base, index } => is_pure_value(base) && is_pure_value(index),
        ValueKind::StructLit { fields, .. } => {
            fields.iter().all(|(_, field)| is_pure_value(field))
        }
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().all(is_pure_value) && fill.as_deref().map_or(true, is_pure_value)
        }
        _ => true,
    }
}

/// The outermost extent of a fixed array, when the type is one.
///
/// A fixed array's length is a compile-time constant, so `len` of one needs no
/// value: nothing is bound and the base reads no storage.
pub(in crate::own) fn fixed_array_extent(ty: &Ty) -> Option<usize> {
    match &ty.kind {
        TyKind::Array { extents, .. } if extents.iter().all(Option::is_some) => {
            extents.first().and_then(|size| *size)
        }
        _ => None,
    }
}

/// True when an initializer is a value-stable constant form.
///
/// `sizeof`/`offsetof` fold through the type table's layout, while the emitted
/// C evaluates the host or target C layout. A const read cannot be folded to
/// one value that is correct on both profiles, so any intrinsic call (and any
/// const chain that reaches one) is excluded. Calls, lambdas, templates, and
/// aggregate literals are not scalar constant forms and are excluded too.
///
/// The initializer's own form is checked here; each constant it names is
/// judged by [`const_is_stable`], whose answer is memoized for the whole
/// compilation.
pub(super) fn value_initializer_is_stable(
    expr: &Expr,
    checker: &FunctionChecker<'_, '_>,
    program: &ProgramInfo<'_>,
    loaded: &Loaded,
    module: &crate::load::Module,
) -> bool {
    let mut named = Vec::new();
    initializer_is_locally_stable(expr, checker, loaded, module, &mut named)
        && named
            .into_iter()
            .all(|id| const_is_stable(id, checker, program, loaded))
}

/// Checks an initializer's own form without following the constants it
/// names, collecting each of them into `named`.
///
/// A name that resolves to no module binding makes the form unstable.
pub(super) fn initializer_is_locally_stable(
    expr: &Expr,
    checker: &FunctionChecker<'_, '_>,
    loaded: &Loaded,
    module: &crate::load::Module,
    named: &mut Vec<ir::GlobalId>,
) -> bool {
    if matches!(
        checker.ty(expr).kind,
        TyKind::Scalar(ScalarType::F32 | ScalarType::F64)
    ) {
        return false;
    }
    let local = |expr: &Expr, named: &mut Vec<ir::GlobalId>| {
        initializer_is_locally_stable(expr, checker, loaded, module, named)
    };
    match &expr.kind {
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Bool(_) => true,
        ExprKind::Name(name) => match crate::init_graph::resolve_name_global(loaded, module, name) {
            Some(global) => {
                named.push(ir::GlobalId::new(global.module, global.name));
                true
            }
            None => false,
        },
        ExprKind::Qualified(name) => match crate::init_graph::resolve_global(loaded, module, name) {
            Some(global) => {
                named.push(ir::GlobalId::new(global.module, global.name));
                true
            }
            None => false,
        },
        ExprKind::Unary { op, operand } => {
            !op.is_update() && wide_integer_operand(checker, operand) && local(operand, named)
        }
        ExprKind::Binary { left, right, .. } => {
            // A narrow operation promotes to `int` in C, while the typed
            // folder wraps at the operand width. A const initializer that
            // uses a narrow operation would fold to a value its own storage
            // does not hold, so keep it as a place.
            wide_integer_operand(checker, left)
                && wide_integer_operand(checker, right)
                && local(left, named)
                && local(right, named)
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => local(value, named),
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => local(condition, named) && local(then_value, named) && local(else_value, named),
        ExprKind::Unsafe(inner) => local(inner, named),
        _ => false,
    }
}

/// True when the constant `root` reads a value-stable form: its own entry and
/// initializer, and those of every constant it reaches, are stable.
///
/// The constants `root` reaches are collected with an explicit stack, and an
/// unstable one makes every constant that reaches it unstable, so a long chain
/// costs no compiler stack. A constant met again on a cycle adds nothing, as
/// before. Every answer is recorded in the compilation's constant results, so
/// each constant is judged once however many reads name it.
pub(super) fn const_is_stable(
    root: ir::GlobalId,
    checker: &FunctionChecker<'_, '_>,
    program: &ProgramInfo<'_>,
    loaded: &Loaded,
) -> bool {
    let results = &checker.sema.const_results;
    if let Some(stable) = results.stable(&root) {
        return stable;
    }
    let mut entries: BTreeMap<ir::GlobalId, (bool, Vec<ir::GlobalId>)> = BTreeMap::new();
    let mut pending = vec![root.clone()];
    while let Some(id) = pending.pop() {
        if entries.contains_key(&id) {
            continue;
        }
        let entry = match results.stable(&id) {
            Some(stable) => (stable, Vec::new()),
            None => const_entry_is_stable(&id, checker, program, loaded),
        };
        pending.extend(entry.1.iter().filter(|next| !entries.contains_key(*next)).cloned());
        entries.insert(id, entry);
    }
    let mut readers: BTreeMap<&ir::GlobalId, Vec<&ir::GlobalId>> = BTreeMap::new();
    for (id, (_, named)) in &entries {
        for target in named {
            readers.entry(target).or_default().push(id);
        }
    }
    let mut unstable: BTreeSet<&ir::GlobalId> = BTreeSet::new();
    let mut spreading: Vec<&ir::GlobalId> = entries
        .iter()
        .filter(|(_, (stable, _))| !*stable)
        .map(|(id, _)| id)
        .collect();
    while let Some(id) = spreading.pop() {
        if !unstable.insert(id) {
            continue;
        }
        spreading.extend(readers.get(id).into_iter().flatten().copied());
    }
    for id in entries.keys() {
        results.record_stable(id.clone(), !unstable.contains(id));
    }
    !unstable.contains(&root)
}

/// Judges one constant without following the constants it names: whether
/// its own entry and initializer form are stable, and which constants the
/// initializer names.
///
/// A constant whose address the program takes, and a float constant, are
/// unstable; a binding that is not a constant, or has no initializer, adds
/// nothing to judge.
pub(super) fn const_entry_is_stable(
    id: &ir::GlobalId,
    checker: &FunctionChecker<'_, '_>,
    program: &ProgramInfo<'_>,
    loaded: &Loaded,
) -> (bool, Vec<ir::GlobalId>) {
    if program.address_taken_consts.contains(id) {
        return (false, Vec::new());
    }
    let Some(info) = program.globals.get(id) else {
        return (true, Vec::new());
    };
    if !info.is_const {
        return (true, Vec::new());
    }
    if matches!(
        info.ty.kind,
        TyKind::Scalar(ScalarType::F32 | ScalarType::F64)
    ) {
        return (false, Vec::new());
    }
    let (Some(initializer), Some(module)) = (info.const_init, loaded.modules.get(&id.module)) else {
        return (true, Vec::new());
    };
    let mut named = Vec::new();
    let stable = initializer_is_locally_stable(initializer, checker, loaded, module, &mut named);
    (stable, named)
}

/// True when an operand's integer type is at least 32 bits wide.
///
/// A narrow operation is promoted to `int` in C but wrapped at the operand
/// width by the typed folder. Folding such an initializer would disagree with
/// the storage value, so the read stays a place.
pub(super) fn wide_integer_operand(checker: &FunctionChecker<'_, '_>, expr: &Expr) -> bool {
    crate::types::integer_scalar(&checker.ty(expr))
        .is_some_and(|scalar| crate::types::scalar_bits(scalar) >= 32)
}

/// True when a conditional's two arms are each a place, or a member chain
/// over a place, with no run-time index, dereference or nested conditional
/// to settle.
pub(super) fn selects_plain_places(value: &Value) -> bool {
    fn plain(value: &Value) -> bool {
        match &value.kind {
            ValueKind::Place(place) => place.projections.iter().all(|projection| matches!(projection, ir::Projection::Field(_))),
            ValueKind::Member { base, .. } => plain(base),
            _ => false,
        }
    }
    match &value.kind {
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => plain(then_value) && plain(else_value),
        _ => false,
    }
}
