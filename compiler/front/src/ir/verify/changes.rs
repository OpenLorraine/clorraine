//! Whether evaluating a stored value may change its own destination, as the
//! verifier derives it.
//!
//! The planner and the emitter share one predicate for this question; the
//! verifier answers it on its own, so a blind spot of that predicate is not
//! also a blind spot here. A move is read from the graph: an owned place
//! read where the evaluated value takes it over (a literal field or element,
//! a conditional arm in such a position, the value a fill stores, a non-place
//! argument an owning `take` formal consumes). A writable lend is read from
//! the lowering's call records (a `borrow` formal of a declared function or
//! a func-typed binding; an `ffi` callee takes its arguments by value), from
//! a module-level func-typed global's type, from
//! an address taken, and from the checker's capture modes (a `[borrow]`
//! lambda capture). A
//! `take` of a plain place is the fill's own move-out, which empties the
//! saved range itself, so it is not counted.

use super::flow::Checker;
use super::recipes::owns;
use crate::ops::{Mode, UnaryOp};
use crate::ir::{Place, Projection, Value, ValueKind};
use crate::types::{CaptureMode, TyKind};

impl Checker<'_> {
    /// True when evaluating `value` may change storage overlapping
    /// `destination` before it is stored.
    pub(super) fn changes(&self, value: &Value, destination: &Place) -> bool {
        self.changes_in(value, true, destination)
    }

    /// True when a function that evaluating `value` calls may reach the storage
    /// of a store that names no place of the body: it gets a raw pointer, a
    /// writable lend or a closure, or it may use a module's pointer.
    pub(super) fn reaches_unnamed(&self, value: &Value) -> bool {
        self.reaches_by_module(value) || self.hands_out_pointer(value)
    }

    /// True when evaluating `value` calls a function of the program while a
    /// module-level binding can hold a pointer: the function may reach any
    /// storage whose address was taken.
    pub(super) fn reaches_by_module(&self, value: &Value) -> bool {
        fn calls(checker: &Checker<'_>, value: &Value) -> bool {
            matches!(&value.kind, ValueKind::Call { callee, .. } if checker.runs_program_code(callee))
                || crate::ir::concrete::value_children(value).into_iter().any(|child| calls(checker, child))
        }
        calls(self, value) && self.types.a_module_holds_pointers()
    }

    /// True when evaluating `value` calls a function with a raw pointer, a
    /// writable lend or a closure.
    fn hands_out_pointer(&self, value: &Value) -> bool {
        let hands = match &value.kind {
            ValueKind::Call { callee, args, receiver, .. } if !callee.starts_with("$cl_closure__") => {
                let modes = match (receiver.as_deref(), args.first()) {
                    (Some(callable), _) => function_modes(callable),
                    (None, Some(callable)) if callee == "$cl_closure_call__" => {
                        std::iter::once(Mode::None).chain(function_modes(callable)).collect()
                    }
                    _ => self.recorded_modes(callee, args.len()),
                };
                args.iter().enumerate().any(|(index, arg)| {
                    modes.get(index) == Some(&Mode::Borrow)
                        || matches!(self.slots.value_type(arg).kind, TyKind::Raw(_) | TyKind::Closure(_))
                })
            }
            _ => false,
        };
        hands || crate::ir::concrete::value_children(value).into_iter().any(|child| self.hands_out_pointer(child))
    }

    /// True for a callee that is neither built in nor an `ffi` function.
    fn runs_program_code(&self, callee: &str) -> bool {
        let foreign = crate::ir::origins::of(self.graph).calls.iter().any(|call| call.callee == callee && call.ffi);
        !foreign && (!callee.starts_with("$cl_") || callee == "$cl_closure_call__")
    }

    /// [`Self::changes`] for a value evaluated where it is taken over
    /// (`moving`) or only read.
    fn changes_in(&self, value: &Value, moving: bool, destination: &Place) -> bool {
        let names = |value: &Value| {
            place_of(value).is_some_and(|place| may_overlap(&place, destination))
                && owns(self.types, &self.slots.value_type(value))
        };
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| self.changes_in(field, true, destination)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().chain(fill.as_deref()).any(|element| self.changes_in(element, true, destination))
            }
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.changes_in(condition, false, destination)
                    || self.changes_in(then_value, moving, destination)
                    || self.changes_in(else_value, moving, destination)
            }
            ValueKind::Call { callee, args, .. } if callee.starts_with("$cl_closure__") => {
                let Some(site) = callee.strip_prefix("$cl_closure__").and_then(|site| site.parse::<usize>().ok()) else {
                    return false;
                };
                let Some(closure) = self.closures.and_then(|closures| closures.get(&site)) else {
                    return false;
                };
                closure.captures.len() == args.len()
                    && closure.captures.iter().zip(args).any(|(info, capture)| {
                        info.mode == CaptureMode::WriteBorrow
                            && matches!(&capture.kind, ValueKind::Unary { op: UnaryOp::AddressOf, operand } if names(operand))
                    })
            }
            ValueKind::Call { callee, args, .. } if callee == "$cl_closure_call__" => {
                let Some((callable, call_args)) = args.split_first() else {
                    return false;
                };
                self.changes_in(callable, false, destination)
                    || self.arguments_change(call_args, &function_modes(callable), destination, &names)
            }
            ValueKind::Call { args, receiver, callee, .. } => {
                let modes = match receiver.as_deref() {
                    Some(callable) => function_modes(callable),
                    None => self.recorded_modes(callee, args.len()),
                };
                receiver.as_deref().is_some_and(|callable| self.changes_in(callable, false, destination))
                    || self.arguments_change(args, &modes, destination, &names)
            }
            ValueKind::Unary {
                op: UnaryOp::AddressOf,
                operand,
            } => names(operand) || self.changes_in(operand, false, destination),
            _ => {
                if place_of(value).is_some() {
                    return moving && names(value);
                }
                // A field or element of a fill takes the whole filled value
                // over from its sources.
                let mut parts = parts_of(value).into_iter();
                match (&value.kind, parts.next()) {
                    (ValueKind::Member { .. } | ValueKind::Index { .. }, Some(base)) => {
                        let base_moving = moving && filled(base);
                        self.changes_in(base, base_moving, destination) || parts.any(|part| self.changes_in(part, false, destination))
                    }
                    (_, Some(first)) => {
                        self.changes_in(first, false, destination) || parts.any(|part| self.changes_in(part, false, destination))
                    }
                    (_, None) => false,
                }
            }
        }
    }

    /// True when a call's arguments change the destination: one lent to a
    /// `borrow` formal names it, or an argument a `take` formal consumes
    /// (other than a plain place) moves part of it.
    fn arguments_change(&self, args: &[Value], modes: &[Mode], destination: &Place, names: &dyn Fn(&Value) -> bool) -> bool {
        args.iter().enumerate().any(|(index, arg)| match modes.get(index) {
            Some(Mode::Borrow) if names(arg) => true,
            Some(Mode::Take) => place_of(arg).is_none() && self.changes_in(arg, true, destination),
            _ => self.changes_in(arg, false, destination),
        })
    }

    /// The declared parameter modes the lowering recorded for a call of
    /// `callee` with `count` arguments, or none when it recorded no such
    /// call. An `ffi` callee follows its mode-ignoring prototype, so its
    /// arguments are passed by value and lend the caller nothing writably:
    /// only a declared function or a func-typed binding counts. Any other
    /// callee is a module-level func-typed global, whose type gives the
    /// modes.
    fn recorded_modes(&self, callee: &str, count: usize) -> Vec<Mode> {
        let binding = self.graph.locals.iter().any(|local| local.name == callee)
            || self.graph.params.iter().any(|param| param.name == callee);
        let declared = match callee.rsplit_once('.') {
            Some((module, simple)) => self.types.function(module, simple).is_some(),
            None => self.types.functions_named(callee).next().is_some(),
        };
        // The caller's module may declare or import an `ffi` function of a name
        // that another module gives to a function or a binding of its own.
        let calls = &crate::ir::origins::of(self.graph).calls;
        if !binding && calls.iter().any(|call| call.callee == callee && call.ffi) {
            return Vec::new();
        }
        if !binding && !declared {
            return self.global_modes(callee);
        }
        calls.iter().find(|call| call.callee == callee && call.modes.len() == count).map(|call| call.modes.clone()).unwrap_or_default()
    }
}

