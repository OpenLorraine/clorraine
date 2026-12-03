//! The dependency order of module constants, and the results that every
//! constant folder of one compilation shares.
//!
//! A constant whose initializer names another constant is folded after it.
//! Before a constant is folded, the constants its initializer reaches are
//! collected with an explicit stack, ordered by their strongly connected
//! components, and folded dependencies first, so folding any one of them
//! finds every constant it names already folded. A chain of any length
//! therefore costs heap memory and time close to linear in its length, never
//! compiler stack.
//!
//! The walker follows only the initializer shapes it can classify: literals,
//! unary and binary operators, casts, and names of module constants, in the
//! same module or another one. Any other initializer (an enum member, an
//! intrinsic call, a conditional) is a node without edges here; its fold still
//! reaches what it names through the folder's own recursion.

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::ast::{Expr, ExprKind, Item};
use crate::ir::GlobalId;
use crate::load::{DeclKind, Loaded, Module};
use crate::types::facts::graph::Graph;
use crate::types::TypeTable;

use super::arithmetic::FoldValue;

/// The layout a fold measures `sizeof` with: the declared layout for a value
/// position, the target ABI for an array extent or an enum member.
///
/// A constant can fold to different values under the two policies, so its
/// results are kept apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Layout {
    /// The declared sizes.
    Declared,
    /// The sizes of the target's C types.
    Abi,
}

/// The constant results of one compilation, shared by every folder that
/// holds them.
///
/// A folder that folds a constant records the result here, failures
/// included, so no other folder of the same compilation folds that constant
/// again. The table also memoizes the lowering's question of whether a
/// constant's value is stable across targets.
///
/// # Example
///
/// ```text
/// let results = Rc::new(ConstResults::default());
/// let folder = ConstFolder::new(&table, module, &loaded).sharing(Rc::clone(&results));
/// ```
#[derive(Debug, Default)]
pub struct ConstResults {
    /// For each module that was asked about, the item index of each of its
    /// `const` declarations, by name.
    index: RefCell<BTreeMap<String, BTreeMap<String, usize>>>,
    /// The result of every constant folded so far, `None` when it is not
    /// constant.
    folded: RefCell<BTreeMap<(Layout, GlobalId), Option<FoldValue>>>,
    /// Whether each constant asked about has a value-stable initializer.
    stable: RefCell<BTreeMap<GlobalId, bool>>,
}

impl ConstResults {
    /// The initializer of the module constant `id`, found through the index.
    ///
    /// The index of a module is built the first time one of its constants is
    /// looked up, so every later lookup costs a map search instead of a scan
    /// of the module's items.
    pub(super) fn initializer<'a>(&self, loaded: &'a Loaded, id: &GlobalId) -> Option<&'a Expr> {
        let module = loaded.module(&id.module)?;
        let position = {
            let mut index = self.index.borrow_mut();
            let names = index.entry(id.module.clone()).or_insert_with(|| {
                module
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(position, item)| match item {
                        Item::GlobalConst(decl) => Some((decl.name.clone(), position)),
                        _ => None,
                    })
                    .collect()
            });
            names.get(&id.name).copied()?
        };
        match &module.items[position] {
            Item::GlobalConst(decl) => Some(&decl.value),
            _ => None,
        }
    }

    /// The recorded result of `id` under `layout`: `None` when it was never
    /// folded, `Some(None)` when it folded to "not constant".
    pub(super) fn folded(&self, layout: Layout, id: &GlobalId) -> Option<Option<FoldValue>> {
        self.folded.borrow().get(&(layout, id.clone())).copied()
    }

    /// Records the result of `id` under `layout`.
    pub(super) fn record(&self, layout: Layout, id: GlobalId, value: Option<FoldValue>) {
        self.folded.borrow_mut().insert((layout, id), value);
    }

    /// The memoized stability of `id`, when it was already decided.
    pub fn stable(&self, id: &GlobalId) -> Option<bool> {
        self.stable.borrow().get(id).copied()
    }

    /// Records the stability of `id`.
    pub fn record_stable(&self, id: GlobalId, stable: bool) {
        self.stable.borrow_mut().insert(id, stable);
    }
}

