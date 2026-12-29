//! Calls, closures, templates, and array and struct literals.

use clc_ir::concrete::OperandSite;
use clc_ir::decls::FieldDecl;
use clc_ir::graph::{Place, Statement, TextForm, Value, ValueKind};
use clc_ir::plan::{CallForm, CaptureKind, LambdaId};
use clc_ir::types::{FuncParam, FuncTy, Ty, TyKind};

use super::super::ctree::expr::{CExpr, ListForm, PrefixToken};
use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::ty::CType;
use super::super::names::called_hook;
use super::super::render::{builtin_cast, runtime_call};
use super::super::types::{type_key, value_type, zero_view_helper};
use super::super::Emitter;
use super::captured;

impl<'a> Emitter<'a> {
    /// A call to a user function, an FFI function, or a helper, in its planned
    /// invocation form when known.
    ///
    /// A call whose callee is a `func`-typed field takes the field as the
    /// callable expression and passes no receiver argument; every other call
    /// resolves the callee name to a C symbol. An unresolved callee name is
    /// spelled as-is.
    ///
    /// C cannot return an array by value, so a function that returns a fixed
    /// array takes the caller's `destination` as one extra trailing argument.
    pub(in crate::codegen) fn call(
        &self,
        form: Option<&CallForm>,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        receiver: Option<&Value>,
        destination: Option<CExpr>,
    ) -> CExpr {
        // A synchronous hook call goes through its generated wrapper. The
        // wrapper's own parameters are the original `ffi` declaration's, so
        // the original arguments cross by the `ffi` ABI, and each appended
        // environment value reads the closure temporary's `env` member.
        if let Some(wrapper) = called_hook(self.hooks(), callee) {
            let original_len = wrapper.params.len().min(args.len());
            let (original, extras) = args.split_at(original_len);
            let ffi_ty = Ty::func(FuncTy {
                params: wrapper
                    .params
                    .iter()
                    .zip(&wrapper.modes)
                    .map(|(ty, mode)| FuncParam {
                        ty: ty.clone(),
                        mode: *mode,
                    })
                    .collect(),
                returns: Box::new(wrapper.returns.clone()),
            });
            let mut arguments = self.call_arguments(&wrapper.callee, &[], original, Some(&ffi_ty), true);
            arguments.extend(
                extras.iter().map(|extra| CExpr::member(CExpr::group(self.value(extra)), CIdent::runtime("env"))),
            );
            return CExpr::call(CExpr::name(CIdent::hook_wrapper(wrapper.id)), arguments);
        }
        // A call through a func value takes its parameter types and modes from
        // the value's own signature, so a `borrow` parameter and a `str`
        // widening reach the arguments.
        let func_ty = self.callee_func_type(callee, receiver);
        // A closure-typed parameter shadows a module function of the same
        // written name, exactly as a local does. Inside a monomorphized
        // generic body such a call goes through the two-word value, whose own
        // parameter types convert the arguments; testing it before the
        // named-function lookup keeps the callee and the result type
        // consistent.
        let closure_param = match form {
            Some(CallForm::ClosureParam) | None if receiver.is_none() => self.closure_param_type(callee),
            _ => None,
        };
        let mut arguments = match closure_param.as_ref().map(|ty| &ty.kind) {
            Some(TyKind::Closure(closure)) => self.closure_arguments(args, Some(&closure.params)),
            _ => self.call_arguments(callee, type_args, args, func_ty.as_ref(), false),
        };
        arguments.extend(destination);
        if let Some(receiver) = receiver {
            return CExpr::call(CExpr::group(self.value(receiver)), arguments);
        }
        if closure_param.is_some() {
            return callable_call(self.place(&Place::param(callee)), arguments);
        }
        // A func-typed binding shadows a module function of the same written
        // name, so the call goes through the binding's own C local before any
        // function or helper name is resolved.
        if let Some(binding) = self.func_binding(callee) {
            return CExpr::call(binding, arguments);
        }
        if let Some(decl) = self.called_function(callee) {
            // The resolved declaration's own name spells the symbol: a name
            // bound by an aliased import resolves to the imported function,
            // whose C symbol keeps its declared name.
            let symbol = if type_args.is_empty() {
                self.function_symbol(&decl.id)
            } else {
                let keys: Vec<String> = type_args.iter().map(type_key).collect();
                self.instance_symbol(&decl.id.name, &keys.join("_"))
            };
            return CExpr::call(CExpr::name(symbol), arguments);
        }
        // A func-typed local is called through its own C spelling, so the
        // compiler's local names map resolves it. An `ffi` call, qualified or
        // not, names the declaration's own C symbol. The free `panic` call is
        // the runtime helper; every other unresolved name is a compiler-known
        // helper spelled as-is.
        let name = match (self.local_names.get(callee), self.called_ffi(callee)) {
            (Some(local), _) => local.clone(),
            (None, Some(decl)) => CIdent::ffi(&decl.id.name),
            (None, None) if callee == "panic" => CIdent::runtime("cl_panic"),
            // A call that the compiler itself makes to the runtime has a prefix
            // that no declaration can have.
            (None, None) => CIdent::ffi(callee.strip_prefix("$cl_runtime__").unwrap_or(callee)),
        };
        CExpr::call(CExpr::name(name), arguments)
    }

