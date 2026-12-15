//! Drop and deleter emission for owned values.
//!
//! A drop releases a handle through its declared deleter and empties the place,
//! so a drop can never run twice on the same storage. An aggregate recurses
//! into the fields that own a value. This module also answers whether a type
//! owns anything at all, which decides whether an assignment needs a scratch
//! local and whether a scope needs a cleanup rung.
//!
//! A drop is emitted inline, as a path per owned leaf, until it would grow
//! past a size bound: a struct whose inline drop would release more than
//! [`DROP_HELPER_LEAVES`] leaves or reach deeper than [`DROP_HELPER_DEPTH`]
//! fields, or a fixed array whose elements would release more than
//! [`DROP_HELPER_LEAVES`] leaves, is released through one generated `static`
//! helper instead, and every drop of it calls that helper. A nested type that
//! has its own helper counts as one leaf, so each helper and each drop site
//! stays bounded and the emitted drop code is linear in the size of the type
//! graph. A struct whose drop reaches itself through a growable `Array<T>`
//! always gets a helper, so the drop's text is finite. The bounds were chosen
//! so every program the size of today's examples keeps its inline drops.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use clc_front::backend::borrow::is_view;
use clc_front::backend::ir::Place;
use clc_front::backend::types::Graph;
use clc_front::backend::types::{contains_param, substitute_instance, type_key, Ty, TyKind};

use super::Emitter;

/// The most leaves an inline drop of a struct or fixed array releases before
/// the type is released through a helper.
const DROP_HELPER_LEAVES: u64 = 64;

/// The most nested fields an inline drop of a struct follows before the
/// struct is released through a helper.
const DROP_HELPER_DEPTH: usize = 32;

/// The environment variable that, set to `1`, releases every droppable struct
/// and fixed array through a helper, so the test suites exercise the helper
/// path on every program.
const FORCE_DROP_HELPERS: &str = "CLORRAINE_FORCE_DROP_HELPERS";

/// The drop helpers a unit emits, and how each planned type is dropped.
#[derive(Default)]
pub(super) struct DropPlan {
    /// Every struct and fixed-array type the plan visited.
    entries: HashMap<Ty, PlanEntry>,
    /// The struct types released through a helper, by type key.
    structs: BTreeMap<String, Ty>,
    /// The fixed-array types released through a helper, by type key.
    arrays: BTreeMap<String, Ty>,
}

/// How one planned type is dropped.
#[derive(Clone, Copy)]
struct PlanEntry {
    /// True when the type is released through its helper.
    helper: bool,
    /// True when its inline drop has no expression form: it reaches a
    /// growable array whose elements need a drop, or a value with no
    /// expression drop such as a closure.
    no_expression: bool,
}

/// The shape of a type the plan visits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    /// A struct released field by field; `Array<T>` with a duplicable element
    /// is one too, but never gets a helper of its own.
    Struct { helper_allowed: bool },
    /// A fixed array whose element needs a drop, with the number of extents
    /// and of elements.
    Array { extents: usize, count: u64 },
    /// A growable `Array<T>` whose element needs a drop: its elements are
    /// released in a loop.
    Growable,
}

/// One visited type: what its inline drop releases directly and the nested
/// types it releases inline.
struct PlanNode {
    ty: Ty,
    kind: NodeKind,
    /// Handles and boxes released directly (per element for an array).
    direct: u64,
    /// True when some field or the element needs a drop.
    owns: bool,
    /// True when a part released directly has no expression drop.
    own_no_expression: bool,
    /// The nested struct and fixed-array types released inline, one per
    /// field (an array or growable array has at most one).
    children: Vec<Ty>,
}

/// The size of an inline drop: the leaves it releases and the longest field
/// path it spells.
#[derive(Clone, Copy)]
struct Cost {
    leaves: u64,
    depth: usize,
    helper: bool,
    no_expression: bool,
}

impl<'a> Emitter<'a> {
    /// Emits a null-safe drop of a place, recursing into owned struct fields.
    ///
    /// The drop empties the place it releases, so a place that is dropped twice
    /// does not release its value twice. That invariant matters most for a
    /// local in a loop body, whose per-iteration cleanup runs on each pass.
    pub(super) fn emit_drop(&mut self, place: &Place) {
        let c_name = self.place(place);
        let ty = self.resolved_place_ty(place);
        self.emit_drop_expr(&c_name, &ty);
    }