/// One strongly connected component of the constants a fold reaches.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Component {
    /// The constants of the component.
    pub(super) nodes: Vec<GlobalId>,
    /// True when the constants name each other in a cycle, so none of them
    /// is constant.
    pub(super) cyclic: bool,
}

/// The constants `root` reaches through classified initializers, as
/// components in dependency order: every component comes after the ones its
/// constants name, and `root`'s own component comes last.
///
/// A constant for which `done` is true is already folded, so the walk stops
/// there; one without a `const` declaration has no initializer and no edges.
pub(super) fn dependency_order(
    results: &ConstResults,
    loaded: &Loaded,
    table: &TypeTable,
    root: &GlobalId,
    done: &dyn Fn(&GlobalId) -> bool,
) -> Vec<Component> {
    let mut nodes: Vec<GlobalId> = vec![root.clone()];
    let mut numbers: BTreeMap<GlobalId, usize> = BTreeMap::from([(root.clone(), 0)]);
    let mut edges: Vec<Vec<usize>> = vec![Vec::new()];
    let mut pending = vec![0usize];
    while let Some(node) = pending.pop() {
        let id = nodes[node].clone();
        let (Some(initializer), Some(module)) = (results.initializer(loaded, &id), loaded.module(&id.module))
        else {
            continue;
        };
        let mut named = Vec::new();
        if !classified_references(initializer, module, table, &mut named) {
            continue;
        }
        for dependency in named {
            if done(&dependency) || results.initializer(loaded, &dependency).is_none() {
                continue;
            }
            let number = match numbers.get(&dependency) {
                Some(&number) => number,
                None => {
                    let number = nodes.len();
                    numbers.insert(dependency.clone(), number);
                    nodes.push(dependency);
                    edges.push(Vec::new());
                    pending.push(number);
                    number
                }
            };
            edges[node].push(number);
        }
    }
    let mut graph = Graph::new(nodes.len());
    for (from, targets) in edges.iter().enumerate() {
        for &to in targets {
            graph.add_edge(from, to);
        }
    }
    graph
        .components()
        .into_iter()
        .map(|component| Component {
            cyclic: graph.is_cyclic(&component),
            nodes: component.into_iter().map(|node| nodes[node].clone()).collect(),
        })
        .collect()
}