    /// The call `value`, whose fixed-array result goes to `destination`.
    ///
    /// `None` when `value` is no call.
    pub(in crate::codegen) fn call_into(&self, value: &Value, destination: &CExpr) -> Option<CExpr> {
        let ValueKind::Call { callee, type_args, args, receiver } = &value.kind else {
            return None;
        };
        let form = self.call_form(value);
        let destination = Some(destination.clone());
        if callee == "$cl_closure_call__" {
            let (callable, arguments) = args.split_first()?;
            return Some(self.call_closure(form, callable, arguments, destination));
        }
        let type_args = self.value_call_type_args(value, type_args);
        Some(self.call(form, callee, &type_args, args, receiver.as_deref(), destination))
    }

    /// The concrete type arguments of the call `value` in the body being
    /// written, as the prepared body resolved them.
    ///
    /// A call outside a prepared body (a module initializer's) carries the
    /// arguments its own lowering resolved, so the recorded list is kept.
    pub(in crate::codegen) fn value_call_type_args(&self, value: &Value, recorded: &[Ty]) -> Vec<Ty> {
        self.prepared_call_type_args(self.sites.site(value), recorded)
    }

    /// The concrete type arguments of the call statement `statement` in the
    /// body being written, as the prepared body resolved them.
    pub(in crate::codegen) fn statement_call_type_args(&self, statement: &Statement, recorded: &[Ty]) -> Vec<Ty> {
        self.prepared_call_type_args(self.sites.statement(statement), recorded)
    }

    /// The prepared type arguments of the call at `site`, or the recorded
    /// ones under the active substitution for a call no prepared body lists.
    pub(super) fn prepared_call_type_args(&self, site: Option<&OperandSite>, recorded: &[Ty]) -> Vec<Ty> {
        if recorded.is_empty() {
            return Vec::new();
        }
        match (self.body, site) {
            (Some(body), Some(site)) => match body.call_type_args(site) {
                Some(prepared) => prepared.to_vec(),
                None => recorded.iter().map(|ty| self.substitute(ty)).collect(),
            },
            _ => recorded.iter().map(|ty| self.substitute(ty)).collect(),
        }
    }

    /// The closure type of a callable parameter of the open function.
    ///
    /// A generic body's `f(x)` names no declared function; when the active
    /// instance substitutes `f`'s parameter with a closure type, the call is a
    /// two-word closure call. A `func`-typed parameter, and every non-parameter
    /// callee, yields `None`.
    pub(in crate::codegen) fn closure_param_type(&self, callee: &str) -> Option<Ty> {
        let function = self.function?;
        let param = function.params.iter().find(|param| param.name == callee)?;
        let ty = self.substitute(&param.ty);
        ty.is_closure().then_some(ty)
    }

    /// The func-typed name the callee refers to.
    ///
    /// A func-typed binding shadows a module function of the same written
    /// name. The binding is found by its IR spelling, which the lowering puts
    /// in the call for a local callee; a shadowing local takes a suffixed IR
    /// name, so a module call written before the local's declaration still
    /// resolves by function name. Inside a lifted lambda, a captured
    /// func-typed binding is reached through the environment, and a
    /// module-level func-typed global resolves to its own symbol, so neither
    /// call falls through to a same-named function or a bare name.
    fn func_binding(&self, callee: &str) -> Option<CExpr> {
        let function = self.function?;
        let declared = function
            .locals
            .iter()
            .map(|local| (&local.name, &local.ty))
            .chain(
                function
                    .params
                    .iter()
                    .map(|param| (&param.name, &param.ty)),
            );
        for (name, ty) in declared {
            if name == callee && matches!(self.substitute(ty).kind, TyKind::Func(_)) {
                return Some(CExpr::name(self.local_ident(name)));
            }
        }
        if let Some(site) = function.lambda_site {
            if let Some(closure) = self.closure(site) {
                if let Some(capture) = closure.captures.iter().find(|cap| cap.name == callee) {
                    if matches!(self.substitute(&capture.ty).kind, TyKind::Func(_)) {
                        // A copied capture is the field itself; a borrow
                        // capture holds the enclosing frame's address, so the
                        // call dereferences the field first.
                        let field = captured(callee);
                        return Some(CExpr::group(match capture.mode {
                            CaptureKind::Copy => field,
                            CaptureKind::ReadOnlyBorrow | CaptureKind::WriteBorrow => {
                                CExpr::prefix(PrefixToken::Dereference, field)
                            }
                        }));
                    }
                }
            }
        }
        // A module-level func-typed global resolves through its own identity:
        // a qualified or imported spelling names the exact binding, and a
        // bare name is taken only when the current module declares it or a
        // single module does.
        self.callee(callee).global.as_ref().map(|id| CExpr::name(self.global_symbol(id)))
    }

