//! The shapes of known leaks the initializer check exempts: a fresh struct
//! one field of which a view binding keeps without the struct being
//! released (issue #108), and every temporary of a binding whose declared
//! type stores a view, kept for the program (issue #109).

use super::{allow, strip_unsafe, Allow, Binding, Fate};
use crate::ast::{Expr, ExprKind};
use crate::types::TyKind;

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

    /// True when a conditional's arm is a fresh call, a field chain over a
    /// fresh root, or a conditional of such arms.
    fn fresh_arm(&self, arm: &Expr) -> bool {
        let arm = strip_unsafe(arm);
        match &arm.kind {
            ExprKind::Member { .. } => self.fresh_root(arm).is_some(),
            ExprKind::Conditional { then_value, else_value, .. } => self.fresh_arm(then_value) && self.fresh_arm(else_value),
            _ => self.is_fresh_call(arm),
        }
    }

    /// Visits the root a view binding's field read keeps through a struct
    /// conditional (#108): each fresh call an arm reaches, directly, through
    /// a field chain or through a nested conditional, may keep a retained
    /// slot; the conditions are lent.
    pub(super) fn keep_fresh_roots(&mut self, root: &Expr) {
        let root = strip_unsafe(root);
        match &root.kind {
            ExprKind::Conditional { condition, then_value, else_value } => {
                self.visit(condition, Fate::Lent);
                self.keep_fresh_roots(then_value);
                self.keep_fresh_roots(else_value);
            }
            ExprKind::Member { .. } => match self.fresh_root(root) {
                Some(inner) => self.keep_fresh_roots(inner),
                None => self.visit(root, Fate::Kept),
            },
            _ => self.visit(root, Fate::Kept),
        }
    }

    /// The fresh call at the root of a field chain an owning `take` formal
    /// consumes, when some link of the chain leaves other owned fields
    /// behind: the plan pins the taken value (or the conditional of the
    /// formal it is an arm of) in an adopted slot and leaves the struct
    /// unreleased, the known leak of issue #110 (`eatS(mkQ2().b, 1)`,
    /// `eatP(mkQ2().q.p)`).
    pub(super) fn taken_chain_root<'e>(&self, expr: &'e Expr) -> Option<&'e Expr> {
        let mut node = strip_unsafe(expr);
        let mut rest = false;
        while let ExprKind::Member { base, name } = &node.kind {
            rest |= self.leaves_rest(base, name);
            node = strip_unsafe(base);
        }
        (rest && self.is_fresh_call(node)).then_some(node)
    }

    /// True when reading field `name` of `base` leaves another field of the
    /// struct that owns, or one whose type is unknown.
    pub(super) fn leaves_rest(&self, base: &Expr, name: &str) -> bool {
        let base_ty = self.ty(base);
        let TyKind::Struct(record, _) = &base_ty.kind else {
            return true;
        };
        let fields = self.types.struct_fields(record).map(<[_]>::to_vec).unwrap_or_default();
        fields
            .iter()
            .any(|(field, _)| field != name && self.types.instance_field(&base_ty, field).is_none_or(|ty| self.owning(&ty)))
    }

    /// Visits `expr` with `fate`; inside the `take` argument at `taken`, a
    /// fresh value it lends is left unreleased with the pinned argument
    /// (#110).
    pub(super) fn visit_unreleased(&mut self, expr: &Expr, fate: Fate, taken: Option<u32>) {
        let outer = self.unreleased_in;
        self.unreleased_in = taken.or(outer);
        self.visit(expr, fate);
        self.unreleased_in = outer;
    }

    /// What may account for a fresh owner of `fate` besides one release:
    /// in a binding whose declared type stores a view, the plan keeps every
    /// temporary it lends for the program, the known leak of issue #109.
    pub(super) fn allow(&self, fate: Fate) -> Allow {
        if let (Fate::Lent, Some(at)) = (fate, self.unreleased_in) {
            return Allow::Unslotted(at);
        }
        if fate == Fate::Lent && self.keeps_all {
            Allow::Retained
        } else {
            allow(fate)
        }
    }
}