    /// Emits a null-safe drop of the C expression `c_name` of type `ty`.
    ///
    /// A handle is released through its deleter and then set to `NULL`; a
    /// struct recurses into each field that owns a value. A dropped place thus
    /// always ends in its empty state, so a later drop is a no-op.
    pub(super) fn emit_drop_expr(&mut self, c_name: &str, ty: &Ty) {
        // Only the outermost release of a value is one event; the field and
        // element releases it expands into belong to it.
        let outermost = self.shadow.as_ref().is_some_and(|recorder| recorder.depth == 0);
        let written = self.out.len();
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.depth += 1;
        }
        self.emit_drop_expr_inner(c_name, ty);
        if let Some(recorder) = self.shadow.as_mut() {
            recorder.depth -= 1;
        }
        // A release that writes no text (a closure whose environment lives
        // in the frame) is no event.
        if outermost && self.needs_drop(ty) && self.out.len() > written {
            self.shadow_release(c_name, ty);
        }
    }

    /// The release that [`Self::emit_drop_expr`] writes.
    fn emit_drop_expr_inner(&mut self, c_name: &str, ty: &Ty) {
        if let Some(call) = self.drop_helper_call(c_name, ty) {
            self.push(&format!("    {call};"));
            return;
        }
        match &ty.kind {
            TyKind::Handle(name) => {
                let deleter = self.deleter_symbol(name);
                let null = self.null_literal();
                self.push(&format!("    if ({c_name}) {{ {deleter}({c_name}); }}"));
                self.push(&format!("    {c_name} = {null};"));
            }
            // A box releases its pointee recursively through the generated
            // helper, then frees the block and empties the place.
            TyKind::Box(inner) => {
                let helper = format!("cl_box_drop__{}", type_key(inner));
                let null = self.null_literal();
                self.push(&format!("    if ({c_name}) {{ {helper}({c_name}); }}"));
                self.push(&format!("    {c_name} = {null};"));
            }
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                if self.needs_drop(element) {
                    let dims: Vec<usize> =
                        extents.iter().filter_map(|size| *size).collect();
                    self.emit_fixed_array_drop(c_name, element, &dims);
                }
            }
            TyKind::Struct(name, args) if name == "Array" && args.len() == 1 => {
                // The growable container owns its buffer and its elements, so it
                // releases the elements through the buffer before the generic
                // field walk frees the buffer. A duplicable element needs no
                // element pass, so it takes the ordinary field walk.
                let element = self.substitute(&args[0]);
                if self.needs_drop(&element) {
                    self.emit_growable_array_drop(c_name, &element);
                } else {
                    self.emit_struct_drop(c_name, name, args);
                }
            }
            TyKind::Struct(name, args) => self.emit_struct_drop(c_name, name, args),
            _ => {}
        }
    }

    /// Emits the drop of a struct by recursing into each owned field.
    ///
    /// The container special cases that handle their own storage do not call
    /// this, so a field is never released twice.
    pub(super) fn emit_struct_drop(&mut self, c_name: &str, name: &str, args: &[Ty]) {
        let fields = self
            .types
            .struct_fields(name)
            .map(<[(String, Ty)]>::to_vec)
            .unwrap_or_default();
        let params = self
            .types
            .struct_type_params(name)
            .unwrap_or(&[])
            .to_vec();
        for (field, declared) in fields {
            let field_ty = self.substitute(&substitute_instance(&declared, &params, args));
            if !self.needs_drop(&field_ty) {
                continue;
            }
            let base = suffix_base(c_name);
            self.emit_drop_expr(&format!("{base}.{}", super::member_c_name(&field)), &field_ty);
        }
    }

    /// Emits the drop of a fixed array one extent per level.
    ///
    /// The C declaration keeps every extent (`ClString grid[2][2]`), so each
    /// level indexes one dimension; a flattened index would name a row, not an
    /// element. The base element is dropped at the deepest level.
    fn emit_fixed_array_drop(&mut self, c_name: &str, element: &Ty, extents: &[usize]) {
        match extents.split_first() {
            None => self.emit_drop_expr(c_name, element),
            Some((head, tail)) => {
                for index in 0..*head {
                    let base = suffix_base(c_name);
                    self.emit_fixed_array_drop(&format!("{base}[{index}]"), element, tail);
                }
            }
        }
    }

    /// Emits the drop of a growable `Array<T>`: its elements through the buffer,
    /// then the buffer itself.
    ///
    /// The buffer pointer is read once and the `data` guard makes an already
    /// dropped array a no-op, so a second drop never reads a freed buffer. The
    /// loop locals are unique, so a user local of the same name is not shadowed.
    fn emit_growable_array_drop(&mut self, c_name: &str, element: &Ty) {
        let data = format!("{c_name}.data");
        let element_c = super::types::c_type(element, self.types);
        let elems = self.unique_local("__cl_elems");
        let index = self.unique_local("__cl_i");
        self.push(&format!("    if ({data}) {{"));
        self.push(&format!(
            "        {element_c} *{elems} = ({element_c} *)cl_buffer_ptr({data});"
        ));
        self.push(&format!("        usize {index} = 0;"));
        self.push(&format!("        while ({index} < {c_name}.count) {{"));
        self.emit_drop_expr(&format!("{elems}[{index}]"), element);
        self.push(&format!("            {index} = {index} + 1;"));
        self.push("        }");
        self.emit_drop_expr(&data, &Ty::handle("Buffer"));
        self.push(&format!("        {c_name}.count = 0;"));
        self.push("    }");
    }

    /// Renders a null-safe drop of a C lvalue as an expression.
    ///
    /// A drop that must embed inside an expression — a guarded operand
    /// re-materialized on a conditional path — cannot be a statement. A handle
    /// becomes `(x ? (deleter(x), x = NULL) : 0)`; a fixed array joins its
    /// element drops with commas; a struct joins its owned fields. Returns
    /// `None` when the shape has no expression form (a growable array's
    /// element loop), so the caller leaves the value as it is.
    pub(super) fn drop_expr_text(&self, c_name: &str, ty: &Ty) -> Option<String> {
        // Only the outermost rendered release is one event; it counts once
        // its text is written.
        let depth = self.shadow_text_depth.get();
        self.shadow_text_depth.set(depth + 1);
        let text = self.drop_expr_text_at(c_name, ty);
        self.shadow_text_depth.set(depth);
        if depth == 0 {
            if let Some(text) = &text {
                if text != "0" && self.needs_drop(ty) {
                    self.shadow_pend_release(text, c_name, ty);
                }
            }
        }
        text
    }

    /// The text [`Self::drop_expr_text`] renders.
    fn drop_expr_text_at(&self, c_name: &str, ty: &Ty) -> Option<String> {
        if let Some(entry) = self.drop_plan().entries.get(ty).filter(|entry| entry.helper) {
            if entry.no_expression {
                return None;
            }
            return self.drop_helper_call(c_name, ty);
        }
        match &ty.kind {
            TyKind::Handle(name) => {
                let deleter = self.deleter_symbol(name);
                let null = self.null_literal();
                Some(format!(
                    "({c_name} ? ({deleter}({c_name}), {c_name} = {null}) : 0)"
                ))
            }
            // A box releases its pointee through the generated helper, then
            // frees the block and empties the place.
            TyKind::Box(inner) => {
                let helper = format!("cl_box_drop__{}", type_key(inner));
                let null = self.null_literal();
                Some(format!(
                    "({c_name} ? ({helper}({c_name}), {c_name} = {null}) : 0)"
                ))
            }
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                if !self.needs_drop(element) {
                    return Some("0".to_owned());
                }
                let dims: Vec<usize> = extents.iter().filter_map(|size| *size).collect();
                self.fixed_array_drop_expr(c_name, element, &dims)
            }
            // A growable container whose element needs no drop releases its
            // buffer and resets the count as one expression, so a guarded
            // operand can drop the previous value before re-materializing it.
            // The element loop has no C expression form, so a drop-needing
            // element keeps the null form and the caller skips the drop.
            TyKind::Struct(name, args) if name == "Array" && args.len() == 1 => {
                let element = self.substitute(&args[0]);
                if self.needs_drop(&element) {
                    return None;
                }
                let data = format!("{c_name}.data");
                let deleter = self.deleter_symbol("Buffer");
                let null = self.null_literal();
                Some(format!(
                    "({data} ? ({deleter}({data}), {data} = {null}, {c_name}.count = 0) : 0)"
                ))
            }
            TyKind::Struct(name, args) => self.struct_drop_expr(c_name, name, args),
            _ => None,
        }
    }

    /// Renders the element drops of a fixed array as one comma expression.
    fn fixed_array_drop_expr(&self, c_name: &str, element: &Ty, extents: &[usize]) -> Option<String> {
        match extents.split_first() {
            None => self.drop_expr_text(c_name, element),
            Some((head, tail)) => {
                let mut parts = Vec::new();
                for index in 0..*head {
                    let base = suffix_base(c_name);
                    parts.push(self.fixed_array_drop_expr(
                        &format!("{base}[{index}]"),
                        element,
                        tail,
                    )?);
                }
                Some(parts.join(", "))
            }
        }
    }

    /// Renders the owned fields of a struct as one comma expression.
    fn struct_drop_expr(&self, c_name: &str, name: &str, args: &[Ty]) -> Option<String> {
        let fields = self
            .types
            .struct_fields(name)
            .map(<[(String, Ty)]>::to_vec)
            .unwrap_or_default();
        let params = self
            .types
            .struct_type_params(name)
            .unwrap_or(&[])
            .to_vec();
        let mut parts = Vec::new();
        for (field, declared) in fields {
            let field_ty = self.substitute(&substitute_instance(&declared, &params, args));
            if !self.needs_drop(&field_ty) {
                continue;
            }
            let base = suffix_base(c_name);
            parts.push(self.drop_expr_text(&format!("{base}.{}", super::member_c_name(&field)), &field_ty)?);
        }
        if parts.is_empty() {
            Some("0".to_owned())
        } else {
            Some(parts.join(", "))
        }
    }

    /// True when a value of this type can use the assignment scratch local to
    /// release its old value.
    ///
    /// This refines [`Self::needs_drop`]. A fixed array is owned and drops its
    /// elements, but it has no arm here: the scratch local would be a C array,
    /// which cannot be assigned, so a fixed-array assignment is routed to its
    /// own byte-copy path before this decision is reached. That path keeps the
    /// old value with a byte copy of its own, so the no-scratch answer here
    /// stays correct. A struct is assignable whatever its fields are, so a
    /// struct that needs a drop — including one whose only owners sit in a
    /// fixed-array field — releases its old value on replacement.
    pub(super) fn emits_drop(&self, ty: &Ty) -> bool {
        self.needs_drop(ty) && (self.types.emits_drop(ty) || matches!(ty.kind, TyKind::Struct(..)))
    }

    /// True when a value of this type needs a drop.
    pub(super) fn needs_drop(&self, ty: &Ty) -> bool {
        !self.types.duplicable(ty)
            && !is_view(ty)
            && !ty.is_unknown()
            && !ty.is_param()
            && !ty.is_void()
    }

    /// The call that releases the value at `c_name` of type `ty` through its
    /// helper, when the plan gives it one.
    ///
    /// A struct helper takes the struct's address. An array helper takes the
    /// array itself, which converts to a pointer to its first element (or
    /// row) whether it is an array object or an array parameter the C
    /// declaration has already turned into a pointer. Every helper returns
    /// 0, so the call is also a complete operand of a comma expression.
    fn drop_helper_call(&self, c_name: &str, ty: &Ty) -> Option<String> {
        self.drop_plan().entries.get(ty).filter(|entry| entry.helper)?;
        Some(match &ty.kind {
            TyKind::Array { .. } => format!("cl_drop_arr__{}({c_name})", type_key(ty)),
            _ => format!("cl_drop__{}(&({c_name}))", type_key(ty)),
        })
    }

    /// The drop plan of this unit, computed once.
    pub(super) fn drop_plan(&self) -> &DropPlan {
        self.drop_plan_cache.get_or_init(|| self.compute_drop_plan())
    }

    /// The struct types and fixed-array types released through a helper, by
    /// type key.
    pub(super) fn planned_drop_helpers(&self) -> (Vec<(String, Ty)>, Vec<(String, Ty)>) {
        let plan = self.drop_plan();
        let structs = plan.structs.iter().map(|(key, ty)| (key.clone(), ty.clone())).collect();
        let arrays = plan.arrays.iter().map(|(key, ty)| (key.clone(), ty.clone())).collect();
        (structs, arrays)
    }

    /// Decides, before any emission, which types are released through a
    /// helper.
    ///
    /// The roots are every emitted struct, every boxed element, and the
    /// fixed-array type of every parameter, local, and temporary of every
    /// emitted body. The nested types each one releases inline are found
    /// with a work list; the cycles among them (a struct that reaches itself
    /// through a growable array) give every struct on them a helper; then the
    /// rest, an acyclic graph, is costed bottom-up with an explicit stack, so
    /// a chain of any length costs heap memory, never compiler stack.
    fn compute_drop_plan(&self) -> DropPlan {
        let forced = std::env::var_os(FORCE_DROP_HELPERS).is_some_and(|value| value == "1");
        self.compute_drop_plan_with(forced)
    }

    /// The drop plan with the ordinary bounds, or with every droppable
    /// struct and fixed array given a helper when `forced` is set.
    pub(super) fn compute_drop_plan_with(&self, forced: bool) -> DropPlan {
        let (leaf_limit, depth_limit) = if forced { (0, 0) } else { (DROP_HELPER_LEAVES, DROP_HELPER_DEPTH) };
        let mut nodes: Vec<PlanNode> = Vec::new();
        let mut index: HashMap<Ty, usize> = HashMap::new();
        let mut work: Vec<Ty> = self.drop_plan_roots();
        work.reverse();
        while let Some(ty) = work.pop() {
            if index.contains_key(&ty) || contains_param(&ty) || ty.is_unknown() {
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
            // A drop of one row of a fixed array (`grid[i]`) drops the
            // array with its first extent removed.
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
        // Every cycle runs through a named struct, because a growable or
        // fixed array cannot contain itself; a helper on each such struct
        // ends every inline drop.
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
        let mut plan = DropPlan::default();
        for (node, cost) in nodes.into_iter().zip(cost) {
            let cost = cost.unwrap_or(Cost { leaves: 0, depth: 0, helper: false, no_expression: true });
            if cost.helper {
                let key = type_key(&node.ty);
                match node.kind {
                    NodeKind::Array { .. } => plan.arrays.insert(key, node.ty.clone()),
                    _ => plan.structs.insert(key, node.ty.clone()),
                };
            }
            plan.entries.insert(node.ty, PlanEntry { helper: cost.helper, no_expression: cost.no_expression });
        }
        plan
    }

    /// The types whose drops the plan starts from.
    fn drop_plan_roots(&self) -> Vec<Ty> {
        let mut roots: Vec<Ty> = Vec::new();
        for &decl in self.structs.values() {
            if decl.type_params.is_empty() {
                roots.push(Ty::struct_(decl.name.clone()));
            }
        }
        for instance in self.ownership.struct_instances() {
            roots.push(Ty::struct_with(instance.name.clone(), instance.args.clone()));
        }
        roots.extend(self.ownership.boxes().iter().cloned());
        let mut bodies: Vec<(&clc_front::backend::ir::Function, BTreeMap<String, Ty>)> = Vec::new();
        for function in self.ownership.functions() {
            bodies.push((function, BTreeMap::new()));
        }
        for instance in self.ownership.instances() {
            let Some(info) = self.first_function_by_name(&instance.function) else {
                continue;
            };
            let Some(body) = self.bodies.get(&info.module).and_then(|module| module.get(&info.decl.name)).copied() else {
                continue;
            };
            bodies.push((body, self.instance_subst(info.decl, &instance.args)));
        }
        bodies.extend(self.lifted_root_bodies());
        for (body, subst) in bodies {
            let declared = body.params.iter().map(|param| &param.ty).chain(body.locals.iter().map(|local| &local.ty));
            for ty in declared.chain(body.temps.iter()) {
                if ty.is_fixed_array() {
                    roots.push(super::substitute_in(ty, &subst));
                }
            }
        }
        roots
    }

    /// Each lifted lambda's body with the substitution it is written under:
    /// once with none when shared, once per recorded enclosing instance when
    /// its types mention an enclosing parameter, each (site, instance) once.
    fn lifted_root_bodies(&self) -> Vec<(&'a clc_front::backend::ir::Function, BTreeMap<String, Ty>)> {
        let mut bodies = Vec::new();
        let mut seen: BTreeSet<(usize, Option<String>)> = BTreeSet::new();
        for function in self.ownership.functions() {
            let Some(site) = function.lambda_site else {
                continue;
            };
            let enclosing = function.enclosing.as_deref().and_then(|name| self.first_function_by_name(name)).map(|info| info.decl);
            let specialized = enclosing
                .is_some_and(|decl| clc_front::backend::own::lifted_needs_specialization(function, decl, self.sema.closures()));
            if !specialized {
                if seen.insert((site, None)) {
                    bodies.push((function, BTreeMap::new()));
                }
                continue;
            }
            let Some(decl) = enclosing else {
                continue;
            };
            for specialization in self.ownership.lifted_specializations() {
                if specialization.site == site && seen.insert((site, Some(self.instance_typekey(&specialization.args)))) {
                    bodies.push((function, self.instance_subst(decl, &specialization.args)));
                }
            }
        }
        bodies
    }

    /// The node of a type whose drop the plan sizes, or `None` for a type
    /// with no inline drop of its own (a handle, a box, a view).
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
            if !self.needs_drop(&part) {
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
                if !self.needs_drop(element) {
                    return None;
                }
                let count = extents.iter().fold(1u64, |count, extent| count.saturating_mul(extent.unwrap_or(0) as u64));
                node.kind = NodeKind::Array { extents: extents.len(), count };
                part(&mut node, (**element).clone());
            }
            TyKind::Struct(name, args) if name == "Array" && args.len() == 1 => {
                let element = self.substitute(&args[0]);
                if self.needs_drop(&element) {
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

    /// The field types of a struct instance, in declaration order, as its
    /// drop substitutes them.
    fn drop_fields(&self, name: &str, args: &[Ty]) -> Vec<Ty> {
        let params = self.types.struct_type_params(name).unwrap_or(&[]);
        self.types
            .struct_fields(name)
            .unwrap_or(&[])
            .iter()
            .map(|(_, declared)| self.substitute(&substitute_instance(declared, params, args)))
            .collect()
    }

    /// The C symbol of a handle's deleter.
    ///
    /// The identity was resolved once in the handle's declaring module, so an
    /// ordinary function mangles its own module and an `ffi` function keeps
    /// its C name. A dotted written name is never passed to either spelling.
    fn deleter_symbol(&self, handle: &str) -> String {
        if handle == "String" {
            return "FreeString".to_owned();
        }
        let identity = self
            .ownership
            .deleter_identities()
            .get(handle)
            .unwrap_or_else(|| panic!("handle '{handle}' has no resolved deleter"));
        if identity.ffi {
            identity.name.clone()
        } else {
            self.function_symbol(&identity.module, &identity.name)
        }
    }
}

/// The cost of one node's inline drop from its children's costs, and
/// whether the node gets a helper.
fn node_cost(node: &PlanNode, children: &[usize], cost: &[Option<Cost>], cyclic: bool, leaf_limit: u64, depth_limit: usize) -> Cost {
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

/// The base a field or element suffix appends to.
///
/// A suffix binds tighter than a unary operator, so a base that is not a
/// primary or postfix expression — the dereferenced element-store target
/// `*(&(out[i]))` — must be parenthesized before `.field` or `[index]` is
/// appended; the target otherwise parses as `*((&(out[i])).a)`, which the
/// strict C build rejects. Identifier, member, index, and already
/// parenthesized bases keep their existing spelling, so every other emitted
/// drop stays byte-identical.
fn suffix_base(c_name: &str) -> String {
    if c_name.starts_with('*') || c_name.starts_with('&') {
        format!("({c_name})")
    } else {
        c_name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::suffix_base;

    #[test]
    fn suffix_bases_are_grouped_only_when_they_are_not_primary() {
        // A dereferenced store target needs grouping before a suffix append.
        assert_eq!(suffix_base("*(&(out[i]))"), "(*(&(out[i])))");
        assert_eq!(suffix_base("&(p.a)"), "(&(p.a))");
        // Identifier, member, index, and parenthesized bases are unchanged.
        assert_eq!(suffix_base("s"), "s");
        assert_eq!(suffix_base("p.a"), "p.a");
        assert_eq!(suffix_base("rows[0]"), "rows[0]");
        assert_eq!(suffix_base("(*__cl_tmp0)"), "(*__cl_tmp0)");
    }
}
