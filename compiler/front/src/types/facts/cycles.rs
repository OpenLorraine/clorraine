//! Structs that contain themselves by value, and generic declarations whose
//! by-value instances grow.
//!
//! The by-value edges between struct declarations ([`super::ByValue`]) form
//! a graph; every strongly connected component of it with a cycle is a
//! struct that contains itself by value. Each such component is reported
//! once, at its first struct in source order:
//!
//! - when its type arguments grow at every turn (a cycle of the expansion
//!   graph through an argument that is not a bare parameter), as
//!   instantiation recursion (`E10305`);
//! - otherwise, as a struct that contains itself (`E10228`), with the path of
//!   `Struct.field` hops of one cycle.
//!
//! The graph reads the final field types: an extent the size pass could not
//! fold is a slice there, which stores nothing inline, so a cycle that runs
//! only through such an extent is left to that extent's own `E10224`.
//!
//! A declaration outside every cycle can still build ever larger instances
//! through its fields (`struct S2<T> { f: S1<P<T, T>>; }`). The growth check
//! reports such a declaration when its expansion passes the instance bounds
//! within the reporting window, as the type stage always has.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};

use crate::ast::Item;
use crate::load::Loaded;
use crate::span::Span;

use super::super::graph::Graph;
use super::super::{instance_over_cap, substitute_instance, Ty, TyKind, TypeTable, MAX_INSTANCES};

/// How many by-value steps from a declaration the growth check looks
/// before it stops reporting.
///
/// The window only decides where a report appears, never an answer: growth
/// that passes the bounds later is accepted until an instance is used, and
/// the instance collector reports that use.
const GROWTH_WINDOW: usize = 32;

/// How one by-value cycle is reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CycleKind {
    /// The cycle comes back to the same type: `E10228` with the path of
    /// `Struct.field` hops, starting at the reported struct.
    ContainsItself(Vec<String>),
    /// The cycle's type arguments grow at every turn: `E10305`.
    Grows,
}

/// One by-value cycle and the struct it is reported at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CycleReport {
    /// The first struct of the cycle in source order.
    pub(crate) name: String,
    /// The span of that struct's name.
    pub(crate) span: Span,
    /// What is reported.
    pub(crate) kind: CycleKind,
}

/// The by-value cycles of a program and the structs that lie in them.
#[derive(Debug, Default)]
pub(crate) struct Cycles {
    /// One report per cycle, keyed by the reported struct's name.
    reports: HashMap<String, CycleReport>,
    /// Every struct that lies in a cycle.
    members: HashSet<String>,
}

impl Cycles {
    /// Finds every by-value cycle among the struct declarations of `loaded`.
    ///
    /// Declarations are numbered in source order (modules in module-name
    /// order, then declaration order), so the first struct of a component is
    /// the first one a reader meets. A name declared twice keeps the declaration
    /// the type table keeps.
    pub(crate) fn find(table: &TypeTable, loaded: &Loaded) -> Self {
        let mut order: Vec<(&str, Span)> = Vec::new();
        let mut number: HashMap<&str, usize> = HashMap::new();
        for module in loaded.modules.values() {
            for item in &module.items {
                if let Item::Struct(decl) = item {
                    if !table.keeps_struct_declared_at(&decl.name, decl.name_span) || number.contains_key(decl.name.as_str()) {
                        continue;
                    }
                    number.insert(&decl.name, order.len());
                    order.push((&decl.name, decl.name_span));
                }
            }
        }
        let mut graph = Graph::new(order.len());
        let mut held = Vec::new();
        for (from, (name, _)) in order.iter().enumerate() {
            held.clear();
            for (_, field) in table.struct_fields(name).unwrap_or(&[]) {
                table.by_value_decls(field, &mut held);
            }
            for to in held.iter().filter_map(|held| number.get(held)) {
                graph.add_edge(from, *to);
            }
        }
        let mut cycles = Cycles::default();
        for component in graph.components() {
            if !graph.is_cyclic(&component) {
                continue;
            }
            let names: Vec<&str> = component.iter().map(|&node| order[node].0).collect();
            let members: HashSet<&str> = names.iter().copied().collect();
            cycles.members.extend(names.iter().map(|name| (*name).to_owned()));
            let (first, span) = order[component[0]];
            let kind = if grows(table, &names, &members) {
                CycleKind::Grows
            } else {
                CycleKind::ContainsItself(cycle_path(table, first, &members))
            };
            cycles.reports.insert(
                first.to_owned(),
                CycleReport {
                    name: first.to_owned(),
                    span,
                    kind,
                },
            );
        }
        cycles
    }

