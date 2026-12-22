//! Sizes, array extents, and module-level types, resolved in the order they
//! depend on each other.
//!
//! An array extent may measure a struct (`u8[sizeof(B)]`), read a constant
//! (`u32[N]`), read a module array's length (`u8[len(G)]`), or read an enum
//! member, and each of those may in turn depend on other extents. The table
//! build therefore leaves every written extent pending, builds a graph of
//! what depends on what, and resolves it one strongly connected component at
//! a time in reverse topological order, so every extent folds against final
//! sizes whatever the declaration order. A component with a cycle leaves its
//! extents unresolved and its structs unsized; the table records each
//! unresolved extent, so the type stage reports it as not constant even
//! where its own fold would measure around the cycle, and a struct that
//! contains itself by value is reported as a cycle.
//!
//! The nodes are:
//!
//! - a struct declaration, whose field types are written and, when it is not
//!   generic, whose size is recorded; it depends on the structs it holds by
//!   value and on its extents in by-value positions;
//! - a written extent with an expression, which depends on what the
//!   expression reads;
//! - a module-level `let` or `const`, whose type is written; it depends on its
//!   extents and, for a `const`, on what its value reads;
//! - an enum member, whose value depends on what it reads and on the members
//!   before it.
//!
//! An extent in a position that is not stored inline (inside a `Box`
//! element, a function pointer's signature, a slice element, or an argument
//! the struct does not hold by value) does not change the struct's size, so
//! it is not a dependency of the struct: `struct S { f: func(u8[sizeof(S)]):
//! u32; }` is not a cycle. `raw u8[N]` is an array of `N` pointers, stored
//! inline, so its extent is.

use std::collections::HashMap;

use crate::ast::{EnumDecl, Expr, ExprKind, IntrinsicArg, Item, StructDecl, Type, TypeKind};
use crate::ops::ScalarType;
use crate::consts::ConstFolder;
use crate::load::{DeclKind, Loaded, Module};

use super::super::facts::graph::Graph;
use super::super::facts::{ByValue, DeclFields};
use super::super::{Ty, TyKind};
use super::{resolve_ty_folded, resolve_ty_with, resolve_ty_with_alias, type_param_names, TypeTable};

/// One node of the size graph.
enum Node<'l> {
    /// A struct declaration.
    Struct {
        /// The declaration.
        decl: &'l StructDecl,
    },
    /// A written extent with an expression.
    Extent {
        /// The module the extent is written in.
        module: &'l Module,
        /// The extent expression.
        expr: &'l Expr,
        /// The field or module-level type the extent is written in.
        owner: Owner<'l>,
    },
    /// A module-level `let` or `const`.
    Global {
        /// The declaring module.
        module: &'l Module,
        /// The written type.
        ty: &'l Type,
        /// A `const`'s initializer, which a constant fold reads.
        value: Option<&'l Expr>,
    },
    /// One member of an enum declaration, whose value may read the members
    /// before it.
    Member {
        /// The declaring module.
        module: &'l Module,
        /// The enum declaration.
        decl: &'l EnumDecl,
        /// The member's position.
        index: usize,
    },
}

/// The written type an extent belongs to, which is written again as soon as
/// the extent is folded, so a later fold that reads it (an `offsetof`, a
/// `len`) sees the extents folded so far.
#[derive(Clone, Copy)]
enum Owner<'l> {
    /// Field `index` of a struct declaration.
    Field {
        /// The declaration.
        decl: &'l StructDecl,
        /// The field's position.
        index: usize,
    },
    /// The type of a module-level `let` or `const`.
    Global {
        /// The declared name.
        name: &'l str,
        /// The written type.
        ty: &'l Type,
    },
}

/// The size graph of one program and the lookups that build its edges.
struct SizeGraph<'l> {
    /// The nodes, in source order: modules in load order, then declarations,
    /// each followed by the extents written in it.
    nodes: Vec<Node<'l>>,
    /// The struct node of each struct name. A name declared twice (an error
    /// the type stage reports) keeps its last declaration, as the table does.
    structs: HashMap<&'l str, usize>,
    /// The node of each module-level `let` or `const`, by module and name.
    globals: HashMap<(&'l str, &'l str), usize>,
    /// The node of each enum member, by enum name and member name.
    members: HashMap<(&'l str, &'l str), usize>,
    /// The node of each extent expression, by address.
    extents: HashMap<usize, usize>,
}

/// The address an extent expression is keyed by.
fn address(expr: &Expr) -> usize {
    expr as *const Expr as usize
}

/// Collects every extent expression written anywhere in `ty`.
fn extent_exprs<'l>(ty: &'l Type, out: &mut Vec<&'l Expr>) {
    match &ty.kind {
        TypeKind::Array { element, extents } => {
            out.extend(extents.iter().filter_map(|extent| extent.size.as_ref()));
            extent_exprs(element, out);
        }
        TypeKind::Raw(inner) => extent_exprs(inner, out),
        TypeKind::Function { params, returns } => {
            for param in params {
                extent_exprs(&param.ty, out);
            }
            extent_exprs(returns, out);
        }
        TypeKind::Named { args, .. } => {
            for arg in args {
                extent_exprs(arg, out);
            }
        }
        TypeKind::Void
        | TypeKind::Scalar(_)
        | TypeKind::Str
        | TypeKind::CString
        | TypeKind::StaticStr
        | TypeKind::Error => {}
    }
}

