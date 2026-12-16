//! Release recipes: how a value of each concrete type is released.
//!
//! A recipe describes the work a release does — the deleter of a handle, the
//! owned fields of a struct in declaration order, the extents of a fixed
//! array, the elements and buffer of a growable array — and whether that work
//! runs inline or through one generated helper. It never decides whether a
//! release happens: the planned operations do that, site by site.
//!
//! A drop is emitted inline until it would grow past a size bound: a struct
//! whose inline drop would release more than [`HELPER_LEAVES`] leaves or reach
//! deeper than [`HELPER_DEPTH`] fields, or a fixed array whose elements would
//! release more than [`HELPER_LEAVES`] leaves, is released through a helper,
//! and a nested type with its own helper counts as one leaf. A struct that
//! reaches itself through a growable array always has a helper, so every
//! inline drop is finite. With helpers forced every droppable struct and fixed
//! array has one.

use std::collections::{BTreeMap, HashMap};


use crate::borrow::is_view;
use crate::ir::Function;
use crate::own::program::DeleterRef;
use crate::types::facts::graph::Graph;
use crate::types::{self, Ty, TyKind, TypeTable};

/// The most leaves an inline drop of a struct or fixed array releases before
/// the type is released through a helper.
pub const HELPER_LEAVES: u64 = 64;

/// The most nested fields an inline drop of a struct follows before the
/// struct is released through a helper.
pub const HELPER_DEPTH: usize = 32;

/// The index of one recipe in a [`RecipeTable`]. Only the planner makes
/// one, so an id always names a recipe some operation, record or helper of
/// the plan names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecipeId(u32);

impl RecipeId {
    /// The id of the recipe at `index` of the plan's recipe list.
    pub(crate) fn new(index: u32) -> Self {
        Self(index)
    }

    /// The position of the recipe in the plan's recipe list.
    pub fn index(&self) -> u32 {
        self.0
    }
}

/// The function that releases a handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deleter {
    /// A runtime release the C runtime provides (`FreeString`).
    Builtin(String),
    /// A Clorraine function, named by its declaring module.
    Native {
        /// The declaring module.
        module: String,
        /// The simple declaration name.
        name: String,
    },
    /// An `ffi` function, named by its C symbol.
    Ffi {
        /// The C symbol.
        name: String,
    },
}

/// What one release does.
#[derive(Clone, Debug, PartialEq)]
pub enum RecipeKind {
    /// Release a handle through its deleter and empty it.
    Handle {
        /// The deleter.
        deleter: Deleter,
    },
    /// Release a box's pointee through the box helper, then free the block.
    Box {
        /// The boxed element's recipe, or `None` when the element needs no
        /// release.
        element: Option<RecipeId>,
    },
    /// Release each owned field of a struct, in declaration order.
    Struct {
        /// The struct type.
        ty: Ty,
        /// The fields with work, with their recipes.
        fields: Vec<(String, RecipeId)>,
    },
    /// Release every element of a fixed array, one extent per level.
    FixedArray {
        /// The array type.
        ty: Ty,
        /// The extents, outermost first.
        extents: Vec<usize>,
        /// The element's recipe.
        element: RecipeId,
    },
    /// Release a growable array's elements, then its buffer, and reset its
    /// count.
    Growable {
        /// The array type.
        ty: Ty,
        /// The element's recipe, or `None` when the elements need no release.
        element: Option<RecipeId>,
        /// The recipe of the buffer field (`data`) that holds the elements.
        buffer: RecipeId,
    },
}

/// The family of a generated release helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HelperFamily {
    /// A struct helper, called with the struct's address.
    Struct,
    /// A fixed-array helper, called with the array.
    Array,
}

/// A generated release helper: its family and its type key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HelperKey {
    /// The family.
    pub family: HelperFamily,
    /// The type key the helper is named with.
    pub key: String,
}

/// How a value of one concrete type is released.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// The concrete type.
    pub ty: Ty,
    /// The work.
    pub kind: RecipeKind,
    /// The helper when the type is released through a generated helper.
    pub helper: Option<HelperKey>,
    /// True when the inline release has a C expression form; a growable array
    /// whose elements need a release has none.
    pub expression: bool,
}

