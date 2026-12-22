//! The lowered value an initializer walk evaluates, and the predicates that
//! read it without evaluating anything.

use std::collections::BTreeSet;

use super::super::SlotOrigin;
use crate::ast::{Expr, ExprKind};
use crate::ops::{BinaryOp, Mode, UnaryOp};
use crate::own::{pin_positions, OperandClass};
use crate::span::Span;
use crate::types::{Ty, TyKind};

/// Where a value comes from in the initializer's source.
#[derive(Clone, Copy, Debug)]
pub(super) struct At {
    pub(super) occurrence: u32,
    pub(super) span: Span,
}

/// One node of a lowered initializer value.
#[derive(Clone, Debug)]
pub(super) struct V {
    pub(super) kind: K,
    pub(super) ty: Ty,
    pub(super) at: Option<At>,
    /// The slot of the fresh value this node makes, when it has one.
    pub(super) slot: Option<usize>,
    /// True when this value's owner moves into a consuming context: a
    /// `take` argument, a field or element of a consumed aggregate, or the
    /// chosen arm of a consumed conditional.
    pub(super) moved: bool,
    /// The node's identity, shared by its walked copies.
    pub(super) id: usize,
}

/// The shape of a lowered value.
#[derive(Clone, Debug)]
pub(super) enum K {
    /// A slot of the init function.
    Local(usize),
    /// A call: the callable value when the call goes through one, the
    /// arguments (a dot receiver first), and the callee's formal modes and
    /// types when they resolve.
    Call {
        callable: Option<Box<V>>,
        args: Vec<V>,
        modes: Option<Vec<Mode>>,
        formals: Option<Vec<Ty>>,
    },
    Intrinsic {
        name: String,
        args: Vec<V>,
    },
    /// A template; `None` pieces are literal text.
    Template(Vec<Option<V>>),
    Lit {
        name: String,
        fields: Vec<(String, V)>,
    },
    Arr {
        elements: Vec<V>,
        fill: Option<Box<V>>,
    },
    Cond {
        condition: Box<V>,
        then_value: Box<V>,
        else_value: Box<V>,
    },
    Member {
        base: Box<V>,
        name: String,
    },
    Index {
        base: Box<V>,
        index: Box<V>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<V>,
    },
    Binary {
        op: BinaryOp,
        left: Box<V>,
        right: Box<V>,
    },
    Cast {
        inner: Box<V>,
    },
    /// A scalar literal; the integer when it is one.
    Scalar(Option<i128>),
    Str,
    Null,
    /// A function, enum member or lambda value.
    Path,
    /// A module binding read, with its order class.
    Global(OperandClass),
    /// Anything the initializer cannot spell.
    Aggregate,
}

/// One slot of the init function.
#[derive(Clone, Debug)]
pub(super) struct Local {
    /// The slot of the owner it holds, when it holds one.
    pub(super) slot: Option<usize>,
    /// True once the initializer releases it.
    pub(super) registered: bool,
    /// True when it holds a call result.
    pub(super) call: bool,
    /// True when it holds a struct literal built field by field.
    pub(super) literal: bool,
    pub(super) ty: Ty,
    pub(super) at: Option<At>,
}

/// Which part of a view destination's literal the binding stores.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Select {
    /// Everything stays reachable through the destination.
    Whole,
    /// One constant position, outermost step first.
    Path(Vec<Step>),
    /// Nothing below this position is stored.
    Unselected,
}

/// One constant projection step.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Step {
    Field(String),
    Index(usize),
}

impl Select {
    pub(super) fn field(&self, name: &str) -> Select {
        match self {
            Select::Path(steps) => match steps.split_first() {
                Some((Step::Field(field), rest)) if field == name => Select::rest(rest),
                _ => Select::Unselected,
            },
            other => other.clone(),
        }
    }

    pub(super) fn index(&self, index: usize) -> Select {
        match self {
            Select::Path(steps) => match steps.split_first() {
                Some((Step::Index(position), rest)) if *position == index => Select::rest(rest),
                _ => Select::Unselected,
            },
            other => other.clone(),
        }
    }

    pub(super) fn fill(&self, prefix: usize) -> Select {
        match self {
            Select::Path(steps) => match steps.first() {
                None => Select::Whole,
                Some(Step::Index(position)) if *position >= prefix => Select::Whole,
                _ => Select::Unselected,
            },
            other => other.clone(),
        }
    }

    pub(super) fn rest(steps: &[Step]) -> Select {
        if steps.is_empty() {
            Select::Whole
        } else {
            Select::Path(steps.to_vec())
        }
    }
}