/// Collects the extent expressions of `ty` that sit in by-value positions:
/// the extents of a fixed array stored inline, including one inside an
/// argument that a struct holds by value. `resolved` is the same type
/// resolved, which names the struct each argument belongs to; where the two
/// stop matching, nothing further is by value.
fn by_value_extents<'l>(ty: &'l Type, resolved: &Ty, by_value: &ByValue, out: &mut Vec<&'l Expr>) {
    match (&ty.kind, &resolved.kind) {
        (TypeKind::Array { element, extents }, TyKind::Array { element: inner, .. }) => {
            if extents.iter().all(|extent| extent.size.is_some()) {
                out.extend(extents.iter().filter_map(|extent| extent.size.as_ref()));
                by_value_extents(element, inner, by_value, out);
            }
        }
        (TypeKind::Named { args, .. }, TyKind::Struct(name, resolved_args)) => {
            for (position, (arg, resolved_arg)) in args.iter().zip(resolved_args).enumerate() {
                if by_value.holds(name, position) {
                    by_value_extents(arg, resolved_arg, by_value, out);
                }
            }
        }
        _ => {}
    }
}

impl<'l> SizeGraph<'l> {
    /// Creates the nodes of every declaration in `loaded`, in source order.
    fn nodes(loaded: &'l Loaded) -> Self {
        let mut graph = SizeGraph {
            nodes: Vec::new(),
            structs: HashMap::new(),
            globals: HashMap::new(),
            members: HashMap::new(),
            extents: HashMap::new(),
        };
        for module in loaded.modules.values() {
            for item in &module.items {
                let mut written: Vec<(&'l Expr, Owner<'l>)> = Vec::new();
                let mut collect = |ty: &'l Type, owner: Owner<'l>| {
                    let mut exprs = Vec::new();
                    extent_exprs(ty, &mut exprs);
                    written.extend(exprs.into_iter().map(|expr| (expr, owner)));
                };
                match item {
                    Item::Struct(decl) => {
                        graph.structs.insert(&decl.name, graph.nodes.len());
                        graph.nodes.push(Node::Struct { decl });
                        for (index, field) in decl.fields.iter().enumerate() {
                            collect(&field.ty, Owner::Field { decl, index });
                        }
                    }
                    Item::GlobalLet(decl) => {
                        graph.globals.insert((&module.name, &decl.name), graph.nodes.len());
                        graph.nodes.push(Node::Global {
                            module,
                            ty: &decl.ty,
                            value: None,
                        });
                        collect(&decl.ty, Owner::Global { name: &decl.name, ty: &decl.ty });
                    }
                    Item::GlobalConst(decl) => {
                        graph.globals.insert((&module.name, &decl.name), graph.nodes.len());
                        graph.nodes.push(Node::Global {
                            module,
                            ty: &decl.ty,
                            value: Some(&decl.value),
                        });
                        collect(&decl.ty, Owner::Global { name: &decl.name, ty: &decl.ty });
                    }
                    Item::Enum(decl) => {
                        for (index, member) in decl.members.iter().enumerate() {
                            graph.members.insert((&decl.name, &member.name), graph.nodes.len());
                            graph.nodes.push(Node::Member { module, decl, index });
                        }
                    }
                    Item::Func(_) | Item::Comptime(_) | Item::Handle(_) | Item::Ffi(_) | Item::Intrinsic(_) => {}
                }
                for (expr, owner) in written {
                    graph.extents.insert(address(expr), graph.nodes.len());
                    graph.nodes.push(Node::Extent { module, expr, owner });
                }
            }
        }
        graph
    }

    /// The edges of every node: what it depends on.
    fn edges(&self, table: &TypeTable) -> Graph {
        let mut graph = Graph::new(self.nodes.len());
        let mut deps = Vec::new();
        for (node, kind) in self.nodes.iter().enumerate() {
            deps.clear();
            match kind {
                Node::Struct { decl, .. } => {
                    if self.structs.get(decl.name.as_str()) != Some(&node) {
                        // A shadowed duplicate is never written to the table.
                        continue;
                    }
                    let resolved = table.struct_fields(&decl.name).unwrap_or(&[]);
                    let mut held = Vec::new();
                    let mut extents = Vec::new();
                    for (field, (_, ty)) in decl.fields.iter().zip(resolved) {
                        table.by_value.decls_held(ty, &mut held);
                        by_value_extents(&field.ty, ty, &table.by_value, &mut extents);
                    }
                    deps.extend(held.iter().filter_map(|name| self.structs.get(name).copied()));
                    deps.extend(extents.iter().filter_map(|expr| self.extents.get(&address(expr)).copied()));
                }
                Node::Extent { module, expr, .. } => self.expr_deps(expr, module, table, &mut deps),
                Node::Global { module, ty, value, .. } => {
                    let mut written = Vec::new();
                    extent_exprs(ty, &mut written);
                    deps.extend(written.iter().filter_map(|expr| self.extents.get(&address(expr)).copied()));
                    if let Some(value) = value {
                        self.expr_deps(value, module, table, &mut deps);
                    }
                }
                Node::Member { module, decl, index } => {
                    // A member without a value continues from the one before
                    // it, and every member is folded after the ones before.
                    if *index > 0 {
                        deps.push(node - 1);
                    }
                    if let Some(value) = &decl.members[*index].value {
                        self.expr_deps(value, module, table, &mut deps);
                    }
                }
            }
            for &dep in &deps {
                graph.add_edge(node, dep);
            }
        }
        graph
    }

