//! Call-argument rendering and the compiler-known intrinsic helpers.
//!
//! The emitter renders a call's argument list here so a pointer-lowered
//! writable lend can take its place's address, and it renders the reserved
//! built-ins and the compiler-known view builders `rawSlice`, `rawStr`, and
//! `slice` here so the view struct and its bounds guard live in one place.

use clc_front::backend::ast::Mode;
use clc_front::backend::ir::{ParameterForm, PlaceBase, Value, ValueKind};
use clc_front::backend::types::{contains_param, Ty, TyKind};

use super::render::escape_c_string;
use super::types::{c_type, declarator, is_struct_view, type_key};
use super::Emitter;

impl Emitter<'_> {
    /// Emits the bounds guard of the `slice` intrinsic.
    ///
    /// A slice is legal only when `lo <= hi` and `hi` lies inside the source
    /// view. The guard runs before the view is built, so an out-of-range
    /// request traps with E11211 instead of reading past the storage.
    pub(super) fn emit_slice_guard(&mut self, args: &[Value]) {
        if let Some(condition) = self.slice_guard_condition(args) {
            self.push(&format!(
                "    if ({condition}) cl_trap(\"E11211\", \"index out of range\");"
            ));
        }
    }

    /// The condition under which a `slice` request is out of range.
    ///
    /// A slice is illegal when `lo > hi` or `hi` lies past the source view.
    /// The same condition drives the statement guard and the inline guard a
    /// short-circuit operand embeds.
    pub(super) fn slice_guard_condition(&self, args: &[Value]) -> Option<String> {
        let view = args.first()?;
        let lo = args.get(1)?;
        let hi = args.get(2)?;
        let source = self.slice_source(view);
        let lo_c = self.value(lo);
        let hi_c = self.value(hi);
        // A zero low bound and a zero high bound are both satisfiable for
        // every unsigned length: `0 > 0` and `0 > len` are false. Emitting
        // the upper comparison would be dead code, and GCC reports the
        // unsigned form under `-Werror=type-limits`.
        if matches!(lo.kind, ValueKind::Int(0)) && matches!(hi.kind, ValueKind::Int(0)) {
            return None;
        }
        let upper = format!("(usize)({hi_c}) > {}", source.length);
        // A constant zero low bound can never exceed an unsigned high bound,
        // so the lower clause is skipped; emitting `0 > x` would be dead code
        // and trips `-Wtype-limits` on an unsigned high bound.
        Some(match &lo.kind {
            ValueKind::Int(0) => upper,
            _ => format!("(usize)({lo_c}) > (usize)({hi_c}) || {upper}"),
        })
    }

    /// The pointer and element count of the storage a `slice` selects from.
    ///
    /// A growable view carries its own `ptr` and `len` fields; a fixed array
    /// decays to a pointer to its first element. The view's element is one
    /// iteration step, so a view of rows stores a row pointer and both the
    /// length and the guard bound count rows. This lets `slice` accept a fixed
    /// array without emitting `(arr).ptr`, which is not C.
    fn slice_source(&self, view: &Value) -> SliceSource {
        let ty = self.substitute(&view.ty);
        let value = self.value(view);
        match &ty.kind {
            TyKind::Array { extents, .. } if extents.iter().all(Option::is_some) => {
                let count = extents.first().and_then(|size| *size).unwrap_or(0);
                SliceSource {
                    pointer: value,
                    length: format!("(usize){count}"),
                }
            }
            _ => SliceSource {
                pointer: format!("({value}).ptr"),
                length: format!("(usize)(({value}).len)"),
            },
        }
    }

    /// Renders a call's argument list, taking the address of pointer-lowered
    /// writable lends and widening a `String` to a `str` view where required.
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
    pub(super) fn call_arguments(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        func_ty: Option<&Ty>,
    ) -> String {
        self.call_arguments_with(callee, type_args, args, func_ty, false)
    }

    /// Renders a call's argument list with an explicit `ffi` ABI sigil.
    ///
    /// `ffi_abi` marks a generated hook-wrapper call: its parameters are the
    /// original `ffi` declaration's, so they cross by value and a view uses
    /// its pointer member even though a `func` type supplied the parameter
    /// list. Without the sigil a `func`-typed callee keeps the language
    /// pointer rules for a borrowed parameter.
    pub(super) fn call_arguments_with(
        &self,
        callee: &str,
        type_args: &[Ty],
        args: &[Value],
        func_ty: Option<&Ty>,
        ffi_abi: bool,
    ) -> String {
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
        let user_call = !ffi_abi && self.resolve_function(callee).is_some();
        // A declared callee passes each argument the way its prepared body
        // takes the formal, so the call and the prototype agree.
        let callee_forms = if func_ty.is_none() && user_call {
            self.callee_parameter_forms(callee, type_args)
        } else {
            None
        };
        let rendered: Vec<String> = args
            .iter()
            .enumerate()
            .map(|(index, arg)| {
                let expected = param_types.as_ref().and_then(|types| types.get(index));
                let mode = modes.as_ref().and_then(|modes| modes.get(index)).copied();
                // A null argument is typed by its parameter: a struct-typed
                // view wants the zero view, while an `ffi` parameter keeps the
                // plain null its mode-ignoring ABI prototype spells. A value
                // inferred from `null` carries the same shape, so it takes the
                // parameter's null value too.
                let text = if !ffi_abi
                    && (matches!(arg.kind, ValueKind::Null)
                        || (self.is_null_shaped(arg)
                            && expected.is_some_and(|expected| self.carries_null_value(expected))))
                    && (func_ty.is_some() || user_call)
                {
                    match expected {
                        Some(expected) => {
                            let empty = self.null_value(expected);
                            // A computed value still runs before the
                            // parameter takes its own empty value; the null
                            // literal itself has nothing to run; and a
                            // conditional renders per arm with the
                            // parameter's own null value.
                            if matches!(arg.kind, ValueKind::Null)
                                || self.carries_null_shape(arg)
                            {
                                empty
                            } else if matches!(arg.kind, ValueKind::Conditional { .. }) {
                                self.conditional_arm(arg, expected)
                            } else {
                                format!("({}, {empty})", self.value(arg))
                            }
                        }
                        None => self.argument_text(arg, expected),
                    }
                } else {
                    self.argument_text(arg, expected)
                };
                // A callback parameter is a C function pointer in the `ffi`
                // ABI spelling. The language value is a compatible plain
                // pointer, but its parameter types may spell the same widths
                // differently (`i32` vs `LONG` on m68k), so the boundary takes
                // an explicit cast the accepted-set contract justifies.
                let text = if ffi_abi || (func_ty.is_none() && !user_call) {
                    match expected {
                        Some(expected) if matches!(expected.kind, TyKind::Func(_)) => {
                            let language = c_type(expected, self.types);
                            let abi = self.ffi_c_type(expected);
                            if language == abi {
                                text
                            } else {
                                // A direct function-type cast trips
                                // `-Wcast-function-type`; the documented
                                // `void (*)(void)` intermediate is the
                                // warning-free spelling of the same
                                // ABI-identical conversion.
                                format!("({abi})(void (*)(void))({text})")
                            }
                        }
                        _ => text,
                    }
                } else {
                    text
                };
                // An uncontracted `ffi` parameter takes its ABI type from the
                // FFI table, so a view argument whose ABI type is a pointer
                // crosses as the view's pointer member rather than as the view
                // struct, cast to the pointer the prototype declares. A
                // `cstring` parameter is already a C pointer (its literals and
                // values render as pointers), so it never wraps. The prototype
                // and the tables are unchanged.
                let text = if ffi_abi || (func_ty.is_none() && !user_call) {
                    match expected {                        Some(expected)
                            if crate::abi::ffi_type_with(expected, None) == "APTR"
                                && self.argument_crosses_as_view(arg, expected) =>
                        {
                            format!("(APTR)({text}).ptr")
                        }
                        _ => text,
                    }
                } else {
                    text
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
                let pointer = if ffi_abi || (func_ty.is_none() && !user_call) {
                    false
                } else if let Some(form) = callee_forms.and_then(|forms| forms.get(index)) {
                    *form == ParameterForm::ByPointer
                } else {
                    match expected.filter(|expected| !contains_param(expected)) {
                        Some(expected) => form_of(expected) == ParameterForm::ByPointer,
                        None => user_call && form_of(&self.substitute(&arg.ty)) == ParameterForm::ByPointer,
                    }
                };
                if pointer {
                    // The address of a conditional is not an lvalue in C, so
                    // each arm takes its own address: the select then yields
                    // the chosen arm's pointer, and a nested conditional
                    // recurses per arm.
                    if matches!(arg.kind, ValueKind::Conditional { .. }) {
                        self.conditional_address_text(arg)
                    } else {
                        format!("&({text})")
                    }
                } else {
                    text
                }
            })
            .collect();
        rendered.join(", ")
    }

    /// The planned parameter forms of a declared callee's prepared body: the
    /// declared function's own, or, with type arguments, the instance's they
    /// name.
    fn callee_parameter_forms(&self, callee: &str, type_args: &[Ty]) -> Option<&[ParameterForm]> {
        let info = self.resolve_function(callee)?;
        let plan = if type_args.is_empty() {
            self.declared_plan(&info.module, &info.decl.name)?
        } else {
            let key: Vec<String> = type_args.iter().map(type_key).collect();
            self.instance_plan(&info.decl.name, &key.join("_"))?
        };
        Some(plan.parameter_forms())
    }

    /// Renders the address of a conditional argument, one address per arm.
    ///
    /// A conditional is not an lvalue in C, so the address of the whole select
    /// cannot be spelled; each arm takes its own address instead, and a nested
    /// conditional recurses. The condition is evaluated once, exactly as the
    /// select itself would evaluate it.
    fn conditional_address_text(&self, value: &Value) -> String {
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            let condition = self.value(condition);
            let then_text = self.conditional_address_text(then_value);
            let else_text = self.conditional_address_text(else_value);
            return format!("({condition} ? {then_text} : {else_text})");
        }
        format!("&({})", self.value(value))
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

    /// Renders a closure call's arguments against the lambda's own parameter
    /// types.
    ///
    /// A closure's value carries its parameter list separately from a named
    /// function's signature. The same widening and literal conversions apply:
    /// an owned `String` passed to a `str` parameter becomes the view, and a
    /// `static str` passed to a `cstring` parameter stays the raw pointer.
    pub(super) fn closure_arguments(
        &self,
        args: &[Value],
        params: Option<&[Ty]>,
    ) -> Vec<String> {
        args.iter()
            .enumerate()
            .map(|(index, arg)| self.argument_text(arg, params.and_then(|p| p.get(index))))
            .collect()
    }

    /// Renders one argument, widening an owned `String` to the `str` view a
    /// parameter expects, or a literal to the C string pointer a `cstring`
    /// expects.
    ///
    /// The view reads the owned bytes through the shim helpers, so it allocates
    /// nothing and stays valid for the call. The conversion is emitted as a
    /// single shim call so a complex argument such as a template builder is
    /// evaluated exactly once. A `static str` literal is already a
    /// NUL-terminated C string, so a `cstring` parameter takes it directly
    /// instead of a `ClStr` view.
    pub(super) fn argument_text(&self, arg: &Value, expected: Option<&Ty>) -> String {
        let wants_cstring = expected.is_some_and(|expected| {
            matches!(self.substitute(expected).kind, TyKind::CString)
        });
        if wants_cstring {
            if let ValueKind::Str(literal) = &arg.kind {
                return escape_c_string(literal.as_bytes());
            }
            // A view's pointer member carries the byte pointer the parameter
            // expects: the sanctioned conversion spells the same cast the
            // store spells. Every other raw argument was rejected before
            // emission.
            if matches!(self.resolved_value_ty(arg).kind, TyKind::Raw(_)) {
                return format!("(char *)({})", self.value(arg));
            }
        }
        // A text view's pointer member passed at a raw parameter spells the
        // sanctioned cast, exactly as the store does.
        if let Some(expected) = expected {
            if self.raw_text_view_pointer(arg, expected) {
                return format!("(u8 *)({})", self.value(arg));
            }
        }
        let text = self.value(arg);
        let arg_ty = self.resolved_value_ty(arg);
        let wants_str = expected.is_some_and(|expected| {
            matches!(
                self.substitute(expected).kind,
                TyKind::Str | TyKind::StaticStr
            )
        });
        if wants_str {
            if let Some(expected) = expected {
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
                // argument carries the parameter's own null guard instead.
                // The argument is evaluated inside an expression, so its own
                // operand guards ride inline, once, ahead of the test. A
                // generic member read resolves through its instance here, so
                // its nullness reaches the guard.
                if matches!(&arg_ty.kind, TyKind::Handle(name) if name == "String") {
                    if let Some(guarded) =
                        self.guarded_view_widening_inline(arg, &arg_ty, expected)
                    {
                        return guarded;
                    }
                    return format!("cl_string_view({text})");
                }
            }
        }
        text
    }

    /// Renders a reserved built-in call or a compiler-known view builder.
    pub(super) fn intrinsic(&self, name: &str, args: &[Value], type_arg: Option<&Ty>) -> String {
        match name {
            "len" => {
                if let Some(inner) = args.first() {
                    let ty = self.resolved_value_ty(inner);
                    let inner_c = self.value(inner);
                    return match &ty.kind {
                        TyKind::Str | TyKind::StaticStr => format!("({inner_c}).len"),
                        // An owned `String` is a handle, not a view: its byte
                        // count comes from the view the implicit `String` to
                        // `str` widening builds.
                        TyKind::Handle(name) if name == "String" => {
                            format!("(cl_string_view({inner_c})).len")
                        }
                        // The zero-terminated view keeps no length field; the
                        // runtime helper walks to the terminator.
                        TyKind::CString => {
                            format!("cl_cstring_len({inner_c})")
                        }
                        // The growable array keeps its element count in a
                        // `count` field, so `len` reads that field.
                        TyKind::Struct(struct_name, _) if struct_name == "Array" => {
                            format!("({inner_c}).count")
                        }
                        TyKind::Array { extents, .. } if extents.iter().any(Option::is_none) => {
                            format!("({inner_c}).len")
                        }
                        // The elements of a fixed array are its
                        // first-dimension values; every later extent belongs
                        // to the element type, so `len` reports the outermost
                        // count.
                        TyKind::Array { extents, .. } => {
                            let extent = extents.first().and_then(|size| *size).unwrap_or(0);
                            format!("{extent}")
                        }
                        _ => "0".to_owned(),
                    };
                }
                "0".to_owned()
            }
            "rawSlice" => {
                let pointer = self.intrinsic_arg(args, 0);
                let count = self.intrinsic_arg(args, 1);
                let element = self.intrinsic_element(type_arg, args.first());
                format!(
                    "((ClSlice_{}){{ {}, (usize)({}) }})",
                    type_key(&element),
                    pointer,
                    count
                )
            }
            "rawStr" => {
                let pointer = self.intrinsic_arg(args, 0);
                let count = self.intrinsic_arg(args, 1);
                format!("((ClStr){{ {}, (usize)({}) }})", pointer, count)
            }
            "slice" => {
                let source = match args.first() {
                    Some(view) => self.slice_source(view),
                    None => SliceSource {
                        pointer: "0".to_owned(),
                        length: "0".to_owned(),
                    },
                };
                let low = self.intrinsic_arg(args, 1);
                let high = self.intrinsic_arg(args, 2);
                let element = self.intrinsic_element(type_arg, args.first());
                let offset = format!("({}) + ({low})", source.pointer);
                format!(
                    "((ClSlice_{}){{ {offset}, (usize)(({high}) - ({low})) }})",
                    type_key(&element)
                )
            }
            // The second argument is the field spelling the parser recorded
            // as a path. The C `offsetof` macro carries the same spelling and
            // measures the real padded layout, so the value position and the
            // constant position agree.
            "offsetof" => match type_arg {
                Some(ty) => {
                    let ty = self.substitute(ty);
                    // A deferred type parameter can instantiate with a type
                    // that has no struct members; the pre-fix spelling was the
                    // zero fallback, which keeps the translation unit valid.
                    if !matches!(ty.kind, TyKind::Struct(..)) {
                        return "0".to_owned();
                    }
                    let field = args
                        .first()
                        .and_then(offsetof_field_name)
                        .unwrap_or_default();
                    format!(
                        "offsetof({}, {})",
                        c_type(&ty, self.types),
                        super::member_c_name(&field)
                    )
                }
                None => "0".to_owned(),
            },
            "sizeof" => match type_arg {
                Some(ty) => {
                    let ty = self.substitute(ty);
                    // A fixed array measures the whole type, spelled through
                    // the declarator so a function-pointer element keeps its
                    // extents inside the pointer's parentheses. The declarator
                    // folds a fixed array to its element for a variable
                    // declaration, which would measure one element instead.
                    match &ty.kind {
                        TyKind::Array { element, extents }
                            if extents.iter().all(Option::is_some) =>
                        {
                            // A function-pointer element keeps its extents
                            // inside the pointer's parentheses; every other
                            // fixed array spells its element's C type with the
                            // extents appended.
                            if matches!(element.kind, TyKind::Func(_)) {
                                format!("sizeof({})", declarator(&ty, "", self.types))
                            } else {
                                let mut text = c_type(element, self.types);
                                for extent in extents.iter().flatten() {
                                    text.push_str(&format!("[{extent}]"));
                                }
                                format!("sizeof({text})")
                            }
                        }
                        _ => format!("sizeof({})", c_type(&ty, self.types)),
                    }
                }
                None => "0".to_owned(),
            },
            // The hardware intrinsics become a `volatile`-qualified access at
            // the intrinsic's native width. The qualifier is what forbids
            // folding, caching, and reordering; no byte swap is emitted.
            "readVolatile8" | "readVolatile16" | "readVolatile32" => {
                let width = volatile_width(name);
                let addr = self.intrinsic_arg(args, 0);
                format!("(*(volatile {width} *)({addr}))")
            }
            "writeVolatile8" | "writeVolatile16" | "writeVolatile32" => {
                let width = volatile_width(name);
                let addr = self.intrinsic_arg(args, 0);
                let value = self.intrinsic_arg(args, 1);
                format!("(*(volatile {width} *)({addr}) = ({value}))")
            }
            _ => "0".to_owned(),
        }
    }

    /// The rendered C of an intrinsic argument, or `0` when it is absent.
    fn intrinsic_arg(&self, args: &[Value], index: usize) -> String {
        args.get(index)
            .map(|arg| self.value(arg))
            .unwrap_or_else(|| "0".to_owned())
    }

    /// The element type of a view-builder intrinsic.
    ///
    /// An explicit type argument wins; otherwise the element is one step of
    /// iteration over the source view, so a multi-extent source yields whole
    /// rows, or the pointee of a first `raw` argument.
    fn intrinsic_element(&self, type_arg: Option<&Ty>, first: Option<&Value>) -> Ty {
        if let Some(ty) = type_arg {
            return self.substitute(ty);
        }
        let Some(first) = first else {
            return Ty::unknown();
        };
        let ty = self.substitute(&first.ty);
        match &ty.kind {
            TyKind::Array { .. } => ty.iterated_element(),
            TyKind::Raw(inner) => (**inner).clone(),
            _ => Ty::unknown(),
        }
    }
}

/// The field spelling of an `offsetof` argument.
///
/// The parser records the field as a simple name; lowering keeps it as a path
/// so it names no storage. A place spelling is accepted too, which keeps the
/// renderer total for a lowered form that resolved the name early.
fn offsetof_field_name(value: &Value) -> Option<String> {
    match &value.kind {
        ValueKind::Path(path) => path.last().cloned(),
        ValueKind::Place(place) => match &place.base {
            PlaceBase::Local(name) | PlaceBase::Param(name) => Some(name.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// The pointer and element count of a slice source.
struct SliceSource {
    /// The pointer the slice offsets advance in elements; for a view of rows
    /// it advances a whole row at a time.
    pointer: String,
    /// The number of elements the source holds.
    length: String,
}

/// The C scalar name a volatile intrinsic accesses, keyed by its name.
///
/// The suffix of `readVolatileN`/`writeVolatileN` is the access width, so the
/// qualifier is applied to the matching unsigned C type.
fn volatile_width(name: &str) -> &'static str {
    match name {
        "readVolatile8" | "writeVolatile8" => "u8",
        "readVolatile16" | "writeVolatile16" => "u16",
        "readVolatile32" | "writeVolatile32" => "u32",
        _ => "u8",
    }
}