impl Checker<'_> {
    /// The parameter modes of the module-level func-typed global a call
    /// names, by its module-qualified spelling, in the body's own module, or
    /// as the only global of that name.
    fn global_modes(&self, callee: &str) -> Vec<Mode> {
        let found = match callee.rsplit_once('.') {
            Some((module, simple)) => self.types.global(module, simple),
            None => self.types.global(&self.graph.module, callee).or_else(|| {
                let mut named = self.types.globals_named(callee);
                let first = named.next();
                named.next().is_none().then_some(first).flatten()
            }),
        };
        match found.map(|ty| &ty.kind) {
            Some(TyKind::Func(signature)) => signature.params.iter().map(|param| param.mode).collect(),
            _ => Vec::new(),
        }
    }
}

/// The parameter modes of a function value's type.
fn function_modes(callable: &Value) -> Vec<Mode> {
    match &callable.ty.kind {
        TyKind::Func(signature) => signature.params.iter().map(|param| param.mode).collect(),
        _ => Vec::new(),
    }
}

/// True when a value is a fill, or a selection from one.
fn filled(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => filled(base),
        _ => false,
    }
}

/// The place a place read or a chain of field and element selections over
/// one names; an index that is not a constant may select any element.
pub(super) fn place_of(value: &Value) -> Option<Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.clone()),
        ValueKind::Member { base, name } => {
            let mut place = place_of(base)?;
            place.projections.push(Projection::Field(name.clone()));
            Some(place)
        }
        ValueKind::Index { base, index } => {
            let mut place = place_of(base)?;
            let at = match index.kind {
                ValueKind::Int(at) => usize::try_from(at).ok(),
                _ => None,
            };
            place.projections.push(Projection::Element(at));
            Some(place)
        }
        _ => None,
    }
}

