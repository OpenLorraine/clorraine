//! Calls, closures, templates, and array and struct literal rendering.

use clc_front::backend::ir::{CallForm, CaptureKind, ClosureForm, OperandSite, Place, Statement, TextForm, Value, ValueKind};
use clc_front::backend::types::{FuncParam, FuncTy, Ty, TyKind};

use super::super::render::escape_c_string;
use super::super::types::{c_type, type_key};
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Renders a call to a user function, an FFI function, or a helper.
    ///
    /// A call whose callee is a `func`-typed field renders the field as the
    /// callable expression and passes no receiver argument; every other call
    /// resolves the callee name to a C symbol. An unresolved callee name is
    /// spelled as-is.
    /// Renders a call using its planned invocation form when known.
    pub(in crate::codegen) fn call_with_form(
        &self,
        form: Option<&CallForm>,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        receiver: Option<&Value>,
    ) -> String {
        self.render_call(callee, type_args, args, receiver, None, form)
    }

    /// Renders a call whose by-value fixed-array result goes to a destination.
    ///
    /// C cannot return an array by value, so a fixed-array-returning function
    /// takes the caller's destination as one extra trailing argument. The
    /// destination is appended after the rendered arguments.
    pub(in crate::codegen) fn call_with_destination(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        receiver: Option<&Value>,
        destination: &str,
    ) -> String {
        self.render_call(callee, type_args, args, receiver, Some(destination), None)
    }

    /// Renders a destination call using its planned invocation form when known.
    pub(in crate::codegen) fn call_with_destination_form(
        &self,
        form: Option<&CallForm>,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        receiver: Option<&Value>,
        destination: &str,
    ) -> String {
        self.render_call(callee, type_args, args, receiver, Some(destination), form)
    }

    /// Renders a call, optionally appending one trailing destination argument.
    pub(super) fn render_call(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        receiver: Option<&Value>,
        destination: Option<&str>,
        form: Option<&CallForm>,
    ) -> String {
        // A synchronous hook call goes through its generated wrapper. The
        // wrapper's own parameters are the original `ffi` declaration's, so
        // the original arguments cross by the `ffi` ABI, and each appended
        // environment value reads the closure temporary's `env` member.
        if let Some(wrapper) = self
            .hooks()
            .iter()
            .find(|wrapper| wrapper.name == callee)
        {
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
            let mut rendered: Vec<String> = Vec::new();
            if !original.is_empty() {
                rendered.push(self.call_arguments_with(
                    &wrapper.callee,
                    &[],
                    original,
                    Some(&ffi_ty),
                    true,
                ));
            }
            for extra in extras {
                rendered.push(format!("({}).env", self.value(extra)));
            }
            let argument_list = rendered.join(", ");
            return format!("{callee}({argument_list})");
        }
        // A call through a func value takes its parameter types and modes from
        // the value's own signature, so a `borrow` parameter and a `str`
        // widening reach the argument renderer.
        let func_ty = self.callee_func_type(callee, receiver);
        let mut rendered: Vec<String> = Vec::new();
        if !args.is_empty() {
            rendered.push(self.call_arguments(callee, type_args, args, func_ty.as_ref()));
        }
        if let Some(destination) = destination {
            rendered.push(destination.to_owned());
        }
        let argument_list = rendered.join(", ");
        if let Some(receiver) = receiver {
            let target = self.value(receiver);
            return format!("({target})({argument_list})");
        }
        // A closure-typed parameter shadows a module function of the same
        // written name, exactly as a local does. Inside a monomorphized
        // generic body such a call goes through the two-word value; testing it
        // before the named-function lookup keeps the callee and the result
        // type consistent.
        let closure_param = match form {
            Some(CallForm::ClosureParam) => true,
            Some(_) => false,
            None => self.closure_param_type(callee).is_some(),
        };
        if closure_param {
            let callable = self.place(&Place::param(callee));
            return if argument_list.is_empty() {
                format!("(({callable}).fn(({callable}).env))")
            } else {
                format!("(({callable}).fn(({callable}).env, {argument_list}))")
            };
        }
        // A func-typed binding shadows a module function of the same written
        // name, so the call goes through the binding's own C local before any
        // function or helper name is resolved.
        if let Some(spelled) = self.func_binding_spelling(callee) {
            return format!("{spelled}({argument_list})");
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
            return format!("{symbol}({argument_list})");
        }
        // A func-typed local is called through its own C spelling, so the
        // compiler's local names map resolves it. An `ffi` call, qualified or
        // not, names the declaration's own C symbol. The free `panic` call is
        // the runtime helper; every other unresolved name is a compiler-known
        // helper spelled as-is.
        let spelled = self
            .local_names
            .get(callee)
            .cloned()
            .or_else(|| {
                self.called_ffi(callee)
                    .map(|decl| decl.id.name.clone())
            })
            .unwrap_or_else(|| match callee {
                "panic" if receiver.is_none() => "cl_panic".to_owned(),
                _ => callee.to_owned(),
            });
        format!("{spelled}({argument_list})")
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

    /// The C spelling of a func-typed name the callee refers to.
    ///
    /// A func-typed binding shadows a module function of the same written
    /// name. The binding is found by its IR spelling, which the lowering puts
    /// in the call for a local callee; a shadowing local takes a suffixed IR
    /// name, so a module call written before the local's declaration still
    /// resolves by function name. Inside a lifted lambda, a captured
    /// func-typed binding is reached through the environment, and a
    /// module-level func-typed global resolves to its own symbol, so neither
    /// call falls through to a same-named function or a bare name.
    pub(super) fn func_binding_spelling(&self, callee: &str) -> Option<String> {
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
                return Some(
                    self.local_names
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| name.clone()),
                );
            }
        }
        if let Some(site) = function.lambda_site {
            if let Some(closure) = self.closure(site) {
                if let Some(capture) = closure.captures.iter().find(|cap| cap.name == callee) {
                    if matches!(self.substitute(&capture.ty).kind, TyKind::Func(_)) {
                        // A copied capture is the field itself; a borrow
                        // capture holds the enclosing frame's address, so the
                        // call dereferences the field first.
                        let member = super::super::member_c_name(callee);
                        return Some(match capture.mode {
                            CaptureKind::Copy => format!("(__env->{member})"),
                            CaptureKind::ReadOnlyBorrow | CaptureKind::WriteBorrow => {
                                format!("(*__env->{member})")
                            }
                        });
                    }
                }
            }
        }
        // A module-level func-typed global resolves through its own identity:
        // a qualified or imported spelling names the exact binding, and a
        // bare name is taken only when the current module declares it or a
        // single module does.
        self.callee(callee).global.as_ref().map(|id| self.global_symbol(id))
    }

    /// Renders a lambda value.
    ///
    /// A capture-less lambda is a plain C function pointer, so it is the lifted
    /// function's name. A capturing lambda is a two-word struct holding the
    /// function pointer and the address of a stack environment built inline; the
    /// environment is valid for the synchronous call that receives it. A lambda
    /// in a generic body names the active instance's specialization.
    pub(super) fn closure_value(&self, value: &Value, captures: &[Value]) -> String {
        let planned = self.closure_form(value);
        let site = self.closure_site_of(value);
        let suffix = || self.closure_instance_suffix(site);
        let symbol = planned
            .map(|form| form.symbol.clone())
            .unwrap_or_else(|| format!("cl_lambda_{site}{}", suffix()));
        if captures.is_empty() {
            return symbol;
        }
        let closure_type = planned
            .and_then(|form| form.closure_type.clone())
            .unwrap_or_else(|| format!("ClClosure_{site}{}", suffix()));
        let environment = self.environment_literal(site, captures, planned);
        format!("(({closure_type}){{ {symbol}, &({environment}) }})")
    }

    /// The lambda-site index encoded on a synthetic closure value callee.
    pub(super) fn closure_site_of(&self, value: &Value) -> usize {
        if let ValueKind::Call { callee, .. } = &value.kind {
            if let Some(site) = callee.strip_prefix("$cl_closure__") {
                return site.parse().unwrap_or(0);
            }
        }
        0
    }

    /// The instance suffix of a lifted lambda's C names.
    ///
    /// A lambda in a generic body that the active enclosing instance
    /// specializes carries the instance key; a shared lifted function, or a
    /// closure rendered outside any instance body, keeps the site-only names.
    pub(super) fn closure_instance_suffix(&self, site: usize) -> String {
        match &self.instance_key {
            Some(key) if self.has_lifted_specialization(site, key) => format!("__{key}"),
            _ => String::new(),
        }
    }

    /// Renders a closure call, optionally passing a fixed-array destination.
    ///
    /// A lifted function with a by-value fixed-array return takes the caller's
    /// destination as one extra trailing argument, after the environment and
    /// the lambda's own arguments, exactly like a named call's hidden
    /// out-parameter.
    pub(in crate::codegen) fn closure_call_with_destination(
        &self,
        form: Option<&CallForm>,
        callable: &Value,
        args: &[Value],
        destination: Option<&str>,
    ) -> String {
        // A closure's parameters live on the recorded closure site or on the
        // two-word value's own type. They are what the argument renderer needs
        // to widen an owned `String` to a `str` parameter, exactly as a named
        // call does.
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
        let mut rendered: Vec<String> = self.closure_arguments(args, params.as_deref());
        if let Some(destination) = destination {
            rendered.push(destination.to_owned());
        }
        let argument_list = rendered.join(", ");
        if matches!(form, Some(CallForm::ClosureLiteral)) {
            if let ValueKind::Call { args: captures, .. } = &callable.kind {
                let planned = self.closure_form(callable);
                let site = self.closure_site_of(callable);
                let suffix = || self.closure_instance_suffix(site);
                let symbol = planned
                    .map(|form| form.symbol.clone())
                    .unwrap_or_else(|| format!("cl_lambda_{site}{}", suffix()));
                if captures.is_empty() {
                    return format!("{symbol}({argument_list})");
                }
                let environment = self.environment_literal(site, captures, planned);
                return if argument_list.is_empty() {
                    format!("{symbol}(&({environment}))")
                } else {
                    format!("{symbol}(&({environment}), {argument_list})")
                };
            }
        }
        let callable_c = self.value(callable);
        if matches!(self.substitute(&callable.ty).kind, TyKind::Func(_)) {
            return format!("({callable_c})({argument_list})");
        }
        if argument_list.is_empty() {
            format!("(({callable_c}).fn(({callable_c}).env))")
        } else {
            format!("(({callable_c}).fn(({callable_c}).env, {argument_list}))")
        }
    }

    /// Renders an environment struct literal holding one capture per field.
    ///
    /// A fixed-array capture cannot initialize its array field from a
    /// whole-array expression — C has no array assignment — so the field is
    /// initialized element by element from the captured place. Every other
    /// capture renders as one expression.
    pub(super) fn environment_literal(
        &self,
        site: usize,
        captures: &[Value],
        planned: Option<&ClosureForm>,
    ) -> String {
        let fields: Vec<String> = captures
            .iter()
            .map(|capture| self.capture_initializer(capture))
            .collect();
        let environment_type = planned
            .and_then(|form| form.environment_type.clone())
            .unwrap_or_else(|| format!("ClEnv_{site}{}", self.closure_instance_suffix(site)));
        format!("((struct {environment_type}){{ {} }})", fields.join(", "))
    }

    /// Renders one capture value for the environment literal.
    pub(super) fn capture_initializer(&self, capture: &Value) -> String {
        let ty = self.substitute(&capture.ty);
        if ty.is_fixed_array() {
            if let ValueKind::Place(place) = &capture.kind {
                return self.array_elements_literal(&self.place(place), &ty);
            }
        }
        self.value(capture)
    }

    /// Renders an array place as a brace-enclosed element list.
    ///
    /// A multi-extent array nests one brace per extent, so the emitted
    /// initializer matches the field's own C shape.
    pub(super) fn array_elements_literal(&self, c_name: &str, ty: &Ty) -> String {
        let TyKind::Array { element, extents } = &ty.kind else {
            return c_name.to_owned();
        };
        let extent = extents.first().and_then(|size| *size).unwrap_or(0);
        if extents.len() > 1 {
            let nested = Ty::array((**element).clone(), extents[1..].to_vec());
            let parts: Vec<String> = (0..extent)
                .map(|index| {
                    self.array_elements_literal(&format!("{c_name}[{index}]"), &nested)
                })
                .collect();
            return format!("{{ {} }}", parts.join(", "));
        }
        let parts: Vec<String> = (0..extent)
            .map(|index| format!("{c_name}[{index}]"))
            .collect();
        format!("{{ {} }}", parts.join(", "))
    }

    /// Renders a planned template call as a string builder call.
    ///
    /// Literal arguments render as byte parts; placeholder arguments carry
    /// their conversion form in the concrete body plan and their ownership in
    /// the cast marker. Integer placeholders become scalar pieces that the
    /// shim formats directly into the result, so they allocate no temporary
    /// `String`; a `bool` piece points at static text. A `str` or `String`
    /// placeholder is copied when the piece is built, before a sibling
    /// placeholder can release its source, which keeps the evaluation-order
    /// safety of the previous lowering. A `float` keeps the documented `%g`
    /// conversion and its one temporary. Any other formattable type falls
    /// back to the explicit converter.
    pub(super) fn template_call(&self, args: &[Value]) -> String {
        let mut parts: Vec<String> = Vec::new();
        for arg in args {
            match &arg.kind {
                ValueKind::Str(text) if text.is_empty() => {}
                ValueKind::Str(text) => parts.push(format!(
                    "cl_str_part_bytes((const u8 *){}, {}u)",
                    escape_c_string(text.as_bytes()),
                    text.len()
                )),
                ValueKind::Cast { to, value: inner } if to.starts_with("__cl_template_") => {
                    let site = self.sites.site(arg);
                    let owned = self
                        .body_plan
                        .zip(site)
                        .is_some_and(|(plan, site)| plan.template_owned(site));
                    let form = self
                        .body_plan
                        .and_then(|plan| {
                            let site = self.sites.site(arg)?;
                            plan.template_form(site).cloned()
                        })
                        .unwrap_or(TextForm::Unresolved);
                    let value = self.value(inner);
                    let part = match form {
                        TextForm::Str => format!(
                            "cl_str_part_owned(cl_text_str(({value}).ptr, ({value}).len))"
                        ),
                        TextForm::StringCopy => {
                            if owned {
                                format!("cl_str_part_owned({value})")
                            } else {
                                format!("cl_str_part_owned(cl_string_copy({value}))")
                            }
                        }
                        TextForm::I32 => format!("cl_str_part_i32((i32)({value}))"),
                        TextForm::U32 => format!("cl_str_part_u32((u32)({value}))"),
                        TextForm::Bool => format!("cl_str_part_bool((int)({value}))"),
                        TextForm::F64 => format!("cl_str_part_f64((double)({value}))"),
                        TextForm::Other(_) | TextForm::Unresolved => {
                            format!("cl_str_part_owned({})", self.text_form_value(inner, &form))
                        }
                    };
                    parts.push(part);
                }
                _ => debug_assert!(false, "a template argument must be literal text or a placeholder marker"),
            }
        }
        format!(
            "cl_string_concat((ClStrPart[]){{ {} }}, {}u)",
            parts.join(", "),
            parts.len()
        )
    }

    /// Renders an array literal as a C brace list.
    ///
    /// Each element renders through its store spelling, so a view element
    /// widens an owned source exactly as a store does and its owner keeps the
    /// single release; a literal element keeps its own brace list.
    pub(in crate::codegen) fn array_literal(&self, ty: &Ty, elements: &[Value], fill: &Option<Box<Value>>) -> String {
        let element_ty = ty.iterated_element();
        if elements.is_empty() {
            if let Some(fill) = fill {
                return format!("{{ {} }}", self.store_text(fill, &element_ty));
            }
        }
        let items: Vec<String> = elements
            .iter()
            .map(|element| self.store_text(element, &element_ty))
            .collect();
        format!("{{ {} }}", items.join(", "))
    }

    /// Renders a struct literal with its fields in declaration order.
    ///
    /// The cast names the literal's concrete type so a generic instantiation
    /// takes its instantiated C struct. A field the literal omits gets the
    /// field type's empty state: the instance's type arguments are substituted
    /// (so a nested generic field becomes a zero state, not a scalar `0`), and
    /// the active generic context's substitution is applied on top.
    pub(super) fn struct_literal(&self, ty: &Ty, name: &str, fields: &[(String, Value)]) -> String {
        // A literal written through an import alias names a struct nothing
        // declares; its written fields are then the only ones known.
        let declared = self.declarations.structs.get(name).map(|decl| decl.fields.as_slice()).unwrap_or_default();
        let mut values: Vec<String> = Vec::new();
        for field in declared.iter().map(|field| field.name.as_str()) {
            match fields.iter().find(|(written, _)| written == field) {
                Some((_, value)) => {
                    let text = self.value(value);
                    // A text view's pointer member at a raw field destination
                    // spells the sanctioned cast, exactly as a store does.
                    let field_ty = self.field_type(ty, field);
                    values.push(if self.raw_text_view_pointer(value, &field_ty) {
                        format!("(u8 *)({text})")
                    } else {
                        text
                    });
                }
                None => {
                    let empty = self.empty_state(&self.field_type(ty, field));
                    values.push(empty);
                }
            }
        }
        if declared.is_empty() {
            for (_, value) in fields {
                values.push(self.value(value));
            }
        }
        let cast = match &ty.kind {
            TyKind::Struct(..) => c_type(ty, self.types),
            _ => format!("Cl{name}"),
        };
        format!("({cast}){{ {} }}", values.join(", "))
    }
}
