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
//! unary and binary operators, casts, names of module constants (in the same
//! module or another one), `sizeof` and `offsetof` (the constants named in
//! the operand type's extents, and in the fields of the structs it holds),
//! enum members (the constants named by the explicit values of the member and
//! of every member before it), and `len`, which names no constant. Any other
//! initializer is a node without edges here; its fold still reaches what it
//! names through the folder's own recursion. An enum member read inside an
//! enum member's value is not classified either, so a chain of enums still
//! folds through that recursion.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{Expr, ExprKind, IntrinsicArg, Item, StructDecl, Type, TypeKind, TypeParam};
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
        if !classified_references(initializer, module, loaded, table, &mut named) {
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

/// One step of the walk over an initializer: an expression read in a module,
/// with whether an enum member there is classified, or a type written in a
/// module.
enum Step<'a> {
    /// An expression; the flag is false inside an enum member's value.
    Expr(&'a Expr, &'a Module, bool),
    /// A type whose written extents are read, with whether it is held by
    /// value (only then does a struct it names add its fields) and the type
    /// parameters of the declaration it is written in.
    Type(&'a Type, &'a Module, bool, &'a [TypeParam]),
}

/// Collects the module constants a classified initializer names into `out`,
/// returning false when the initializer has a shape the walker does not
/// classify.
///
/// Names resolve exactly as the folder resolves them: a bare name is a
/// constant of its own module or an import of one, and a dotted name is a
/// module path ending in a constant or an enum member. A `sizeof` or
/// `offsetof` operand names the constants written in its extents and,
/// through every struct it holds by value, in that struct's field extents,
/// each read in the module that declares it; `offsetof` reads the fields up
/// to the one it names. Behind a `raw` pointer, a view, or a function type
/// the size does not depend on a struct's fields, and the walk cannot tell
/// whether a generic struct holds a type argument by value, so it enters
/// none of them: an edge there could close a false cycle, while a missing
/// edge only leaves that fold to the folder's own recursion. A
/// generic struct's own type parameter never names a module struct. An enum
/// member names the constants in the
/// explicit values of itself and the members before it, exactly the prefix
/// the folder folds; a later member is never walked, so a member that a
/// constant reads may itself read that constant's earlier members. The types
/// and enum values are walked from an explicit list with each struct and enum
/// visited once, so a long chain through them costs no compiler stack.
pub(super) fn classified_references<'a>(
    expr: &'a Expr,
    module: &'a Module,
    loaded: &'a Loaded,
    table: &TypeTable,
    out: &mut Vec<GlobalId>,
) -> bool {
    let mut steps = vec![Step::Expr(expr, module, true)];
    let mut structs: BTreeSet<(String, String)> = BTreeSet::new();
    let mut enums: BTreeSet<(String, String)> = BTreeSet::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Expr(expr, module, members) => {
                if !expr_references(expr, module, loaded, table, members, &mut enums, &mut steps, out) {
                    return false;
                }
            }
            Step::Type(ty, module, by_value, params) => {
                type_references(ty, module, by_value, params, loaded, &mut structs, &mut steps);
            }
        }
    }
    true
}