    /// A lambda value.
    ///
    /// A capture-less lambda is a plain C function pointer, so it is the lifted
    /// function's name. A capturing lambda is a two-word struct holding the
    /// function pointer and the address of a stack environment built inline; the
    /// environment is valid for the synchronous call that receives it. A lambda
    /// in a generic body names the active instance's specialization.
    pub(super) fn closure_value(&self, value: &Value, captures: &[Value]) -> CExpr {
        let lambda = self.closure_lambda(value);
        let function = CExpr::name(CIdent::lambda(lambda.site, lambda.instance.as_deref()));
        if captures.is_empty() {
            return function;
        }
        let words = vec![function, self.environment_address(&lambda, captures)];
        let callable = CType::name(CTypeName::closure(lambda.site, lambda.instance.as_deref()));
        CExpr::group(CExpr::compound(callable, CExpr::list(ListForm::Spaced, words)))
    }

    /// The lifted lambda the closure value `value` names.
    ///
    /// The body's plan records it. A closure the plan does not list is named
    /// by the site its callee carries, and by the active instance when that
    /// instance specializes the site.
    fn closure_lambda(&self, value: &Value) -> LambdaId {
        if let Some(form) = self.closure_form(value) {
            return form.lambda.clone();
        }
        let site = match &value.kind {
            ValueKind::Call { callee, .. } => {
                callee.strip_prefix("$cl_closure__").and_then(|site| site.parse().ok()).unwrap_or(0)
            }
            _ => 0,
        };
        let instance = self.instance_key.clone().filter(|key| self.has_lifted_specialization(site, key));
        LambdaId { site, instance }
    }

    /// A closure call, optionally passing a fixed-array destination.
    ///
    /// A lifted function with a by-value fixed-array return takes the caller's
    /// destination as one extra trailing argument, after the environment and
    /// the lambda's own arguments, exactly like a named call's hidden
    /// out-parameter.
    pub(in crate::codegen) fn call_closure(
        &self,
        form: Option<&CallForm>,
        callable: &Value,
        args: &[Value],
        destination: Option<CExpr>,
    ) -> CExpr {
        // A closure's parameters live on the recorded closure site or on the
        // two-word value's own type. The arguments need them to widen an
        // owned `String` to a `str` parameter, exactly as a named call does.
        let params_from_ty = || match &self.substitute(&callable.ty).kind {
            TyKind::Closure(closure) => Some(closure.params.clone()),
            TyKind::Func(signature) => Some(
                signature
                    .params
                    .iter()
                    .map(|param| param.ty.clone())
                    .collect(),
            ),
            _ => None,
        };
        let params: Option<Vec<Ty>> = self
            .closure_form(callable)
            .map(|form| form.params.clone())
            .or_else(params_from_ty);
        let mut arguments = self.closure_arguments(args, params.as_deref());
        arguments.extend(destination);
        if matches!(form, Some(CallForm::ClosureLiteral)) {
            if let ValueKind::Call { args: captures, .. } = &callable.kind {
                let lambda = self.closure_lambda(callable);
                if !captures.is_empty() {
                    arguments.insert(0, self.environment_address(&lambda, captures));
                }
                let function = CIdent::lambda(lambda.site, lambda.instance.as_deref());
                return CExpr::call(CExpr::name(function), arguments);
            }
        }
        let target = self.value(callable);
        if matches!(self.substitute(&callable.ty).kind, TyKind::Func(_)) {
            return CExpr::call(CExpr::group(target), arguments);
        }
        callable_call(target, arguments)
    }