    /// The report a struct carries when it is the first of a cycle.
    pub(crate) fn report_at(&self, name: &str) -> Option<&CycleReport> {
        self.reports.get(name)
    }

    /// True when the struct lies in a by-value cycle.
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.members.contains(name)
    }
}

/// Collects the struct instances a field type stores inline, each with the
/// arguments it is instantiated with: a struct named directly or through
/// fixed arrays, and the struct instances in the arguments it holds by value.
fn instances_held<'t>(table: &TypeTable, ty: &'t Ty, out: &mut Vec<(&'t str, &'t [Ty])>) {
    match &ty.kind {
        TyKind::Array { element, .. } if !ty.is_slice() => instances_held(table, element, out),
        TyKind::Struct(name, args) => {
            out.push((name, args));
            for (position, arg) in args.iter().enumerate() {
                if table.holds_by_value(name, position) {
                    instances_held(table, arg, out);
                }
            }
        }
        _ => {}
    }
}

/// True when a type term contains the parameter `param`.
fn mentions(ty: &Ty, param: &str) -> bool {
    match &ty.kind {
        TyKind::Param(name) => name == param,
        TyKind::Array { element, .. } | TyKind::Raw(element) | TyKind::Box(element) => mentions(element, param),
        TyKind::Struct(_, args) => args.iter().any(|arg| mentions(arg, param)),
        TyKind::Func(signature) => {
            signature.params.iter().any(|item| mentions(&item.ty, param)) || mentions(&signature.returns, param)
        }
        _ => false,
    }
}

/// True when the instantiation of a cyclic component grows without closing:
/// the expansion graph over the component's `(declaration, parameter)`
/// pairs has a cycle through an expanding edge.
///
/// An edge `(S, i) -> (D, j)` says that a by-value instance of `D` in `S`
/// gives `D`'s parameter `j` a term that mentions `S`'s parameter `i`; it is
/// expanding when that term is not the bare parameter.
fn grows(table: &TypeTable, names: &[&str], members: &HashSet<&str>) -> bool {
    let mut node: HashMap<(&str, usize), usize> = HashMap::new();
    for name in names {
        for position in 0..table.struct_type_params(name).map_or(0, <[String]>::len) {
            let next = node.len();
            node.insert((name, position), next);
        }
    }
    let mut graph = Graph::new(node.len());
    let mut expanding: Vec<(usize, usize)> = Vec::new();
    for name in names {
        let params = table.struct_type_params(name).unwrap_or(&[]);
        let mut instances = Vec::new();
        for (_, field) in table.struct_fields(name).unwrap_or(&[]) {
            instances_held(table, field, &mut instances);
        }
        for (target, args) in instances {
            if !members.contains(target) {
                continue;
            }
            for (j, arg) in args.iter().enumerate() {
                let Some(&to) = node.get(&(target, j)) else {
                    continue;
                };
                for (i, param) in params.iter().enumerate() {
                    if !mentions(arg, param) {
                        continue;
                    }
                    let from = node[&(*name, i)];
                    graph.add_edge(from, to);
                    if !matches!(&arg.kind, TyKind::Param(bare) if bare == param) {
                        expanding.push((from, to));
                    }
                }
            }
        }
    }
    let components = graph.components();
    let mut component_of = vec![0usize; graph.len()];
    for (index, component) in components.iter().enumerate() {
        for &member in component {
            component_of[member] = index;
        }
    }
    expanding.iter().any(|&(from, to)| component_of[from] == component_of[to])
}

