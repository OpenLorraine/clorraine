//! Struct emission ordering and array-parameter decay spelling.

use std::collections::HashMap;

use clc_ir::types::graph::Graph;
use clc_ir::types::{Ty, TyKind};

use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::types::{declared_type, struct_name, value_type, Spelling};

/// The parameter of an array drop helper: a pointer to the array's first
/// element (`E *name`), or to its first row (`E (*name)[M]...`) for an array
/// of more than one extent, the type an array argument converts to.
pub(super) fn decayed_array_parameter(ty: &Ty, name: CIdent, table: Spelling<'_>) -> CDeclarator {
    let ctype = match &ty.kind {
        TyKind::Array { element, extents } if extents.len() > 1 => {
            declared_type(&Ty::raw(Ty::array((**element).clone(), extents[1..].to_vec())), table)
        }
        TyKind::Array { element, .. } => CType::attached_pointer(value_type(element, table).attached()),
        _ => declared_type(ty, table),
    };
    CDeclarator::named(ctype, name)
}

/// One struct definition to emit: a non-generic struct or a generic instance.
pub(in crate::codegen) struct StructUnit {
    /// The C type name of the struct, which is also its tag.
    pub(in crate::codegen) name: CTypeName,
    /// The fields in declaration order, with any instance substitution applied.
    pub(super) fields: Vec<(String, Ty, bool)>,
    /// The structs this definition embeds by value, which must be defined
    /// first.
    pub(in crate::codegen) deps: Vec<CTypeName>,
}

/// Adds the name of every aggregate type `ty` embeds by value.
///
/// A pointer, handle, function pointer, or slice does not embed its referent,
/// so only a struct and a fixed array contribute.
pub(super) fn collect_value_deps(ty: &Ty, deps: &mut Vec<CTypeName>) {
    match &ty.kind {
        TyKind::Struct(..) => deps.push(struct_name(ty)),
        TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
            collect_value_deps(element, deps);
        }
        _ => {}
    }
}

/// Orders struct definitions so a by-value dependency precedes its user, in the
/// order of [`dependency_order`]. A cycle of by-value structs is rejected by the
/// checker, so a valid program has none.
pub(in crate::codegen) fn order_struct_units(units: Vec<StructUnit>) -> Vec<StructUnit> {
    let index: HashMap<&str, usize> = units.iter().enumerate().map(|(at, unit)| (unit.name.as_str(), at)).collect();
    let mut graph = Graph::new(units.len());
    for (at, unit) in units.iter().enumerate() {
        for dep in &unit.deps {
            if let Some(&target) = index.get(dep.as_str()) {
                if target != at {
                    graph.add_edge(at, target);
                }
            }
        }
    }
    let order = dependency_order(&graph);
    let mut slots: Vec<Option<StructUnit>> = units.into_iter().map(Some).collect();
    order.into_iter().filter_map(|at| slots[at].take()).collect()
}

/// The order of a graph's nodes in which each node follows those it has an edge
/// to, and which keeps the input order where no edge asks for another.
///
/// The order is the one a repeated scan gives: each pass takes, in input order,
/// every node whose dependencies are all taken, counting those taken earlier in
/// the same pass. A node's pass is therefore one more than the latest pass among
/// the dependencies that follow it in the input, and the same as the latest
/// among those that precede it: `pass(u) = max(1, max over d of pass(d) + [d
/// follows u])`. The passes are computed in one traversal of the graph in
/// dependency order and the nodes sorted by `(pass, input index)`, so the cost is
/// linear in the nodes and their edges. A node on a cycle, or one that depends on
/// such a node, never becomes ready; those keep their input order at the end, as
/// the repeated scan left them.
pub(super) fn dependency_order(graph: &Graph) -> Vec<usize> {
    // Components come out with every component a node depends on before
    // it, so each node's dependencies have their passes when it is reached.
    let mut pass: Vec<Option<usize>> = vec![None; graph.len()];
    for component in graph.components() {
        if graph.is_cyclic(&component) {
            continue;
        }
        let at = component[0];
        let mut own = Some(1usize);
        for &dep in graph.successors(at) {
            own = match (own, pass[dep]) {
                (Some(current), Some(theirs)) => Some(current.max(theirs + usize::from(dep > at))),
                _ => None,
            };
        }
        pass[at] = own;
    }
    let mut ready: Vec<(usize, usize)> = Vec::new();
    let mut never: Vec<usize> = Vec::new();
    for (at, slot) in pass.iter().enumerate() {
        match slot {
            Some(p) => ready.push((*p, at)),
            None => never.push(at),
        }
    }
    ready.sort_unstable();
    ready.into_iter().map(|(_, at)| at).chain(never).collect()
}

