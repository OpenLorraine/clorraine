//! Report-time witnesses: the concrete node that makes a fact true.
//!
//! A summary says only whether a declaration satisfies a fact. A diagnostic
//! that names what was reached (the overlay type of `E10207`, the element of
//! a `Box` rule) finds it when it reports, from the concrete type, in the
//! order the old walk visited: a node's own test first, then its parts in
//! order (struct fields after substitution, array elements, a `Box`
//! element, and the other parts the fact follows). The search uses an
//! explicit stack, enters only a part whose exact answer is true, visits a
//! struct instance once, skips an instance whose arguments pass the instance
//! bounds, and visits at most [`MAX_INSTANCES`] generic instances; so for every type
//! the old walk finished, it names the same node. A witness that lies only
//! past those bounds is not reported here: a use of such a type passes the
//! instance bounds, which the instance collector reports.

use std::collections::{HashMap, HashSet};

use super::defs::{step, FactId, Step};
use super::super::{instance_over_cap, substitute_instance, Ty, TyKind, TypeTable, MAX_INSTANCES};

/// The parts of a node that `fact` follows, each with the fact it asks of
/// it, in the order the old walk visited them.
fn parts(table: &TypeTable, fact: FactId, ty: &Ty) -> Vec<(FactId, Ty)> {
    match step(fact, ty, &|name| table.is_overlay(name)) {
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
/// rules, the instance bounds, or its instance budget leave no path, it
/// follows instead the field that first made each answer true, which leads to
/// a witness unless the way there passes the instance bounds.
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
    let mut instances = 0usize;
    let mut stack: Vec<(FactId, Ty)> = vec![(fact, ty.clone())];
    while let Some((node_fact, node)) = stack.pop() {
        match step(node_fact, &node, &|name| table.is_overlay(name)) {
            Step::Holds => return Some(node),
            Step::Stop | Step::Param(_) => continue,
            Step::Struct { args, .. } => {
                if instance_over_cap(args).is_some() || !visited.insert((node_fact, node.clone())) {
                    continue;
                }
                instances += usize::from(!args.is_empty());
                if instances > MAX_INSTANCES {
                    break;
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
/// the path is well founded; it stops at an instance past the instance
/// bounds, and the step budget only guards against a table that was changed
/// after its facts were computed.
fn first_path(table: &TypeTable, fact: FactId, ty: &Ty) -> Option<Ty> {
    let mut current = (fact, ty.clone());
    for _ in 0..MAX_INSTANCES * 64 {
        let (node_fact, node) = current;
        if matches!(step(node_fact, &node, &|name| table.is_overlay(name)), Step::Holds) {
            return Some(node);
        }
        current = first_path_step(table, node_fact, &node)?;
    }
    None
}

/// One step of [`first_path`]: the part of `ty` whose answer for its fact
/// first made `fact` true for `ty`; `None` at a node that does not hold, and
/// at an instance past the instance bounds.
fn first_path_step(table: &TypeTable, fact: FactId, ty: &Ty) -> Option<(FactId, Ty)> {
    match step(fact, ty, &|name| table.is_overlay(name)) {
        Step::Holds | Step::Stop | Step::Param(_) => None,
        Step::Follow(parts) => parts
            .into_iter()
            .find(|(part_fact, part)| table.holds(*part_fact, part))
            .map(|(part_fact, part)| (part_fact, part.clone())),
        Step::Struct { args, .. } if instance_over_cap(args).is_some() => None,
        Step::Struct { name, args, also } => {
            let summary = table.fact_summary(name, fact)?;
            let params = table.struct_type_params(name).unwrap_or(&[]);
            let fields = table.struct_fields(name).unwrap_or(&[]);
            let through = |field: usize| {
                fields
                    .get(field)
                    .map(|(_, field)| (fact, substitute_instance(field, params, args)))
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
    }
}

/// The name of the first overlay struct a value of `ty` holds, in the old
/// walk's order; `None` when it holds none, or when the overlay lies only
/// past the instance bounds. The answer is kept per type, so every site that
/// checks one type searches once.
pub(crate) fn overlay_reached(table: &TypeTable, ty: &Ty) -> Option<String> {
    let kept = &table.facts().overlay_names;
    if let Some(known) = kept.borrow().get(ty) {
        return known.clone();
    }
    let name = match witness(table, FactId::ReachesOverlay, ty).map(|node| node.kind) {
        Some(TyKind::Struct(name, _)) => Some(name),
        _ => None,
    };
    kept.borrow_mut().insert(ty.clone(), name.clone());
    name
}

/// What a node on the path of a `Box` rule search may keep of the answer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// Nothing was skipped below the node: its own search, from wherever it
    /// starts, finds the same violation.
    Anywhere,
    /// The search below the node met the node itself again (a cycle through
    /// `raw`): a search that starts at the node finds the same violation, but
    /// one that reaches it from elsewhere in the cycle may not.
    AtRoot,
    /// The search below the node skipped a struct its own search would enter.
    Nothing,
}

/// The first rule a `Box` reachable from `ty` violates, as its registered
/// code and first line, in the old walk's order: at each `Box`, a non-static
/// view element (`E10227`), then an element that reaches an overlay
/// (`E10207`, naming it), then an element that contains a closure (`E10306`,
/// showing the element), and only then the `Box` rule inside the element.
///
/// The search is the witness search, stopped at the `Box` whose element
/// fails a test, with the same bounds; when they leave no path, it follows
/// the field that first made each answer true instead.
///
/// The answer is kept for the nodes on the path to that `Box` that would
/// find the same one ([`Keep`]): a struct met again on its own path is
/// skipped by a search that starts at that struct too, so the struct keeps
/// the answer for a query of itself and spoils only the nodes between; a
/// struct visited elsewhere spoils every node; a struct past the instance
/// bounds is skipped by every search and spoils nothing. A search that stops
/// at its instance budget keeps its answer for the queried type only.
/// Auditing every instance of a long chain therefore costs time linear in
/// the chain, and each type is searched once.
pub(crate) fn box_rule_violation(table: &TypeTable, ty: &Ty) -> Option<(&'static str, String)> {
    box_rule_search(table, ty, MAX_INSTANCES)
}

/// [`box_rule_violation`] with a budget of `budget` generic instances.
pub(crate) fn box_rule_search(table: &TypeTable, ty: &Ty, budget: usize) -> Option<(&'static str, String)> {
    if !table.holds(FactId::BoxRule, ty) {
        return None;
    }
    let facts = table.facts();
    if let Some(known) = facts.box_violations.borrow().get(ty) {
        return Some(known.clone());
    }
    if let Some(known) = facts.box_violations_at_root.borrow().get(ty) {
        return known.clone();
    }
    let mut visited: HashSet<Ty> = HashSet::new();
    let mut instances = 0usize;
    // Each entry is a node and its depth; `path` holds, by depth, the nodes
    // above the one being visited and what each may keep; `on_path` gives the
    // depth of each struct on the path.
    let mut stack: Vec<(Ty, usize)> = vec![(ty.clone(), 0)];
    let mut path: Vec<(Ty, Keep)> = Vec::new();
    let mut on_path: HashMap<Ty, usize> = HashMap::new();
    let mut exhausted = false;
    while let Some((node, depth)) = stack.pop() {
        for (left, _) in path.drain(depth..) {
            on_path.remove(&left);
        }
        let found = match &node.kind {
            TyKind::Struct(..) => facts.box_violations.borrow().get(&node).cloned(),
            _ => None,
        }
        .or_else(|| box_element_violation(table, &node));
        if let Some(violation) = found {
            for (above, keep) in &path {
                match keep {
                    Keep::Anywhere => {
                        facts.box_violations.borrow_mut().insert(above.clone(), violation.clone());
                    }
                    Keep::AtRoot => {
                        facts.box_violations_at_root.borrow_mut().insert(above.clone(), Some(violation.clone()));
                    }
                    Keep::Nothing => {}
                }
            }
            return Some(violation);
        }
        if let TyKind::Struct(_, args) = &node.kind {
            if instance_over_cap(args).is_some() {
                continue;
            }
            if !visited.insert(node.clone()) {
                match on_path.get(&node) {
                    Some(&at) => {
                        for (_, keep) in &mut path[at + 1..] {
                            *keep = Keep::Nothing;
                        }
                        for (_, keep) in &mut path[..=at] {
                            if *keep == Keep::Anywhere {
                                *keep = Keep::AtRoot;
                            }
                        }
                    }
                    None => {
                        for (_, keep) in &mut path {
                            *keep = Keep::Nothing;
                        }
                    }
                }
                continue;
            }
            if !args.is_empty() {
                instances += 1;
                #[cfg(test)]
                {
                    let mut counters = facts.counters.get();
                    counters.witness_instances += 1;
                    facts.counters.set(counters);
                }
            }
            if instances > budget {
                exhausted = true;
                break;
            }
            on_path.insert(node.clone(), depth);
        }
        let next: Vec<Ty> = parts(table, FactId::BoxRule, &node)
            .into_iter()
            .filter(|(part_fact, part)| *part_fact == FactId::BoxRule && table.holds(FactId::BoxRule, part))
            .map(|(_, part)| part)
            .collect();
        path.push((node, Keep::Anywhere));
        stack.extend(next.into_iter().rev().map(|part| (part, depth + 1)));
    }
    let answer = first_path_violation(table, ty);
    if exhausted {
        facts.box_violations_at_root.borrow_mut().insert(ty.clone(), answer.clone());
    }
    answer
}

/// The `Box` rule violation on the path of first fields from `ty`, stopping
/// at an instance past the instance bounds.
fn first_path_violation(table: &TypeTable, ty: &Ty) -> Option<(&'static str, String)> {
    let mut current = ty.clone();
    for _ in 0..MAX_INSTANCES * 64 {
        if let Some(violation) = box_element_violation(table, &current) {
            return Some(violation);
        }
        current = match first_path_step(table, FactId::BoxRule, &current)? {
            (FactId::BoxRule, next) => next,
            _ => return None,
        };
    }
    None
}

/// The violation of a `Box` node whose element fails one of the element
/// tests; `None` for any other node.
fn box_element_violation(table: &TypeTable, node: &Ty) -> Option<(&'static str, String)> {
    let TyKind::Box(element) = &node.kind else {
        return None;
    };
    if table.holds(FactId::NonStaticView, element) {
        return Some(("E10227", "view-typed box element is not allowed".to_owned()));
    }
    if let Some(name) = overlay_reached(table, element) {
        return Some(("E10207", format!("overlay type '{name}' cannot be used by value")));
    }
    if table.holds(FactId::ContainsClosure, element) {
        return Some((
            "E10306",
            format!("'Box<{}>' cannot be instantiated with an ephemeral type argument", element.display()),
        ));
    }
    None
}
