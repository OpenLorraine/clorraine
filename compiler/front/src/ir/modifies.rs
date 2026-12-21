//! Whether storing a conditional arm may change its own destination.
//!
//! An owned conditional store keeps the destination's old value in a save
//! before the arms run, so the save can be released once the chosen arm is
//! in place. An arm whose evaluation changes the destination first leaves
//! the save holding a value the destination no longer has: a part the arm
//! moved out, or a part a callee lent the destination writably replaced.
//! Such an arm takes the save again from the destination right before its
//! store (#324, #325). The planner and the C emitter ask the same question
//! through [`arm_may_modify`], each with its own type and signature facts.

use crate::ast::{Mode, UnaryOp};
use crate::types::TyKind;

use super::{Place, Projection, Value, ValueKind, TemplatePart};

/// The facts [`arm_may_modify`] reads from its caller.
pub struct ModifyFacts<'f> {
    /// Whether a value's type owns storage.
    pub owns: &'f dyn Fn(&Value) -> bool,
    /// The parameter modes of a call or closure call, one per argument, or
    /// `None` when they are unknown.
    pub modes: &'f dyn Fn(&Value) -> Option<Vec<Mode>>,
    /// For the lambda at a site, whether each capture, in order, is a
    /// writable `[borrow]` capture.
    pub writable_captures: &'f dyn Fn(usize) -> Vec<bool>,
}

/// True when evaluating `arm` may change storage overlapping `destination`
/// before the arm is stored: it moves an owned part of the destination into
/// the value being built, or it lends an owned part writably, to a `borrow`
/// formal, through its address, or to a lambda's `[borrow]` capture. A
/// `take` argument is not counted: its move-out empties the saved range on
/// its own.
///
/// # Example
///
/// ```ignore
/// let facts = ModifyFacts { owns: &owns, modes: &modes, writable_captures: &captures };
/// let refresh = arm_may_modify(arm, &destination, &facts);
/// ```
pub fn arm_may_modify(arm: &Value, destination: &Place, facts: &ModifyFacts<'_>) -> bool {
    moves_from(arm, destination, facts) || lends_writably(arm, destination, facts)
}

/// For the lambda at `site`, whether each capture, in order, is a writable
/// `[borrow]` capture.
pub(crate) fn writable_captures(closures: &std::collections::BTreeMap<usize, crate::types::ClosureSite>, site: usize) -> Vec<bool> {
    closures
        .get(&site)
        .map(|closure| closure.captures.iter().map(|capture| capture.mode == crate::types::CaptureMode::WriteBorrow).collect())
        .unwrap_or_default()
}

/// The place a store through `pointer` writes, when the pointer is the
/// address of a named place or of one of its fields or elements.
pub fn stored_place(pointer: &Value) -> Option<Place> {
    match &pointer.kind {
        ValueKind::Unary {
            op: UnaryOp::AddressOf,
            operand,
        } => named_place(operand),
        _ => None,
    }
}

/// The parameter modes of a call or closure call, one per argument: a call
/// through a func value, through a func-typed local or parameter of
/// `function`, or through a module-level func-typed global no function in
/// scope shadows, takes them from that function type, and a named call from
/// the declaration the emitter resolves the name to (the module-qualified
/// function, the caller's own, an imported one, else the only function of
/// that name).
pub(crate) fn call_modes(
    types: &crate::types::TypeTable,
    loaded: Option<&crate::load::Loaded>,
    function: &super::Function,
    call: &Value,
) -> Option<Vec<Mode>> {
    let from_type = |callable: &Value| match &callable.ty.kind {
        crate::types::TyKind::Func(signature) => Some(signature.params.iter().map(|param| param.mode).collect()),
        _ => None,
    };
    match &call.kind {
        ValueKind::ClosureCall { callable, .. } => from_type(callable),
        ValueKind::Call {
            receiver: Some(callable), ..
        } => from_type(callable),
        ValueKind::Call { callee, .. } => {
            // A func-typed local or parameter shadows a function of the same
            // name; the call names it by its IR spelling.
            let binding = function
                .locals
                .iter()
                .map(|local| (&local.name, &local.ty))
                .chain(function.params.iter().map(|param| (&param.name, &param.ty)))
                .find(|(name, _)| *name == callee);
            if let Some((_, ty)) = binding {
                return match &ty.kind {
                    crate::types::TyKind::Func(signature) => Some(signature.params.iter().map(|param| param.mode).collect()),
                    _ => None,
                };
            }
            let module = function.module.as_str();
            // A module-level func-typed global, unless the caller's module
            // declares or imports a function of that name: spelled with its
            // module, declared by the caller's module, or the only one.
            let imported = || loaded.and_then(|loaded| loaded.module(module)?.import(callee));
            let function_in_scope = types.function(module, callee).is_some()
                || imported().is_some_and(|binding| types.function(&binding.module, &binding.original).is_some());
            if !function_in_scope {
                if let Some(TyKind::Func(signature)) = func_global(types, module, callee).map(|ty| &ty.kind) {
                    return Some(signature.params.iter().map(|param| param.mode).collect());
                }
            }
            let signature = if let Some((qualifier, simple)) = callee.rsplit_once('.') {
                types.function(qualifier, simple)
            } else if let Some(found) = types.function(module, callee) {
                Some(found)
            } else if let Some(binding) = loaded.and_then(|loaded| loaded.module(module)?.import(callee)).filter(|binding| {
                types.function(&binding.module, &binding.original).is_some()
            }) {
                types.function(&binding.module, &binding.original)
            } else {
                let mut found = types.functions_named(callee);
                let first = found.next();
                if found.next().is_some() {
                    None
                } else {
                    first
                }
            };
            signature.map(|signature| signature.modes.clone())
        }
        _ => None,
    }
}

