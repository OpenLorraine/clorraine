//! Calls, closures, templates, and array and struct literal rendering.

use clc_front::backend::ast::ScalarType;
use clc_front::backend::ir::{OperandSite, Place, Statement, Value, ValueKind, ValuePiece};
use clc_front::backend::types::{CaptureMode, FuncParam, FuncTy, Ty, TyKind};

use super::super::render::escape_c_string;
use super::super::types::{c_type, type_key};
use super::super::Emitter;

impl<'a> Emitter<'a> {
    /// Renders a call to a user function, an FFI function, or a helper.
    ///
    /// A call whose callee is a `func`-typed field renders the field as the
    /// callable expression and passes no receiver argument; every other call
    /// resolves the callee name to a C symbol. An unresolved callee name is
    /// spelled as-is; the `text` intrinsic never reaches this path because
    /// every spelling lowers through the `$text` sentinel.
    pub(in crate::codegen) fn call(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        receiver: Option<&Value>,
    ) -> String {
        self.render_call(callee, type_args, args, receiver, None)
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
        self.render_call(callee, type_args, args, receiver, Some(destination))
    }

    /// Renders a call, optionally appending one trailing destination argument.
    pub(super) fn render_call(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        receiver: Option<&Value>,
        destination: Option<&str>,
    ) -> String {
        // An internal template copy renders through the same converter as the
        // explicit `text` helper. The sentinel never reaches the C output.
        if callee == "$text" {
            return self.text_call(
                args.first()
                    .expect("internal error: the `$text` sentinel has no argument"),
            );
        }
        // A `boxAlloc<T>()` call is lowered to a fixed helper name carrying the
        // element key. In a generic body that key still names the parameter, so
        // the concrete instance substitutes it here.
        let resolved_callee = if callee.starts_with("cl_box_alloc__") {
            type_args.first().map(|element| {
                format!(
                    "cl_box_alloc__{}",
                    type_key(&self.substitute(element))
                )
            })
        } else {
            None
        };
        let callee = resolved_callee.as_deref().unwrap_or(callee);
        // A synchronous hook call goes through its generated wrapper. The
        // wrapper's own parameters are the original `ffi` declaration's, so
        // the original arguments cross by the `ffi` ABI, and each appended
        // environment value reads the closure temporary's `env` member.
        if let Some(wrapper) = self
            .ownership
            .hook_wrappers()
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
        if let Some(closure) = self.closure_param_type(callee) {
            let callable = self.place(&Place::param(callee).with_type(closure));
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
        if let Some(info) = self.resolve_function(callee) {
            // The resolved declaration's own name spells the symbol: a name
            // bound by an aliased import resolves to the imported function,
            // whose C symbol keeps its declared name.
            let name = info.decl.name.as_str();
            let symbol = if type_args.is_empty() {
                self.function_symbol(&info.module, name)
            } else {
                let keys: Vec<String> = type_args.iter().map(type_key).collect();
                self.instance_symbol(name, &keys.join("_"))
            };
            return format!("{symbol}({argument_list})");
        }
        // A func-typed local is called through its own C spelling, so the
        // compiler's local names map resolves it. An `ffi` call, qualified or
        // not, names the declaration's own C symbol. Every other unresolved
        // name is a compiler-known helper spelled as-is. The `text` intrinsic
        // never reaches here: every spelling lowers through `$text`.
        let spelled = self
            .local_names
            .get(callee)
            .cloned()
            .or_else(|| {
                self.ffi_callee_signature(callee)
                    .map(|signature| signature.name.clone())
            })
            .unwrap_or_else(|| callee.to_owned());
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
            if let Some(closure) = self.sema.closures().get(&site) {
                if let Some(capture) = closure.captures.iter().find(|cap| cap.name == callee) {
                    if matches!(self.substitute(&capture.ty).kind, TyKind::Func(_)) {
                        // A copied capture is the field itself; a borrow
                        // capture holds the enclosing frame's address, so the
                        // call dereferences the field first.
                        let member = super::super::member_c_name(callee);
                        return Some(match capture.mode {
                            CaptureMode::Copy => format!("(__env->{member})"),
                            CaptureMode::ReadOnlyBorrow | CaptureMode::WriteBorrow => {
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
        self.func_global_binding(callee)
            .map(|(id, _)| self.global_symbol(&id.module, &id.name))
    }

    /// Renders a lambda value.
    ///
    /// A capture-less lambda is a plain C function pointer, so it is the lifted
    /// function's name. A capturing lambda is a two-word struct holding the
    /// function pointer and the address of a stack environment built inline; the
    /// environment is valid for the synchronous call that receives it. A lambda
    /// in a generic body names the active instance's specialization.
    pub(super) fn closure_value(&self, site: usize, captures: &[Value]) -> String {
        let suffix = self.closure_instance_suffix(site);
        if captures.is_empty() {
            return format!("cl_lambda_{site}{suffix}");
        }
        let environment = self.environment_literal(site, captures);
        format!("((ClClosure_{site}{suffix}){{ cl_lambda_{site}{suffix}, &({environment}) }})")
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

    /// Renders a call of a value that is an ephemeral closure.
    ///
    /// A literal closure is called through its lifted function directly, so the
    /// environment expression is evaluated once. Any other callable renders its
    /// two-word value once into a C temporary expression and calls through the
    /// pointer with the environment as the first argument.
    pub(super) fn closure_call(&self, callable: &Value, args: &[Value]) -> String {
        self.closure_call_with_destination(callable, args, None)
    }

    /// Renders a closure call, optionally passing a fixed-array destination.
    ///
    /// A lifted function with a by-value fixed-array return takes the caller's
    /// destination as one extra trailing argument, after the environment and
    /// the lambda's own arguments, exactly like a named call's hidden
    /// out-parameter.
    pub(in crate::codegen) fn closure_call_with_destination(
        &self,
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
        let params: Option<Vec<Ty>> = if let ValueKind::Closure { site, .. } = &callable.kind {
            self.sema
                .closures()
                .get(site)
                .map(|closure| closure.params.clone())
                .or_else(params_from_ty)
        } else {
            params_from_ty()
        };
        let mut rendered: Vec<String> = self.closure_arguments(args, params.as_deref());
        if let Some(destination) = destination {
            rendered.push(destination.to_owned());
        }
        let argument_list = rendered.join(", ");
        if let ValueKind::Closure { site, captures } = &callable.kind {
            let suffix = self.closure_instance_suffix(*site);
            if captures.is_empty() {
                return format!("cl_lambda_{site}{suffix}({argument_list})");
            }
            let environment = self.environment_literal(*site, captures);
            return if argument_list.is_empty() {
                format!("cl_lambda_{site}{suffix}(&({environment}))")
            } else {
                format!("cl_lambda_{site}{suffix}(&({environment}), {argument_list})")
            };
        }
        let callable_c = self.value(callable);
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
    pub(super) fn environment_literal(&self, site: usize, captures: &[Value]) -> String {
        let fields: Vec<String> = captures
            .iter()
            .map(|capture| self.capture_initializer(capture))
            .collect();
        let suffix = self.closure_instance_suffix(site);
        format!("((struct ClEnv_{site}{suffix}){{ {} }})", fields.join(", "))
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

    /// Renders a call to the compiler-known `text` conversion.
    ///
    /// The compiler chooses the shim conversion from the argument type. A `str`
    /// or `static str` passes its pointer and length, because a view is a
    /// pointer-and-length struct that the shim cannot receive by value; a
    /// `String` is copied so the caller owns a fresh handle; a scalar passes
    /// its value directly. This is the same conversion a template placeholder
    /// lowers to, so both spellings agree. Sema enforces the one-argument form,
    /// so the argument is mandatory here.
    pub(super) fn text_call(&self, arg: &Value) -> String {
        let ty = self.substitute(&arg.ty);
        let value = self.value(arg);
        match &ty.kind {
            TyKind::Str | TyKind::StaticStr => {
                format!("cl_text_str(({value}).ptr, ({value}).len)")
            }
            TyKind::Handle(name) if name == "String" => format!("cl_string_copy({value})"),
            // The shim defines one converter per distinct C integer width it
            // can format. A narrower or wider scalar is normalized to the
            // converter that preserves its value: a 32-bit signed or unsigned
            // conversion covers every machine-word integer, and a `float` is
            // promoted to `double`, matching how C already passes it to a
            // variadic formatter.
            TyKind::Scalar(scalar) => self.scalar_text(*scalar, &value),
            _ => {
                // The shim defines one converter per value type; a nullable
                // value formats through the same converter, so the helper
                // spelling must not carry the nullability marker.
                let value_ty = Ty {
                    kind: ty.kind.clone(),
                    nullable: false,
                };
                format!("cl_text_{}({value})", type_key(&value_ty))
            }
        }
    }

    /// The shim call that formats a scalar, normalizing to the converters the
    /// shim defines.
    ///
    /// A 16-bit or 8-bit integer and the pointer-sized signed integer fit the
    /// `i32` converter; `usize` on the 32-bit target fits the `u32` converter;
    /// an `f32` promotes to the `f64` converter. The decimal value is unchanged
    /// by the widening cast, so the printed text is the same.
    pub(super) fn scalar_text(&self, scalar: ScalarType, value: &str) -> String {
        match scalar {
            ScalarType::I8
            | ScalarType::I16
            | ScalarType::I32
            | ScalarType::Isize => format!("cl_text_i32((i32)({value}))"),
            ScalarType::U8 | ScalarType::U16 | ScalarType::U32 | ScalarType::Usize => {
                format!("cl_text_u32((u32)({value}))")
            }
            ScalarType::Bool => format!("cl_text_bool((int)({value}))"),
            ScalarType::F32 | ScalarType::F64 => format!("cl_text_f64((double)({value}))"),
        }
    }

    /// Renders a template as a string builder call, or a plain literal.
    ///
    /// A template with no placeholder is a `str` view of its literal bytes and
    /// allocates nothing. A template with a placeholder is an owned `String`.
    /// Integer placeholders become scalar pieces that the shim formats
    /// directly into the result, so they allocate no temporary `String`; a
    /// `bool` piece points at static text. A `str` or `String` placeholder is
    /// copied when the piece is built, before a sibling placeholder can
    /// release its source, which keeps the evaluation-order safety of the
    /// previous lowering. A `float` keeps the documented `%g` conversion and
    /// its one temporary. Any other formattable type falls back to the
    /// explicit converter.
    pub(super) fn template(&self, pieces: &[ValuePiece]) -> String {
        let has_placeholder = pieces
            .iter()
            .any(|piece| matches!(piece, ValuePiece::Placeholder { .. }));
        if !has_placeholder {
            let mut literal = Vec::new();
            for piece in pieces {
                if let ValuePiece::Literal(text) = piece {
                    literal.extend_from_slice(text.as_bytes());
                }
            }
            return format!("cl_str({})", escape_c_string(&literal));
        }
        let mut parts: Vec<String> = Vec::new();
        for piece in pieces {
            match piece {
                ValuePiece::Literal(text) if text.is_empty() => {}
                ValuePiece::Literal(text) => parts.push(format!(
                    "cl_str_part_bytes((const u8 *){}, {}u)",
                    escape_c_string(text.as_bytes()),
                    text.len()
                )),
                ValuePiece::Placeholder { value: inner, owned } => {
                    let ty = self.substitute(&inner.ty);
                    let value = self.value(inner);
                    let part = match &ty.kind {
                        TyKind::Str | TyKind::StaticStr => format!(
                            "cl_str_part_owned(cl_text_str(({value}).ptr, ({value}).len))"
                        ),
                        TyKind::Handle(name) if name == "String" => {
                            // An ordered placeholder already owns its copy at
                            // this position; a raw String piece (a producer
                            // that bypassed the ordering walk) keeps the
                            // defensive copy.
                            if *owned {
                                format!("cl_str_part_owned({value})")
                            } else {
                                format!("cl_str_part_owned(cl_string_copy({value}))")
                            }
                        }
                        TyKind::Scalar(scalar) => match scalar {
                            ScalarType::I8
                            | ScalarType::I16
                            | ScalarType::I32
                            | ScalarType::Isize => {
                                format!("cl_str_part_i32((i32)({value}))")
                            }
                            ScalarType::U8
                            | ScalarType::U16
                            | ScalarType::U32
                            | ScalarType::Usize => {
                                format!("cl_str_part_u32((u32)({value}))")
                            }
                            ScalarType::Bool => format!("cl_str_part_bool((int)({value}))"),
                            ScalarType::F32 | ScalarType::F64 => {
                                format!("cl_str_part_f64((double)({value}))")
                            }
                        },
                        _ => format!("cl_str_part_owned({})", self.text_call(inner)),
                    };
                    parts.push(part);
                }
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
        let declared = self
            .types
            .struct_fields(name)
            .map(<[(String, Ty)]>::to_vec)
            .unwrap_or_default();
        let mut values: Vec<String> = Vec::new();
        for (field, _) in &declared {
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