/// The role a value plays for its consumer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    /// The binding's own value, an operand, a condition.
    Value,
    /// A call argument or dot receiver; `taken` when the callee receives it.
    Pin { taken: bool },
    /// The base of a member or element read.
    Residual,
    /// A field or element moved into an aggregate the initializer keeps.
    Field,
    /// A field or element moved into an aggregate that is itself consumed.
    MovedField,
    /// A template placeholder.
    Placeholder,
}

impl Role {
    pub(super) fn origin(self) -> SlotOrigin {
        match self {
            Role::Pin { .. } => SlotOrigin::Pin,
            Role::Residual => SlotOrigin::Residual,
            _ => SlotOrigin::Binding,
        }
    }

    /// True when the value itself moves into a consuming context.
    pub(super) fn is_moved(self) -> bool {
        match self {
            Role::Pin { taken } => taken,
            Role::MovedField => true,
            _ => false,
        }
    }

    /// The role of an owned part of a value with this role.
    pub(super) fn part(self, owned: bool) -> Role {
        if self.is_moved() && owned {
            Role::MovedField
        } else {
            Role::Field
        }
    }
}

/// The name of a view intrinsic a call spells, when it spells one.
pub(super) fn intrinsic_name(callee: &Expr) -> Option<String> {
    let name = match &callee.kind {
        ExprKind::Name(name) => name.clone(),
        ExprKind::Qualified(path) => path.segments.last()?.clone(),
        ExprKind::Member { name, .. } => name.clone(),
        _ => return None,
    };
    matches!(name.as_str(), "len" | "rawSlice" | "rawStr" | "slice").then_some(name)
}

/// The constant projection steps from a literal root to the stored value.
pub(super) fn view_select(value: &V) -> Select {
    let mut steps = Vec::new();
    let mut cursor = value;
    loop {
        match &cursor.kind {
            K::Member { base, name } => {
                steps.push(Step::Field(name.clone()));
                cursor = base;
            }
            K::Index { base, index } => {
                let K::Scalar(Some(position)) = index.kind else {
                    return Select::Whole;
                };
                let Ok(position) = usize::try_from(position) else {
                    return Select::Whole;
                };
                steps.push(Step::Index(position));
                cursor = base;
            }
            _ => break,
        }
    }
    if !matches!(cursor.kind, K::Lit { .. }) || steps.is_empty() {
        return Select::Whole;
    }
    steps.reverse();
    Select::Path(steps)
}

/// Replaces the root of a projection chain.
pub(super) fn rebind_root(value: &V, root: V) -> V {
    match &value.kind {
        K::Member { base, name } => V {
            kind: K::Member { base: Box::new(rebind_root(base, root)), name: name.clone() },
            ..value.clone()
        },
        K::Index { base, index } => V {
            kind: K::Index { base: Box::new(rebind_root(base, root)), index: index.clone() },
            ..value.clone()
        },
        _ => root,
    }
}

/// True when a value can be rendered where it is used.
pub(super) fn pure(value: &V) -> bool {
    match &value.kind {
        K::Call { .. } | K::Intrinsic { .. } | K::Template(_) => false,
        K::Unary { op, operand } => !op.is_update() && pure(operand),
        K::Binary { left, right, .. } => pure(left) && pure(right),
        K::Cast { inner } => pure(inner),
        K::Cond {
            condition,
            then_value,
            else_value,
        } => pure(condition) && pure(then_value) && pure(else_value),
        K::Member { base, .. } => pure(base),
        K::Index { base, index } => pure(base) && pure(index),
        K::Lit { fields, .. } => fields.iter().all(|(_, field)| pure(field)),
        K::Arr { elements, fill } => elements.iter().chain(fill.as_deref()).all(pure),
        _ => true,
    }
}

pub(super) fn pinned(earlier: OperandClass, later: &[OperandClass]) -> bool {
    let mut classes = Vec::with_capacity(later.len() + 1);
    classes.push(earlier);
    classes.extend_from_slice(later);
    pin_positions(&classes)[0]
}

pub(super) fn moves_pointee(value: &V) -> bool {
    match &value.kind {
        K::Unary { op: UnaryOp::Deref, .. } => true,
        K::Member { base, .. } | K::Index { base, .. } => moves_pointee(base),
        _ => false,
    }
}

pub(super) fn reads_stable_storage(value: &V) -> bool {
    match &value.kind {
        K::Null | K::Local(_) | K::Global(_) => true,
        K::Member { base, .. } | K::Index { base, .. } => reads_stable_storage(base),
        K::Cond { then_value, else_value, .. } => reads_stable_storage(then_value) && reads_stable_storage(else_value),
        _ => false,
    }
}

