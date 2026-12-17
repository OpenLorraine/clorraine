//! Module-initializer intrinsic, callable and projected-read lowering.


use clc_front::backend::ast::{
    Expr, ExprKind,
};
use clc_front::backend::ir::{
    GlobalId, Place, PlaceBase, Projection, RawViewKind, Value, ValueKind,
};
use clc_front::backend::load::Module;
use clc_front::backend::types::{view_type, Ty, TyKind};

use super::super::Emitter;

use super::init_helpers::{qualified_callee_name};

impl<'a> Emitter<'a> {
    /// The `std.fmt.text` ffi signature a module-initializer callee names.
    ///
    /// A real `ffi` declaration wins over the value-head field fallback,
    /// exactly as it does in a body. Only the exact `std.fmt.text` path and
    /// its imported aliases resolve.
    pub(super) fn init_text_ffi_name(&self, module: &Module, callee: &Expr) -> Option<String> {
        let (module_name, simple) = match &callee.kind {
            ExprKind::Name(name) => {
                let binding = module.import(name)?;
                if binding.poisoned {
                    return None;
                }
                (binding.module.clone(), binding.original.clone())
            }
            ExprKind::Qualified(path) if path.segments.len() >= 2 => {
                let simple = path.segments.last()?.clone();
                let module_name = path.segments[..path.segments.len() - 1].join(".");
                (module_name, simple)
            }
            _ => return None,
        };
        if module_name != "std.fmt" || simple != "text" {
            return None;
        }
        self.ffi_functions
            .get(&(module_name.clone(), simple.clone()))?;
        // Keep the qualified spelling so the emitter resolves this ffi, not a
        // same-named function of the initializing module.
        Some(format!("{module_name}.{simple}"))
    }

    /// The callable value a func-typed callee names, carrying its signature.
    ///
    /// Mirrors the body's call resolution: a bare or qualified name resolving
    /// to a func-typed module global, or a value projection resolving to a
    /// func-typed field, is the callable; the value's type is the resolved
    /// func signature, so the call renders through the callable and the
    /// argument conversions apply. A declared function path and a module path
    /// are not callables — they keep the named-call lowering.
    pub(super) fn init_callable_value(&mut self, module: &Module, callee: &Expr) -> Option<Value> {
        let global = match &callee.kind {
            ExprKind::Name(name) => {
                clc_front::backend::init_graph::resolve_name_global(self.modules, module, name)
            }
            ExprKind::Qualified(name) => {
                clc_front::backend::init_graph::resolve_global(self.modules, module, name)
            }
            _ => None,
        };
        if let Some(global) = global {
            let identity = GlobalId::new(global.module, global.name);
            if let Some(info) = self.globals.get(&identity) {
                let func_ty = self.substitute(&info.ty);
                if matches!(func_ty.kind, TyKind::Func(_)) {
                    let mut callable = Value::new(
                        func_ty.clone(),
                        ValueKind::Place(Place::global(identity).with_type(func_ty)),
                    );
                    callable.occurrence = self.init_occurrence(callee);
                    return Some(callable);
                }
            }
        }
        // A projection (a member or element read) resolving to a func-typed
        // field is the callable; a path or literal is not.
        let read = self.lower_global(module, callee);
        if !matches!(
            read.kind,
            ValueKind::Place(_) | ValueKind::Member { .. } | ValueKind::Index { .. }
        ) {
            return None;
        }
        let resolved = self.resolved_value_ty(&read);
        if matches!(resolved.kind, TyKind::Func(_)) {
            let mut callable = read;
            callable.ty = resolved;
            Some(callable)
        } else {
            None
        }
    }

