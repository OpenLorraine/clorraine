//! Operand classification for strict left-to-right evaluation.
//!
//! Clorraine evaluates the operands of every ordered construct — a call's
//! callee, receiver, and arguments; a binary operator's two sides; an index's
//! base and index; a literal's fields or elements; an assignment's target and
//! value — strictly left to right. C leaves the order of most of those
//! operands unspecified, so the lowering must store an operand into a
//! temporary ("pin" it) whenever a later operand could observe or change what
//! the earlier one did. Pinning every operand would be correct but would grow
//! every expression; this module decides where a pin is needed.
//!
//! Each operand is classified from the source expression, before any operand
//! of the construct is lowered:
//!
//! - **Effect** — it can change program state or run code: a call, an
//!   intrinsic other than `sizeof`, `offsetof`, `len`, and `embed`, `++`/`--`,
//!   an assignment, a template, a volatile access, a `take` or writable lend of
//!   a non-duplicable place, or a lambda with a `borrow` capture;
//! - **Trap** — it can stop the program with a runtime fault: a run-time index,
//!   a `/` or `%` whose divisor is not a safe constant, or a float-to-integer
//!   conversion;
//! - **Stable** — no other operand can change or observe it: a literal, a
//!   folded constant, or a by-value read of a scalar local or parameter that is
//!   never the operand of `&` in the function and that no operand of the same
//!   construct updates, assigns, or captures by `borrow`, and any pure,
//!   non-trapping operator or cast over stable parts;
//! - **Read** — everything else: globals, views, raw dereferences, member and
//!   element reads of aggregates, values of a generic type.
//!
//! A part that is an effect makes the whole operand an effect; otherwise a
//! trap makes it a trap; otherwise it is stable only when every part is.
//! Operand `i` is pinned when some later operand `j` satisfies
//! (`i` is an effect and `j` is not stable) or (`i` is not stable and `j` is
//! an effect). The last operand is never pinned, and a trap never counts as
//! stable, so a fault keeps its position relative to the effects around it.
//!
//! Restricting "stable" to scalars keeps the address check to one form: a
//! scalar's storage is reachable through a pointer only by `&x`, while an
//! aggregate's storage is also reached through `&s.a`, `&xs[0]`, a `raw` cast
//! of the array, or a fixed-array parameter that C receives as a pointer.

use std::collections::BTreeSet;

use super::*;
use crate::ast::{Block, ElseBranch, ForInit, IntrinsicArg, LambdaBody, Stmt, SwitchLabel, TemplatePiece};

/// How an operand constrains the order of its siblings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperandClass {
    /// Changes program state or runs code.
    Effect,
    /// Can stop the program with a runtime fault.
    Trap,
    /// Cannot be changed or observed by a sibling operand.
    Stable,
    /// Any other read.
    Read,
}

impl OperandClass {
    /// The class of an operand made of two parts.
    ///
    /// An effect anywhere wins, then a trap; the result is stable only when
    /// both parts are.
    pub fn join(self, other: OperandClass) -> OperandClass {
        use OperandClass::*;
        match (self, other) {
            (Effect, _) | (_, Effect) => Effect,
            (Trap, _) | (_, Trap) => Trap,
            (Stable, Stable) => Stable,
            _ => Read,
        }
    }
}

/// Which operands of a construct must be pinned, by position.
///
/// Operand `i` is pinned when a later operand `j` satisfies (`i` is an effect
/// and `j` is not stable) or (`i` is not stable and `j` is an effect). The last
/// operand is never pinned.
///
/// # Examples
///
/// ```ignore
/// use OperandClass::*;
/// // `pair(next(), next())`: the first call runs before the second.
/// assert_eq!(pin_positions(&[Effect, Effect]), vec![true, false]);
/// // `counter + next()`: the global read happens before the call.
/// assert_eq!(pin_positions(&[Read, Effect]), vec![true, false]);
/// // `x + next()` with `x` a stable scalar local: nothing to pin.
/// assert_eq!(pin_positions(&[Stable, Effect]), vec![false, false]);
/// ```
pub(crate) fn pin_positions(classes: &[OperandClass]) -> Vec<bool> {
    use OperandClass::*;
    classes
        .iter()
        .enumerate()
        .map(|(position, &earlier)| {
            classes[position + 1..].iter().any(|&later| {
                (earlier == Effect && later != Stable) || (earlier != Stable && later == Effect)
            })
        })
        .collect()
}

