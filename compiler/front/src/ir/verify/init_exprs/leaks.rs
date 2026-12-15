//! The shapes of the known leak of issue #108 the initializer check
//! exempts: a fresh struct one field of which a view binding keeps without
//! the struct being released.

use super::{strip_unsafe, Binding, Fate};
use crate::ast::{Expr, ExprKind};

impl Binding<'_> {
    /// The fresh struct a retained field read takes its value from, when
    /// the plan keeps that struct for the binding without releasing it: the
    /// known leak of issue #108. The read is a field chain over a fresh call
    /// or over a conditional of fresh calls, and a view of the binding keeps
    /// what it reads.
    pub(super) fn unreleased_root<'e>(&self, expr: &'e Expr, fate: Fate) -> Option<&'e Expr> {
        if fate != Fate::Retained || !matches!(strip_unsafe(expr).kind, ExprKind::Member { .. }) {
            return None;
        }
        self.fresh_root(expr)
    }

    /// The root of a field chain when it is a fresh call or a conditional
    /// whose arms are field chains over fresh roots.
    pub(super) fn fresh_root<'e>(&self, expr: &'e Expr) -> Option<&'e Expr> {
        let expr = strip_unsafe(expr);
        match &expr.kind {
            ExprKind::Member { base, .. } => {
                let base = strip_unsafe(base);
                match &base.kind {
                    ExprKind::Member { .. } => self.fresh_root(base),
                    _ if self.is_fresh_call(base) => Some(base),
                    ExprKind::Conditional { then_value, else_value, .. }
                        if self.fresh_arm(then_value) && self.fresh_arm(else_value) =>
                    {
                        Some(base)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// True when a conditional's arm is a fresh call or a field chain over
    /// a fresh root.
    fn fresh_arm(&self, arm: &Expr) -> bool {
        self.is_fresh_call(arm) || (matches!(strip_unsafe(arm).kind, ExprKind::Member { .. }) && self.fresh_root(arm).is_some())
    }
}
