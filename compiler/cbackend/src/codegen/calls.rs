//! Call arguments and compiler-known argument conversions.
//!
//! The emitter builds a call's argument list here so a pointer-lowered
//! writable lend can take its place's address and a `String` widens to the
//! `str` view a parameter expects.

use clc_ir::ops::Mode;
use clc_ir::graph::{Value, ValueKind};
use clc_ir::plan::ParameterForm;
use clc_ir::types::{contains_param, Ty, TyKind};

use super::ctree::expr::CExpr;
use super::ctree::ident::CTypeName;
use super::ctree::ty::CType;
use super::render::{address_of, builtin_cast, byte_pointer, char_pointer, view_pointer, widen_text_view};
use super::types::{is_struct_view, type_key, value_type};
use super::Emitter;

impl Emitter<'_> {
    /// A call's arguments, taking the address of pointer-lowered writable lends
    /// and widening a `String` to a `str` view where required.
    ///
    /// A `borrow` parameter of a non-duplicable struct lowers to `T *`, so the
    /// caller passes the address of its place; a nullable `borrow` parameter is
    /// an ownership out-slot and lowers to a pointer the same way. A call
    /// through a `func` value takes its parameter types and modes from
    /// `func_ty`. A declared function's parameter types follow the call's
    /// explicit type arguments, so an instantiated nullable slot decides its own
    /// pointer spelling. An `ffi` callee instead follows its mode-ignoring ABI
    /// prototype, so its arguments stay by value. A `str` parameter widens a
    /// `String` argument to a view over the owned bytes. Every other argument
    /// is passed as its value.
    ///
    /// `ffi_abi` marks a generated hook-wrapper call: its parameters are the
    /// original `ffi` declaration's, so they cross by value and a view uses
    /// its pointer member even though a `func` type supplied the parameter
    /// list. Without it a `func`-typed callee keeps the language pointer rules
    /// for a borrowed parameter.
    pub(super) fn call_arguments(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        func_ty: Option<&Ty>,
        ffi_abi: bool,
    ) -> Vec<CExpr> {
        let (modes, param_types) = match func_ty.and_then(|ty| match &self.substitute(ty).kind {
            TyKind::Func(signature) => Some((
                signature
                    .params
                    .iter()
                    .map(|param| param.mode)
                    .collect::<Vec<_>>(),
                signature
                    .params
                    .iter()
                    .map(|param| param.ty.clone())
                    .collect::<Vec<_>>(),
            )),
            _ => None,
        }) {
            Some((modes, types)) => (Some(modes), Some(types)),
            // A declared function keeps its own signature, instantiated with
            // the call's explicit type arguments when there are any.
            None => (
                self.callee_modes(callee),
                self.instance_param_types(callee, type_args),
            ),
        };
        let user_call = !ffi_abi && self.called_function(callee).is_some();
        // A declared callee passes each argument the way its prepared body
        // takes the formal, so the call and the prototype agree.
        let callee_forms = if func_ty.is_none() && user_call {
            self.callee_parameter_forms(callee, type_args)
        } else {
            None
        };
        // An `ffi` callee ignores the language's modes and types its parameters
        // by the ABI table.
        let crosses_ffi = ffi_abi || (func_ty.is_none() && !user_call);
        args.iter()
            .enumerate()
            .map(|(index, arg)| {
                let expected = param_types.as_ref().and_then(|types| types.get(index));
                let mode = modes.as_ref().and_then(|modes| modes.get(index)).copied();
                // A null argument is typed by its parameter: a struct-typed
                // view wants the zero view, while an `ffi` parameter keeps the
                // plain null its mode-ignoring ABI prototype spells. A value
                // inferred from `null` carries the same shape, so it takes the
                // parameter's null value too.
                let null_parameter = expected.filter(|expected| {
                    !crosses_ffi
                        && (matches!(arg.kind, ValueKind::Null)
                            || (self.is_null_shaped(arg) && self.carries_null_value(expected)))
                });
                let nulls = expected.filter(|_| !crosses_ffi).and_then(|expected| self.null_conditional(arg, expected));
                let passed = match (nulls, null_parameter) {
                    (Some(nulls), _) => nulls,
                    // A computed value still runs before the parameter takes
                    // its own empty value; the null literal itself has nothing
                    // to run; and a conditional takes the parameter's own null
                    // value in each arm.
                    (None, Some(expected)) => {
                        if matches!(arg.kind, ValueKind::Null) || self.carries_null_shape(arg) {
                            self.null_value(expected)
                        } else if matches!(arg.kind, ValueKind::Conditional { .. }) {
                            self.conditional_arm(arg, expected)
                        } else {
                            CExpr::group(CExpr::comma(self.value(arg), self.null_value(expected)))
                        }
                    }
                    (None, None) => self.argument(arg, expected),
                };
                let passed = match expected {
                    Some(expected) if crosses_ffi => self.ffi_argument(arg, expected, passed),
                    _ => passed,
                };
                // The planned form of the formal decides whether the argument
                // is the address of the caller's storage (a nullable out-slot,
                // a struct lent in place), not the written argument type; the
                // front end has already required such an argument to be an
                // exact-typed place. A declared callee's prepared body plans
                // its own formals. A call through a `func` value takes the
                // program's form for its signature's parameter; one that still
                // mentions a type parameter is not yet the instance's type, so
                // the substituted argument type stands in for it. An `ffi`
                // callee ignores modes in its prototype, so its arguments stay
                // by value.
                let form_of = |ty: &Ty| self.types.forms.form(ty, mode.unwrap_or(Mode::None));
                let pointer = if crosses_ffi {
                    false
                } else if let Some(form) = callee_forms.and_then(|forms| forms.get(index)) {
                    *form == ParameterForm::ByPointer
                } else {
                    match expected.filter(|expected| !contains_param(expected)) {
                        Some(expected) => form_of(expected) == ParameterForm::ByPointer,
                        None => user_call && form_of(&self.substitute(&arg.ty)) == ParameterForm::ByPointer,
                    }
                };
                match arg.kind {
                    _ if !pointer => passed,
                    // The address of a conditional is not an lvalue in C, so
                    // each arm takes its own address: the select then yields
                    // the chosen arm's pointer, and a nested conditional
                    // recurses per arm.
                    ValueKind::Conditional { .. } => self.conditional_address(arg),
                    _ => address_of(passed),
                }
            })
            .collect()
    }

    /// An argument as the ABI type its `ffi` parameter declares.
    fn ffi_argument(&self, arg: &Value, expected: &Ty, passed: CExpr) -> CExpr {
        // A callback parameter is a C function pointer in the `ffi` ABI
        // spelling. The language value is a compatible plain pointer, but its
        // parameter types may spell the same widths differently (`i32` vs
        // `LONG` on m68k), so the boundary takes an explicit cast the
        // accepted-set contract justifies.
        if matches!(expected.kind, TyKind::Func(_)) {
            let abi = self.ffi_ctype(expected);
            if value_type(expected, self.types).same_c(&abi) {
                return passed;
            }
            // A direct function-type cast trips `-Wcast-function-type`; the
            // documented `void (*)(void)` intermediate is the warning-free
            // spelling of the same ABI-identical conversion.
            let any = CType::pointer(CType::function(CType::name(CTypeName::builtin("void")), Vec::new()));
            return CExpr::cast(abi, CExpr::cast(any, CExpr::group(passed)));
        }
        // An uncontracted `ffi` parameter takes its ABI type from the FFI
        // table, so a view argument whose ABI type is a pointer crosses as the
        // view's pointer member rather than as the view struct, cast to the
        // pointer the prototype declares. A `cstring` parameter is already a C
        // pointer (its literals and values are pointers), so it never wraps.
        if crate::abi::ffi_type(expected) == "APTR" && self.argument_crosses_as_view(arg, expected) {
            return builtin_cast("APTR", view_pointer(passed));
        }
        passed
    }

    /// The planned parameter forms of a declared callee's prepared body: the
    /// declared function's own, or, with type arguments, the instance's they
    /// name.
    fn callee_parameter_forms(&self, callee: &str, type_args: &[Ty]) -> Option<&[ParameterForm]> {
        let decl = self.called_function(callee)?;
        let plan = if type_args.is_empty() {
            self.declared_plan(&decl.id)?
        } else {
            let key: Vec<String> = type_args.iter().map(type_key).collect();
            self.instance_plan(&decl.id.name, &key.join("_"))?
        };
        Some(plan.parameter_forms())
    }

    /// The address of a conditional argument, one address per arm.
    ///
    /// A conditional is not an lvalue in C, so the address of the whole select
    /// cannot be spelled; each arm takes its own address instead, and a nested
    /// conditional recurses. The condition is evaluated once, exactly as the
    /// select itself would evaluate it.
    fn conditional_address(&self, value: &Value) -> CExpr {
        match &value.kind {
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => CExpr::group(CExpr::conditional(
                self.value(condition),
                self.conditional_address(then_value),
                self.conditional_address(else_value),
            )),
            _ => address_of(self.value(value)),
        }
    }

    /// True when an uncontracted extern receives the argument as a view.
    ///
    /// A slice or `str` value crosses as its pointer member; an owned `String`
    /// widens to the `str` view first, so the widened value crosses the same
    /// way. A `cstring` argument is already a C pointer and never wraps.
    fn argument_crosses_as_view(&self, arg: &Value, expected: &Ty) -> bool {
        // The argument's recorded type can still be opaque in a generic body;
        // the instance substitution resolves the member read, exactly as the
        // argument widening does.
        let arg_ty = self.resolved_value_ty(arg);
        if is_struct_view(&arg_ty) {
            return true;
        }
        matches!(&arg_ty.kind, TyKind::Handle(name) if name == "String")
            && matches!(
                self.substitute(expected).kind,
                TyKind::Str | TyKind::StaticStr
            )
    }

    /// A closure call's arguments against the lambda's own parameter types.
    ///
    /// A closure's value carries its parameter list separately from a named
    /// function's signature. The same widening and literal conversions apply:
    /// an owned `String` passed to a `str` parameter becomes the view, and a
    /// `static str` passed to a `cstring` parameter stays the raw pointer.
    pub(super) fn closure_arguments(&self, args: &[Value], params: Option<&[Ty]>) -> Vec<CExpr> {
        args.iter()
            .enumerate()
            .map(|(index, arg)| self.argument(arg, params.and_then(|params| params.get(index))))
            .collect()
    }

    /// One argument, widening an owned `String` to the `str` view a parameter
    /// expects, or a literal to the C string pointer a `cstring` expects.
    ///
    /// The view reads the owned bytes through the shim helpers, so it allocates
    /// nothing and stays valid for the call. The conversion is a single shim
    /// call so a complex argument such as a template builder is evaluated
    /// exactly once. A `static str` literal is already a NUL-terminated C
    /// string, so a `cstring` parameter takes it directly instead of a `ClStr`
    /// view.
    fn argument(&self, arg: &Value, expected: Option<&Ty>) -> CExpr {
        let Some(expected) = expected else {
            return self.value(arg);
        };
        let wanted = self.substitute(expected);
        if matches!(wanted.kind, TyKind::CString) {
            if let ValueKind::Str(literal) = &arg.kind {
                return CExpr::string(literal.as_bytes());
            }
            // A view's pointer member carries the byte pointer the parameter
            // expects: the sanctioned conversion spells the same cast the
            // store spells. Every other raw argument was rejected before
            // emission.
            if matches!(self.resolved_value_ty(arg).kind, TyKind::Raw(_)) {
                return char_pointer(self.value(arg));
            }
        }
        // A text view's pointer member passed at a raw parameter spells the
        // sanctioned cast, exactly as the store does.
        if self.raw_text_view_pointer(arg, expected) {
            return byte_pointer(self.value(arg));
        }
        if matches!(wanted.kind, TyKind::Str | TyKind::StaticStr) {
            // A conditional argument keeps each arm's own nullness: a null
            // arm carries the parameter's zero view and an owned arm
            // widens to the view, so one C `?:` carries one type in both
            // arms. Widening the whole conditional would build a view over
            // whichever arm ran, including the null one, which
            // dereferences the null handle.
            if matches!(arg.kind, ValueKind::Conditional { .. }) {
                return self.conditional_arm(arg, expected);
            }
            // A possibly-null handle keeps its nullness through the
            // widening: the view constructor would dereference it, so the
            // argument selects the parameter's empty view under a null
            // test. A generic member read resolves through its instance
            // here, so its nullness reaches the test.
            let arg_ty = self.resolved_value_ty(arg);
            if let Some(guarded) = self.guarded_view_widening(arg, &arg_ty, expected) {
                return guarded;
            }
            return widen_text_view(self.value(arg), &arg_ty, &wanted);
        }
        self.value(arg)
    }
}