/// Classifies one expression of the walk: pushes the constants it names to
/// `out` and the types and enum values it reaches to `steps`; returns false
/// for a shape the walker does not classify.
#[allow(clippy::too_many_arguments)]
fn expr_references<'a>(
    expr: &'a Expr,
    module: &'a Module,
    loaded: &'a Loaded,
    table: &TypeTable,
    members: bool,
    enums: &mut BTreeSet<(String, String)>,
    steps: &mut Vec<Step<'a>>,
    out: &mut Vec<GlobalId>,
) -> bool {
    match &expr.kind {
        ExprKind::Int(..) | ExprKind::Bool(_) | ExprKind::Char(_) | ExprKind::Float(_) | ExprKind::Str(_) => true,
        ExprKind::Unary { operand, .. } => {
            expr_references(operand, module, loaded, table, members, enums, steps, out)
        }
        ExprKind::Binary { left, right, .. } => {
            expr_references(left, module, loaded, table, members, enums, steps, out)
                && expr_references(right, module, loaded, table, members, enums, steps, out)
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
            expr_references(value, module, loaded, table, members, enums, steps, out)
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
                if !members {
                    return false;
                }
                let member = name.segments.last().expect("a dotted name");
                enum_prefix_references(&name.segments[0], member, loaded, enums, steps);
                return true;
            }
            if let Some((last, head)) = name.segments.split_last() {
                out.push(GlobalId::new(head.join("."), last.clone()));
            }
            true
        }
        ExprKind::IntrinsicCall { name, args } => match name.as_str() {
            "sizeof" => {
                if let Some(IntrinsicArg::Type(ty)) = args.first() {
                    steps.push(Step::Type(ty, module, true, &[]));
                }
                true
            }
            "offsetof" => {
                if let (Some(IntrinsicArg::Type(ty)), Some(IntrinsicArg::Expr(field))) = (args.first(), args.get(1)) {
                    offsetof_references(ty, field, module, loaded, steps);
                }
                true
            }
            // `len` reads a literal's length or a module array's resolved
            // extent and folds no constant of its own.
            "len" => true,
            _ => false,
        },
        _ => false,
    }
}

/// Queues the explicit values of the enum member `member` and of every
/// member before it, each read where the enum is declared; an enum already
/// queued in this walk is not queued again.
fn enum_prefix_references<'a>(
    enum_name: &str,
    member: &str,
    loaded: &'a Loaded,
    enums: &mut BTreeSet<(String, String)>,
    steps: &mut Vec<Step<'a>>,
) {
    let Some((module_name, declaration)) = super::ConstFolder::find_enum(loaded, enum_name) else {
        return;
    };
    let Some(declaring) = loaded.module(module_name) else {
        return;
    };
    for declared in &declaration.members {
        if enums.insert((enum_name.to_owned(), declared.name.clone())) {
            if let Some(value) = &declared.value {
                steps.push(Step::Expr(value, declaring, false));
            }
        }
        if declared.name == member {
            break;
        }
    }
}

/// Queues what an `offsetof` operand names: the extents written in the type
/// and, when it names a struct, the fields up to and including the one
/// measured; a later field does not move the offset.
fn offsetof_references<'a>(ty: &'a Type, field: &'a Expr, module: &'a Module, loaded: &'a Loaded, steps: &mut Vec<Step<'a>>) {
    let TypeKind::Named { name, args } = &ty.kind else {
        return;
    };
    for arg in args {
        steps.push(Step::Type(arg, module, false, &[]));
    }
    let ExprKind::Name(field_name) = &field.kind else {
        return;
    };
    if let Some((declaring, decl)) = named_struct(&name.segments, module, loaded) {
        for declared in &decl.fields {
            steps.push(Step::Type(&declared.ty, declaring, true, &decl.type_params));
            if &declared.name == field_name {
                break;
            }
        }
    }
}

/// Queues what a type names: the expressions of its written extents, the
/// types inside it, and, when it is held by value, the field types of a
/// struct it names, read in that struct's module; a struct already queued in
/// this walk is not queued again. `params` are the type parameters of the
/// declaration the type is written in, which never name a module struct.
fn type_references<'a>(
    ty: &'a Type,
    module: &'a Module,
    by_value: bool,
    params: &'a [TypeParam],
    loaded: &'a Loaded,
    structs: &mut BTreeSet<(String, String)>,
    steps: &mut Vec<Step<'a>>,
) {
    match &ty.kind {
        TypeKind::Array { element, extents } => {
            // An omitted extent makes the array a view of fixed size.
            let fixed = extents.iter().all(|extent| extent.size.is_some());
            steps.push(Step::Type(element, module, by_value && fixed, params));
            for extent in extents {
                if let Some(size) = &extent.size {
                    steps.push(Step::Expr(size, module, true));
                }
            }
        }
        TypeKind::Raw(inner) => steps.push(Step::Type(inner, module, false, params)),
        TypeKind::Function { params: parameters, returns } => {
            for parameter in parameters {
                steps.push(Step::Type(&parameter.ty, module, false, params));
            }
            steps.push(Step::Type(returns, module, false, params));
        }
        TypeKind::Named { name, args } => {
            for arg in args {
                steps.push(Step::Type(arg, module, false, params));
            }
            let parameter = matches!(name.segments.as_slice(), [single] if params.iter().any(|param| &param.name == single));
            if !by_value || parameter {
                return;
            }
            if let Some((declaring, decl)) = named_struct(&name.segments, module, loaded) {
                if structs.insert((declaring.name.clone(), decl.name.clone())) {
                    for field in &decl.fields {
                        steps.push(Step::Type(&field.ty, declaring, true, &decl.type_params));
                    }
                }
            }
        }
        _ => {}
    }
}