/// Every recipe a program's plan names, with its helper inventory.
///
/// Recipes are built on first use, in the order the plan visits bodies and
/// sites, so their ids are deterministic.
#[derive(Clone, Debug, Default)]
pub(super) struct RecipeTable {
    pub(super) recipes: Vec<Recipe>,
    pub(super) index: HashMap<Ty, RecipeId>,
    /// The helper decision of every struct and fixed-array type the helper
    /// plan sized: `(helper, no_expression)`.
    plan: HashMap<Ty, (bool, bool)>,
    /// The helpers, structs first, each family in key order.
    pub(super) helpers: Vec<HelperKey>,
    /// Every struct and fixed-array type the helper plan sized, in key order,
    /// each with whether it has a helper.
    pub(super) sized: Vec<(Ty, bool)>,
    /// A handle whose release was asked for but whose deleter is unknown,
    /// reported by the planner as an unresolved decision.
    pub(super) missing_deleter: Option<String>,
}

/// True when a value of this concrete type needs a release.
pub(super) fn needs_release(types: &TypeTable, ty: &Ty) -> bool {
    !types.duplicable(ty) && !is_view(ty) && !ty.is_unknown() && !ty.is_param() && !ty.is_void()
}

/// The shape of a type the helper plan visits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    /// A struct released field by field; `Array<T>` with a duplicable element
    /// is one too, but never gets a helper of its own.
    Struct { helper_allowed: bool },
    /// A fixed array whose element needs a release.
    Array { extents: usize, count: u64 },
    /// A growable `Array<T>` whose element needs a release.
    Growable,
}

/// One visited type: what its inline drop releases directly and the nested
/// types it releases inline.
struct PlanNode {
    ty: Ty,
    kind: NodeKind,
    direct: u64,
    owns: bool,
    own_no_expression: bool,
    children: Vec<Ty>,
}

/// The size of an inline drop.
#[derive(Clone, Copy)]
struct Cost {
    leaves: u64,
    depth: usize,
    helper: bool,
    no_expression: bool,
}

/// The facts recipe building reads.
pub(super) struct Builder<'a> {
    pub(super) types: &'a TypeTable,
    pub(super) deleters: &'a BTreeMap<String, DeleterRef>,
}

