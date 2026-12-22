//! Collects the declaration records the C backend reads.
//!
//! The collector runs once, after planning, over the loaded program. Each fact
//! is resolved the way its reader needs it: a signature in its own module with
//! constant extents folded, an `ffi` type from the written names alone, a
//! field through the type table.

use std::collections::BTreeSet;

use super::actions::ActionPlan;
use super::concrete::{ConcreteProgram, Origin};
use super::decls::{
    Declarations, EntryDecl, EnumDecl, FfiDecl, FfiId, FfiParameter, FieldDecl, FunctionDecl, FunctionId, GlobalDecl,
    ModuleDecl, ParameterDecl, StructDecl,
};
use super::resolutions;
use super::GlobalId;
use crate::ast::{self, Expr, ExprKind, IntrinsicArg, Item, TemplatePiece};
use crate::consts::ConstFolder;
use crate::load::{Loaded, Module};
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::types::{contains_param, int_literal_value, resolve_ty, resolve_ty_folded, view_element, Ty, TyKind};

/// Collects every declaration record of a planned program.
///
/// # Example
///
/// ```ignore
/// let program = concrete::prepare(loaded, sema, ownership)?;
/// let plan = actions::plan(loaded, sema, ownership, &program, false)?;
/// let declarations = declarations::collect(loaded, sema, ownership, &program, &plan);
/// ```
pub fn collect(
    loaded: &Loaded,
    sema: &SemaOutput,
    ownership: &OwnershipOutput,
    concrete: &ConcreteProgram,
    plan: &ActionPlan,
) -> Declarations {
    let mut declarations = Declarations::default();
    let mut handles = BTreeSet::new();
    for module in loaded.modules.values() {
        declarations.modules.push(ModuleDecl {
            name: module.name.clone(),
            embedded: module.embedded,
            span: module.decl_span,
        });
        let folded = |ty: &ast::Type, params: &[String]| resolve_ty_folded(ty, params, &sema.table, module, loaded);
        for item in &module.items {
            match item {
                Item::Func(decl) => {
                    let id = FunctionId { module: module.name.clone(), name: decl.name.clone() };
                    let type_params: Vec<String> = decl.type_params.iter().map(|param| param.name.clone()).collect();
                    declarations.functions.entry(id.clone()).or_insert_with(|| FunctionDecl {
                        params: decl
                            .params
                            .iter()
                            .map(|param| ParameterDecl {
                                name: param.name.clone(),
                                ty: folded(&param.ty, &type_params),
                                mode: param.mode,
                            })
                            .collect(),
                        returns: folded(&decl.returns, &type_params),
                        exported: decl.exported,
                        span: decl.span,
                        name_span: decl.name_span,
                        id,
                        type_params,
                    });
                }
                Item::Struct(decl) => {
                    declarations.structs.entry(decl.name.clone()).or_insert_with(|| struct_decl(decl, sema));
                }
                Item::Enum(decl) => {
                    declarations.enums.entry(decl.name.clone()).or_insert_with(|| EnumDecl {
                        name: decl.name.clone(),
                        typedef_backing: resolve_ty(&decl.backing, &[], &sema.table),
                        abi_backing: sema.table.enum_backing(&decl.name).cloned(),
                        members: enum_member_values(loaded, sema, module, decl),
                    });
                }
                Item::GlobalLet(decl) => {
                    declarations.globals.entry(GlobalId::new(&module.name, &decl.name)).or_insert_with(|| GlobalDecl {
                        ty: folded(&decl.ty, &[]),
                        volatile: decl.volatile,
                    });
                    initializer_slices(sema, &decl.value, declarations.initializer_slices.entry(module.name.clone()).or_default());
                }
                Item::GlobalConst(decl) => {
                    declarations.globals.entry(GlobalId::new(&module.name, &decl.name)).or_insert_with(|| GlobalDecl {
                        ty: folded(&decl.ty, &[]),
                        volatile: false,
                    });
                    initializer_slices(sema, &decl.value, declarations.initializer_slices.entry(module.name.clone()).or_default());
                }
                Item::Ffi(block) => {
                    for signature in &block.decls {
                        let id = FfiId { module: module.name.clone(), name: signature.name.clone() };
                        declarations.ffi_index.entry(id.clone()).or_insert(declarations.ffi.len());
                        declarations.ffi.push(FfiDecl {
                            id,
                            params: signature
                                .params
                                .iter()
                                .map(|param| FfiParameter {
                                    ty: resolve_ty(&param.ty, &[], &sema.table),
                                    mode: param.mode,
                                })
                                .collect(),
                            returns: resolve_ty(&signature.returns, &[], &sema.table),
                            name_span: signature.name_span,
                        });
                    }
                }
                Item::Handle(decl) => {
                    handles.insert(decl.name.clone());
                }
                _ => {}
            }
        }
    }
    declarations.handles = handles.into_iter().collect();
    declarations.init_order = init_order(loaded);
    resolutions::collect(&mut declarations, loaded, ownership, concrete, plan);
    declarations.entry = entry(&declarations, loaded, ownership, concrete);
    declarations
}