/// The struct a written type name denotes in `module`, with its declaring
/// module: a struct the module declares, one it imports, or one a module
/// path names.
fn named_struct<'a>(segments: &[String], module: &'a Module, loaded: &'a Loaded) -> Option<(&'a Module, &'a StructDecl)> {
    let (declaring, name) = match segments {
        [name] => match module.decl(name).map(|decl| decl.kind) {
            Some(DeclKind::Struct) => (module, name.clone()),
            Some(_) => return None,
            None => {
                let binding = module.import(name).filter(|binding| !binding.poisoned)?;
                (loaded.module(&binding.module)?, binding.original.clone())
            }
        },
        [head @ .., name] => (loaded.module(&head.join("."))?, name.clone()),
        [] => return None,
    };
    declaring.items.iter().find_map(|item| match item {
        Item::Struct(decl) if decl.name == name => Some((declaring, decl)),
        _ => None,
    })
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
            "module test;\nconst K: i32 = 1;\nconst X: i32 = true ? K : 2;\n",
            "X",
        );
        assert_eq!(order, [(names(&["X"]), false)]);
    }

    #[test]
    fn a_sizeof_operand_names_the_constants_in_its_extents() {
        let order = order_of(
            "module test;\nconst A: usize = 2;\nconst B: usize = 3;\nconst X: usize = sizeof(u8[A][B]) + sizeof(raw u16[B]);\n",
            "X",
        );
        assert_eq!(order.last(), Some(&(names(&["X"]), false)));
        let mut reached: Vec<String> = order.iter().flat_map(|(nodes, _)| nodes.clone()).collect();
        reached.sort();
        assert_eq!(reached, names(&["A", "B", "X"]));
    }

    #[test]
    fn an_offsetof_operand_names_the_constants_in_nested_struct_fields() {
        let order = order_of(
            "module test;\nconst N: usize = 4;\nstruct In { a: u8[N]; }\nstruct Out { i: In; b: u8; }\nconst X: usize = offsetof(Out, b);\n",
            "X",
        );
        assert_eq!(order, [(names(&["N"]), false), (names(&["X"]), false)]);
    }

    #[test]
    fn an_enum_member_names_the_constants_of_itself_and_earlier_members_only() {
        // `K` reads `E.b`, whose prefix is `a` and `b`; the later member `c`
        // reads `K` back, which would be a false cycle if it were walked.
        let order = order_of(
            "module test;\nconst A: u8 = 1;\nenum E: u8 { a = A, b, c = K }\nconst K: u8 = u8(E.b) + 10;\n",
            "K",
        );
        assert_eq!(order, [(names(&["A"]), false), (names(&["K"]), false)]);
    }

    #[test]
    fn len_is_a_leaf_that_names_no_constant() {
        let order = order_of(
            "module test;\nlet G: u8[4] = [; 0];\nconst C0: usize = 1;\nconst C1: usize = C0 + len(G);\n",
            "C1",
        );
        assert_eq!(order, [(names(&["C0"]), false), (names(&["C1"]), false)]);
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