#[cfg(test)]
mod struct_order_tests {
    use super::*;

    /// A unit with no fields and the given dependencies.
    fn unit(symbol: &str, deps: &[&str]) -> StructUnit {
        StructUnit {
            name: CTypeName::nominal(symbol),
            fields: Vec::new(),
            deps: deps.iter().map(|dep| CTypeName::nominal(dep)).collect(),
        }
    }

    /// The name a unit was made with.
    fn source_name(name: &CTypeName) -> String {
        name.as_str().trim_start_matches("Cl").to_owned()
    }

    /// The names of `units` in the order the pass gives.
    fn ordered(units: Vec<StructUnit>) -> Vec<String> {
        order_struct_units(units).iter().map(|unit| source_name(&unit.name)).collect()
    }

    /// Asserts that, in the order the pass gives an acyclic set of units,
    /// every unit comes after each other unit it depends on.
    fn assert_dependencies_first(label: &str, units: Vec<StructUnit>) {
        let deps: HashMap<String, Vec<String>> = units.iter().map(|unit| (source_name(&unit.name), unit.deps.iter().map(source_name).collect())).collect();
        let order = ordered(units);
        let position: HashMap<&str, usize> = order.iter().enumerate().map(|(at, symbol)| (symbol.as_str(), at)).collect();
        for symbol in &order {
            for dep in &deps[symbol] {
                if let Some(&at) = position.get(dep.as_str()).filter(|_| dep != symbol) {
                    assert!(at < position[symbol.as_str()], "{label}: {dep} must be defined before {symbol}");
                }
            }
        }
    }

    #[test]
    fn the_order_follows_passes_and_keeps_input_order_within_one() {
        // A chain named against its dependency order comes out reversed; one
        // named with it keeps its order.
        let reverse: Vec<StructUnit> = (0..300).map(|i| unit(&format!("N{i:04}"), &[&format!("N{:04}", i + 1)])).collect();
        let expected: Vec<String> = (0..300).rev().map(|i| format!("N{i:04}")).collect();
        assert_eq!(ordered(reverse), expected);
        let forward: Vec<StructUnit> = (0..300)
            .map(|i| {
                let dep = format!("S{:04}", i.max(1) - 1);
                let deps: Vec<&str> = if i == 0 { Vec::new() } else { vec![dep.as_str()] };
                unit(&format!("S{i:04}"), &deps)
            })
            .collect();
        let expected: Vec<String> = (0..300).map(|i| format!("S{i:04}")).collect();
        assert_eq!(ordered(forward), expected);
        // A self dependency and a symbol that is not a unit are skipped; a
        // unit waits a pass for a dependency that follows it; a cycle and
        // every unit that depends on it never become ready and keep their
        // input order at the end.
        let mixed = vec![
            unit("A", &["A", "ClSlice_u8"]),
            unit("B", &["C"]),
            unit("C", &["B"]),
            unit("D", &["B", "A"]),
            unit("E", &["A", "A", "F"]),
            unit("F", &[]),
        ];
        assert_eq!(ordered(mixed), ["A", "F", "E", "B", "C", "D"]);
        // A unit whose dependency precedes it is defined in the same pass,
        // right after it: the order is not a layering by dependency depth.
        let same_pass = vec![unit("X", &[]), unit("Y", &["X"]), unit("Z", &[])];
        assert_eq!(ordered(same_pass), ["X", "Y", "Z"]);
    }

    #[test]
    fn every_unit_of_a_generated_acyclic_graph_follows_its_dependencies() {
        // Each graph ranks its units at random and lets a unit depend only on
        // units of a lower rank, wherever they stand in the input.
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move |bound: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % bound
        };
        for case in 0..400 {
            let len = 1 + next(40) as usize;
            let rank: Vec<u64> = (0..len).map(|_| next(1_000_000)).collect();
            let per_mille = next(200);
            let units: Vec<StructUnit> = (0..len)
                .map(|from| {
                    let deps: Vec<String> = (0..len)
                        .filter(|&to| rank[to] < rank[from] && next(1000) < per_mille)
                        .map(|to| format!("U{to}"))
                        .collect();
                    let deps: Vec<&str> = deps.iter().map(String::as_str).collect();
                    unit(&format!("U{from}"), &deps)
                })
                .collect();
            assert_dependencies_first(&format!("generated graph {case}"), units);
        }
    }
}