/// The type of the module-level func-typed global a callee names: spelled
/// with its module, declared by `module`, or the only one of that name.
fn func_global<'t>(types: &'t crate::types::TypeTable, module: &str, callee: &'t str) -> Option<&'t crate::types::Ty> {
    let is_func = |ty: &&crate::types::Ty| matches!(ty.kind, TyKind::Func(_));
    if let Some((qualifier, simple)) = callee.rsplit_once('.') {
        return types.global(qualifier, simple).filter(is_func);
    }
    if let Some(found) = types.global(module, callee).filter(is_func) {
        return Some(found);
    }
    let mut found = types.globals_named(callee).filter(is_func);
    let first = found.next();
    if found.next().is_some() {
        None
    } else {
        first
    }
}

/// True when evaluating `value` moves an owned part of `destination` out of
/// it: a place read in a moving position (a literal field or element, an arm
/// of a conditional in a moving position, the value a materialization fills,
/// a non-place argument a `take` formal consumes) that names storage
/// overlapping the destination, or a projection of such a materialization.
/// Every evaluated position is searched, call arguments included, so a
/// literal passed to a call moves its fields as any literal does. A `take`
/// of a plain place is not counted: its move-out empties the saved range on
/// its own.
fn moves_from(value: &Value, destination: &Place, facts: &ModifyFacts<'_>) -> bool {
    moves_in(value, true, destination, facts)
}

/// [`moves_from`] for a value evaluated in a moving position or not.
fn moves_in(value: &Value, moving: bool, destination: &Place, facts: &ModifyFacts<'_>) -> bool {
    let within = |value: &Value, moving: bool| moves_in(value, moving, destination, facts);
    // A call's arguments move only where a `take` formal consumes them.
    let arguments = |call: &Value, args: &[Value]| {
        let modes = (facts.modes)(call).unwrap_or_default();
        args.iter().enumerate().any(|(index, arg)| {
            let taken = modes.get(index) == Some(&Mode::Take);
            !(taken && named_place(arg).is_some()) && within(arg, taken)
        })
    };
    match &value.kind {
        ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| within(field, true)),
        ValueKind::ArrayLit { elements, fill } => elements.iter().chain(fill.as_deref()).any(|element| within(element, true)),
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => within(condition, false) || within(then_value, moving) || within(else_value, moving),
        ValueKind::Materialize { value: inner, .. } => within(inner, moving),
        ValueKind::Call { args, receiver, .. } => {
            receiver.as_deref().is_some_and(|receiver| within(receiver, false)) || arguments(value, args)
        }
        ValueKind::ClosureCall { callable, args } => within(callable, false) || arguments(value, args),
        // A closure's captures are copies or addresses, never moves.
        ValueKind::Closure { .. } => false,
        _ => match named_place(value) {
            Some(place) => moving && overlaps(&place, destination) && (facts.owns)(value),
            // A field or element of a materialized value moves the whole
            // materialized value out of its sources first.
            None => match projection_root(value) {
                Some(root) if matches!(root.kind, ValueKind::Materialize { .. }) => {
                    within(root, moving) || children(value).into_iter().skip(1).any(|child| within(child, false))
                }
                _ => children(value).into_iter().any(|child| within(child, false)),
            },
        },
    }
}

