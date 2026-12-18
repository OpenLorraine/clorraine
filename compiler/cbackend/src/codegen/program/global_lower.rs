//! Module-initializer expression lowering and text intrinsic names.


use clc_front::backend::ast::{
    Expr, ExprKind, IntrinsicArg, Item,
    TemplatePiece,
};
use clc_front::backend::ir::{
    GlobalId, Place, PlaceBase, Projection, Value, ValueKind, TemplatePart,
};
use clc_front::backend::load::Module;
use clc_front::backend::types::Ty;

use super::super::Emitter;

use super::init_helpers::{callee_name, qualified_callee_name};

impl<'a> Emitter<'a> {
    /// The lowered spelling of a module-initializer `text` call.
    ///
    /// A module initializer has its own AST walk, so it cannot rely on the
    /// body lowering's `$text` canonicalization. This mirrors the type stage:
    /// the bare and `std.fmt` alias spellings are the intrinsic unless a real
    /// declaration of the spelling wins; the exact `std.fmt.text` path is the
    /// intrinsic unless a real declaration wins. A module-level/imported value
    /// head does not shadow the module path (MOD-13).
    pub(super) fn init_text_intrinsic_name(&self, module: &Module, callee: &Expr) -> Option<String> {
        let path: Vec<String> = match &callee.kind {
            ExprKind::Name(name) => {
                if module.decl(name).is_some_and(|decl| {
                    matches!(
                        decl.kind,
                        clc_front::backend::load::DeclKind::Global
                            | clc_front::backend::load::DeclKind::Const
                            | clc_front::backend::load::DeclKind::Func
                    )
                }) {
                    return None;
                }
                if module.items.iter().any(|item| {
                    matches!(
                        item,
                        Item::Ffi(block)
                            if block.decls.iter().any(|signature| signature.name == *name)
                    )
                }) {
                    return None;
                }
                if let Some(binding) = module.import(name) {
                    if !binding.poisoned
                        && binding.module == "std.fmt"
                        && binding.original == "text"
                    {
                        let target = self.modules.module("std.fmt")?;
                        if Self::declares_text(target) {
                            return None;
                        }
                        return Some("cl_text".to_owned());
                    }
                    return None;
                }
                if name == "text" {
                    vec!["std".to_owned(), "fmt".to_owned(), "text".to_owned()]
                } else {
                    return None;
                }
            }
            ExprKind::Qualified(path) => path.segments.clone(),
            _ => return None,
        };
        if path.len() != 3 || path[0] != "std" || path[1] != "fmt" || path[2] != "text" {
            return None;
        }
        let target = self.modules.module("std.fmt")?;
        if Self::declares_text(target) {
            return None;
        }
        Some("cl_text".to_owned())
    }

    /// True when a module declares `text` in any form.
    ///
    /// A function, global, type, or `ffi` signature of the spelling is a real
    /// declaration; the intrinsic must not displace it. This mirrors the type
    /// and ownership stages, which decline the intrinsic for any declaration.
    /// The loader records `ffi` signatures in the declaration table, so one
    /// lookup covers every form.
    pub(super) fn declares_text(module: &Module) -> bool {
        module.decl("text").is_some()
    }

    /// Lowers a module-initializer call the checker resolved as a conversion.
    ///
    /// The body lowering reads the checker's recorded cast set; a module
    /// initializer has its own AST walk, so it reads the same set. A module
    /// function, global, or import with the same written name was not recorded
    /// as a cast and keeps the call path.
    pub(super) fn lower_global_type_cast(
        &mut self,
        site: usize,
        module: &Module,
        args: &[clc_front::backend::ast::Arg],
        ty: &Ty,
    ) -> Option<ValueKind> {
        if !self.sema.type_casts().contains(&site) || ty.is_unknown() {
            return None;
        }
        if args.len() != 1 {
            return None;
        }
        let inner = self.lower_global(module, &args[0].value);
        Some(ValueKind::Cast {
            to: ty.display(),
            value: Box::new(inner),
        })
    }

    /// Lowers a module-level initializer expression to a typed IR value.
    ///
    /// Module initialization is a program-level phase, so it reuses the IR
    /// value renderer instead of the per-function body emitter. Only the forms
    /// an initializer can spell are built here; a global name, whether bare,
    /// field-projected, or written as a full module path, becomes a global
    /// place so the renderer spells its mangled symbol, and an enum member
    /// keeps its dotted path.
    pub(super) fn lower_global(&mut self, module: &Module, expr: &Expr) -> Value {
        let mut lowered = self.lower_global_node(module, expr);
        if lowered.occurrence.is_none() {
            lowered.occurrence = self.init_occurrence(expr);
        }
        lowered
    }