impl Builder<'_> {
    /// Sizes the helper plan from its roots and returns an empty table that
    /// builds recipes on demand.
    ///
    /// The roots are every non-generic struct, every struct instance, every
    /// boxed element, and the fixed-array type of every slot of every body.
    pub(super) fn table(&self, roots: Vec<Ty>, forced: bool) -> RecipeTable {
        let entries = self.helper_plan(roots, forced);
        let mut table = RecipeTable::default();
        let mut structs = Vec::new();
        let mut arrays = Vec::new();
        for (key, (ty, helper, no_expression)) in entries {
            if helper {
                let family = match ty.kind {
                    TyKind::Array { .. } => HelperFamily::Array,
                    _ => HelperFamily::Struct,
                };
                let entry = HelperKey { family, key };
                match family {
                    HelperFamily::Array => arrays.push(entry),
                    HelperFamily::Struct => structs.push(entry),
                }
            }
            table.sized.push((ty.clone(), helper));
            table.plan.insert(ty, (helper, no_expression));
        }
        table.helpers = structs.into_iter().chain(arrays).collect();
        table
    }

    /// The recipe of `ty`, built with its children on first use.
    ///
    /// Recursion follows the type graph, whose depth the instance bounds
    /// limit; a struct that reaches itself does so through a growable array,
    /// whose element recipe is reserved before it is filled.
    pub(super) fn recipe(&self, table: &mut RecipeTable, ty: &Ty) -> Option<RecipeId> {
        // The walk is iterative: a declaration chain can nest structs far
        // deeper than the compiler stack allows a recursion to follow. Ids are
        // assigned when a type is first reached, in depth-first order, and a
        // recipe is completed once all its children are, so a type that
        // reaches itself through a box sees its own unfinished entry.
        let first = match self.enter(table, ty) {
            Entered::Done(result) => return result,
            Entered::Open(frame) => frame,
        };
        let mut stack = vec![first];
        loop {
            let top = stack.last_mut().expect("an open recipe");
            if top.next < top.children.len() {
                let child = top.children[top.next].1.clone();
                top.next += 1;
                match self.enter(table, &child) {
                    Entered::Done(result) => stack.last_mut().expect("an open recipe").results.push(result),
                    Entered::Open(frame) => stack.push(frame),
                }
                continue;
            }
            let frame = stack.pop().expect("an open recipe");
            let id = frame.id;
            self.complete(table, frame);
            match stack.last_mut() {
                Some(parent) => parent.results.push(Some(id)),
                None => return Some(id),
            }
        }
    }

    /// Reaches `ty`: an answer when it needs no new recipe, or a new entry
    /// whose children are still to be walked.
    fn enter(&self, table: &mut RecipeTable, ty: &Ty) -> Entered {
        if !self.has_recipe(ty) {
            return Entered::Done(None);
        }
        if let Some(id) = table.index.get(ty) {
            return Entered::Done(Some(*id));
        }
        let id = RecipeId(table.recipes.len() as u32);
        let (helper, no_expression) = table.plan.get(ty).copied().unwrap_or((false, false));
        table.index.insert(ty.clone(), id);
        table.recipes.push(Recipe {
            ty: ty.clone(),
            kind: RecipeKind::Growable { ty: ty.clone(), element: None, buffer: id },
            helper: helper.then(|| HelperKey {
                family: if ty.is_fixed_array() { HelperFamily::Array } else { HelperFamily::Struct },
                key: types::type_key(ty),
            }),
            expression: !no_expression,
        });
        let children = match &ty.kind {
            TyKind::Box(inner) => vec![(String::new(), (**inner).clone())],
            TyKind::Array { element, .. } => vec![(String::new(), (**element).clone())],
            // A growable array releases its elements, then the buffer field
            // that holds them.
            TyKind::Struct(name, args) if name == "Array" && args.len() == 1 => {
                let buffer = self
                    .types
                    .struct_fields(name)
                    .and_then(|fields| fields.iter().find(|(field, _)| field == "data"))
                    .map_or_else(|| Ty::handle("Buffer"), |(_, declared)| declared.clone());
                vec![(String::new(), args[0].clone()), ("data".to_owned(), buffer)]
            }
            TyKind::Struct(name, args) => {
                let params = self.types.struct_type_params(name).unwrap_or(&[]).to_vec();
                self.types
                    .struct_fields(name)
                    .map(<[(String, Ty)]>::to_vec)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(field, declared)| (field, types::substitute_instance(&declared, &params, args)))
                    .collect()
            }
            _ => Vec::new(),
        };
        Entered::Open(Frame {
            id,
            ty: ty.clone(),
            helper,
            no_expression,
            results: Vec::with_capacity(children.len()),
            children,
            next: 0,
        })
    }

    /// Completes a recipe whose children are all walked.
    fn complete(&self, table: &mut RecipeTable, frame: Frame) {
        let Frame {
            id,
            ty,
            helper,
            no_expression,
            children,
            results,
            ..
        } = frame;
        let kind = match &ty.kind {
            TyKind::Handle(name) => RecipeKind::Handle {
                deleter: self.deleter(name).unwrap_or_else(|| {
                    table.missing_deleter.get_or_insert_with(|| name.clone());
                    Deleter::Builtin(name.clone())
                }),
            },
            TyKind::Box(_) => RecipeKind::Box { element: results[0] },
            TyKind::Array { extents, .. } => RecipeKind::FixedArray {
                ty: ty.clone(),
                extents: extents.iter().filter_map(|extent| *extent).collect(),
                element: results[0].expect("a fixed array with a recipe has an element recipe"),
            },
            TyKind::Struct(name, _) if name == "Array" && children.len() == 2 && results.len() == 2 => {
                RecipeKind::Growable {
                    ty: ty.clone(),
                    element: results[0],
                    buffer: results[1].expect("a growable array's buffer has a recipe"),
                }
            }
            _ => RecipeKind::Struct {
                ty: ty.clone(),
                fields: children
                    .into_iter()
                    .zip(results)
                    .filter_map(|((field, _), result)| result.map(|id| (field, id)))
                    .collect(),
            },
        };
        let expression = match &kind {
            RecipeKind::Growable { element: Some(_), .. } => false,
            RecipeKind::Struct { fields, .. } => {
                fields.iter().all(|(_, field)| table.recipes[field.0 as usize].expression)
            }
            RecipeKind::FixedArray { element, .. } => table.recipes[element.0 as usize].expression,
            _ => true,
        };
        let entry = &mut table.recipes[id.0 as usize];
        entry.kind = kind;
        if !helper {
            entry.expression = expression && !no_expression;
        }
    }

    /// True when a value of `ty` has a release recipe: it needs a release
    /// and is a handle, a box, a struct, a growable array, or a fixed array
    /// of known extents whose element has a recipe. The element walk follows
    /// written array nesting only, which the type depth limit bounds.
    fn has_recipe(&self, ty: &Ty) -> bool {
        if !needs_release(self.types, ty) {
            return false;
        }
        match &ty.kind {
            TyKind::Handle(_) | TyKind::Box(_) | TyKind::Struct(..) => true,
            TyKind::Array { element, extents } => extents.iter().all(Option::is_some) && self.has_recipe(element),
            _ => false,
        }
    }

    /// The deleter of a handle, or `None` when the handle declares none the
    /// program can name.
    fn deleter(&self, handle: &str) -> Option<Deleter> {
        if handle == "String" {
            return Some(Deleter::Builtin("FreeString".to_owned()));
        }
        self.deleters.get(handle).map(|identity| {
            if identity.ffi {
                Deleter::Ffi {
                    name: identity.name.clone(),
                }
            } else {
                Deleter::Native {
                    module: identity.module.clone(),
                    name: identity.name.clone(),
                }
            }
        })
    }

    /// Decides which struct and fixed-array types are released through a
    /// helper, keyed by type key: `(type, helper, no_expression)`.
    ///
    /// The nested types each root releases inline are found with a work list;
    /// every struct on a cycle gets a helper; the rest, an acyclic graph, is
    /// costed bottom-up with an explicit stack.
    fn helper_plan(&self, roots: Vec<Ty>, forced: bool) -> BTreeMap<String, (Ty, bool, bool)> {
        let (leaf_limit, depth_limit) = if forced { (0, 0) } else { (HELPER_LEAVES, HELPER_DEPTH) };
        let mut nodes: Vec<PlanNode> = Vec::new();
        let mut index: HashMap<Ty, usize> = HashMap::new();
        let mut work: Vec<Ty> = roots;
        work.reverse();
        while let Some(ty) = work.pop() {
            if index.contains_key(&ty) || types::contains_param(&ty) || ty.is_unknown() {
                continue;
            }
            let Some(node) = self.plan_node(&ty) else {
                continue;
            };
            for child in node.children.iter().rev() {
                if !index.contains_key(child) {
                    work.push(child.clone());
                }
            }
            if let TyKind::Array { element, extents } = &ty.kind {
                if extents.len() > 1 {
                    work.push(Ty::array((**element).clone(), extents[1..].to_vec()));
                }
            }
            index.insert(ty, nodes.len());
            nodes.push(node);
        }
        let children: Vec<Vec<usize>> = nodes
            .iter()
            .map(|node| node.children.iter().filter_map(|child| index.get(child).copied()).collect())
            .collect();
        let mut graph = Graph::new(nodes.len());
        for (from, targets) in children.iter().enumerate() {
            for &to in targets {
                graph.add_edge(from, to);
            }
        }
        let mut cyclic = vec![false; nodes.len()];
        for component in graph.components() {
            if graph.is_cyclic(&component) {
                for at in component {
                    cyclic[at] = true;
                }
            }
        }
        let mut cost: Vec<Option<Cost>> = vec![None; nodes.len()];
        for (at, node) in nodes.iter().enumerate() {
            if cyclic[at] && matches!(node.kind, NodeKind::Struct { helper_allowed: true }) {
                cost[at] = Some(Cost { leaves: 1, depth: 0, helper: true, no_expression: true });
            }
        }
        for start in 0..nodes.len() {
            let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
            while let Some((at, next)) = stack.last().copied() {
                if cost[at].is_some() {
                    stack.pop();
                    continue;
                }
                if let Some(&child) = children[at].get(next) {
                    if let Some(frame) = stack.last_mut() {
                        frame.1 += 1;
                    }
                    if cost[child].is_none() {
                        stack.push((child, 0));
                    }
                    continue;
                }
                stack.pop();
                cost[at] = Some(node_cost(&nodes[at], &children[at], &cost, cyclic[at], leaf_limit, depth_limit));
            }
        }
        let mut entries = BTreeMap::new();
        for (node, cost) in nodes.into_iter().zip(cost) {
            let cost = cost.unwrap_or(Cost { leaves: 0, depth: 0, helper: false, no_expression: true });
            entries.insert(types::type_key(&node.ty), (node.ty, cost.helper, cost.no_expression));
        }
        entries
    }

    /// The node of a type whose drop the helper plan sizes, or `None` for a
    /// type with no inline drop of its own (a handle, a box, a view).
    fn plan_node(&self, ty: &Ty) -> Option<PlanNode> {
        let mut node = PlanNode {
            ty: ty.clone(),
            kind: NodeKind::Struct { helper_allowed: true },
            direct: 0,
            owns: false,
            own_no_expression: false,
            children: Vec::new(),
        };
        let part = |node: &mut PlanNode, part: Ty| {
            if !needs_release(self.types, &part) {
                return;
            }
            node.owns = true;
            match &part.kind {
                TyKind::Handle(_) | TyKind::Box(_) => node.direct += 1,
                TyKind::Struct(..) => node.children.push(part),
                TyKind::Array { extents, .. } if extents.iter().all(Option::is_some) => node.children.push(part),
                _ => node.own_no_expression = true,
            }
        };
        match &ty.kind {
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                if !needs_release(self.types, element) {
                    return None;
                }
                let count = extents
                    .iter()
                    .fold(1u64, |count, extent| count.saturating_mul(extent.unwrap_or(0) as u64));
                node.kind = NodeKind::Array { extents: extents.len(), count };
                part(&mut node, (**element).clone());
            }
            TyKind::Struct(name, args) if name == "Array" && args.len() == 1 => {
                let element = args[0].clone();
                if needs_release(self.types, &element) {
                    node.kind = NodeKind::Growable;
                    node.own_no_expression = true;
                    part(&mut node, element);
                } else {
                    node.kind = NodeKind::Struct { helper_allowed: false };
                    for field in self.drop_fields(name, args) {
                        part(&mut node, field);
                    }
                }
            }
            TyKind::Struct(name, args) => {
                for field in self.drop_fields(name, args) {
                    part(&mut node, field);
                }
            }
            _ => return None,
        }
        Some(node)
    }

    /// The field types of a struct instance, in declaration order.
    fn drop_fields(&self, name: &str, args: &[Ty]) -> Vec<Ty> {
        let params = self.types.struct_type_params(name).unwrap_or(&[]);
        self.types
            .struct_fields(name)
            .unwrap_or(&[])
            .iter()
            .map(|(_, declared)| types::substitute_instance(declared, params, args))
            .collect()
    }
}