/// True when evaluating `value` lends an owned part of `destination`
/// writably: a `borrow` argument naming it, its address taken, or a
/// lambda's `[borrow]` capture of it.
fn lends_writably(value: &Value, destination: &Place, facts: &ModifyFacts<'_>) -> bool {
    let names_destination = |value: &Value| {
        named_place(value).is_some_and(|place| overlaps(&place, destination)) && (facts.owns)(value)
    };
    match &value.kind {
        ValueKind::Unary {
            op: UnaryOp::AddressOf,
            operand,
        } if names_destination(operand) => return true,
        ValueKind::Call { args, .. } | ValueKind::ClosureCall { args, .. } => {
            let modes = (facts.modes)(value).unwrap_or_default();
            if args
                .iter()
                .enumerate()
                .any(|(index, arg)| modes.get(index) == Some(&Mode::Borrow) && names_destination(arg))
            {
                return true;
            }
        }
        // A borrow capture is the captured place's address; only a
        // `[borrow]` capture lets the lambda write through it.
        ValueKind::Closure { site, captures } => {
            let writable = (facts.writable_captures)(*site);
            return writable.len() == captures.len()
                && captures.iter().zip(writable).any(|(capture, writable)| {
                    writable
                        && matches!(&capture.kind, ValueKind::Unary { op: UnaryOp::AddressOf, operand } if names_destination(operand))
                });
        }
        _ => {}
    }
    children(value).into_iter().any(|child| lends_writably(child, destination, facts))
}

/// The values evaluated as part of `value`.
fn children(value: &Value) -> Vec<&Value> {
    match &value.kind {
        ValueKind::Call { args, receiver, .. } => receiver.as_deref().into_iter().chain(args).collect(),
        ValueKind::ClosureCall { callable, args } => std::iter::once(callable.as_ref()).chain(args).collect(),
        ValueKind::Member { base, .. } => vec![base],
        ValueKind::Index { base, index } => vec![base, index],
        ValueKind::Unary { operand, .. } => vec![operand],
        ValueKind::Binary { left, right, .. } => vec![left, right],
        ValueKind::Cast { value: inner, .. } => vec![inner],
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => vec![condition, then_value, else_value],
        ValueKind::StructLit { fields, .. } => fields.iter().map(|(_, field)| field).collect(),
        ValueKind::ArrayLit { elements, fill } => elements.iter().chain(fill.as_deref()).collect(),
        ValueKind::TemplateBuild(pieces) => pieces
            .iter()
            .filter_map(|piece| match piece {
                TemplatePart::Literal(_) => None,
                TemplatePart::Placeholder { value: inner, .. } => Some(inner),
            })
            .collect(),
        ValueKind::Intrinsic { args, .. } => args.iter().collect(),
        ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => vec![inner],
        ValueKind::RawView { pointer, length, .. } => vec![pointer, length],
        ValueKind::SliceView { source, lo, hi, .. } => vec![source, lo, hi],
        ValueKind::IsNaN(inner) => vec![inner],
        ValueKind::DiscardThen { effects, value: inner } => vec![effects, inner],
        ValueKind::Materialize { value: inner, .. } => vec![inner],
        _ => Vec::new(),
    }
}

/// The place a plain place read or a chain of field and element selections
/// over one names; an index that is not a constant may select any element.
fn named_place(value: &Value) -> Option<Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.clone()),
        ValueKind::Member { base, name } => {
            let mut place = named_place(base)?;
            place.projections.push(Projection::Field(name.clone()));
            Some(place)
        }
        ValueKind::Index { base, index } => {
            let mut place = named_place(base)?;
            let constant = match index.kind {
                ValueKind::Int(at) => usize::try_from(at).ok(),
                _ => None,
            };
            place.projections.push(Projection::Element(constant));
            Some(place)
        }
        _ => None,
    }
}

/// The value a chain of field and element selections starts from.
fn projection_root(value: &Value) -> Option<&Value> {
    match &value.kind {
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => {
            projection_root(base).or(Some(base.as_ref()))
        }
        _ => None,
    }
}

/// True when two places may name overlapping storage: the same base, and
/// along their common selections the same fields and elements whose indexes
/// may be equal (two different constant indexes never are).
pub(crate) fn places_overlap(one: &Place, two: &Place) -> bool {
    overlaps(one, two)
}

fn overlaps(one: &Place, two: &Place) -> bool {
    one.base == two.base
        && one.projections.iter().zip(&two.projections).all(|pair| match pair {
            (Projection::Field(left), Projection::Field(right)) => left == right,
            (Projection::Element(Some(left)), Projection::Element(Some(right))) => left == right,
            (Projection::Field(_), _) | (_, Projection::Field(_)) => false,
            _ => true,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{PlaceBase, TextForm};
    use crate::types::Ty;

    #[test]
    fn text_value_children_include_the_converted_operand() {
        let place = Place {
            base: PlaceBase::Local("value".to_owned()),
            projections: Vec::new(),
            ty: Ty::handle("String"),
        };
        let text = Value::new(
            Ty::handle("String"),
            ValueKind::Text {
                value: Box::new(Value::new(Ty::handle("String"), ValueKind::Place(place.clone()))),
                form: TextForm::StringCopy,
            },
        );
        let children = children(&text);
        assert_eq!(children.len(), 1);
        assert!(matches!(&children[0].kind, ValueKind::Place(found) if found == &place));
    }
}