/// One struct's record. The type table resolves a field's imported alias in
/// the declaring module, which the written type alone cannot; a field the
/// table does not hold keeps its written type.
fn struct_decl(decl: &ast::StructDecl, sema: &SemaOutput) -> StructDecl {
    let type_params: Vec<String> = decl.type_params.iter().map(|param| param.name.clone()).collect();
    let resolved = sema.table.struct_fields(&decl.name);
    let fields = decl
        .fields
        .iter()
        .enumerate()
        .map(|(index, field)| FieldDecl {
            name: field.name.clone(),
            ty: resolved
                .and_then(|fields| fields.get(index))
                .map(|(_, ty)| ty.clone())
                .unwrap_or_else(|| resolve_ty(&field.ty, &type_params, &sema.table)),
            volatile: field.volatile,
        })
        .collect();
    StructDecl { name: decl.name.clone(), type_params, fields }
}

/// The folded value of every member of `decl`, in declaration order.
///
/// The sequence is folded with the declaring module's folder. The checker
/// already rejected a non-constant or out-of-range member; the literal
/// fallback keeps the record total when a diagnostic path reaches it.
fn enum_member_values(loaded: &Loaded, sema: &SemaOutput, module: &Module, decl: &ast::EnumDecl) -> Vec<(String, i128)> {
    let mut folder = ConstFolder::new(&sema.table, module, loaded).sharing(std::rc::Rc::clone(&sema.const_results));
    if let Some(values) = folder.enum_member_values(&decl.name) {
        return values;
    }
    let mut next: i128 = 0;
    decl.members
        .iter()
        .map(|member| {
            let value = member.value.as_ref().and_then(int_literal_value).unwrap_or(next);
            next = value + 1;
            (member.name.clone(), value)
        })
        .collect()
}

/// The modules in the order the generated entry point initializes them.
///
/// A module follows every module it imports or names in a global initializer,
/// transitively; independent modules follow their dotted names compared
/// byte-wise, so the order is deterministic. A dependency cycle was rejected
/// before; the walk stays total and appends the rest in name order.
fn init_order(loaded: &Loaded) -> Vec<String> {
    let dependencies = crate::init_graph::module_dependencies(loaded);
    let mut order: Vec<String> = Vec::new();
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let names: Vec<&str> = loaded.modules.keys().map(String::as_str).collect();
    while order.len() < names.len() {
        // The names are sorted, so the first ready one is the smallest.
        let ready = names.iter().copied().find(|name| {
            !done.contains(name) && dependencies.get(*name).is_none_or(|needs| needs.iter().all(|need| done.contains(need.as_str())))
        });
        let next: Vec<&str> = match ready {
            Some(name) => vec![name],
            None => names.iter().copied().filter(|name| !done.contains(name)).collect(),
        };
        for name in next {
            done.insert(name);
            order.push(name.to_owned());
        }
    }
    order
}