    /// The address of an environment struct literal holding one capture per
    /// field.
    fn environment_address(&self, lambda: &LambdaId, captures: &[Value]) -> CExpr {
        let fields = captures.iter().map(|capture| self.capture_initializer(capture)).collect();
        let environment = CIdent::environment(lambda.site, lambda.instance.as_deref());
        let literal = CExpr::compound(
            CType::name(CTypeName::tagged(&environment)),
            CExpr::list(ListForm::Spaced, fields),
        );
        CExpr::prefix(PrefixToken::AddressOf, CExpr::group(CExpr::group(literal)))
    }

    /// One capture value for the environment literal.
    ///
    /// A fixed-array capture cannot initialize its array field from a
    /// whole-array expression — C has no array assignment — so the field is
    /// initialized element by element from the captured place. Every other
    /// capture is one expression.
    fn capture_initializer(&self, capture: &Value) -> CExpr {
        let ty = self.substitute(&capture.ty);
        match (&capture.kind, &ty.kind) {
            (ValueKind::Place(place), TyKind::Array { extents, .. }) if ty.is_fixed_array() => {
                let extents: Vec<usize> = extents.iter().map(|extent| extent.unwrap_or(0)).collect();
                array_elements(self.place(place), &extents)
            }
            _ => self.value(capture),
        }
    }

    /// A planned template call as a string builder call.
    ///
    /// Literal arguments become byte parts; placeholder arguments carry
    /// their conversion form in the concrete body plan and their ownership in
    /// the cast marker. Integer placeholders become scalar pieces that the
    /// shim formats directly into the result, so they allocate no temporary
    /// `String`; a `bool` piece points at static text. A `str` or `String`
    /// placeholder is copied when the piece is built, before a sibling
    /// placeholder can release its source, which keeps the evaluation-order
    /// safety of the previous lowering. A `float` keeps the documented `%g`
    /// conversion and its one temporary. Any other formattable type falls
    /// back to the explicit converter.
    pub(super) fn template_call(&self, args: &[Value]) -> CExpr {
        let mut parts: Vec<CExpr> = Vec::new();
        for arg in args {
            match &arg.kind {
                ValueKind::Str(text) if text.is_empty() => {}
                ValueKind::Str(text) => {
                    let bytes = CType::pointer(CType::name(CTypeName::builtin("const u8")));
                    parts.push(runtime_call(
                        "cl_str_part_bytes",
                        vec![
                            CExpr::cast(bytes, CExpr::string(text)),
                            CExpr::unsigned_integer(text.len() as i128),
                        ],
                    ));
                }
                ValueKind::Cast { to, value: inner } if to.starts_with("__cl_template_") => {
                    parts.push(self.template_part(arg, inner));
                }
                _ => debug_assert!(false, "a template argument must be literal text or a placeholder marker"),
            }
        }
        let count = CExpr::unsigned_integer(parts.len() as i128);
        let array = CType::open_array(CType::name(CTypeName::builtin("ClStrPart")));
        let parts = CExpr::compound(array, CExpr::list(ListForm::Spaced, parts));
        runtime_call("cl_string_concat", vec![parts, count])
    }

    /// The piece of a template that the placeholder `marker` around `value`
    /// adds.
    fn template_part(&self, marker: &Value, value: &Value) -> CExpr {
        let planned = self.body_plan.zip(self.sites.site(marker));
        let owned = planned.is_some_and(|(plan, site)| plan.template_owned(site));
        let form = planned
            .and_then(|(plan, site)| plan.template_form(site).cloned())
            .unwrap_or(TextForm::Unresolved);
        let scalar = |name, scalar| {
            runtime_call(name, vec![builtin_cast(scalar, CExpr::group(self.value(value)))])
        };
        match form {
            TextForm::I32 => scalar("cl_str_part_i32", "i32"),
            TextForm::U32 => scalar("cl_str_part_u32", "u32"),
            TextForm::Bool => scalar("cl_str_part_bool", "int"),
            TextForm::F64 => scalar("cl_str_part_f64", "double"),
            TextForm::StringCopy if owned => runtime_call("cl_str_part_owned", vec![self.value(value)]),
            TextForm::Str | TextForm::StringCopy | TextForm::Other(_) | TextForm::Unresolved => {
                runtime_call("cl_str_part_owned", vec![self.text_form_value(value, &form)])
            }
        }
    }

    /// An array literal as a C brace list.
    ///
    /// Each element takes its store form, so a view element widens an owned
    /// source exactly as a store does and its owner keeps the single release;
    /// a literal element keeps its own brace list.
    pub(super) fn array_literal(&self, ty: &Ty, elements: &[Value], fill: Option<&Value>) -> CExpr {
        let element_ty = ty.iterated_element();
        let written = if elements.is_empty() { fill.into_iter().collect() } else { elements.iter().collect::<Vec<_>>() };
        let items = written.into_iter().map(|element| self.store_value(element, &element_ty)).collect();
        CExpr::list(ListForm::Spaced, items)
    }