/// The `Struct.field` hops of one by-value cycle from `start` back to it.
///
/// The hops are found over struct instances when that search closes, and
/// otherwise over the declarations of the cycle, which always closes: the
/// component is cyclic, and its edges are the declarations' by-value fields.
fn cycle_path<'a>(table: &TypeTable, start: &'a str, members: &HashSet<&'a str>) -> Vec<String> {
    instance_path(table, start, members).unwrap_or_else(|| declaration_path(table, start, members))
}

/// True when a value of `ty` holds a struct of the cycle by value: the
/// struct it names, or one named by the type arguments it holds by value.
/// Only such an instance can lead back to the cycle's first struct.
fn leads_into(table: &TypeTable, ty: &Ty, members: &HashSet<&str>) -> bool {
    let mut held = Vec::new();
    table.by_value_decls(ty, &mut held);
    held.iter().any(|name| members.contains(name))
}

/// The cycle's hops over struct instances, so a hop through a generic
/// declaration names that declaration's field (`'A.w', 'W.v'`).
///
/// The search is breadth-first, fields in declaration order, so the path is
/// the shortest one and the same on every run. It enters only instances that
/// lead back into the cycle. A non-generic instance is one declaration, so
/// those are bounded by the program; generic instances count against
/// [`MAX_INSTANCES`], and one whose arguments pass the instance bounds is
/// skipped, so a search that cannot close ends with `None`.
fn instance_path(table: &TypeTable, start: &str, members: &HashSet<&str>) -> Option<Vec<String>> {
    let params = table.struct_type_params(start).unwrap_or(&[]);
    let root = Ty::struct_with(
        start.to_owned(),
        params
            .iter()
            .map(|param| Ty {
                kind: TyKind::Param(param.clone()),
                nullable: false,
            })
            .collect(),
    );
    let mut seen: HashSet<Ty> = HashSet::from([root.clone()]);
    let mut generic_seen = 0usize;
    let mut came_from: HashMap<Ty, (Ty, String)> = HashMap::new();
    let mut queue: VecDeque<Ty> = VecDeque::from([root]);
    while let Some(current) = queue.pop_front() {
        let TyKind::Struct(name, args) = &current.kind else {
            continue;
        };
        let params = table.struct_type_params(name).unwrap_or(&[]);
        for (field_name, field) in table.struct_fields(name).unwrap_or(&[]) {
            let hop = format!("{name}.{field_name}");
            let mut targets = Vec::new();
            outermost_instances(&substitute_instance(field, params, args), &mut targets);
            for target in targets {
                let TyKind::Struct(target_name, target_args) = &target.kind else {
                    continue;
                };
                if target_name == start {
                    let mut path = vec![hop.clone()];
                    let mut back = current.clone();
                    while let Some((previous, previous_hop)) = came_from.get(&back) {
                        path.push(previous_hop.clone());
                        back = previous.clone();
                    }
                    path.reverse();
                    return Some(path);
                }
                if !leads_into(table, &target, members) {
                    continue;
                }
                let generic = !target_args.is_empty();
                if generic && (generic_seen >= MAX_INSTANCES || instance_over_cap(target_args).is_some()) {
                    continue;
                }
                if !seen.insert(target.clone()) {
                    continue;
                }
                generic_seen += usize::from(generic);
                came_from.insert(target.clone(), (current.clone(), hop.clone()));
                queue.push_back(target);
            }
        }
    }
    None
}

/// The cycle's hops over its declarations: breadth-first from `start`,
/// fields in declaration order, along the by-value edges the cycle graph was
/// built from. A hop through a generic declaration outside the cycle is
/// folded into the field that names it.
fn declaration_path<'a>(table: &TypeTable, start: &'a str, members: &HashSet<&'a str>) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::from([start]);
    let mut came_from: HashMap<&str, (&str, String)> = HashMap::new();
    let mut queue: VecDeque<&str> = VecDeque::from([start]);
    let mut held = Vec::new();
    while let Some(current) = queue.pop_front() {
        for (field_name, field) in table.struct_fields(current).unwrap_or(&[]) {
            let hop = format!("{current}.{field_name}");
            held.clear();
            table.by_value_decls(field, &mut held);
            for &name in &held {
                if name == start {
                    let mut path = vec![hop.clone()];
                    let mut back = current;
                    while let Some((previous, previous_hop)) = came_from.get(back) {
                        path.push(previous_hop.clone());
                        back = *previous;
                    }
                    path.reverse();
                    return path;
                }
                if let Some(&member) = members.get(name) {
                    if seen.insert(member) {
                        came_from.insert(member, (current, hop.clone()));
                        queue.push_back(member);
                    }
                }
            }
        }
    }
    Vec::new()
}

