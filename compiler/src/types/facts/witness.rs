//! Report-time witnesses: the concrete node that makes a fact true.
//!
//! A summary says only whether a declaration satisfies a fact. A diagnostic
//! that names what was reached (the overlay type of `E10207`, the element of
//! a `Box` rule) finds it when it reports, from the concrete type, in the
//! order the old walk visited: a node's own test first, then its parts in
//! order (struct fields after substitution, array elements, a `Box`
//! element, and the other parts the fact follows). The search uses an
//! explicit stack, enters only a part whose exact answer is true, visits a
//! struct instance once, and skips an instance whose arguments pass the
//! instance bounds; so for every type the old walk finished, it names the
//! same node.

use std::collections::HashSet;

use super::defs::{step, FactId, Step};
use super::super::{instance_over_cap, substitute_instance, Ty, TypeTable, MAX_INSTANCES};

/// The parts of a node that `fact` follows, each with the fact it asks of
/// it, in the order the old walk visited them.
fn parts(table: &TypeTable, fact: FactId, ty: &Ty) -> Vec<(FactId, Ty)> {
    match step(fact, ty) {
        Step::Holds | Step::Stop | Step::Param(_) => Vec::new(),
        Step::Follow(parts) => parts.into_iter().map(|(part_fact, part)| (part_fact, part.clone())).collect(),
        Step::Struct { name, args, also } => {
            let params = table.struct_type_params(name).unwrap_or(&[]);
            let mut out: Vec<(FactId, Ty)> = table
                .struct_fields(name)
                .unwrap_or(&[])
                .iter()
                .map(|(_, field)| (fact, substitute_instance(field, params, args)))
                .collect();
            out.extend(also.into_iter().map(|(part_fact, part)| (part_fact, part.clone())));
            out
        }
    }
}

/// The first node, in the old walk's order, at which `fact` holds on its own
/// for a value of `ty`; `None` when the fact is false for `ty`.
///
/// The depth-first search enters only parts whose exact answer is true, so
/// it never explores a part that cannot lead to a witness. When its visiting
/// and instance-bound rules leave no path (a struct reached again, or a
/// growing chain past the bounds), it follows instead the field that first
/// made each answer true, which always leads to a witness.
///
/// # Example
///
/// ```text
/// struct L { s: String; }   struct P { a: i32; b: L; }
/// witness(OwnsMoveOnly, P)  gives  String (through P.b, then L.s)
/// ```
pub(crate) fn witness(table: &TypeTable, fact: FactId, ty: &Ty) -> Option<Ty> {
    if !table.holds(fact, ty) {
        return None;
    }
    let mut visited: HashSet<(FactId, Ty)> = HashSet::new();
    let mut stack: Vec<(FactId, Ty)> = vec![(fact, ty.clone())];
    while let Some((node_fact, node)) = stack.pop() {
        match step(node_fact, &node) {
            Step::Holds => return Some(node),
            Step::Stop | Step::Param(_) => continue,
            Step::Struct { args, .. } => {
                if instance_over_cap(args).is_some() || !visited.insert((node_fact, node.clone())) {
                    continue;
                }
            }
            Step::Follow(_) => {}
        }
        let mut next: Vec<(FactId, Ty)> = parts(table, node_fact, &node)
            .into_iter()
            .filter(|(part_fact, part)| table.holds(*part_fact, part))
            .collect();
        next.reverse();
        stack.extend(next);
    }
    first_path(table, fact, ty)
}

/// Follows, from `ty`, the field that first made each answer true, until a
/// node holds on its own.
///
/// Each step takes the field recorded when the summary entry first rose, and
/// that field's contribution was computed from entries that rose before, so
/// the path is well founded; the step budget only guards against a table
/// that was changed after its facts were computed.
fn first_path(table: &TypeTable, fact: FactId, ty: &Ty) -> Option<Ty> {
    let mut current = (fact, ty.clone());
    for _ in 0..MAX_INSTANCES * 64 {
        let (node_fact, node) = current;
        let next = match step(node_fact, &node) {
            Step::Holds => return Some(node),
            Step::Stop | Step::Param(_) => return None,
            Step::Follow(parts) => parts
                .into_iter()
                .find(|(part_fact, part)| table.holds(*part_fact, part))
                .map(|(part_fact, part)| (part_fact, part.clone())),
            Step::Struct { name, args, also } => {
                let summary = table.fact_summary(name, node_fact)?;
                let params = table.struct_type_params(name).unwrap_or(&[]);
                let fields = table.struct_fields(name).unwrap_or(&[]);
                let through = |field: usize| {
                    fields
                        .get(field)
                        .map(|(_, field)| (node_fact, substitute_instance(field, params, args)))
                };
                if summary.holds {
                    summary.first.and_then(through)
                } else if let Some(position) = summary
                    .depends
                    .iter()
                    .position(|&(dep_fact, arg)| args.get(arg).is_some_and(|arg| table.holds(dep_fact, arg)))
                {
                    through(summary.depends_first[position])
                } else {
                    also.into_iter()
                        .find(|(part_fact, part)| table.holds(*part_fact, part))
                        .map(|(part_fact, part)| (part_fact, part.clone()))
                }
            }
        };
        current = next?;
    }
    None
}