    /// The type of a literal `T {}` of a type parameter: what the instance being
    /// written has for `T`. `None` for any other value.
    pub(in crate::codegen) fn type_parameter_zero(&self, value: &Value) -> Option<Ty> {
        let literal = matches!(&value.kind, ValueKind::StructLit { fields, .. } if fields.is_empty());
        (literal && self.substitute(&value.ty).is_unknown()).then(|| self.resolved_value_ty(value)).filter(|ty| !ty.is_unknown())
    }

    /// The zero value of type `ty`, written `name {}`, as an expression.
    ///
    /// C has no array values: where one is passed on instead of stored or
    /// returned, the type parameter's own name stays in the C, which no compiler
    /// accepts, so no wrong value can go through.
    pub(super) fn zero_literal(&self, ty: &Ty, name: &str) -> CExpr {
        match &ty.kind {
            TyKind::Struct(declared, _) => self.struct_literal(ty, declared, &[]),
            TyKind::Array { .. } if ty.is_fixed_array() => {
                CExpr::compound(CType::name(CTypeName::nominal(name)), CExpr::list(ListForm::Tight, vec![CExpr::integer(0)]))
            }
            _ => match zero_view_helper(ty) {
                Some(helper) => CExpr::call(CExpr::name(helper), Vec::new()),
                None => self.empty_value(ty),
            },
        }
    }

    /// A struct literal with its fields in declaration order.
    ///
    /// The cast names the literal's concrete type so a generic instantiation
    /// takes its instantiated C struct. Each written field takes its store
    /// form, as an assignment to the field does: a null view is a struct in C,
    /// and a bare null would fill its first member only and shift the fields
    /// after it. A field the literal omits gets the field type's empty state:
    /// the instance's type arguments are substituted (so a nested generic field
    /// becomes a zero state, not a scalar `0`), and the active generic context's
    /// substitution is applied on top.
    pub(super) fn struct_literal(&self, ty: &Ty, name: &str, fields: &[(String, Value)]) -> CExpr {
        // A literal written through an import alias names a struct nothing
        // declares; its written fields are then the only ones known.
        let declared = self.declarations.structs.get(name).map(|decl| decl.fields.as_slice()).unwrap_or_default();
        let values = if declared.is_empty() {
            fields.iter().map(|(_, value)| self.value(value)).collect()
        } else {
            // A field written `T {}` is one the literal could have left out.
            let written = |name: &str| fields.iter().find(|(written, _)| written == name).map(|(_, value)| value).filter(|value| self.type_parameter_zero(value).is_none());
            let types: Vec<Ty> = declared.iter().map(|field| self.field_type(ty, &field.name)).collect();
            let omitted: Vec<Ty> = declared.iter().zip(&types).filter(|(field, _)| written(&field.name).is_none()).map(|(_, ty)| ty.clone()).collect();
            let mut zeros = self.omitted_fields(&omitted).into_iter();
            let value = |(field, ty): (&FieldDecl, &Ty)| match written(&field.name) {
                Some(value) => Some(self.store_value(value, ty)),
                None => zeros.next(),
            };
            declared.iter().zip(&types).filter_map(value).collect()
        };
        let concrete = match &ty.kind {
            TyKind::Struct(..) => value_type(ty, self.types),
            _ => CType::name(CTypeName::nominal(name)),
        };
        CExpr::compound(concrete, CExpr::list(ListForm::Spaced, values))
    }
}

/// A call through the two-word value of a capturing lambda: its function word
/// called with its environment word first.
fn callable_call(callable: CExpr, mut arguments: Vec<CExpr>) -> CExpr {
    let word = |name| CExpr::member(CExpr::group(callable.clone()), CIdent::runtime(name));
    arguments.insert(0, word("env"));
    CExpr::group(CExpr::call(word("fn"), arguments))
}

/// The elements of an array object as a brace list, one brace per extent, so
/// the initializer matches the array's own C shape.
fn array_elements(array: CExpr, extents: &[usize]) -> CExpr {
    let Some((extent, inner)) = extents.split_first() else {
        return array;
    };
    let element = |index: usize| array_elements(CExpr::index(array.clone(), CExpr::integer(index as i128)), inner);
    CExpr::list(ListForm::Spaced, (0..*extent).map(element).collect())
}