/// Collects the struct types a field type stores inline at its top: a
/// struct, or the element of a fixed array. Its arguments are reached
/// through its own fields.
fn outermost_instances(ty: &Ty, out: &mut Vec<Ty>) {
    match &ty.kind {
        TyKind::Struct(name, args) => out.push(Ty::struct_with(name.clone(), args.clone())),
        TyKind::Array { element, .. } if !ty.is_slice() => outermost_instances(element, out),
        _ => {}
    }
}

/// The growth check: which field of a declaration, if any, builds a
/// by-value instance past the instance bounds within the reporting window.
///
/// The expansion starts from the declaration with its parameters as
/// placeholders and substitutes each by-value field's struct instance. Each
/// declaration starts from an empty memo, so its answer does not depend on
/// which declarations were checked before it. The window bounds how far one
/// declaration's expansion reaches, so a long declaration chain costs time
/// linear in its length; a declaration that reaches [`MAX_INSTANCES`]
/// distinct instances stops without a report, so a branching chain costs at
/// most that per declaration.
#[derive(Default)]
pub(crate) struct Growth {
    /// Whether an instance, at a step of the window, passes the bounds
    /// within the steps left; emptied for each declaration.
    memo: RefCell<HashMap<(Ty, usize), bool>>,
}

impl Growth {
    /// The position of the first field of `name` whose expansion passes the
    /// instance bounds within the window.
    pub(crate) fn field_past_bounds(&self, table: &TypeTable, name: &str) -> Option<usize> {
        let params = table.struct_type_params(name).unwrap_or(&[]);
        let renamed: Vec<Ty> = (0..params.len())
            .map(|position| Ty {
                kind: TyKind::Param(format!("${position}")),
                nullable: false,
            })
            .collect();
        self.memo.borrow_mut().clear();
        let mut budget = MAX_INSTANCES;
        for (position, (_, field)) in table.struct_fields(name).unwrap_or(&[]).iter().enumerate() {
            let field = substitute_instance(field, params, &renamed);
            match self.passes(table, &field, 0, &mut budget) {
                Some(true) => return Some(position),
                Some(false) => {}
                None => return None,
            }
        }
        None
    }

    /// Whether `ty`, met `depth` by-value steps from the declaration, passes
    /// the instance bounds within the window: `None` when the declaration's
    /// instance budget ran out first.
    ///
    /// The recursion is bounded by the window, not by the declaration chain.
    fn passes(&self, table: &TypeTable, ty: &Ty, depth: usize, budget: &mut usize) -> Option<bool> {
        if depth > GROWTH_WINDOW {
            return Some(false);
        }
        match &ty.kind {
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                self.passes(table, element, depth + 1, budget)
            }
            TyKind::Struct(name, args) => {
                if instance_over_cap(args).is_some() {
                    return Some(true);
                }
                let key = (ty.clone(), depth);
                if let Some(&known) = self.memo.borrow().get(&key) {
                    return Some(known);
                }
                if *budget == 0 {
                    return None;
                }
                *budget -= 1;
                let params = table.struct_type_params(name).unwrap_or(&[]);
                let mut answer = false;
                for (_, field) in table.struct_fields(name).unwrap_or(&[]) {
                    if self.passes(table, &substitute_instance(field, params, args), depth + 1, budget)? {
                        answer = true;
                        break;
                    }
                }
                self.memo.borrow_mut().insert(key, answer);
                Some(answer)
            }
            _ => Some(false),
        }
    }
}