pub(super) fn index_in_range(base: &V, index: &V) -> bool {
    match (&index.kind, &base.ty.kind) {
        (K::Scalar(Some(position)), TyKind::Array { extents, .. }) => extents
            .first()
            .copied()
            .flatten()
            .is_some_and(|extent| u128::try_from(*position).is_ok_and(|at| at < extent as u128)),
        _ => false,
    }
}

pub(super) fn safe_divisor(divisor: &V) -> bool {
    match &divisor.kind {
        K::Scalar(Some(value)) => *value != 0 && *value != -1,
        K::Unary { op: UnaryOp::Neg, operand } => matches!(operand.kind, K::Scalar(Some(value)) if value != 0 && value != 1),
        _ => false,
    }
}

pub(super) fn float_to_integer(target: &Ty, source: &Ty) -> bool {
    target.is_integer() && source.is_numeric() && !source.is_integer()
}

/// True when evaluating a value eagerly writes a runtime check statement.
pub(super) fn emits_check(value: &V) -> bool {
    match &value.kind {
        K::Index { base, index } => !index_in_range(base, index) || emits_check(base) || emits_check(index),
        K::Binary {
            op: BinaryOp::LogicalAnd | BinaryOp::LogicalOr,
            left,
            ..
        } => emits_check(left),
        K::Binary { op, left, right } => {
            (matches!(op, BinaryOp::Div | BinaryOp::Rem) && !safe_divisor(right)) || emits_check(left) || emits_check(right)
        }
        K::Cast { inner } => float_to_integer(&value.ty, &inner.ty) || emits_check(inner),
        K::Intrinsic { name, args } => name == "slice" || args.iter().any(emits_check),
        K::Cond { condition, .. } => emits_check(condition),
        K::Call { callable, args, .. } => callable.as_deref().into_iter().chain(args).any(emits_check),
        K::Member { base, .. } => emits_check(base),
        K::Unary { operand, .. } => emits_check(operand),
        K::Lit { fields, .. } => fields.iter().any(|(_, field)| emits_check(field)),
        K::Arr { elements, fill } => elements.iter().chain(fill.as_deref()).any(emits_check),
        K::Template(pieces) => pieces.iter().flatten().any(emits_check),
        _ => false,
    }
}

pub(super) fn is_fixed_literal(value: &V) -> bool {
    matches!(value.kind, K::Arr { .. }) && value.ty.is_fixed_array()
}

pub(super) fn fixed_leaves<'v>(value: &'v V, leaves: &mut Vec<&'v V>) {
    let K::Arr { elements, fill } = &value.kind else {
        return;
    };
    for part in elements.iter().chain(fill.as_deref()) {
        if is_fixed_literal(part) {
            fixed_leaves(part, leaves);
        } else {
            leaves.push(part);
        }
    }
}

/// True when a module array fill binds part of an element before the
/// element stores.
pub(super) fn fill_binds(value: &V) -> bool {
    match &value.kind {
        K::Call { .. } | K::Cond { .. } => true,
        K::Index { base, index } => fill_binds(base) || !pure(index),
        K::Member { base, .. } => fill_binds(base),
        K::Arr { elements, fill } => elements.iter().chain(fill.as_deref()).any(fill_binds),
        _ => false,
    }
}

/// Records the array literals a module array fill prepares element by
/// element.
pub(super) fn collect_fill_rows(value: &V, rows: &mut BTreeSet<usize>) {
    match &value.kind {
        K::Arr { elements, fill } => {
            rows.insert(value.id);
            for part in elements.iter().chain(fill.as_deref()) {
                collect_fill_rows(part, rows);
            }
        }
        K::Cond { then_value, else_value, .. } => {
            collect_fill_rows(then_value, rows);
            collect_fill_rows(else_value, rows);
        }
        K::Member { base, .. } | K::Index { base, .. } => collect_fill_rows(base, rows),
        K::Call { callable, args, .. } => {
            for part in callable.as_deref().into_iter().chain(args) {
                collect_fill_rows(part, rows);
            }
        }
        _ => {}
    }
}

/// True when a fixed-array value has an element-wise fill form.
pub(super) fn fills_element_wise(value: &V) -> bool {
    match &value.kind {
        K::Arr { .. } | K::Global(_) | K::Local(_) | K::Call { .. } => true,
        K::Member { base, .. } | K::Index { base, .. } => fills_element_wise(base),
        K::Cond { then_value, else_value, .. } => fills_element_wise(then_value) && fills_element_wise(else_value),
        _ => false,
    }
}