/// The function the C entry point calls: the one the name `main` stands for in
/// the module of the last body the backend writes.
fn entry(declarations: &Declarations, loaded: &Loaded, ownership: &OwnershipOutput, concrete: &ConcreteProgram) -> Option<EntryDecl> {
    let written = concrete.bodies().iter().rev().find_map(|body| match body.origin() {
        Origin::Declared { module, .. } | Origin::Instance { module, .. } => Some(module.clone()),
        Origin::Lifted { .. } => Some(ownership.functions[body.function()].module.clone()),
    });
    // Without any body, the last initializer written is the last one opened.
    let module = written
        .or_else(|| declarations.init_order.iter().rev().find(|name| ownership.initializer_functions.contains_key(*name)).cloned())
        .unwrap_or_default();
    let function = resolutions::Names::new(declarations, loaded).function(&module, "main")?;
    let span = declarations.functions.get(&function)?.span;
    Some(EntryDecl { function, span })
}

/// Records the element of every slice view `ty` spells, in walk order.
///
/// A function-pointer type spells its parameter and result types in C, so a
/// slice written only inside one still needs its typedef. A slice over a type
/// parameter has no concrete element; its instances add their own.
fn slice_elements(ty: &Ty, found: &mut Vec<Ty>) {
    match &ty.kind {
        TyKind::Array { element, extents } => {
            if extents.iter().any(Option::is_none) {
                let view = view_element(ty);
                if !contains_param(&view) {
                    found.push(view);
                }
            }
            slice_elements(element, found);
        }
        TyKind::Raw(inner) => slice_elements(inner, found),
        TyKind::Func(signature) => {
            for param in &signature.params {
                slice_elements(&param.ty, found);
            }
            slice_elements(&signature.returns, found);
        }
        _ => {}
    }
}

/// Records the slice elements a module initializer spells.
///
/// An initializer's own expression types appear in no signature, so an
/// initializer that builds a view is the only evidence of its element type. A
/// lambda body is lowered as its own function and collected there.
fn initializer_slices(sema: &SemaOutput, expr: &Expr, found: &mut Vec<Ty>) {
    if let Some(ty) = sema.expr_types.get(&(expr as *const Expr as usize)) {
        slice_elements(ty, found);
    }
    match &expr.kind {
        ExprKind::Call { callee, args, .. } => {
            initializer_slices(sema, callee, found);
            for arg in args {
                initializer_slices(sema, &arg.value, found);
            }
        }
        ExprKind::Index { base, index } => {
            initializer_slices(sema, base, found);
            initializer_slices(sema, index, found);
        }
        ExprKind::Member { base, .. } => initializer_slices(sema, base, found),
        ExprKind::Unary { operand, .. } => initializer_slices(sema, operand, found),
        ExprKind::Binary { left, right, .. } => {
            initializer_slices(sema, left, found);
            initializer_slices(sema, right, found);
        }
        ExprKind::Assign { target, value, .. } => {
            initializer_slices(sema, target, found);
            initializer_slices(sema, value, found);
        }
        ExprKind::Conditional { condition, then_value, else_value } => {
            initializer_slices(sema, condition, found);
            initializer_slices(sema, then_value, found);
            initializer_slices(sema, else_value, found);
        }
        ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => initializer_slices(sema, value, found),
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                initializer_slices(sema, &field.value, found);
            }
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            for element in elements {
                initializer_slices(sema, element, found);
            }
            if let Some(fill) = fill {
                initializer_slices(sema, fill, found);
            }
        }
        ExprKind::Unsafe(inner) => initializer_slices(sema, inner, found),
        ExprKind::IntrinsicCall { args, .. } => {
            for arg in args {
                match arg {
                    IntrinsicArg::Expr(inner) => initializer_slices(sema, inner, found),
                    // A written type argument such as `i32[]` needs its
                    // typedef like a value does. It is resolved from its
                    // written names alone.
                    IntrinsicArg::Type(written) => slice_elements(&resolve_ty(written, &[], &sema.table), found),
                }
            }
        }
        ExprKind::Template(pieces) => {
            for piece in pieces {
                if let TemplatePiece::Placeholder(inner) = piece {
                    initializer_slices(sema, inner, found);
                }
            }
        }
        _ => {}
    }
}