    /// The receiver value of a module-level dot callee.
    ///
    /// The receiver is the callee's base for a member spelling and the
    /// segments before the called name for a qualified spelling. Both the
    /// dot-call receiver argument and the structural `len` fold read this
    /// value, and the read carries the projected field's type: the fold
    /// reports the field's extent and the call's argument conversions see the
    /// receiver's own signature.
    pub(super) fn global_dot_receiver(&mut self, module: &Module, callee: &Expr) -> Option<Value> {
        match &callee.kind {
            ExprKind::Member { base, .. } => Some(self.lower_global(module, base)),
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                self.global_projected_read(module, &name.segments[..name.segments.len() - 1])
            }
            _ => None,
        }
    }

    /// The projected read a module-level qualified receiver path names.
    ///
    /// The path resolves like a read: a leading module path first, then a
    /// same-module or imported head, and the segments after the binding are
    /// field projections. The read carries the projected field's type, so a
    /// receiver that is a module-path binding is not mistaken for a callee. A
    /// path that names no binding has no read.
    pub(super) fn global_projected_read(&mut self, module: &Module, segments: &[String]) -> Option<Value> {
        // A receiver path that names a loaded module is a module qualifier,
        // not a binding: a parent module's same-spelled export must not
        // become the receiver of the qualified call.
        if segments.len() >= 2 && self.modules.has_module(&segments.join(".")) {
            return None;
        }
        let path = clc_front::backend::ast::QualifiedName {
            segments: segments.to_vec(),
            span: clc_front::backend::span::Span::default(),
        };
        let global = clc_front::backend::init_graph::resolve_global(self.modules, module, &path)?;
        let identity = GlobalId::new(global.module, global.name);
        let mut ty = self
            .globals
            .get(&identity)
            .map(|info| info.ty.clone())
            .unwrap_or_else(Ty::unknown);
        let mut projections: Vec<Projection> = Vec::new();
        for segment in &global.fields {
            projections.push(Projection::Field(segment.clone()));
            ty = self.field_type(&ty, segment);
        }
        Some(Value::new(
            ty.clone(),
            ValueKind::Place(Place {
                base: PlaceBase::Global(identity),
                projections,
                ty,
            }),
        ))
    }

    /// The extent a fixed-array `len` operand folds to, when it folds.
    ///
    /// A fixed-array length is a structural property: the fold reads no
    /// runtime value, so the operand's stores never emit and its operands
    /// are never evaluated, exactly as the function path's structural fold
    /// drops them. A slice or an owned `Array` yields `None`, because their
    /// length is a runtime field. Both the dot spelling and the free `len`
    /// spelling fold through this rule.
    pub(super) fn fixed_array_len_extent(&self, receiver: &Value) -> Option<usize> {
        let ty = self.resolved_value_ty(receiver);
        match &ty.kind {
            TyKind::Array { extents, .. } => extents.first().and_then(|size| *size),
            _ => None,
        }
    }

    /// Lowers a module-level call that names a compiler intrinsic.
    ///
    /// Mirrors the function path's rule: a user or `ffi` declaration of the
    /// name keeps its own symbol, and only the receiver-taking `len` spelling
    /// and the three view builders lower as intrinsics. The emission walk
    /// stores an impure operand once where the construction is evaluated, so
    /// no operand binds here, where the enclosing choice is not yet known.
    pub(super) fn lower_global_intrinsic(
        &mut self,
        module: &Module,
        callee: &Expr,
        type_args: &[clc_front::backend::ast::Type],
        args: &[clc_front::backend::ast::Arg],
    ) -> Option<Value> {
        let name = self.global_intrinsic_call(module, callee)?;
        if name == "len" {
            // The dot spelling takes the receiver; the module-qualified free
            // spelling takes its first argument.
            let dot = self.global_dot_callee(module, callee);
            let operand = if dot {
                self.global_dot_receiver(module, callee)?
            } else {
                let argument = args.first()?;
                self.lower_global(module, &argument.value)
            };
            // A fixed-array place folds to its extent before any
            // materialization: the fold reads no runtime value, so the
            // receiver's stores never emit and its operands are never
            // evaluated, exactly as the function path's structural fold drops
            // them. A slice or an owned `Array` keeps its operand, because
            // their length is a runtime field. A call or literal keeps its
            // evaluation because it may have effects.
            let foldable = dot
                || matches!(
                    args.first().map(|argument| &argument.value.kind),
                    Some(ExprKind::Name(_) | ExprKind::Qualified(_))
                );
            if foldable {
                if let Some(extent) = self.fixed_array_len_extent(&operand) {
                    return Some(Value::new(Ty::usize_ty(), ValueKind::Int(extent as i128)));
                }
            }
            let form = clc_front::backend::ir::len_form(&self.resolved_value_ty(&operand));
            return Some(Value::new(
                Ty::usize_ty(),
                ValueKind::Len {
                    value: Box::new(operand),
                    form,
                },
            ));
        }
        let explicit: Vec<Ty> = type_args.iter().map(|ty| self.resolve_written(ty)).collect();
        let lowered: Vec<Value> = args
            .iter()
            .map(|arg| self.lower_global(module, &arg.value))
            .collect();
        // The view's element is one step of iteration over the source: whole
        // rows for a multi-extent source, the scalar for a single-extent one.
        let source_element = lowered
            .first()
            .map(|value| self.substitute(&value.ty).iterated_element());
        // An explicit type argument fixes the view's element, so it must name
        // the source's element exactly, exactly as the function path requires.
        if name == "slice" {
            if let (Some(explicit_ty), Some(source_element)) =
                (explicit.first(), source_element.as_ref())
            {
                if !source_element.is_unknown() && explicit_ty != source_element {
                    if let Some(source) = lowered.first() {
                        self.reports.push(
                            clc_front::backend::diag::Diagnostic::error(
                                "E10200",
                                format!(
                                    "cannot convert '{}' to '{}' implicitly",
                                    self.substitute(&source.ty).display(),
                                    view_type(explicit_ty.clone()).display()
                                ),
                                type_args[0].span,
                            )
                            .with_help("use an explicit cast `T(expr)`"),
                        );
                    }
                }
            }
        }
        let type_arg = explicit
            .first()
            .cloned()
            .or_else(|| source_element.filter(|element| !element.is_unknown()));
        let is_raw_str = name == "rawStr";
        let result = if is_raw_str {
            Ty {
                kind: TyKind::Str,
                nullable: false,
            }
        } else {
            view_type(type_arg.clone().unwrap_or_else(Ty::unknown))
        };
        if is_raw_str || name == "rawSlice" {
            let pointer = lowered
                .first()
                .cloned()
                .unwrap_or_else(|| Value::new(Ty::unknown(), ValueKind::Aggregate));
            let length = lowered
                .get(1)
                .cloned()
                .unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
            let kind = if is_raw_str {
                RawViewKind::Str
            } else {
                RawViewKind::Slice
            };
            let element = if is_raw_str {
                Ty::unknown()
            } else {
                type_arg.unwrap_or_else(Ty::unknown)
            };
            return Some(Value::new(
                result,
                ValueKind::RawView {
                    kind,
                    element,
                    pointer: Box::new(pointer),
                    length: Box::new(length),
                },
            ));
        }
        if name == "slice" {
            let mut args = lowered.into_iter();
            let source = args.next().unwrap_or_else(|| Value::new(Ty::unknown(), ValueKind::Aggregate));
            let lo = args.next().unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
            let hi = args.next().unwrap_or_else(|| Value::new(Ty::usize_ty(), ValueKind::Int(0)));
            let form = clc_front::backend::ir::slice_form(&self.resolved_value_ty(&source));
            let element = type_arg.unwrap_or_else(Ty::unknown);
            return Some(Value::new(
                result,
                ValueKind::SliceView {
                    source: Box::new(source),
                    lo: Box::new(lo),
                    hi: Box::new(hi),
                    element,
                    form,
                },
            ));
        }
        Some(Value::new(
            result,
            ValueKind::Intrinsic {
                name,
                args: lowered,
                type_arg,
            },
        ))
    }

    /// The compiler intrinsic a module-level call names, when it names one.
    ///
    /// A user or `ffi` declaration of the name keeps its own symbol, exactly
    /// as the function path resolves the call; the view builders and the
    /// receiver-taking `len` are the intrinsics a module initializer can
    /// spell.
    pub(super) fn global_intrinsic_call(&mut self, module: &Module, callee: &Expr) -> Option<String> {
        let written = qualified_callee_name(callee);
        let name = written.rsplit('.').next().unwrap_or(&written);
        if !matches!(name, "len" | "rawSlice" | "rawStr" | "slice") {
            return None;
        }
        // A module path that ends at the final segment names that module's
        // declaration. Only the compiler intrinsic there lowers as the
        // built-in helper; a user or `ffi` declaration of the same simple
        // name keeps its own symbol. A path that ends earlier is a dot call on
        // a module binding, so the simple-name shadow checks below apply.
        let module_path = match &callee.kind {
            ExprKind::Qualified(target) if target.segments.len() >= 2 => {
                self.global_module_prefix(&target.segments)
                    .filter(|split| split + 1 == target.segments.len())
                    .map(|split| target.segments[..split].join("."))
            }
            _ => None,
        };
        if let Some(module_path) = module_path {
            let intrinsic = self
                .modules
                .module(&module_path)
                .and_then(|target| target.decl(name))
                .is_some_and(|decl| matches!(decl.kind, clc_front::backend::load::DeclKind::Intrinsic));
            if !intrinsic {
                return None;
            }
        } else if self.ffi_callee_signature(name).is_some()
            || self
                .functions
                .keys()
                .any(|(_, simple)| simple.as_str() == name)
        {
            return None;
        }
        if self.init_callable_value(module, callee).is_some() {
            return None;
        }
        Some(name.to_owned())
    }

    /// The length of the longest leading module path in a qualified name.
    ///
    /// The search runs from the longest candidate down so a nested module wins
    /// over its parent's prefix. A single-segment module counts as a path.
    pub(super) fn global_module_prefix(&self, segments: &[String]) -> Option<usize> {
        (1..segments.len())
            .rev()
            .find(|split| self.modules.has_module(&segments[..*split].join(".")))
    }

    /// True when a module-initializer callee is a dot call.
    ///
    /// The leading segments must name a module and the final segment a
    /// declaration in it for the callee to be a module-qualified free call.
    /// When the module prefix ends earlier, the next segment is a module
    /// binding and the rest are its members, so the callee is a dot call on
    /// that binding. A `Member` callee always has a receiver.
    pub(super) fn global_dot_callee(&self, module: &Module, callee: &Expr) -> bool {
        match &callee.kind {
            ExprKind::Member { .. } => true,
            ExprKind::Qualified(name) if name.segments.len() >= 2 => {
                if let Some(split) = self.global_module_prefix(&name.segments) {
                    return split + 1 < name.segments.len();
                }
                // No module path: a module-level binding head followed by its
                // members is a dot call on that binding.
                let receiver = clc_front::backend::ast::QualifiedName {
                    segments: name.segments[..name.segments.len() - 1].to_vec(),
                    span: name.span,
                };
                clc_front::backend::init_graph::resolve_global(self.modules, module, &receiver).is_some()
            }
            _ => false,
        }
    }

}