/// The locals the operands of one construct update, assign, or capture by
/// `borrow`, by written name.
///
/// A by-value scalar read of such a local is not stable within the
/// construct, because a sibling operand changes it. Names are compared as
/// written, so a shadowed local only makes the classification more cautious.
pub(super) struct ConstructWrites {
    names: BTreeSet<String>,
}

impl ConstructWrites {
    /// Collects the written locals of every operand.
    pub(super) fn of(operands: &[&Expr]) -> ConstructWrites {
        let mut names = BTreeSet::new();
        for operand in operands {
            collect_writes(operand, &mut names);
        }
        ConstructWrites { names }
    }

    /// True when some operand writes the named local.
    fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }
}

/// The local a place expression's storage belongs to, when it roots at one.
fn root_name(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => root_name(base),
        ExprKind::Unsafe(inner) => root_name(inner),
        _ => None,
    }
}

/// Adds the locals `expr` updates, assigns, or captures by `borrow`.
///
/// A lambda body is not entered: its own statements run when the lambda is
/// called, and the locals it can change are exactly its `borrow` captures.
fn collect_writes(expr: &Expr, names: &mut BTreeSet<String>) {
    match &expr.kind {
        ExprKind::Unary { op, operand } => {
            if op.is_update() {
                if let Some(name) = root_name(operand) {
                    names.insert(name.to_owned());
                }
            }
            collect_writes(operand, names);
        }
        ExprKind::Assign { target, value, .. } => {
            if let Some(name) = root_name(target) {
                names.insert(name.to_owned());
            }
            collect_writes(target, names);
            collect_writes(value, names);
        }
        ExprKind::Lambda { captures, .. } => {
            for capture in captures {
                if capture.mode == Mode::Borrow {
                    names.insert(capture.name.clone());
                }
            }
        }
        _ => for_each_child(expr, |child| collect_writes(child, names)),
    }
}

/// Calls `visit` on every direct child expression of `expr`, except a
/// lambda's body.
pub(crate) fn for_each_child<'e>(expr: &'e Expr, mut visit: impl FnMut(&'e Expr)) {
    match &expr.kind {
        ExprKind::Call { callee, args, .. } => {
            visit(callee);
            for arg in args {
                visit(&arg.value);
            }
        }
        ExprKind::Index { base, index } => {
            visit(base);
            visit(index);
        }
        ExprKind::Member { base, .. } => visit(base),
        ExprKind::Unary { operand, .. } => visit(operand),
        ExprKind::Binary { left, right, .. } => {
            visit(left);
            visit(right);
        }
        ExprKind::Assign { target, value, .. } => {
            visit(target);
            visit(value);
        }
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            visit(condition);
            visit(then_value);
            visit(else_value);
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => visit(value),
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                visit(&field.value);
            }
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            for element in elements {
                visit(element);
            }
            if let Some(fill) = fill {
                visit(fill);
            }
        }
        ExprKind::Unsafe(inner) => visit(inner),
        ExprKind::IntrinsicCall { args, .. } => {
            for arg in args {
                if let IntrinsicArg::Expr(inner) = arg {
                    visit(inner);
                }
            }
        }
        ExprKind::Template(pieces) => {
            for piece in pieces {
                if let TemplatePiece::Placeholder(inner) = piece {
                    visit(inner);
                }
            }
        }
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_)
        | ExprKind::Qualified(_)
        | ExprKind::Lambda { .. }
        | ExprKind::Error => {}
    }
}

/// The written names that are the operand of `&` anywhere in `block`,
/// lambda bodies included.
///
/// A scalar local whose address is taken can be changed through the pointer
/// by any call, so its read is never stable anywhere in the function.
pub(super) fn address_taken_names(block: &Block) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    visit_block_exprs(block, &mut |expr| {
        if let ExprKind::Unary {
            op: UnaryOp::AddressOf,
            operand,
        } = &expr.kind
        {
            if let Some(name) = root_name(operand) {
                names.insert(name.to_owned());
            }
        }
    });
    names
}

/// Calls `visit` on every expression of `block`, nested ones and lambda
/// bodies included, each before its operands.
pub(super) fn visit_block_exprs(block: &Block, visit: &mut dyn FnMut(&Expr)) {
    for statement in &block.statements {
        visit_stmt_exprs(statement, visit);
    }
}

