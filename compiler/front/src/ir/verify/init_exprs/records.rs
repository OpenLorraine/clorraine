//! An initializer plan's per-expression records checked against the
//! binding's own expression and the checker's types.
//!
//! The emitter writes a module initializer from the binding's expression and
//! takes every ownership decision at an expression from the plan's record of
//! that expression, found by its number in source pre-order. Each record
//! must agree with what the expression is:
//!
//! - an expression has a release recipe exactly when its type owns storage,
//!   and the recipe is one of that type;
//! - a call record names a call expression of its own span;
//! - a pin whose copy holds an owned slot names a registered owned slot made
//!   for the pin at the pinned expression, and a pinned expression whose
//!   type owns storage holds one wherever the initializer registers owners
//!   (outside a binding that keeps view storage and outside an argument a
//!   `take` formal consumes);
//! - an operand the order rule leaves in place unpinned owns storage, where
//!   the initializer registers owners;
//! - a position a store empties belongs to an expression whose value owns
//!   storage;
//! - a save the plan releases is the old value of a store of a conditional
//!   whose value owns storage.

use std::collections::HashSet;

use super::super::recipes::{owns, same_type};
use super::super::{Invariant, Violation};
use super::strip_unsafe;
use crate::ast::{Expr, ExprKind};
use crate::ops::Mode;
use crate::ir::actions::{ActionPlan, InitializerPlan, SlotKind, SlotOrigin};
use crate::sema::SemaOutput;
use crate::types::{Ty, TyKind};

/// Checks the records of the initializer of binding `global` of `module`,
/// whose expression is `value`.
pub(super) fn check(sema: &SemaOutput, plan: &ActionPlan, module: &str, global: &str, value: &Expr) -> Result<(), Violation> {
    let Some(init) = plan.initializers().iter().find(|init| init.module == module && init.global == global) else {
        return Ok(());
    };
    let mut nodes = Vec::new();
    preorder(value, &mut nodes);
    let records = Records {
        sema,
        plan,
        init,
        nodes: &nodes,
        taken: taken_arguments(sema, init, value),
        retains: sema.table.global(module, global).is_some_and(|ty| !ty.is_unknown() && sema.table.stores_view_storage(ty)),
        function: format!("{module}::{global}"),
    };
    records.releases()?;
    records.calls()?;
    records.pins()?;
    records.emptyings()?;
    records.saves()
}

/// One initializer's records and what they are checked against.
struct Records<'r> {
    sema: &'r SemaOutput,
    plan: &'r ActionPlan,
    init: &'r InitializerPlan,
    /// The binding's expressions in source pre-order.
    nodes: &'r [&'r Expr],
    /// The expressions inside an argument a `take` formal consumes, by
    /// number.
    taken: HashSet<u32>,
    /// True when the binding keeps the storage its value points into.
    retains: bool,
    function: String,
}