    /// The number in source pre-order of an expression of the module
    /// initializer being written.
    pub(super) fn init_occurrence(&self, expr: &Expr) -> Option<u32> {
        self.init_plan.and_then(|plan| plan.occurrence_number(expr as *const Expr as usize))
    }

    /// The value of one initializer expression, before its occurrence is
    /// recorded.
    pub(super) fn lower_global_node(&mut self, module: &Module, expr: &Expr) -> Value {
        let ty = self.expr_type(expr).unwrap_or_else(Ty::unknown);
        let kind = match &expr.kind {
            ExprKind::Int(value, _) => ValueKind::Int(*value as i128),
            ExprKind::Float(value) => ValueKind::Float(*value),
            ExprKind::Char(byte) => ValueKind::Char(*byte),
            ExprKind::Bool(value) => ValueKind::Bool(*value),
            ExprKind::Null => ValueKind::Null,
            ExprKind::Str(bytes) => ValueKind::Str(String::from_utf8_lossy(bytes).into_owned()),
            ExprKind::Name(name) => {
                match clc_front::backend::init_graph::resolve_name_global(self.modules, module, name) {
                    Some(global) => ValueKind::Place(
                        Place::global(GlobalId::new(global.module, global.name))
                            .with_type(ty.clone()),
                    ),
                    None => ValueKind::Path(vec![name.clone()]),
                }
            }
            ExprKind::Qualified(name) => {
                // A module function value names the function symbol, even
                // when an imported value shares the head's spelling. The
                // module path wins in a module initializer exactly as it does
                // in a function body.
                if let Some(info) = self.resolve_function(&name.segments.join(".")) {
                    if info.decl.type_params.is_empty() {
                        return Value::new(ty, ValueKind::Path(name.segments.clone()));
                    }
                }
                match clc_front::backend::init_graph::resolve_global(self.modules, module, name) {
                    Some(global) => {
                        let identity = GlobalId::new(global.module, global.name);
                        let projections =
                            global.fields.into_iter().map(Projection::Field).collect();
                        ValueKind::Place(Place {
                            base: PlaceBase::Global(identity),
                            projections,
                            ty: ty.clone(),
                        })
                    }
                    None => ValueKind::Path(name.segments.clone()),
                }
            }
            ExprKind::Member { base, name } => ValueKind::Member {
                base: Box::new(self.lower_global(module, base)),
                name: name.clone(),
            },
            ExprKind::Index { base, index } => ValueKind::Index {
                base: Box::new(self.lower_global(module, base)),
                index: Box::new(self.lower_global(module, index)),
            },
            ExprKind::Unary { op, operand } => ValueKind::Unary {
                op: *op,
                operand: Box::new(self.lower_global(module, operand)),
            },
            ExprKind::Binary { op, left, right } => ValueKind::Binary {
                op: *op,
                left: Box::new(self.lower_global(module, left)),
                right: Box::new(self.lower_global(module, right)),
            },
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => ValueKind::Cast {
                to: ty.display(),
                value: Box::new(self.lower_global(module, value)),
            },
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => ValueKind::Conditional {
                condition: Box::new(self.lower_global(module, condition)),
                then_value: Box::new(self.lower_global(module, then_value)),
                else_value: Box::new(self.lower_global(module, else_value)),
            },
            ExprKind::StructLiteral { name, fields, .. } => ValueKind::StructLit {
                name: name.segments.last().cloned().unwrap_or_default(),
                fields: fields
                    .iter()
                    .map(|field| (field.name.clone(), self.lower_global(module, &field.value)))
                    .collect(),
            },
            ExprKind::ArrayLiteral { elements, fill } => ValueKind::ArrayLit {
                elements: elements
                    .iter()
                    .map(|element| self.lower_global(module, element))
                    .collect(),
                fill: fill
                    .as_ref()
                    .map(|fill| Box::new(self.lower_global(module, fill))),
            },
            ExprKind::Unsafe(inner) => return self.lower_global(module, inner),
            ExprKind::IntrinsicCall { name, args } => {
                let mut values = Vec::new();
                let mut type_arg = None;
                for arg in args {
                    match arg {
                        IntrinsicArg::Expr(inner) => {
                            // `offsetof`'s field spelling is not a value read.
                            // A module binding of the same name must not turn
                            // it into a place whose name the C macro cannot
                            // spell.
                            if name == "offsetof" {
                                if let ExprKind::Name(field) = &inner.kind {
                                    values.push(Value::new(
                                        Ty::unknown(),
                                        ValueKind::Path(vec![field.clone()]),
                                    ));
                                    continue;
                                }
                            }
                            values.push(self.lower_global(module, inner));
                        }
                        IntrinsicArg::Type(written) => type_arg = Some(self.resolve_written(written)),
                    }
                }
                // The free `len` spelling folds a fixed-array operand exactly
                // as the dot spelling does: the extent is a structural
                // property, so the operand never materializes and its own
                // operands are never evaluated.
                if name == "len" && type_arg.is_none() {
                    if let [receiver] = values.as_slice() {
                        if let Some(extent) = self.fixed_array_len_extent(receiver) {
                            return Value::new(Ty::usize_ty(), ValueKind::Int(extent as i128));
                        }
                    }
                }
                let kind = if name == "len" && type_arg.is_none() && values.len() == 1 {
                    let operand = values.pop().expect("the len operand");
                    let form = clc_front::backend::ir::len_form(&self.resolved_value_ty(&operand));
                    ValueKind::Len {
                        value: Box::new(operand),
                        form,
                    }
                } else if name == "sizeof" {
                    match type_arg.clone() {
                        Some(ty) => ValueKind::SizeOf(ty),
                        None => ValueKind::Int(0),
                    }
                } else if name == "offsetof" {
                    match type_arg.clone() {
                        Some(ty) => ValueKind::OffsetOf {
                            ty,
                            field: values
                                .first()
                                .and_then(|value| match &value.kind {
                                    ValueKind::Path(path) => path.last().cloned(),
                                    ValueKind::Place(place) => match &place.base {
                                        PlaceBase::Local(name) | PlaceBase::Param(name) => {
                                            Some(name.clone())
                                        }
                                        _ => None,
                                    },
                                    _ => None,
                                })
                                .unwrap_or_default(),
                        },
                        None => ValueKind::Int(0),
                    }
                } else if matches!(
                    name.as_str(),
                    "readVolatile8"
                        | "readVolatile16"
                        | "readVolatile32"
                        | "writeVolatile8"
                        | "writeVolatile16"
                        | "writeVolatile32"
                ) {
                    let callee = match name.as_str() {
                        "readVolatile8" => "cl_volatile_read8",
                        "readVolatile16" => "cl_volatile_read16",
                        "readVolatile32" => "cl_volatile_read32",
                        "writeVolatile8" => "cl_volatile_write8",
                        "writeVolatile16" => "cl_volatile_write16",
                        "writeVolatile32" => "cl_volatile_write32",
                        _ => name.as_str(),
                    };
                    ValueKind::Call {
                        callee: callee.to_owned(),
                        type_args: Vec::new(),
                        args: values,
                        receiver: None,
                    }
                } else {
                    ValueKind::Intrinsic {
                        name: name.clone(),
                        args: values,
                        type_arg,
                    }
                };
                kind
            }
            ExprKind::Template(pieces) => {
                if pieces.iter().all(|piece| matches!(piece, TemplatePiece::Literal(_))) {
                    let text: String = pieces
                        .iter()
                        .filter_map(|piece| match piece {
                            TemplatePiece::Literal(bytes) => {
                                Some(String::from_utf8_lossy(bytes).into_owned())
                            }
                            TemplatePiece::Placeholder(_) => None,
                        })
                        .collect();
                    ValueKind::Str(text)
                } else {
                    ValueKind::TemplateBuild(
                        pieces
                            .iter()
                            .map(|piece| match piece {
                                TemplatePiece::Literal(bytes) => {
                                    TemplatePart::Literal(String::from_utf8_lossy(bytes).into_owned())
                                }
                                TemplatePiece::Placeholder(inner) => {
                                    let value = self.lower_global(module, inner);
                                    let form = clc_front::backend::ir::TextForm::for_type(&value.ty);
                                    TemplatePart::Placeholder {
                                        value,
                                        owned: false,
                                        form,
                                    }
                                }
                            })
                            .collect(),
                    )
                }
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                if let Some(cast) =
                    self.lower_global_type_cast(expr as *const Expr as usize, module, args, &ty)
                {
                    return Value::new(ty, cast);
                }
                if let Some(intrinsic) =
                    self.lower_global_intrinsic(module, callee, type_args, args)
                {
                    return intrinsic;
                }
                // A lambda-literal callee resolves to the lifted function the
                // ownership stage recorded for the node (a module initializer
                // has no enclosing body to lift it).
                if let ExprKind::Lambda { .. } = &callee.kind {
                    if let Some(&site) = self
                        .ownership
                        .init_lambdas()
                        .get(&(callee.as_ref() as *const Expr as usize))
                    {
                        let lambda_ty = self.expr_type(callee).unwrap_or_else(Ty::unknown);
                        let mut callable = Value::new(
                            lambda_ty,
                            ValueKind::Closure {
                                site,
                                captures: Vec::new(),
                            },
                        );
                        callable.occurrence = self.init_occurrence(callee);
                        return Value::new(
                            ty,
                            ValueKind::ClosureCall {
                                callable: Box::new(callable),
                                args: args
                                    .iter()
                                    .map(|arg| self.lower_global(module, &arg.value))
                                    .collect(),
                            },
                        );
                    }
                }
                // A func-typed global or field names the callable itself; the
                // callable carries its own signature, so the argument
                // conversions run exactly as a body call's.
                // A func-typed global or field names the callable itself; the
                // callable carries its own signature, so the argument
                // conversions run exactly as a body call's. Every other dot
                // call passes its receiver as the first argument, exactly as
                // the body's call lowering builds its list, and the inferred
                // instance key below must align with that list.
                // A real `std.fmt.text` ffi declaration wins over the
                // value-head field fallback in an initializer, exactly as it
                // does in a body.
                if let Some(ffi_name) = self.init_text_ffi_name(module, callee) {
                    let values: Vec<Value> = args
                        .iter()
                        .map(|arg| self.lower_global(module, &arg.value))
                        .collect();
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: ffi_name,
                            type_args: Vec::new(),
                            args: values,
                            receiver: None,
                        },
                    );
                }
                // Decide the compiler-known text conversion before the
                // callable fallback: a module-level `std` value must not turn
                // the module path into a field call (MOD-13). A real
                // std.fmt.text function/ffi/global makes the helper return
                // None and keeps the ordinary callable path.
                if let Some(text_name) = self.init_text_intrinsic_name(module, callee) {
                    let values: Vec<Value> = args
                        .iter()
                        .map(|arg| self.lower_global(module, &arg.value))
                        .collect();
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: text_name,
                            type_args: Vec::new(),
                            args: values,
                            receiver: None,
                        },
                    );
                }
                let callable = self.init_callable_value(module, callee);
                let receiver = match callable {
                    Some(_) => None,
                    None => self.global_dot_receiver(module, callee),
                };
                // A callee carrying its own callable, or a dot call's receiver,
                // keeps the simple member name; a module-qualified free
                // function keeps its whole path so the exact declaration is
                // reached.
                let name = if callable.is_some() || receiver.is_some() {
                    callee_name(callee).unwrap_or_default()
                } else {
                    qualified_callee_name(callee)
                };
                let resolved_type_args: Vec<Ty> = if callable.is_some() {
                    type_args
                        .iter()
                        .map(|ty| self.resolve_written(ty))
                        .collect()
                } else if !type_args.is_empty() {
                    type_args
                        .iter()
                        .map(|ty| self.resolve_written(ty))
                        .collect()
                } else {
                    // A call that writes no type arguments instantiates its
                    // generic callee with the ones the initializer's plan
                    // inferred.
                    self.init_plan
                        .map(|plan| plan.call_type_args(expr.span).to_vec())
                        .unwrap_or_default()
                };
                if let Some(callable) = callable {
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: callee_name(callee).unwrap_or_default(),
                            type_args: resolved_type_args,
                            args: args
                                .iter()
                                .map(|arg| self.lower_global(module, &arg.value))
                                .collect(),
                            receiver: Some(Box::new(callable)),
                        },
                    );
                }
                // An expression callee — a call result or a conditional over
                // func values — is the callable itself. Lower it as a value
                // and attach it as the call's receiver, so the emitted C calls
                // the value the callee produced instead of collapsing the
                // call into its arguments.
                if callee_name(callee).is_none() {
                    let callable = self.lower_global(module, callee);
                    return Value::new(
                        ty,
                        ValueKind::Call {
                            callee: String::new(),
                            type_args: resolved_type_args,
                            args: args
                                .iter()
                                .map(|arg| self.lower_global(module, &arg.value))
                                .collect(),
                            receiver: Some(Box::new(callable)),
                        },
                    );
                }
                // Any other dot call passes its receiver as the first
                // argument, like the body's dot-call path; a path that names a
                // module or a declared function has no receiver.
                let mut written_args: Vec<Value> = Vec::new();
                if let Some(receiver) = receiver {
                    written_args.push(receiver);
                }
                for arg in args {
                    written_args.push(self.lower_global(module, &arg.value));
                }
                ValueKind::Call {
                    callee: name,
                    type_args: resolved_type_args,
                    args: written_args,
                    receiver: None,
                }
            }
            ExprKind::Lambda { .. } => {
                // A lifted initializer lambda renders its function identity,
                // exactly as a body lambda's capture-less value does.
                match self
                    .ownership
                    .init_lambdas()
                    .get(&(expr as *const Expr as usize))
                {
                    Some(site) => ValueKind::Closure {
                        site: *site,
                        captures: Vec::new(),
                    },
                    None => ValueKind::Aggregate,
                }
            }
            _ => ValueKind::Aggregate,
        };
        Value::new(ty, kind)
    }

}