/// Collects the module constants a classified initializer names into `out`,
/// returning false when the initializer has a shape the walker does not
/// classify.
///
/// Names resolve exactly as the folder resolves them: a bare name is a
/// constant of its own module or an import of one, and a dotted name is a
/// module path ending in a constant. A dotted name that starts with an enum
/// is an enum member, which the walker does not classify.
pub(super) fn classified_references(expr: &Expr, module: &Module, table: &TypeTable, out: &mut Vec<GlobalId>) -> bool {
    match &expr.kind {
        ExprKind::Int(..) | ExprKind::Bool(_) | ExprKind::Char(_) | ExprKind::Float(_) | ExprKind::Str(_) => true,
        ExprKind::Unary { operand, .. } => classified_references(operand, module, table, out),
        ExprKind::Binary { left, right, .. } => {
            classified_references(left, module, table, out) && classified_references(right, module, table, out)
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
            classified_references(value, module, table, out)
        }
        ExprKind::Name(name) => {
            match module.decl(name).map(|decl| decl.kind) {
                Some(DeclKind::Const) => out.push(GlobalId::new(module.name.clone(), name.clone())),
                Some(_) => {}
                None => {
                    if let Some(binding) = module.import(name).filter(|binding| !binding.poisoned) {
                        out.push(GlobalId::new(binding.module.clone(), binding.original.clone()));
                    }
                }
            }
            true
        }
        ExprKind::Qualified(name) => {
            if name.segments.len() < 2 {
                return true;
            }
            if table.is_enum(&name.segments[0]) {
                return false;
            }
            if let Some((last, head)) = name.segments.split_last() {
                out.push(GlobalId::new(head.join("."), last.clone()));
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Diagnostics;
    use crate::parse::Parser;
    use crate::span::SourceMap;

    /// The dependency order of `root` in the single module `source`, as the
    /// constant names of each component with its cycle flag.
    fn order_of(source: &str, root: &str) -> Vec<(Vec<String>, bool)> {
        let mut source_map = SourceMap::new();
        let mut diagnostics = Diagnostics::new(false, None);
        let id = source_map.add_file("test.clo".to_owned(), source.to_owned());
        let program = Parser::new(&source_map, id, &mut diagnostics).parse_program();
        let loaded = crate::load::load(vec![(id, program)], &mut diagnostics);
        let table = TypeTable::build(&loaded, crate::types::AbiLayout::host());
        let results = ConstResults::default();
        dependency_order(&results, &loaded, &table, &GlobalId::new("test", root), &|_| false)
            .into_iter()
            .map(|component| (component.nodes.into_iter().map(|node| node.name).collect(), component.cyclic))
            .collect()
    }

    /// The names of `names` as owned strings.
    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_chain_is_ordered_dependencies_first() {
        let order = order_of(
            "module test;\nconst C2: i32 = C1 + 1;\nconst C1: i32 = C0 * 2;\nconst C0: i32 = 3;\n",
            "C2",
        );
        assert_eq!(
            order,
            [(names(&["C0"]), false), (names(&["C1"]), false), (names(&["C2"]), false)]
        );
    }

    #[test]
    fn a_cycle_is_one_cyclic_component_before_its_readers() {
        let order = order_of(
            "module test;\nconst R: i32 = A + 1;\nconst A: i32 = B + 1;\nconst B: i32 = i32(A);\nconst S: i32 = S;\n",
            "R",
        );
        assert_eq!(order, [(names(&["A", "B"]), true), (names(&["R"]), false)]);
        assert_eq!(order_of("module test;\nconst S: i32 = S;\n", "S"), [(names(&["S"]), true)]);
    }

    #[test]
    fn an_unclassified_initializer_is_a_node_without_edges() {
        let order = order_of(
            "module test;\nenum E: u8 { a, b }\nconst K: i32 = 1;\nconst X: i32 = i32(E.b) + K;\n",
            "X",
        );
        assert_eq!(order, [(names(&["X"]), false)]);
    }

    #[test]
    fn a_name_that_is_not_a_constant_adds_no_node() {
        let order = order_of("module test;\nlet G: i32 = 3;\nconst C: i32 = G + 1;\n", "C");
        assert_eq!(order, [(names(&["C"]), false)]);
    }

    #[test]
    fn the_walk_stops_at_a_constant_already_folded() {
        let mut source_map = SourceMap::new();
        let mut diagnostics = Diagnostics::new(false, None);
        let text = "module test;\nconst C0: i32 = 0;\nconst C1: i32 = C0 + 1;\nconst C2: i32 = C1 + 1;\n";
        let id = source_map.add_file("test.clo".to_owned(), text.to_owned());
        let program = Parser::new(&source_map, id, &mut diagnostics).parse_program();
        let loaded = crate::load::load(vec![(id, program)], &mut diagnostics);
        let table = TypeTable::build(&loaded, crate::types::AbiLayout::host());
        let results = ConstResults::default();
        let done = |id: &GlobalId| id.name == "C1";
        let order = dependency_order(&results, &loaded, &table, &GlobalId::new("test", "C2"), &done);
        assert_eq!(order.len(), 1, "C1 is already folded, so only C2 is left: {order:?}");
    }
}
