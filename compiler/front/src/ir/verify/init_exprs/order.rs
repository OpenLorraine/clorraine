//! The evaluation order of an initializer's call arguments, checked against
//! the binding's own expression.
//!
//! A call's arguments are evaluated in source order (spec 04 §3). The C
//! translation evaluates the arguments it leaves inline in an unspecified
//! order, so an argument that reads a module-level binding a later argument
//! could change must have that read stored before the later argument runs.
//! The read is found here from the expression itself: a mutable module-level
//! binding read inline in an argument, while some later argument calls a
//! function, assigns or updates. It is stored when the plan pins it or an
//! expression around it inside the argument, or stores such an expression
//! at its own position for another reason than a pin (a condition evaluated
//! once ahead of its arms, a result kept in a local, a value kept in a slot;
//! a pin's slot alone, without its pin, stores nothing); a read inside a
//! nested call runs when that call does, at the argument's own position.
//!
//! The verifier's six invariants are fixed; an argument left to read a
//! binding after a later argument may have written it is reported as `read
//! after move`, the one that names a read of a value that is no longer the
//! one the source reads.

use std::collections::{HashMap, HashSet};

use super::super::{Invariant, Violation};
use crate::ast::{Expr, ExprKind, Item};
use crate::ir::actions::{ActionPlan, SlotOrigin};
use crate::load::{Loaded, Module};

/// Checks the argument order of the initializer of binding `global` of
/// `module`, whose expression is `value`.
pub(super) fn check(loaded: &Loaded, module: &Module, plan: &ActionPlan, global: &str, value: &Expr) -> Result<(), Violation> {
    let Some(init) = plan.initializers().iter().find(|init| init.module == module.name && init.global == global) else {
        return Ok(());
    };
    let mut nodes = Vec::new();
    let mut parents = HashMap::new();
    number(value, None, &mut nodes, &mut parents);
    let numbers: HashMap<usize, u32> = nodes.iter().enumerate().map(|(at, expr)| (*expr as *const Expr as usize, at as u32)).collect();
    let stored: HashSet<u32> = init
        .pins()
        .iter()
        .filter_map(|pin| pin.occurrence)
        .chain(init.slots().iter().filter(|slot| slot.origin != SlotOrigin::Pin).map(|slot| slot.id.occurrence))
        .chain(init.bound().iter().copied())
        .collect();
    for expr in &nodes {
        let ExprKind::Call { args, .. } = &expr.kind else {
            continue;
        };
        for (index, arg) in args.iter().enumerate() {
            if !args[index + 1..].iter().any(|later| writes(&later.value)) {
                continue;
            }
            let top = numbers[&(&arg.value as *const Expr as usize)];
            let mut reads = Vec::new();
            mutable_reads(loaded, module, &arg.value, &mut reads);
            for read in reads {
                let mut at = numbers[&(read as *const Expr as usize)];
                let covered = loop {
                    if stored.contains(&at) {
                        break true;
                    }
                    if at == top {
                        break false;
                    }
                    match parents.get(&at) {
                        Some(parent) => at = *parent,
                        None => break false,
                    }
                };
                if !covered {
                    return Err(Violation {
                        invariant: Invariant::ReadAfterMove,
                        function: format!("{}::{global}", module.name),
                        position: format!("initializer {} slot 0", numbers[&(read as *const Expr as usize)]),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Numbers the expressions in source pre-order, the numbering the plan's
/// records use, with each one's enclosing expression.
fn number<'e>(expr: &'e Expr, parent: Option<u32>, nodes: &mut Vec<&'e Expr>, parents: &mut HashMap<u32, u32>) {
    let at = nodes.len() as u32;
    nodes.push(expr);
    if let Some(parent) = parent {
        parents.insert(at, parent);
    }
    crate::own::for_each_child(expr, |child| number(child, Some(at), nodes, parents));
}

/// True when evaluating `expr` can write storage: it calls a function,
/// assigns or updates.
fn writes(expr: &Expr) -> bool {
    let here = match &expr.kind {
        ExprKind::Call { .. } | ExprKind::Assign { .. } => true,
        ExprKind::Unary { op, .. } => op.is_update(),
        _ => false,
    };
    let mut nested = false;
    crate::own::for_each_child(expr, |child| nested |= writes(child));
    here || nested
}

/// The reads of mutable module-level bindings that `expr` leaves inline:
/// none inside a nested call, which runs at the argument's own position.
fn mutable_reads<'e>(loaded: &Loaded, module: &Module, expr: &'e Expr, reads: &mut Vec<&'e Expr>) {
    let global = match &expr.kind {
        ExprKind::Call { .. } => return,
        ExprKind::Name(name) => crate::init_graph::resolve_name_global(loaded, module, name),
        ExprKind::Qualified(name) => crate::init_graph::resolve_global(loaded, module, name),
        _ => None,
    };
    if let Some(global) = global {
        let mutable = loaded.module(&global.module).is_some_and(|declaring| {
            declaring.items.iter().any(|item| matches!(item, Item::GlobalLet(decl) if decl.name == global.name))
        });
        if mutable {
            reads.push(expr);
        }
        return;
    }
    crate::own::for_each_child(expr, |child| mutable_reads(loaded, module, child, reads));
}