/// True when two places may share storage: one base, and the same field at
/// each common step, an element of any index matching any other unless
/// both are different constants.
pub(super) fn may_overlap(one: &Place, two: &Place) -> bool {
    one.base == two.base
        && one.projections.iter().zip(&two.projections).all(|step| match step {
            (Projection::Field(left), Projection::Field(right)) => left == right,
            (Projection::Field(_), _) | (_, Projection::Field(_)) => false,
            (Projection::Element(Some(left)), Projection::Element(Some(right))) => left == right,
            _ => true,
        })
}

/// The operands evaluated as part of `value`, base first for a selection.
pub(super) fn parts_of(value: &Value) -> Vec<&Value> {
    match &value.kind {
        ValueKind::Member { base, .. } => vec![base],
        ValueKind::Index { base, index } => vec![base, index],
        ValueKind::Unary { operand, .. } => vec![operand],
        ValueKind::Binary { left, right, .. } => vec![left, right],
        ValueKind::Cast { value: inner, .. } => vec![inner],
        ValueKind::Len { value: inner, .. } => vec![inner],
        ValueKind::RawView { pointer, length, .. } => vec![pointer, length],
        ValueKind::SliceView { source, lo, hi, .. } => vec![source, lo, hi],
        ValueKind::IsNaN(inner) => vec![inner],
        _ => Vec::new(),
    }
}