/// Walks one statement for [`visit_block_exprs`].
fn visit_stmt_exprs(statement: &Stmt, visit: &mut dyn FnMut(&Expr)) {
    match statement {
        Stmt::Let(decl) => {
            if let Some(value) = &decl.value {
                visit_expr_tree(value, visit);
            }
        }
        Stmt::Const(decl) => visit_expr_tree(&decl.value, visit),
        Stmt::Expr(expr) => visit_expr_tree(expr, visit),
        Stmt::If(decl) => visit_if_exprs(decl, visit),
        Stmt::While(decl) => {
            visit_expr_tree(&decl.condition, visit);
            visit_block_exprs(&decl.body, visit);
        }
        Stmt::DoWhile(decl) => {
            visit_block_exprs(&decl.body, visit);
            visit_expr_tree(&decl.condition, visit);
        }
        Stmt::ForC(decl) => {
            match &decl.init {
                Some(ForInit::Let(init)) => {
                    if let Some(value) = &init.value {
                        visit_expr_tree(value, visit);
                    }
                }
                Some(ForInit::Const(init)) => visit_expr_tree(&init.value, visit),
                Some(ForInit::Expr(expressions)) => {
                    for expression in expressions {
                        visit_expr_tree(expression, visit);
                    }
                }
                None => {}
            }
            if let Some(condition) = &decl.condition {
                visit_expr_tree(condition, visit);
            }
            for step in &decl.step {
                visit_expr_tree(step, visit);
            }
            visit_block_exprs(&decl.body, visit);
        }
        Stmt::ForIn(decl) => {
            visit_expr_tree(&decl.iterable, visit);
            visit_block_exprs(&decl.body, visit);
        }
        Stmt::Return { value, .. } => {
            if let Some(value) = value {
                visit_expr_tree(value, visit);
            }
        }
        Stmt::Switch(decl) => {
            visit_expr_tree(&decl.scrutinee, visit);
            for clause in &decl.clauses {
                if let SwitchLabel::Case(value) = &clause.label {
                    visit_expr_tree(value, visit);
                }
                for statement in &clause.statements {
                    visit_stmt_exprs(statement, visit);
                }
            }
        }
        Stmt::Defer(block) | Stmt::Unsafe(block) | Stmt::Block(block) => {
            visit_block_exprs(block, visit);
        }
        Stmt::Break(_) | Stmt::Continue(_) => {}
    }
}

/// Walks an `if` and its `else if` chain for [`visit_block_exprs`].
fn visit_if_exprs(decl: &crate::ast::IfStmt, visit: &mut dyn FnMut(&Expr)) {
    visit_expr_tree(&decl.condition, visit);
    visit_block_exprs(&decl.then_block, visit);
    match &decl.else_branch {
        Some(ElseBranch::If(nested)) => visit_if_exprs(nested, visit),
        Some(ElseBranch::Block(block)) => visit_block_exprs(block, visit),
        None => {}
    }
}

/// Visits an expression, then its operands, entering lambda bodies.
pub(super) fn visit_expr_tree(expr: &Expr, visit: &mut dyn FnMut(&Expr)) {
    visit(expr);
    match &expr.kind {
        ExprKind::Lambda { body, .. } => match body {
            LambdaBody::Expr(inner) => visit_expr_tree(inner, visit),
            LambdaBody::Block(block) => visit_block_exprs(block, visit),
        },
        _ => for_each_child(expr, |child| visit_expr_tree(child, visit)),
    }
}