/// The helper plan's roots for a program's bodies.
///
/// `bodies` holds each emitted graph with its substitution; a graph is also
/// visited unsubstituted, as the printer does, and its unresolved slots are
/// skipped.
pub(super) fn roots(
    struct_names: &[String],
    struct_instances: &[Ty],
    boxes: &[Ty],
    bodies: &[(&Function, BTreeMap<String, Ty>)],
) -> Vec<Ty> {
    let mut roots: Vec<Ty> = struct_names.iter().map(|name| Ty::struct_(name.clone())).collect();
    roots.extend(struct_instances.iter().cloned());
    roots.extend(boxes.iter().cloned());
    for (body, subst) in bodies {
        let declared = body
            .params
            .iter()
            .map(|param| &param.ty)
            .chain(body.locals.iter().map(|local| &local.ty));
        for ty in declared.chain(body.temps.iter()) {
            if ty.is_fixed_array() {
                roots.push(types::substitute(ty, subst));
            }
        }
    }
    roots
}

/// The cost of one node's inline drop from its children's costs, and whether
/// the node gets a helper.
fn node_cost(
    node: &PlanNode,
    children: &[usize],
    cost: &[Option<Cost>],
    cyclic: bool,
    leaf_limit: u64,
    depth_limit: usize,
) -> Cost {
    let mut leaves = node.direct;
    let mut depth = 0usize;
    let mut no_expression = node.own_no_expression || cyclic;
    for &child in children {
        let Some(child) = cost[child] else {
            continue;
        };
        no_expression |= child.no_expression;
        let (child_leaves, child_depth) = if child.helper { (1, 0) } else { (child.leaves, child.depth) };
        leaves = leaves.saturating_add(child_leaves);
        depth = depth.max(child_depth);
    }
    let (leaves, depth, helper) = match node.kind {
        NodeKind::Struct { helper_allowed } => {
            let depth = if node.owns { 1 + depth } else { 0 };
            let helper = helper_allowed && leaves > 0 && (leaves > leaf_limit || depth > depth_limit);
            (leaves, depth, helper)
        }
        NodeKind::Array { extents, count } => {
            let leaves = count.saturating_mul(leaves);
            (leaves, extents + depth, leaves > 0 && leaves > leaf_limit)
        }
        NodeKind::Growable => (leaves.saturating_add(1), 1 + depth, false),
    };
    Cost { leaves, depth, helper, no_expression }
}

/// The outcome of reaching a type in the recipe walk.
enum Entered {
    /// The type needs no new recipe: none, or an existing one.
    Done(Option<RecipeId>),
    /// A new recipe whose children are still to be walked.
    Open(Frame),
}

/// One recipe under construction in the walk.
struct Frame {
    id: RecipeId,
    ty: Ty,
    helper: bool,
    no_expression: bool,
    /// The children in walk order, with the field name of a struct's.
    children: Vec<(String, Ty)>,
    /// The recipe of each child walked so far.
    results: Vec<Option<RecipeId>>,
    next: usize,
}
