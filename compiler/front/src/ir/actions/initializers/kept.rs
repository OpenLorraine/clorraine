//! The positions a view binding keeps of the fresh values it selects.
//!
//! A view stored into a module binding keeps pointing into the value it was
//! read from. When that value is a temporary the initializer releases, the
//! kept position must be emptied first, or the release frees what the view
//! still names.

use super::{expr_type, owns, preorder, strip_unsafe, InitClear, SlotId};
use crate::ast::{Expr, ExprKind};
use crate::sema::SemaOutput;
use crate::types::Ty;

/// The owned positions a view binding keeps of the fresh values its
/// expression can select: for each value the binding may store (either arm
/// of a conditional, each element of an array literal), the member and
/// constant-element chain from that value down to its root, spelled as an
/// emptied position of the root's first slot, when the projected position
/// itself owns storage.
pub(super) fn positions(sema: &SemaOutput, module: &str, global: &str, declared: &Ty, value: &Expr) -> Vec<InitClear> {
    if !crate::borrow::is_view_like(declared) {
        return Vec::new();
    }
    let numbers = preorder(value);
    let mut kept = Vec::new();
    let mut pending = vec![value];
    while let Some(selected) = pending.pop() {
        let selected = strip_unsafe(selected);
        match &selected.kind {
            ExprKind::Conditional { then_value, else_value, .. } => {
                pending.push(else_value);
                pending.push(then_value);
                continue;
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                pending.extend(fill.iter().map(|fill| &**fill));
                pending.extend(elements.iter().rev());
                continue;
            }
            _ => {}
        }
        if !owns(sema, &expr_type(sema, selected)) {
            continue;
        }
        let mut expr = selected;
        let mut steps = Vec::new();
        loop {
            match &expr.kind {
                ExprKind::Member { base, name } => {
                    steps.push(format!(".{name}"));
                    expr = strip_unsafe(base);
                }
                ExprKind::Index { base, index } => {
                    steps.push(match strip_unsafe(index).kind {
                        ExprKind::Int(position, _) => format!("[{position}]"),
                        _ => "[?]".to_owned(),
                    });
                    expr = strip_unsafe(base);
                }
                _ => break,
            }
        }
        let Some(occurrence) = numbers.get(&(expr as *const Expr as usize)) else {
            continue;
        };
        if steps.is_empty() {
            continue;
        }
        steps.reverse();
        kept.push(InitClear {
            slot: SlotId {
                module: module.to_owned(),
                global: global.to_owned(),
                occurrence: *occurrence,
                slot: 0,
            },
            path: steps.concat(),
            guard: Vec::new(),
        });
    }
    kept
}