/// True when `expr` names storage (a local, global, member, element, or
/// dereference) rather than producing a fresh value.
fn names_storage(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Name(_) | ExprKind::Qualified(_) => true,
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => names_storage(base),
        ExprKind::Unary {
            op: UnaryOp::Deref, ..
        } => true,
        ExprKind::Unsafe(inner) => names_storage(inner),
        _ => false,
    }
}

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// Which operands of a construct must be pinned, by position.
    ///
    /// `operands` are the construct's operands in source order, each with the
    /// parameter mode it is passed in when the construct is a call (a `take`
    /// or writable lend of a non-duplicable place is an effect); other
    /// constructs pass `None`.
    pub(super) fn operand_pins(&self, operands: &[(&Expr, Option<Mode>)]) -> Vec<bool> {
        let expressions: Vec<&Expr> = operands.iter().map(|(expr, _)| *expr).collect();
        let writes = ConstructWrites::of(&expressions);
        let classes: Vec<OperandClass> = operands
            .iter()
            .map(|(expr, mode)| self.classify_argument(expr, *mode, &writes))
            .collect();
        pin_positions(&classes)
    }

    /// The pins of a call's operands: whether the callable value or dot
    /// receiver (position zero) is pinned, and whether each written argument
    /// is.
    ///
    /// `has_callable` is true when the call goes through a callable value (an
    /// expression callee such as `getF(1)(…)` or a `func`-typed field), which
    /// is then the first operand; otherwise a dot call's receiver is. A dot
    /// receiver spelled as a qualified path (`x.f(…)`) has no expression of
    /// its own and is classified as a read, the cautious class. `modes` are
    /// the callee's parameter modes, receiver first for a dot call.
    pub(super) fn call_operand_pins(
        &self,
        callee: &Expr,
        args: &[crate::ast::Arg],
        has_callable: bool,
        modes: Option<&[Mode]>,
    ) -> (bool, Vec<bool>) {
        let dot = !has_callable && self.is_dot_call(callee);
        let receiver: Option<Option<&Expr>> = if has_callable {
            Some(Some(callee))
        } else if dot {
            Some(match &callee.kind {
                ExprKind::Member { base, .. } => Some(base.as_ref()),
                _ => None,
            })
        } else {
            None
        };
        let mode_offset = usize::from(dot);
        let mode_at = |position: usize| modes.and_then(|modes| modes.get(position)).copied();
        let mut expressions: Vec<&Expr> = args.iter().map(|arg| &arg.value).collect();
        if let Some(Some(expr)) = receiver {
            expressions.push(expr);
        }
        let writes = ConstructWrites::of(&expressions);
        let mut classes = Vec::with_capacity(args.len() + 1);
        if let Some(expr) = receiver {
            classes.push(match expr {
                Some(expr) if has_callable => self.classify_operand(expr, &writes),
                Some(expr) => self.classify_argument(expr, mode_at(0), &writes),
                None => OperandClass::Read,
            });
        }
        for (position, arg) in args.iter().enumerate() {
            classes.push(self.classify_argument(&arg.value, mode_at(position + mode_offset), &writes));
        }
        let mut pins = pin_positions(&classes);
        let receiver_pin = if receiver.is_some() { pins.remove(0) } else { false };
        (receiver_pin, pins)
    }

    /// True when lowering this loop condition emits loop-head statements
    /// anyway: an eagerly evaluated call argument or dot receiver with no C
    /// value form (a by-value fixed array, an owned temporary, a literal), an
    /// element or member of a by-value fixed-array call result, or a template
    /// with an effectful part.
    ///
    /// The parts a short-circuit or `?:` evaluates only on some path are not
    /// examined: they fill on their own path and never become head statements.
    pub(super) fn loop_condition_needs_statements(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Binary {
                op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
                left,
                ..
            } => self.loop_condition_needs_statements(left),
            ExprKind::Conditional { condition, .. } => self.loop_condition_needs_statements(condition),
            ExprKind::Lambda { .. } => false,
            ExprKind::Call { callee, args, .. } => {
                let site = expr as *const Expr as usize;
                let conversion = self.sema.type_casts.contains(&site);
                let receiver_needs = match &callee.kind {
                    ExprKind::Member { base, .. } if !conversion => {
                        self.argument_needs_statement_position(base)
                    }
                    _ => false,
                };
                (!conversion
                    && (receiver_needs
                        || args.iter().any(|arg| self.argument_needs_statement_position(&arg.value))))
                    || self.loop_condition_needs_statements(callee)
                    || args.iter().any(|arg| self.loop_condition_needs_statements(&arg.value))
            }
            ExprKind::Index { base, .. } | ExprKind::Member { base, .. }
                if matches!(base.kind, ExprKind::Call { .. }) && self.ty(base).is_fixed_array() =>
            {
                true
            }
            // A template stores its effectful parts by statements.
            ExprKind::Template(pieces)
                if pieces.iter().any(|piece| match piece {
                    TemplatePiece::Placeholder(inner) => {
                        self.classify_operand(inner, &ConstructWrites::of(&[])) == OperandClass::Effect
                    }
                    TemplatePiece::Literal(_) => false,
                }) =>
            {
                true
            }
            _ => {
                let mut found = false;
                for_each_child(expr, |child| {
                    found = found || self.loop_condition_needs_statements(child);
                });
                found
            }
        }
    }

    /// The order pins of a fixed-array literal's leaf elements, in source
    /// order.
    ///
    /// The literal is stored element by element once every element is
    /// lowered, so leaves are evaluated in order at their stores unless a later
    /// leaf emits statements while it is lowered (its own pins, an update, a
    /// template part, an owned argument's binding); those statements would run
    /// first. A leaf that is not stable is therefore pinned when some later
    /// leaf may emit statements.
    pub(super) fn literal_leaf_pins(&self, leaves: &[&Expr], view_elements: bool) -> Vec<bool> {
        let writes = ConstructWrites::of(leaves);
        let hoists: Vec<bool> = leaves
            .iter()
            .map(|leaf| {
                self.may_emit_statements(leaf)
                    || self.literal_effect_operand(leaf)
                    || (view_elements && self.array_element_needs_owning_settlement(leaf))
            })
            .collect();
        leaves
            .iter()
            .enumerate()
            .map(|(position, leaf)| {
                self.classify_operand(leaf, &writes) != OperandClass::Stable
                    && hoists[position + 1..].iter().any(|hoists| *hoists)
            })
            .collect()
    }

    /// True when lowering this literal operand ends in a direct owner-free
    /// scalar effect form that the eager literal store materializes.
    fn literal_effect_operand(&self, expr: &Expr) -> bool {
        if !self.literal_settle_scope {
            return false;
        }
        match &expr.kind {
            ExprKind::Call { args, .. } => {
                let site = expr as *const Expr as usize;
                let ty = self.ty(expr);
                !(self.sema.type_casts.contains(&site) && args.len() == 1)
                    && !ty.is_unknown()
                    && !ty.is_fixed_array()
                    && !is_view_like(&ty)
                    && (self.can_split_type(&ty)
                        || self.owns_drop(&ty)
                        || self.maybe_owns(&ty))
            }
            ExprKind::Unsafe(inner) => self.literal_effect_operand(inner),
            _ => false,
        }
    }

    /// True when lowering `expr` in an eager context may emit statements of
    /// its own: an update, a template with an effectful part, a construct
    /// whose operands the order rule pins, or a call argument that is an owned
    /// call result or that has no C value form (both are bound by a statement).
    /// A lambda body is not examined.
    /// True when lowering `expr` as a scalar child emits a statement for a
    /// nested effect form (its materialization into a temporary).
    fn settle_would_emit(&self, expr: &Expr) -> bool {
        if !self.can_split_type(&self.ty(expr)) {
            return false;
        }
        match &expr.kind {
            ExprKind::Call { .. } => true,
            ExprKind::Unary { op, operand } if !op.is_update() => self.settle_would_emit(operand),
            ExprKind::Binary { op, left, right }
                if !matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) =>
            {
                self.settle_would_emit(left) || self.settle_would_emit(right)
            }
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.settle_would_emit(value)
            }
            ExprKind::Index { base, index } => {
                self.settle_would_emit(base) || self.settle_would_emit(index)
            }
            ExprKind::Conditional { condition, .. } => self.settle_would_emit(condition),
            _ => false,
        }
    }

    pub(super) fn may_emit_statements(&self, expr: &Expr) -> bool {
        let operands = |exprs: Vec<&Expr>| -> bool {
            let pairs: Vec<(&Expr, Option<Mode>)> = exprs.into_iter().map(|expr| (expr, None)).collect();
            self.operand_pins(&pairs).into_iter().any(|pin| pin)
        };
        let owned_call = |arg: &Expr| {
            matches!(arg.kind, ExprKind::Call { .. }) && {
                let ty = self.ty(arg);
                !self.sema.table.duplicable(&ty) && !is_view(&ty)
            }
        };
        let local = match &expr.kind {
            ExprKind::Unary { op, .. } if op.is_update() => true,
            ExprKind::Unary { op, operand } if !op.is_update() => self.settle_would_emit(operand),
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.settle_would_emit(value)
            }
            ExprKind::Template(pieces) => pieces.iter().any(|piece| match piece {
                TemplatePiece::Placeholder(inner) => {
                    self.classify_operand(inner, &ConstructWrites::of(&[])) == OperandClass::Effect
                }
                TemplatePiece::Literal(_) => false,
            }),
            ExprKind::Call { callee, args, .. } => {
                let receiver_binds = match &callee.kind {
                    ExprKind::Member { base, .. } => {
                        owned_call(base) || self.argument_needs_statement_position(base)
                    }
                    _ => false,
                };
                // The callable value or dot receiver is position zero of the
                // call's order pins, exactly as the call lowering decides.
                let has_callable = !self.is_dot_call(callee)
                    && !matches!(callee.kind, ExprKind::Name(_) | ExprKind::Qualified(_));
                let (receiver_pin, argument_pins) =
                    self.call_operand_pins(callee, args, has_callable, None);
                receiver_binds
                    || args.iter().any(|arg| {
                        owned_call(&arg.value)
                            || self.argument_needs_statement_position(&arg.value)
                            || self.settle_would_emit(&arg.value)
                    })
                    || receiver_pin
                    || argument_pins.into_iter().any(|pin| pin)
            }
            ExprKind::IntrinsicCall { args, .. } => {
                let exprs: Vec<&Expr> = args
                    .iter()
                    .filter_map(|arg| match arg {
                        IntrinsicArg::Expr(inner) => Some(inner),
                        IntrinsicArg::Type(_) => None,
                    })
                    .collect();
                exprs
                    .iter()
                    .any(|arg| owned_call(arg) || self.argument_needs_statement_position(arg))
                    || operands(exprs)
            }
            ExprKind::Binary { op, left, right }
                if !matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) =>
            {
                operands(vec![left, right])
                    || self.settle_would_emit(left)
                    || self.settle_would_emit(right)
            }
            // An element of a fixed-array literal reads a temporary the
            // literal's element stores fill first.
            ExprKind::Index { base, .. } | ExprKind::Member { base, .. }
                if matches!(base.kind, ExprKind::ArrayLiteral { .. }) && self.ty(base).is_fixed_array() =>
            {
                true
            }
            ExprKind::Index { base, index } => {
                operands(vec![base, index])
                    || self.settle_would_emit(base)
                    || self.settle_would_emit(index)
            }
            // A field holding a fixed array is never pinned (it keeps its
            // element-wise store), so only the other fields' pins count.
            ExprKind::StructLiteral { fields, .. } => {
                let pairs: Vec<(&Expr, Option<Mode>)> =
                    fields.iter().map(|field| (&field.value, None)).collect();
                self.operand_pins(&pairs)
                    .into_iter()
                    .zip(fields)
                    .any(|(pin, field)| pin && !self.ty(&field.value).is_fixed_array())
            }
            // A fixed-array literal follows its own leaf rule; a view-array
            // literal follows the ordinary operand rule.
            ExprKind::ArrayLiteral { elements, fill } => {
                if self.ty(expr).is_fixed_array() {
                    let leaves: Vec<&Expr> = elements.iter().chain(fill.as_deref()).collect();
                    self.literal_leaf_pins(&leaves, is_view_like(&self.ty(expr))).into_iter().any(|pin| pin)
                } else {
                    operands(elements.iter().chain(fill.as_deref()).collect())
                }
            }
            _ => false,
        };
        if local {
            return true;
        }
        let mut found = false;
        for_each_child(expr, |child| {
            found = found || self.may_emit_statements(child);
        });
        found
    }

    /// The class of one call argument passed in `mode`.
    fn classify_argument(&self, expr: &Expr, mode: Option<Mode>, writes: &ConstructWrites) -> OperandClass {
        let class = self.classify_operand(expr, writes);
        let transfers = matches!(mode, Some(Mode::Take | Mode::Borrow))
            && names_storage(expr)
            && !self.sema.table.duplicable(&self.ty(expr));
        if transfers {
            OperandClass::Effect
        } else {
            class
        }
    }

    /// The class of one operand expression within its construct.
    pub(super) fn classify_operand(&self, expr: &Expr, writes: &ConstructWrites) -> OperandClass {
        use OperandClass::*;
        match &expr.kind {
            ExprKind::Int(_, _)
            | ExprKind::Float(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Null => Stable,
            ExprKind::Name(name) => self.classify_name(expr, name, writes),
            ExprKind::Qualified(_) => {
                // `regs.a` through an overlay pointer (a local, a parameter,
                // or a module `const raw` register base) is spelled as a path:
                // a step that reaches an overlay struct is a volatile access,
                // done in order. A path through any other `raw` pointer reads
                // storage a call can change, so even a `const` base is a read.
                let (overlay, through_raw) = self.path_steps(expr);
                if overlay {
                    OperandClass::Effect
                } else {
                    match self.classify_global_read(expr) {
                        OperandClass::Stable if through_raw => OperandClass::Read,
                        class => class,
                    }
                }
            }
            ExprKind::Member { base, name } => {
                let base_ty = self.ty(base);
                if name == "len" && base_ty.is_fixed_array() {
                    return self.classify_operand(base, writes).join(Stable);
                }
                if self.reaches_overlay(&base_ty) {
                    return Effect;
                }
                self.classify_operand(base, writes).join(Read)
            }
            ExprKind::Index { base, index } => {
                let parts = self
                    .classify_operand(base, writes)
                    .join(self.classify_operand(index, writes));
                let constant_in_range = match (&index.kind, &self.ty(base).kind) {
                    (ExprKind::Int(value, _), TyKind::Array { extents, .. }) => extents
                        .first()
                        .copied()
                        .flatten()
                        .is_some_and(|extent| (*value as u128) < extent as u128),
                    _ => false,
                };
                parts.join(if constant_in_range { Read } else { Trap })
            }
            ExprKind::Unary { op, operand } => match op {
                _ if op.is_update() => Effect,
                UnaryOp::Not | UnaryOp::BitNot | UnaryOp::Neg => self.classify_operand(operand, writes),
                UnaryOp::AddressOf | UnaryOp::Deref => self.classify_operand(operand, writes).join(Read),
                _ => Read,
            },
            ExprKind::Binary { op, left, right } => {
                let parts = self
                    .classify_operand(left, writes)
                    .join(self.classify_operand(right, writes));
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) && !self.safe_divisor(right) {
                    parts.join(Trap)
                } else {
                    parts
                }
            }
            ExprKind::Call { args, .. } => {
                let site = expr as *const Expr as usize;
                if self.sema.type_casts.contains(&site) && args.len() == 1 {
                    return self.classify_conversion(expr, &args[0].value, writes);
                }
                Effect
            }
            ExprKind::IntrinsicCall { name, args } => match name.as_str() {
                "sizeof" | "offsetof" | "embed" => Stable,
                "len" => match args.first() {
                    Some(IntrinsicArg::Expr(inner)) => self.classify_operand(inner, writes),
                    _ => Stable,
                },
                _ => Effect,
            },
            ExprKind::Assign { .. } | ExprKind::Template(_) => Effect,
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => self
                .classify_operand(condition, writes)
                .join(self.classify_operand(then_value, writes))
                .join(self.classify_operand(else_value, writes)),
            ExprKind::Cast { value, .. } => self.classify_conversion(expr, value, writes),
            ExprKind::RawCast { value, .. } => self.classify_operand(value, writes).join(Read),
            ExprKind::StructLiteral { fields, .. } => fields
                .iter()
                .fold(Stable, |class, field| class.join(self.classify_operand(&field.value, writes))),
            ExprKind::ArrayLiteral { elements, fill } => {
                let class = elements
                    .iter()
                    .fold(Stable, |class, element| class.join(self.classify_operand(element, writes)));
                match fill {
                    Some(fill) => class.join(self.classify_operand(fill, writes)),
                    None => class,
                }
            }
            ExprKind::Lambda { captures, .. } => {
                if captures.iter().any(|capture| capture.mode == Mode::Borrow) {
                    Effect
                } else {
                    Read
                }
            }
            ExprKind::Unsafe(inner) => self.classify_operand(inner, writes),
            ExprKind::Error => Read,
        }
    }

    /// The class of a bare name: a stable scalar local or parameter, a
    /// constant or function, or a global read.
    fn classify_name(&self, expr: &Expr, name: &str, writes: &ConstructWrites) -> OperandClass {
        let Some(id) = self.lookup(name) else {
            return self.classify_global_read(expr);
        };
        let binding = &self.bindings[id];
        let scalar = matches!(binding.ty.kind, TyKind::Scalar(_) | TyKind::Enum(_));
        let by_value = matches!(binding.kind, BindingKind::Local | BindingKind::Param)
            && binding.base.is_none();
        if scalar && by_value && !self.address_taken.contains(name) && !writes.contains(name) {
            OperandClass::Stable
        } else {
            OperandClass::Read
        }
    }

    /// The class of a name or qualified name that is not a local: a folded
    /// constant, an enum member, or a function is stable; a volatile global is
    /// an effect; any other global is a read.
    fn classify_global_read(&self, expr: &Expr) -> OperandClass {
        match self.place_target(expr) {
            Some(PlaceTarget::Global(id, _)) => match self.program.globals.get(&id) {
                Some(global) if global.is_const => OperandClass::Stable,
                Some(global) if global.volatile => OperandClass::Effect,
                _ => OperandClass::Read,
            },
            Some(PlaceTarget::Local(..)) => OperandClass::Read,
            None => {
                let ty = self.ty(expr);
                if matches!(ty.kind, TyKind::Enum(_) | TyKind::Func(_)) {
                    OperandClass::Stable
                } else {
                    OperandClass::Read
                }
            }
        }
    }

    /// The class of a conversion: a float-to-integer conversion can trap;
    /// every other conversion takes its operand's class.
    fn classify_conversion(&self, expr: &Expr, value: &Expr, writes: &ConstructWrites) -> OperandClass {
        let class = self.classify_operand(value, writes);
        let target = self.ty(expr);
        let source = self.ty(value);
        if target.is_integer() && source.is_numeric() && !source.is_integer() {
            class.join(OperandClass::Trap)
        } else {
            class
        }
    }

    /// True when a divisor is a constant that cannot fault: not `0`, and not
    /// `-1` (which overflows a signed minimum).
    fn safe_divisor(&self, divisor: &Expr) -> bool {
        match &divisor.kind {
            ExprKind::Int(value, _) => *value != 0,
            ExprKind::Unary {
                op: UnaryOp::Neg,
                operand,
            } => matches!(operand.kind, ExprKind::Int(value, _) if value != 0 && value != 1),
            ExprKind::Unsafe(inner) => self.safe_divisor(inner),
            _ => false,
        }
    }

    /// What a path read (`x.f.g`, resolved to its binding and projections)
    /// steps through: an overlay struct, whose fields may be volatile
    /// registers, and a `raw` pointer, whose pointee any call can change.
    /// The answer is `(reaches_overlay, through_raw)`.
    fn path_steps(&self, expr: &Expr) -> (bool, bool) {
        let (mut ty, projections) = match self.place_target(expr) {
            Some(PlaceTarget::Local(id, projections)) => (self.bindings[id].ty.clone(), projections),
            Some(PlaceTarget::Global(id, projections)) => match self.program.globals.get(&id) {
                Some(global) => (global.ty.clone(), projections),
                None => return (false, false),
            },
            None => return (false, false),
        };
        let mut through_raw = false;
        for projection in &projections {
            if self.reaches_overlay(&ty) {
                return (true, true);
            }
            let base = match &ty.kind {
                TyKind::Raw(inner) => {
                    through_raw = true;
                    (**inner).clone()
                }
                _ => ty.clone(),
            };
            ty = match projection {
                crate::ir::Projection::Field(field) => match self.sema.table.instance_field(&base, field) {
                    Some(next) => next,
                    None => return (false, through_raw),
                },
                crate::ir::Projection::Element(_) | crate::ir::Projection::ElementTemp(_) => {
                    base.iterated_element()
                }
            };
        }
        (false, through_raw)
    }

    /// True when a member read goes through an overlay struct, whose fields
    /// may be volatile hardware registers that every read can change.
    fn reaches_overlay(&self, base: &Ty) -> bool {
        match &base.kind {
            TyKind::Struct(name, _) => self.sema.table.is_overlay(name),
            TyKind::Raw(inner) => self.reaches_overlay(inner),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::OperandClass::*;
    use super::{pin_positions, OperandClass};

    #[test]
    fn join_prefers_an_effect_then_a_trap_and_is_stable_only_when_both_parts_are() {
        assert_eq!(Effect.join(Stable), Effect);
        assert_eq!(Trap.join(Effect), Effect);
        assert_eq!(Read.join(Trap), Trap);
        assert_eq!(Stable.join(Read), Read);
        assert_eq!(Stable.join(Stable), Stable);
    }

    #[test]
    fn pins_an_effect_before_any_later_operand_that_is_not_stable() {
        assert_eq!(pin_positions(&[Effect, Effect]), vec![true, false]);
        assert_eq!(pin_positions(&[Effect, Read]), vec![true, false]);
        assert_eq!(pin_positions(&[Effect, Trap]), vec![true, false]);
        assert_eq!(pin_positions(&[Effect, Stable]), vec![false, false]);
    }

    #[test]
    fn pins_a_read_or_trap_before_a_later_effect() {
        assert_eq!(pin_positions(&[Read, Effect]), vec![true, false]);
        assert_eq!(pin_positions(&[Trap, Effect]), vec![true, false]);
        assert_eq!(pin_positions(&[Stable, Effect]), vec![false, false]);
    }

    #[test]
    fn never_pins_reads_and_traps_among_themselves_or_the_last_operand() {
        assert_eq!(pin_positions(&[Read, Trap, Read]), vec![false, false, false]);
        assert_eq!(pin_positions(&[Effect]), vec![false]);
        assert_eq!(pin_positions(&[] as &[OperandClass]), Vec::<bool>::new());
    }

    #[test]
    fn looks_past_a_stable_operand_to_a_later_effect() {
        assert_eq!(pin_positions(&[Read, Stable, Effect]), vec![true, false, false]);
        assert_eq!(
            pin_positions(&[Effect, Stable, Stable, Read]),
            vec![true, false, false, false]
        );
    }
}