impl Records<'_> {
    fn violation(&self, invariant: Invariant, occurrence: u32) -> Violation {
        Violation {
            invariant,
            function: self.function.clone(),
            position: format!("initializer {occurrence} slot 0"),
        }
    }

    fn ty(&self, expr: &Expr) -> Ty {
        self.sema.expr_types.get(&(expr as *const Expr as usize)).cloned().unwrap_or_else(Ty::unknown)
    }

    /// True when the value of the expression numbered `occurrence` owns
    /// storage; `None` when the binding has no such expression.
    fn owning(&self, occurrence: u32) -> Option<bool> {
        let ty = self.ty(self.nodes.get(occurrence as usize)?);
        Some(!ty.is_unknown() && !crate::types::contains_param(&ty) && owns(&self.sema.table, &ty))
    }

    /// True when the initializer registers no owner at the expression
    /// numbered `occurrence`.
    fn registers_nothing(&self, occurrence: u32) -> bool {
        self.retains || self.taken.contains(&occurrence)
    }

    fn releases(&self) -> Result<(), Violation> {
        for (number, expr) in self.nodes.iter().enumerate() {
            let occurrence = number as u32;
            let owning = self.owning(occurrence).unwrap_or(false);
            match self.init.release_at(occurrence) {
                Some(id) => {
                    let ty = self.ty(expr);
                    let same = self.plan.recipes().get(id.index() as usize).is_some_and(|recipe| same_type(&recipe.ty, &ty));
                    if !owning {
                        return Err(self.violation(Invariant::DoubleRelease, occurrence));
                    }
                    if !same {
                        return Err(self.violation(Invariant::MissingDrop, occurrence));
                    }
                }
                None if owning => return Err(self.violation(Invariant::MissingDrop, occurrence)),
                None => {}
            }
        }
        Ok(())
    }

    fn calls(&self) -> Result<(), Violation> {
        for call in self.init.calls() {
            let named = self
                .nodes
                .get(call.occurrence as usize)
                .is_some_and(|expr| matches!(expr.kind, ExprKind::Call { .. }) && expr.span == call.span);
            if !named {
                return Err(self.violation(Invariant::InvalidCleanupContinuation, call.occurrence));
            }
        }
        Ok(())
    }

    fn pins(&self) -> Result<(), Violation> {
        for pin in self.init.pins() {
            let Some(occurrence) = pin.occurrence else {
                continue;
            };
            let Some(owning) = self.owning(occurrence) else {
                return Err(self.violation(Invariant::InvalidCleanupContinuation, occurrence));
            };
            match &pin.slot {
                Some(id) => {
                    // The copy's owner is released only through an owned slot
                    // the initializer took over.
                    let slot = self.init.slots().iter().find(|slot| slot.id == *id && slot.kind == SlotKind::Owned);
                    if slot.is_none() || !self.init.registered().contains(id) {
                        return Err(self.violation(Invariant::MissingDrop, occurrence));
                    }
                    if id.occurrence != occurrence || slot.is_some_and(|slot| slot.origin != SlotOrigin::Pin) {
                        return Err(self.violation(Invariant::InvalidCleanupContinuation, occurrence));
                    }
                }
                None if owning && !self.registers_nothing(occurrence) => {
                    return Err(self.violation(Invariant::MissingDrop, occurrence));
                }
                None => {}
            }
        }
        for occurrence in self.init.unpinned().iter().flatten() {
            match self.owning(*occurrence) {
                Some(true) if !self.registers_nothing(*occurrence) => {}
                Some(true) => return Err(self.violation(Invariant::InvalidCleanupContinuation, *occurrence)),
                _ => return Err(self.violation(Invariant::DoubleRelease, *occurrence)),
            }
        }
        Ok(())
    }

    fn emptyings(&self) -> Result<(), Violation> {
        for emptying in self.init.emptyings() {
            let Some(occurrence) = emptying.occurrence else {
                continue;
            };
            if self.owning(occurrence) != Some(true) {
                return Err(self.violation(Invariant::LiveOverwrite, occurrence));
            }
        }
        Ok(())
    }

    fn saves(&self) -> Result<(), Violation> {
        for save in self.init.saves().iter().filter(|save| save.released) {
            let Some(occurrence) = save.occurrence else {
                continue;
            };
            let conditional = self
                .nodes
                .get(occurrence as usize)
                .is_some_and(|expr| matches!(strip_unsafe(expr).kind, ExprKind::Conditional { .. }));
            if !conditional || self.owning(occurrence) != Some(true) {
                return Err(self.violation(Invariant::DoubleRelease, occurrence));
            }
        }
        Ok(())
    }
}

/// The expressions of an initializer in source pre-order, the numbering the
/// plan's records use.
fn preorder<'e>(expr: &'e Expr, nodes: &mut Vec<&'e Expr>) {
    nodes.push(expr);
    crate::own::for_each_child(expr, |child| preorder(child, nodes));
}

/// The numbers of the expressions inside an argument the plan's calls pass
/// to a `take` formal, unless an owned `String` widens to a text view there
/// and the caller keeps it.
fn taken_arguments(sema: &SemaOutput, init: &InitializerPlan, value: &Expr) -> HashSet<u32> {
    let mut formals = Vec::new();
    for call in init.calls() {
        for (index, (argument, mode)) in call.arguments.iter().zip(&call.modes).enumerate() {
            if let (Some(span), Mode::Take) = (argument, mode) {
                formals.push((*span, call.formals.get(index).cloned()));
            }
        }
    }
    let ty = |expr: &Expr| sema.expr_types.get(&(expr as *const Expr as usize)).cloned().unwrap_or_else(Ty::unknown);
    let widens = |arg: &Ty, formal: &Option<Ty>| {
        matches!(&arg.kind, TyKind::Handle(name) if name == "String")
            && formal.as_ref().is_some_and(|formal| matches!(formal.kind, TyKind::Str | TyKind::StaticStr))
    };
    let mut nodes = Vec::new();
    preorder(value, &mut nodes);
    let mut taken = HashSet::new();
    for (number, expr) in nodes.iter().enumerate() {
        let consumed = formals.iter().any(|(span, formal)| *span == expr.span && !widens(&ty(expr), formal));
        if consumed {
            let mut inside = Vec::new();
            preorder(expr, &mut inside);
            taken.extend((number..number + inside.len()).map(|at| at as u32));
        }
    }
    taken
}