    /// Collects the nodes a constant fold of `expr` in `module` reads.
    ///
    /// The rules mirror [`ConstFolder`]: a `sizeof` reads the structs its type
    /// holds by value and anything its own extents read; an `offsetof` reads
    /// only the fields up to the one it names; a `len` of a module array reads
    /// that array's type; a constant name reads the constant; an enum member
    /// reads that member, which reads the members before it.
    fn expr_deps(&self, expr: &Expr, module: &Module, table: &TypeTable, out: &mut Vec<usize>) {
        match &expr.kind {
            ExprKind::Unary { operand, .. } => self.expr_deps(operand, module, table, out),
            ExprKind::Binary { left, right, .. } => {
                self.expr_deps(left, module, table, out);
                self.expr_deps(right, module, table, out);
            }
            ExprKind::Cast { ty, value } => {
                self.type_deps(ty, module, table, out);
                self.expr_deps(value, module, table, out);
            }
            ExprKind::RawCast { value, .. } => self.expr_deps(value, module, table, out),
            ExprKind::Name(name) => match module.decl(name).map(|decl| decl.kind) {
                Some(DeclKind::Const) => out.extend(self.globals.get(&(module.name.as_str(), name.as_str())).copied()),
                Some(_) => {}
                None => {
                    if let Some(binding) = module.import(name).filter(|binding| !binding.poisoned) {
                        out.extend(self.globals.get(&(binding.module.as_str(), binding.original.as_str())).copied());
                    }
                }
            },
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                if table.is_enum(&name.segments[0]) {
                    let member = name.segments.last().map_or("", String::as_str);
                    out.extend(self.members.get(&(name.segments[0].as_str(), member)).copied());
                } else if let Some((last, head)) = name.segments.split_last() {
                    let owner = head.join(".");
                    out.extend(self.globals.get(&(owner.as_str(), last.as_str())).copied());
                }
            }
            ExprKind::IntrinsicCall { name, args } => match (name.as_str(), args.first()) {
                ("sizeof", Some(IntrinsicArg::Type(ty))) => self.type_deps(ty, module, table, out),
                ("offsetof", Some(IntrinsicArg::Type(ty))) => {
                    let field = match args.get(1) {
                        Some(IntrinsicArg::Expr(Expr { kind: ExprKind::Name(field), .. })) => Some(field.as_str()),
                        _ => None,
                    };
                    self.offset_deps(ty, field, module, table, out);
                }
                ("len", Some(IntrinsicArg::Expr(inner))) => {
                    if let ExprKind::Name(global) = &inner.kind {
                        out.extend(self.globals.get(&(module.name.as_str(), global.as_str())).copied());
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// Collects the nodes `offsetof(ty, field)` reads: the fields before
    /// `field`, whose sizes place it, and the structs `field` holds by value,
    /// whose alignment rounds it, and whatever the written type's own
    /// extents read.
    ///
    /// Neither a later field nor the named field's own extents move the
    /// field, so an extent of the struct may measure an earlier field's
    /// offset, or its own, without a cycle: `struct A { v: u32; w: u32;
    /// x: u8[offsetof(A, w)]; }` folds to 4, and `pad: u8[8 - offsetof(H,
    /// pad)]` pads a header. A field the struct does not declare reads the
    /// structs every field holds, since the fold measures them all before it
    /// fails; a type that is not a struct reads what `sizeof` would. The type
    /// stage reports both.
    fn offset_deps(&self, ty: &Type, field: Option<&str>, module: &Module, table: &TypeTable, out: &mut Vec<usize>) {
        let resolved = resolve_ty_with(ty, &[], table, &mut |_| Some(0));
        let declared = match &resolved.kind {
            TyKind::Struct(name, _) => self.structs.get(name.as_str()).and_then(|&node| match &self.nodes[node] {
                Node::Struct { decl, .. } => Some(*decl),
                _ => None,
            }),
            _ => None,
        };
        let (Some(decl), TyKind::Struct(name, args)) = (declared, &resolved.kind) else {
            self.type_deps(ty, module, table, out);
            return;
        };
        let fields = table.struct_fields(name).unwrap_or(&[]);
        let params = table.struct_type_params(name).unwrap_or(&[]);
        let named = field.and_then(|field| fields.iter().position(|(declared, _)| declared == field));
        let mut held = Vec::new();
        let mut extents = Vec::new();
        for (index, ((_, declared), written)) in fields.iter().zip(&decl.fields).enumerate() {
            if named.is_some_and(|named| index > named) {
                break;
            }
            table.by_value.decls_held(&super::super::substitute_instance(declared, params, args), &mut held);
            if named.is_some_and(|named| index < named) {
                by_value_extents(&written.ty, declared, &table.by_value, &mut extents);
            }
        }
        out.extend(held.iter().filter_map(|name| self.structs.get(name).copied()));
        out.extend(extents.iter().filter_map(|expr| self.extents.get(&address(expr)).copied()));
        let mut written = Vec::new();
        extent_exprs(ty, &mut written);
        for expr in written {
            self.expr_deps(expr, module, table, out);
        }
    }

    /// Collects the nodes measuring the written type `ty` reads: the structs
    /// it holds by value, and whatever its own extents read.
    fn type_deps(&self, ty: &Type, module: &Module, table: &TypeTable, out: &mut Vec<usize>) {
        // The folder resolves a measured type without import aliases or
        // type parameters; the dependency walk resolves it the same way.
        let resolved = resolve_ty_with(ty, &[], table, &mut |_| Some(0));
        let mut held = Vec::new();
        table.by_value.decls_held(&resolved, &mut held);
        out.extend(held.iter().filter_map(|name| self.structs.get(name).copied()));
        let mut written = Vec::new();
        extent_exprs(ty, &mut written);
        for expr in written {
            self.expr_deps(expr, module, table, out);
        }
    }
}

/// The folded value of every extent, by address: `Some(value)` once folded,
/// `None` when the fold failed or the extent lies in a cycle. An extent with
/// no entry is still pending.
type ExtentValues = HashMap<usize, Option<i128>>;

impl TypeTable {
    /// Resolves the written extents, the struct field types and sizes, and
    /// the module-level types in dependency order, then the function
    /// signatures against the finished table.
    ///
    /// On entry the struct fields and module-level types are resolved with
    /// every written extent pending (a fixed array of unknown length); each
    /// is written again as soon as its extent is folded. On return every
    /// extent is folded or, inside a cycle or when it is not constant,
    /// omitted, as an extent the folder cannot resolve always was, and its
    /// address is recorded, so the type stage reports it even where its own
    /// fold of the same written type succeeds.
    pub(super) fn resolve_sizes(&mut self, loaded: &Loaded) {
        self.by_value = self.by_value_of_fields();
        let sizes = SizeGraph::nodes(loaded);
        let graph = sizes.edges(self);
        let mut values = ExtentValues::new();
        for component in graph.components() {
            let cyclic = graph.is_cyclic(&component);
            for &node in &component {
                match &sizes.nodes[node] {
                    Node::Extent { module, expr, owner } => {
                        let value = if cyclic {
                            None
                        } else {
                            ConstFolder::for_extents(self, module, loaded).integer_at(expr, Some(ScalarType::Usize))
                        };
                        values.insert(address(expr), value);
                        if value.is_none() {
                            self.unfolded_extents.insert(address(expr));
                        }
                        self.write_owner(module, *owner, &sizes, &values);
                    }
                    Node::Struct { decl, .. } if sizes.structs.get(decl.name.as_str()) == Some(&node) => {
                        let measure = if cyclic || !decl.type_params.is_empty() {
                            None
                        } else {
                            let fields = self.struct_fields(&decl.name).unwrap_or(&[]);
                            self.layout
                                .fields(fields.iter().map(|(_, ty)| ty), &mut |ty| self.struct_measure(self.layout, ty), self)
                        };
                        if let Some(info) = self.structs.get_mut(&decl.name) {
                            info.measure = measure;
                            info.sized = true;
                            info.cyclic = cyclic;
                        }
                    }
                    Node::Struct { .. } | Node::Global { .. } | Node::Member { .. } => {}
                }
            }
        }
        // An extent left unfolded is a slice now, which stores nothing
        // inline. The fact is read again from the final field types, so the
        // cycle check sees the fields the type stage and the emitter see.
        if !self.unfolded_extents.is_empty() {
            self.by_value = self.by_value_of_fields();
        }
        self.building.set(false);
        self.resolve_signatures(loaded);
    }

    /// The by-value fact of the struct fields as they are written now.
    fn by_value_of_fields(&self) -> ByValue {
        let decls: Vec<DeclFields<'_>> = self
            .structs
            .iter()
            .map(|(name, info)| DeclFields {
                name,
                params: &info.type_params,
                fields: info.fields.iter().map(|(_, ty)| ty).collect(),
            })
            .collect();
        ByValue::compute(&decls)
    }

    /// Writes the field or module-level type an extent belongs to again, with
    /// the extents folded so far; a pending extent keeps a placeholder length,
    /// so its array stays fixed. A struct declaration the table does not keep
    /// (a duplicate name) is never written.
    fn write_owner(&mut self, module: &Module, owner: Owner<'_>, sizes: &SizeGraph<'_>, values: &ExtentValues) {
        match owner {
            Owner::Field { decl, index } => {
                let kept = sizes.structs.get(decl.name.as_str()).is_some_and(|&node| {
                    matches!(&sizes.nodes[node], Node::Struct { decl: kept, .. } if std::ptr::eq(*kept, decl))
                });
                if !kept {
                    return;
                }
                let params = type_param_names(&decl.type_params);
                let ty = self.resolve_with_values(&decl.fields[index].ty, &params, module, values);
                if let Some(field) = self.structs.get_mut(&decl.name).and_then(|info| info.fields.get_mut(index)) {
                    field.1 = ty;
                }
            }
            Owner::Global { name, ty } => {
                let resolved = self.resolve_with_values(ty, &[], module, values);
                if let Some(globals) = self.globals.get_mut(&module.name) {
                    globals.insert(name.to_owned(), resolved);
                }
            }
        }
    }

    /// Resolves a written type, reading each extent's folded value.
    fn resolve_with_values(&self, ty: &Type, params: &[String], module: &Module, values: &ExtentValues) -> Ty {
        let mut alias = |name: &str| module.import(name).map(|binding| binding.original.clone());
        resolve_ty_with_alias(
            ty,
            params,
            self,
            &mut |expr| values.get(&address(expr)).copied().unwrap_or(Some(0)),
            &mut alias,
            module.embedded && module.name == "std.mem",
        )
    }

    /// Resolves every function signature against the finished table, so a
    /// parameter's extent sees the final sizes of the structs it measures.
    fn resolve_signatures(&mut self, loaded: &Loaded) {
        for module in loaded.modules.values() {
            for item in &module.items {
                let (Item::Func(decl) | Item::Comptime(decl)) = item else {
                    continue;
                };
                let params = type_param_names(&decl.type_params);
                let signature = super::FuncSig {
                    params: decl
                        .params
                        .iter()
                        .map(|param| resolve_ty_folded(&param.ty, &params, self, module, loaded))
                        .collect(),
                    modes: decl.params.iter().map(|param| param.mode).collect(),
                    returns: resolve_ty_folded(&decl.returns, &params, self, module, loaded),
                    type_params: super::type_param_sigs(&decl.type_params, &params, self),
                };
                if let Some(module_functions) = self.functions.get_mut(&module.name) {
                    module_functions.insert(decl.name.clone(), signature);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::analysis::{analyze, Mode, SourceFile};
    use crate::diag::Diagnostics;
    use crate::parse::Parser;
    use crate::profile::Profile;
    use crate::span::SourceMap;
    use crate::types::AbiLayout;

    /// Parses and loads one module from source, with an empty `main`.
    fn load_source(source: &str) -> Loaded {
        let mut source_map = SourceMap::new();
        let mut diagnostics = Diagnostics::new(false, None);
        let source = format!("{source}func main(): i32 {{ return 0; }}\n");
        let id = source_map.add_file("test.clo".to_owned(), source);
        let program = Parser::new(&source_map, id, &mut diagnostics).parse_program();
        let loaded = crate::load::load(vec![(id, program)], &mut diagnostics);
        assert_eq!(diagnostics.error_count(), 0, "the test source must load");
        loaded
    }

    /// A short label for a size-graph node, for order assertions.
    fn label(node: &Node<'_>) -> String {
        match node {
            Node::Struct { decl, .. } => decl.name.clone(),
            Node::Extent { .. } => "extent".to_owned(),
            Node::Global { .. } => "global".to_owned(),
            Node::Member { decl, index, .. } => format!("{}.{}", decl.name, decl.members[*index].name),
        }
    }

    #[test]
    fn components_resolve_what_an_extent_measures_first() {
        let loaded = load_source(
            "module test;\nstruct A { buf: u8[sizeof(B)]; }\nstruct B { x: u32; c: u8[M]; }\nconst M: usize = sizeof(C);\nstruct C { a: u32; }\n",
        );
        let table = TypeTable::build(&loaded, AbiLayout::host());
        let sizes = SizeGraph::nodes(&loaded);
        let order: Vec<String> = sizes
            .edges(&table)
            .components()
            .into_iter()
            .map(|component| {
                assert_eq!(component.len(), 1, "the program has no cycle");
                label(&sizes.nodes[component[0]])
            })
            .collect();
        let position = |name: &str| order.iter().position(|label| label == name).expect("a node");
        assert!(position("C") < position("global"));
        assert!(position("global") < position("B"));
        assert!(position("B") < position("A"));
        assert_eq!(table.abi_size_of(&Ty::struct_("A")), Some(8));
        assert_eq!(table.struct_field("A", "buf"), Some(Ty::array(Ty::scalar(ScalarType::U8), vec![Some(8)])));
    }

    #[test]
    fn a_cycle_leaves_only_its_own_extents_and_structs_unresolved() {
        let loaded = load_source(
            "module test;\nconst N: usize = 4;\nstruct A { b: B; buf: u8[N]; }\nstruct B { a: A; }\nstruct S { f: func(u8[sizeof(S)]): u32; v: u32; }\nstruct R { p: raw u8[sizeof(R)]; }\n",
        );
        let table = TypeTable::build(&loaded, AbiLayout::host());
        assert_eq!(table.struct_field("A", "buf"), Some(Ty::array(Ty::scalar(ScalarType::U8), vec![Some(4)])));
        assert_eq!(table.size_of(&Ty::struct_("A")), None);
        assert_eq!(table.size_of(&Ty::struct_("B")), None);
        // An extent in a function pointer's signature does not change the
        // struct's size, so it measures the struct that holds it.
        assert_eq!(table.abi_size_of(&Ty::struct_("S")), Some(16));
        let Some(TyKind::Func(signature)) = table.struct_field("S", "f").map(|ty| ty.kind) else {
            panic!("S.f is a function pointer");
        };
        assert_eq!(signature.params[0].ty, Ty::array(Ty::scalar(ScalarType::U8), vec![Some(16)]));
        // An array of pointers is stored inline, so measuring the struct that
        // holds it is a cycle.
        assert_eq!(table.size_of(&Ty::struct_("R")), None);
    }

    #[test]
    fn an_offsetof_extent_reads_only_the_fields_up_to_the_one_it_names() {
        let loaded = load_source(
            "module test;\nstruct A { v: u32; w: u32; x: u8[offsetof(A, w)]; }\nstruct C { n: u8[2]; v: u32; w: u32; x: u8[offsetof(C, w)]; }\nstruct D { v: u32; x: u8[offsetof(D, w)]; w: u32; }\n",
        );
        let table = TypeTable::build(&loaded, AbiLayout::host());
        let bytes = |count| Some(Ty::array(Ty::scalar(ScalarType::U8), vec![Some(count)]));
        assert_eq!(table.struct_field("A", "x"), bytes(4));
        assert_eq!(table.abi_size_of(&Ty::struct_("A")), Some(12));
        // An earlier field's own extent is folded before the offset is read.
        assert_eq!(table.struct_field("C", "x"), bytes(8));
        // A field after the extent moves with it: the extent depends on
        // itself, so it is left unfolded for the type stage to report.
        assert_eq!(table.unfolded_extents.len(), 1, "only D's extent is left unfolded");
        assert!(table.struct_field("D", "x").is_some_and(|ty| ty.is_slice()));
    }

    #[test]
    fn an_offsetof_extent_of_its_own_field_pads_a_header_on_every_layout() {
        let source = "module test;\nstruct Hdr { magic: u32; len: u16; pad: u8[8 - offsetof(Hdr, pad)]; }\n";
        for layout in [AbiLayout::host(), AbiLayout::m68k()] {
            let loaded = load_source(source);
            let table = TypeTable::build(&loaded, layout);
            assert_eq!(table.struct_field("Hdr", "pad"), Some(Ty::array(Ty::scalar(ScalarType::U8), vec![Some(2)])));
            assert!(table.unfolded_extents.is_empty());
        }
    }

    #[test]
    fn an_enum_member_reads_only_the_members_before_it() {
        let loaded = load_source("module test;\nenum E: u32 { a = 4, b = sizeof(S) }\nstruct S { x: u8[usize(E.a)]; }\n");
        let table = TypeTable::build(&loaded, AbiLayout::host());
        let order: Vec<String> = SizeGraph::nodes(&loaded)
            .edges(&table)
            .components()
            .into_iter()
            .map(|component| {
                assert_eq!(component.len(), 1, "the program has no cycle");
                label(&SizeGraph::nodes(&loaded).nodes[component[0]])
            })
            .collect();
        let position = |name: &str| order.iter().position(|label| label == name).expect("a node");
        assert!(position("E.a") < position("S"));
        assert!(position("S") < position("E.b"));
        assert_eq!(table.struct_field("S", "x"), Some(Ty::array(Ty::scalar(ScalarType::U8), vec![Some(4)])));
    }

    #[test]
    fn a_measured_chain_keeps_every_instance_it_passed() {
        let mut source = String::from("module test;\nstruct S0<T> { v: T; }\n");
        for level in 1..=2000 {
            source.push_str(&format!("struct S{level}<T> {{ f: S{}<T>; }}\n", level - 1));
        }
        let loaded = load_source(&source);
        let table = TypeTable::build(&loaded, AbiLayout::host());
        let at = |level: usize| Ty::struct_with(format!("S{level}"), vec![Ty::scalar(ScalarType::U16)]);
        assert_eq!(table.size_of(&at(2000)), Some(2));
        // Every instance on the way is kept with its count, so measuring a
        // shallower level is a lookup.
        let kept = table.measures.borrow().get(&at(1000)).copied().flatten();
        assert_eq!(kept.map(|instance| instance.instances), Some(1001));
    }

    #[test]
    fn an_enum_backing_does_not_cache_a_size_read_before_the_size_pass() {
        let loaded = load_source(
            "module test;\nconst N: usize = 4;\nstruct W<T> { v: T; x: u8[N]; }\nenum E: u8[sizeof(W<u32>)] { a }\nstruct B { y: u8[sizeof(W<u32>)]; }\n",
        );
        let table = TypeTable::build(&loaded, AbiLayout::host());
        assert_eq!(table.struct_field("B", "y"), Some(Ty::array(Ty::scalar(ScalarType::U8), vec![Some(8)])));
        assert_eq!(table.enum_backing("E"), Some(&Ty::unknown()));
    }

    #[test]
    fn a_measure_does_not_depend_on_the_queries_before_it() {
        let mut source = String::from("module test;\nstruct S0<T> { v: T; }\n");
        for level in 1..=5000 {
            source.push_str(&format!("struct S{level}<T> {{ f: S{}<T>; }}\n", level - 1));
        }
        let loaded = load_source(&source);
        let table = TypeTable::build(&loaded, AbiLayout::host());
        let at = |level: usize| Ty::struct_with(format!("S{level}"), vec![Ty::scalar(ScalarType::U16)]);
        assert_eq!(table.size_of(&at(3000)), Some(2));
        // 5,001 instances pass the per-query budget whether or not 3,001 of
        // them were measured by the query before.
        assert_eq!(table.size_of(&at(5000)), None);
        assert_eq!(table.size_of(&at(3000)), Some(2));
    }

    #[test]
    fn the_by_value_fact_follows_held_arguments_only() {
        let loaded = load_source(
            "module test;\nstruct Array<T> { data: raw T; count: usize; }\nstruct W<T> { v: T; }\nstruct P<T> { p: raw T; }\nstruct H<T> { b: Box<T>?; }\nstruct Node { kids: Array<Node>; q: P<Node>; h: H<Node>; w: W<u32>; }\n",
        );
        let table = TypeTable::build(&loaded, AbiLayout::host());
        assert!(table.by_value.holds("W", 0));
        assert!(!table.by_value.holds("Array", 0));
        assert!(!table.by_value.holds("P", 0));
        assert!(!table.by_value.holds("H", 0));
        let mut held = Vec::new();
        for (_, field) in table.struct_fields("Node").expect("Node") {
            table.by_value.decls_held(field, &mut held);
        }
        assert_eq!(held, vec!["Array", "P", "H", "W"], "Node does not hold itself");
        assert!(table.size_of(&Ty::struct_("Node")).is_some());
    }

    #[test]
    fn the_build_keeps_only_final_measures() {
        let loaded = load_source(
            "module test;\nstruct W<T> { v: T; }\nstruct L<T> { v: T; n: L<T>; }\nstruct A { x: u8[sizeof(W<u32>)]; }\nstruct B { y: u8[sizeof(L<u8>)]; }\n",
        );
        let table = TypeTable::build(&loaded, AbiLayout::host());
        let measures = table.measures.borrow().clone();
        assert!(measures.get(&Ty::struct_with("W", vec![Ty::scalar(ScalarType::U32)])).is_some_and(Option::is_some));
        assert!(
            !measures.contains_key(&Ty::struct_with("L", vec![Ty::scalar(ScalarType::U8)])),
            "an unknown measure read during the build is not kept"
        );
        assert_eq!(table.size_of(&Ty::struct_with("L", vec![Ty::scalar(ScalarType::U8)])), None);
        assert!(
            table.measures.borrow().contains_key(&Ty::struct_with("L", vec![Ty::scalar(ScalarType::U8)])),
            "after the build an unknown measure is kept too"
        );
    }

    #[test]
    fn a_long_generic_chain_measures_without_recursion() {
        // A chain of generic declarations instantiated from its far end: each
        // instance holds the next one, so a recursive measure would use one
        // frame per declaration.
        let mut source = String::from("module test;\nstruct S0<T> { v: T; }\n");
        for level in 1..=3000 {
            source.push_str(&format!("struct S{level}<T> {{ f: S{}<T>; }}\n", level - 1));
        }
        let loaded = load_source(&source);
        let table = TypeTable::build(&loaded, AbiLayout::m68k());
        let deep = Ty::struct_with("S3000", vec![Ty::scalar(ScalarType::U16)]);
        assert_eq!(table.size_of(&deep), Some(2));
        assert_eq!(AbiLayout::host().size_of(&table, &deep), Some(2));
    }

    #[test]
    fn an_argument_held_behind_a_pointer_does_not_change_the_measure_key() {
        // Each level wraps the argument once more, but the leaf holds it
        // behind `raw`, so every level has one layout whatever the argument.
        let mut source = String::from("module test;\nstruct W<T> { v: T; }\nstruct S0<T> { p: raw T; n: u16; }\n");
        for level in 1..=200 {
            source.push_str(&format!("struct S{level}<T> {{ f: S{}<W<T>>; }}\n", level - 1));
        }
        let loaded = load_source(&source);
        let table = TypeTable::build(&loaded, AbiLayout::m68k());
        let deep = Ty::struct_with("S200", vec![Ty::scalar(ScalarType::U16)]);
        assert_eq!(table.size_of(&deep), Some(6), "a pointer and a u16, at any depth");
        // One kept measure per declaration, not one per wrapped argument.
        let kept = table.measures.borrow().len();
        assert!(kept <= 202, "{kept} measures kept");
        // An argument held inline still counts against the instance bounds.
        let mut inline = Ty::scalar(ScalarType::U16);
        for _ in 0..100 {
            inline = Ty::struct_with("W", vec![inline]);
        }
        assert_eq!(table.size_of(&Ty::struct_with("W", vec![inline])), None);
    }

    /// The `main.clo`-relative path of the repository root.
    fn repository() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The profile a recorded name selects.
    fn profile(name: &str) -> Profile {
        match name {
            "host" => Profile::Host,
            "hosted-amiga" => Profile::HostedAmiga,
            "hosted-amiga-13" => Profile::HostedAmiga13,
            "freestanding" => Profile::Freestanding,
            other => panic!("unknown profile {other}"),
        }
    }

    /// One size-table row per struct the program declares or instantiates:
    /// the layout, the type, its declared size, its ABI size and alignment,
    /// and each field's declared and ABI offset.
    fn size_rows(profile: Profile, path: String, text: String) -> Vec<String> {
        crate::stack::run_on_compiler_stack(move || {
            let analysis = analyze(profile, vec![SourceFile { path: path.clone(), text }], Mode::Full, true);
            let (sema, own) = analysis.typed.unwrap_or_else(|| panic!("{path} must type-check"));
            let loaded = analysis.loaded.expect("a loaded program");
            let table = &sema.table;
            let layout = AbiLayout::for_profile(profile);
            let layout_name = if layout == AbiLayout::host() { "host" } else { "m68k" };
            let mut types: Vec<Ty> = Vec::new();
            for module in loaded.modules.values() {
                for item in &module.items {
                    if let Item::Struct(decl) = item {
                        if decl.type_params.is_empty() {
                            types.push(Ty::struct_(decl.name.clone()));
                        }
                    }
                }
            }
            for instance in own.monomorphization.struct_instances() {
                types.push(Ty::struct_with(instance.name.clone(), instance.args.clone()));
            }
            let show = |value: Option<usize>| value.map_or("?".to_owned(), |value| value.to_string());
            types
                .iter()
                .map(|ty| {
                    let TyKind::Struct(name, _) = &ty.kind else {
                        unreachable!("only struct types are listed")
                    };
                    let fields: Vec<String> = table
                        .struct_fields(name)
                        .unwrap_or(&[])
                        .iter()
                        .map(|(field, _)| {
                            format!("{field}@{}/{}", show(table.offset_of(ty, field)), show(table.abi_offset_of(ty, field)))
                        })
                        .collect();
                    format!(
                        "{layout_name} {} packed={} abi={}/{} fields={}",
                        ty.display(),
                        show(table.size_of(ty)),
                        show(table.abi_size_of(ty)),
                        show(layout.align_of(table, ty)),
                        fields.join(",")
                    )
                })
                .collect()
        })
    }

    #[test]
    fn every_struct_of_the_emission_set_keeps_its_base_layout() {
        // The table was recorded from the compiler before sizes were resolved
        // in dependency order, over the corpus, the examples, the benchmarks,
        // and two layout fixtures, on every profile that accepts each program.
        let root = repository();
        let fixtures = root.join("compiler/tests/fixtures/deep_type_walks");
        let list = std::fs::read_to_string(fixtures.join("emission-set.txt")).expect("the emission set");
        let mut entries: Vec<(String, String)> = list
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(profile, file)| (profile.to_owned(), file.to_owned()))
            .collect();
        for name in ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"] {
            entries.push((name.to_owned(), "compiler/tests/fixtures/deep_type_walks/layout-zoo.clo".to_owned()));
        }
        for name in ["host", "hosted-amiga"] {
            entries.push((name.to_owned(), "compiler/tests/fixtures/deep_type_walks/heap-zoo.clo".to_owned()));
        }
        let mut rows = BTreeSet::new();
        for (name, file) in entries {
            let text = std::fs::read_to_string(root.join(&file)).unwrap_or_else(|err| panic!("{file}: {err}"));
            rows.extend(size_rows(profile(&name), file, text));
        }
        let expected = std::fs::read_to_string(fixtures.join("base-sizes.txt")).expect("the base size table");
        let expected: BTreeSet<String> = expected.lines().map(str::to_owned).collect();
        let missing: Vec<&String> = expected.difference(&rows).collect();
        let extra: Vec<&String> = rows.difference(&expected).collect();
        assert!(missing.is_empty() && extra.is_empty(), "layout drift:\nbase only: {missing:#?}\nhead only: {extra:#?}");
    }
}
