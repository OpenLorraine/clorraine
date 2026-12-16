//! Module initializers checked against their own expressions.
//!
//! The initializer checks in `init` judge the planner's records against each
//! other; a fresh owner the planner never recorded would leave them nothing
//! to judge. This check reads each binding's expression and the checker's
//! types instead, and finds every fresh owned value the init function makes:
//! a call result, a template, or a struct or array literal of an owning
//! type. Each must be accounted for by its context:
//!
//! - the binding's own value (through `?:` arms and conversions) is stored in
//!   the binding;
//! - a field or element of a literal whose destination owns is moved into
//!   that literal;
//! - an argument to a `take` formal whose type owns (resolved from the type
//!   table, a type parameter instantiated from the call's explicit type
//!   arguments or its argument's type) is consumed by the callee;
//! - a value a view field or element of the binding's own value keeps, an
//!   argument lent to a call whose result the binding keeps and which may
//!   hold a view, and the position of a fresh value that a kept projection
//!   reads (a view binding's `mk().name`) are retained by the binding: the
//!   last needs either its slot released once or a retained slot;
//! - a field moved out of a fresh struct whose other fields own nothing
//!   leaves nothing to release;
//! - a fresh value lent (with no mode or `const`) to a call whose result is
//!   itself passed to an owning `take` formal is never released by the
//!   initializer: the plan pins that `take` argument in an adopted slot and
//!   gives the lent value no slot at all. This mirrors the known leak of
//!   issue #110 (a function body releases it); the exemption holds only
//!   while the plan has exactly that shape, so a value the plan does slot
//!   must still be released once, and one whose `take` argument is not
//!   pinned is reported. The same holds for a fresh struct one of whose
//!   fields an owning `take` formal consumes while its other owned fields
//!   remain (`eatS(mkQ2().b, 1)`): the taken field is pinned and the struct
//!   has no slot. The same holds for a field chain of a fresh struct
//!   (`eatP(mkQ2().q.p)`), and reached through the arms of a conditional
//!   the formal consumes (`eatP(ok ? mkQ().p : mkQ2().q.p)`) the
//!   conditional is pinned instead. Inside a pinned `take` argument
//!   (through conditional arms and the owned fields and elements of
//!   literals), the plan also leaves unreleased what a non-owning field of
//!   a literal, the condition of a conditional, or a call the argument is or
//!   moves into lends (`eatK(K { p: …, n: cntP(mkP("b")) })`,
//!   `eatP(cntP(mkP("b")) > 0 ? … : …)`, `eatP(pickP(mkP("a"),
//!   cntP(mkP("b"))))`), a fresh struct one field of which moves into a
//!   literal or array element (`eatK(K { p: mkQ().p, n: 1 })`), and the
//!   chosen struct of a conditional of fresh calls one field of which is
//!   taken or moved (`eatP((ok ? mkQ() : mkQ()).p)`).
//! - a fresh struct one field of which a view binding keeps without the
//!   struct being released, the known leak of issue #108, is retained: the
//!   field read in a call argument whose result the binding keeps, in an
//!   array literal inside a conditional's arm or a nested row, or through a
//!   struct conditional of fresh calls at the top of the binding, whose
//!   arms may be field chains or nested conditionals of fresh calls
//!   (`(ok ? mkQ() : mkQ()).p.a`, `(ok ? mkQ().p : mkQ().p).a`). The plan
//!   keeps each such struct in a retained slot and never releases its
//!   other fields; like the #110 exemption it holds only while the plan has
//!   that slot, and the same read at the top of the binding without a
//!   conditional (`mkS(1).a`) must still release the struct.
//! - in a binding whose declared type stores a view, every temporary the
//!   initializer lends may be kept for the program in a retained slot
//!   instead of being released, the known leak of issue #109
//!   (`let v: str = pick(view(stringOf("a")), size(stringOf("bb")));`);
//!   with no slot at all it is reported, and a binding that stores no view
//!   must release it.
//!
//! Every other fresh owned value is lent for the duration of the binding's
//! evaluation and needs an `Owned` slot at its position (its number in the
//! expression's source pre-order) that the initializer releases exactly
//! once. A lent literal may instead be released through its parts: then
//! each owned part it holds is accounted for the same way, unless a part
//! was emptied as it moved in, which leaves its value in the literal; a
//! literal arm of a conditional stored in a released slot of its own is
//! released with that slot. A lent literal released whole releases only
//! what moved into it: a part that moved in (through a conditional field's
//! chosen arm, a conversion or a projection too) and has a released slot of
//! its own must have that slot emptied at the position it moved, and every
//! other part (an argument of a call the part is, the struct a non-owning
//! field reads from) is owed on its own.
//!
//! The plan's records of single expressions (release recipes, calls, pins,
//! emptyings and saves) are checked against the expression in `records`.
//!
//! A dot call resolves by its name to a module or imported function whose
//! first formal is the receiver. A call the type table cannot name (a call through a
//! function value or a function-typed field, a dot intrinsic) or a formal
//! whose type depends on a type parameter it cannot instantiate decides
//! nothing for its arguments; neither does a template placeholder or a
//! lambda.

mod leaks;
mod order;
mod records;
mod settle;

use std::collections::HashMap;

use super::recipes::owns;
use self::settle::Facts;
use super::{Invariant, Violation};
use crate::ast::{Expr, ExprKind, Item, Mode};
use crate::ir::actions::{ActionPlan, SlotKind};
use crate::load::{Loaded, Module};
use crate::sema::SemaOutput;
use crate::types::{Ty, TyKind, TypeTable};

/// Where a value's ownership goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fate {
    /// Stored in the binding, or moved into a literal that is.
    Bound,
    /// Moved into a literal that is itself lent.
    Moved,
    /// Consumed by a `take` formal.
    Taken,
    /// Kept by a view of the binding's value.
    Retained,
    /// Read by a projection the binding keeps: released, or retained where
    /// the binding keeps a view into it.
    Kept,
    /// Lent with no mode or `const` to the call at this position, whose
    /// result an owning `take` formal consumes, or a fresh struct whose field
    /// at this position such a formal consumes (the known leak of issue
    /// #110).
    Unreleased(u32),
    /// Lent while the binding is evaluated; the initializer releases it.
    Lent,
    /// Not decided from the expression.
    Unknown,
}

/// Checks every module-level binding's expression against the plan.
pub(super) fn check(loaded: &Loaded, sema: &SemaOutput, plan: &ActionPlan) -> Result<(), Violation> {
    for (name, module) in &loaded.modules {
        for item in &module.items {
            let (global, value) = match item {
                Item::GlobalLet(decl) => (&decl.name, &decl.value),
                Item::GlobalConst(decl) => (&decl.name, &decl.value),
                _ => continue,
            };
            let declared = sema.table.global(name, global);
            let view = declared.is_none_or(|ty| ty.is_unknown() || sema.table.reaches_storage(ty, true));
            let keeps_all = declared.is_some_and(|ty| !ty.is_unknown() && sema.table.stores_view_storage(ty));
            Binding {
                sema,
                types: &sema.table,
                module,
                numbers: preorder(value),
                lent: Vec::new(),
                view,
                keeps_all,
                in_rows: false,
                moving: None,
                moved: HashMap::new(),
                arm_of: HashMap::new(),
                taken_through: None,
                taken_arg: None,
                unreleased_in: None,
            }
            .run(name, global, value, plan)?;
            records::check(sema, plan, name, global, value)?;
            order::check(loaded, module, plan, global, value)?;
        }
    }
    Ok(())
}

/// A lent fresh owner the initializer must release.
#[derive(Debug)]
enum Owed {
    /// A value with no parts of its own, at its position, and what else may
    /// account for it.
    At(u32, Allow),
    /// A literal at its position, released whole or through its parts.
    Literal(u32, Allow, Vec<Owed>),
}

/// What may account for a lent fresh owner besides one release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Allow {
    /// Nothing else.
    Release,
    /// A retained slot at its position.
    Retained,
    /// No slot at all, while the call at this position is pinned in an
    /// adopted slot (the known leak of issue #110).
    Unslotted(u32),
}

/// One binding's walk.
struct Binding<'s> {
    sema: &'s SemaOutput,
    types: &'s TypeTable,
    module: &'s Module,
    /// The source pre-order number of every node of the expression.
    numbers: HashMap<usize, u32>,
    /// The lent fresh owners, in source pre-order.
    lent: Vec<Owed>,
    /// True when the binding holds a view, a pointer or a handle into other
    /// storage.
    view: bool,
    /// True when the binding's declared type stores a view: the plan keeps
    /// every temporary of the initializer (issue #109).
    keeps_all: bool,
    /// True while the visit is inside a conditional's arm or an array
    /// literal's element.
    in_rows: bool,
    /// Set while the visited value moves into the literal around it: the
    /// position below the visited value the move reads, spelled `.field`,
    /// or `None` inside it when an index makes it unknown.
    moving: Option<Option<String>>,
    /// The fresh owners whose value, or a position of it, moves into the
    /// literal around them, by position, with the position moved.
    moved: HashMap<u32, Option<String>>,
    /// The conditional each arm belongs to, by position.
    arm_of: HashMap<u32, u32>,
    /// Set while the visit is in an arm of a conditional an owning `take`
    /// formal consumes: the position of the outermost such conditional.
    taken_through: Option<u32>,
    /// Set while the visit is in the value an owning `take` formal
    /// consumes, through conditional arms and the owned fields of
    /// literals: the position of the argument.
    taken_arg: Option<u32>,
    /// Set inside the parts of a `take` argument the plan leaves
    /// unreleased (#110): the position of the pinned argument.
    unreleased_in: Option<u32>,
}

impl Binding<'_> {
    fn run(mut self, module: &str, global: &str, value: &Expr, plan: &ActionPlan) -> Result<(), Violation> {
        self.visit(value, Fate::Bound);
        if self.lent.is_empty() {
            return Ok(());
        }
        let function = format!("{module}::{global}");
        let init = plan.initializers().iter().find(|init| init.module == module && init.global == global);
        // The most releases any owned slot at a position gets, or `None` when
        // the position has no owned slot; whether it has a retained slot; and
        // whether it has any slot.
        let slots = |occurrence: u32| -> Slots {
            let Some(init) = init else {
                return Slots::default();
            };
            let survivors = plan.module_releases(module);
            let at = || init.slots().iter().filter(move |slot| slot.id.occurrence == occurrence);
            Slots {
                released: at()
                    .filter(|slot| slot.kind == SlotKind::Owned)
                    .map(|slot| init.releases().iter().chain(survivors).filter(|id| **id == slot.id).count())
                    .max(),
                retained: at().any(|slot| slot.kind == SlotKind::Retained),
                adopted: at().any(|slot| slot.kind == SlotKind::Adopted),
                any: at().next().is_some(),
                cleared: at()
                    .filter(|slot| slot.kind == SlotKind::Owned)
                    .flat_map(|slot| init.clears().iter().filter(move |clear| clear.slot == slot.id))
                    .map(|clear| clear.path.clone())
                    .collect(),
            }
        };
        for owed in &self.lent {
            if let Err((invariant, occurrence)) = settle::settle(owed, &slots, &Facts { moved: &self.moved, arm_of: &self.arm_of }) {
                let position = format!("initializer {occurrence} slot 0");
                return Err(Violation { invariant, function, position });
            }
        }
        Ok(())
    }

    /// The checker's type of `expr`.
    fn ty(&self, expr: &Expr) -> Ty {
        self.sema.expr_types.get(&(expr as *const Expr as usize)).cloned().unwrap_or_else(Ty::unknown)
    }

    /// True when a value of `ty` is a fresh owner the initializer accounts for.
    fn owning(&self, ty: &Ty) -> bool {
        !ty.is_unknown() && !crate::types::contains_param(ty) && owns(self.types, ty)
    }

    /// The position of `expr` when it is a lent fresh owner.
    fn owed(&self, expr: &Expr, fate: Fate) -> Option<u32> {
        if matches!(fate, Fate::Lent | Fate::Kept | Fate::Unreleased(_)) && self.owning(&self.ty(expr)) {
            self.numbers.get(&(expr as *const Expr as usize)).copied()
        } else {
            None
        }
    }

    /// Records the fate of a fresh owner with no parts at `expr`.
    fn fresh(&mut self, expr: &Expr, fate: Fate, moving: Option<Option<String>>) {
        if let Some(at) = self.owed(expr, fate) {
            self.lent.push(Owed::At(at, self.allow(fate)));
            if let Some(path) = moving {
                self.moved.insert(at, path);
            }
        }
    }

    /// Visits a literal's parts, each with its fate and whether it moves
    /// into the literal; a lent literal owes itself, or every owned part it
    /// holds. Inside the `take` argument at `taken`, the owned parts move on
    /// with the argument and what the others lend is left unreleased with
    /// it.
    fn literal_in(&mut self, expr: &Expr, fate: Fate, moving: Option<Option<String>>, parts: Vec<(&Expr, Fate, bool)>, taken: Option<u32>) {
        let owed = self.owed(expr, fate);
        let start = self.lent.len();
        for (part, fate, moves) in parts {
            self.moving = moves.then(|| Some(String::new()));
            if moves {
                self.taken_arg = taken;
                self.visit(part, fate);
            } else {
                self.visit_unreleased(part, fate, taken);
            }
        }
        if let Some(at) = owed {
            let parts = self.lent.split_off(start);
            self.lent.push(Owed::Literal(at, self.allow(fate), parts));
            if let Some(path) = moving {
                self.moved.insert(at, path);
            }
        }
    }

    /// The fate of a part stored in a slot of type `slot` of a literal whose
    /// own fate is `fate`: moved where the slot owns, kept by a view
    /// otherwise.
    fn part(&self, slot: Option<Ty>, fate: Fate) -> Fate {
        match (self.slot_owns(&slot), fate) {
            (true, Fate::Bound) => Fate::Bound,
            (true, Fate::Moved | Fate::Taken) => Fate::Moved,
            // The parts of a lent literal are released with it.
            (true, Fate::Lent | Fate::Unreleased(_)) => Fate::Lent,
            (true, Fate::Kept) => Fate::Kept,
            (false, Fate::Bound | Fate::Kept) => Fate::Retained,
            (false, Fate::Lent | Fate::Moved | Fate::Taken | Fate::Unreleased(_)) => Fate::Lent,
            (_, other) => other,
        }
    }

    /// True when a literal's slot of type `slot` owns what it holds.
    fn slot_owns(&self, slot: &Option<Ty>) -> bool {
        slot.as_ref().is_none_or(|ty| ty.is_unknown() || crate::types::contains_param(ty) || owns(self.types, ty))
    }

    fn visit(&mut self, expr: &Expr, fate: Fate) {
        let expr = strip_unsafe(expr);
        // Only the value itself, through conditionals, conversions and
        // projections, moves on; its other parts do not.
        let moving = self.moving.take();
        let taken_through = self.taken_through.take();
        let taken_arg = self.taken_arg.take();
        match &expr.kind {
            ExprKind::Conditional { condition, then_value, else_value } => {
                let position = self.numbers.get(&(expr as *const Expr as usize)).copied();
                let through = if fate == Fate::Taken { taken_through.or(position) } else { None };
                if let Some(&at) = self.numbers.get(&(expr as *const Expr as usize)) {
                    for arm in [then_value, else_value] {
                        if let Some(&arm) = self.numbers.get(&(strip_unsafe(arm) as *const Expr as usize)) {
                            self.arm_of.insert(arm, at);
                        }
                    }
                }
                // The condition of a conditional a `take` argument consumes,
                // or one moved into a literal it consumes, is left
                // unreleased with the argument (#110).
                let in_taken = taken_arg.filter(|_| matches!(fate, Fate::Taken | Fate::Moved));
                self.visit_unreleased(condition, Fate::Lent, in_taken);
                let rows = std::mem::replace(&mut self.in_rows, true);
                self.moving = moving.clone();
                self.taken_through = through;
                self.taken_arg = in_taken;
                self.visit(then_value, fate);
                self.moving = moving;
                self.taken_through = through;
                self.taken_arg = in_taken;
                self.visit(else_value, fate);
                self.in_rows = rows;
            }
            ExprKind::Cast { value, .. } | ExprKind::RawCast { value, .. } => {
                self.moving = moving;
                self.visit(value, fate);
            }
            ExprKind::Call { args, .. } if self.sema.type_casts.contains(&(expr as *const Expr as usize)) => {
                for arg in args {
                    self.moving = moving.clone();
                    self.visit(&arg.value, fate);
                }
            }
            ExprKind::Call { callee, type_args, args } => {
                self.fresh(expr, fate, moving);
                let key = expr as *const Expr as usize;
                // A dot call the checker read as an intrinsic decides nothing.
                if self.sema.dot_intrinsic_calls.contains(&key) || self.sema.volatile_dot_calls.contains(&key) {
                    if let ExprKind::Member { base, .. } = &strip_unsafe(callee).kind {
                        self.visit(base, Fate::Unknown);
                    }
                    for arg in args {
                        self.visit(&arg.value, Fate::Unknown);
                    }
                    return;
                }
                let mut fates = self.argument_fates(callee, type_args, args);
                // A result the binding keeps may hold a view into what the
                // call was lent: the binding retains it.
                if matches!(fate, Fate::Bound | Fate::Retained | Fate::Kept) && self.keeps_view(&self.ty(expr)) {
                    for formal in &mut fates {
                        if *formal == Fate::Lent {
                            *formal = Fate::Retained;
                        }
                    }
                    if fates.is_empty() {
                        fates = vec![Fate::Unknown; args.len()];
                    }
                }
                // What this call is lent with no mode or `const`, when an
                // owning `take` formal consumes its result, is the known
                // leak of issue #110.
                if fate == Fate::Taken {
                    if let Some(at) = self.numbers.get(&(expr as *const Expr as usize)).copied() {
                        let plain = self.plain_lends(callee);
                        for (formal, plain) in fates.iter_mut().zip(plain) {
                            if *formal == Fate::Lent && plain {
                                *formal = Fate::Unreleased(at);
                            }
                        }
                    }
                }
                if let ExprKind::Member { base, .. } = &strip_unsafe(callee).kind {
                    let receiver = if fates.len() == args.len() + 1 { fates[0] } else { Fate::Unknown };
                    self.visit(base, receiver);
                }
                // A call a `take` argument is, one moving into a literal it
                // consumes, or one lent to the call whose result it takes,
                // leaves what it lends unreleased with the argument (#110).
                let lends_in = match fate {
                    Fate::Taken | Fate::Moved => taken_arg,
                    Fate::Unreleased(at) => Some(at),
                    _ => None,
                };
                let offset = fates.len().saturating_sub(args.len());
                for (index, arg) in args.iter().enumerate() {
                    let fate = fates.get(offset + index).copied().unwrap_or(Fate::Unknown);
                    if fate == Fate::Taken {
                        self.taken_arg = self.numbers.get(&(strip_unsafe(&arg.value) as *const Expr as usize)).copied();
                    }
                    match self.unreleased_root(&arg.value, fate) {
                        Some(root) => self.visit(root, Fate::Kept),
                        None if fate == Fate::Lent => self.visit_unreleased(&arg.value, fate, lends_in),
                        None => self.visit(&arg.value, fate),
                    }
                }
            }
            ExprKind::IntrinsicCall { args, .. } => {
                for arg in args {
                    self.visit_any(arg, Fate::Lent);
                }
            }
            ExprKind::Template(pieces) => {
                self.fresh(expr, fate, moving);
                for piece in pieces {
                    if let crate::ast::TemplatePiece::Placeholder(inner) = piece {
                        self.visit(inner, Fate::Unknown);
                    }
                }
            }
            ExprKind::StructLiteral { fields, .. } => {
                let ty = self.ty(expr);
                let parts = fields
                    .iter()
                    .map(|field| {
                        let slot = self.types.instance_field(&ty, &field.name);
                        (&field.value, self.part(slot.clone(), fate), self.slot_owns(&slot))
                    })
                    .collect();
                // A literal a `take` argument consumes moves its owned fields
                // on with the argument; what its other fields evaluate is
                // left unreleased with it (#110).
                let taken = taken_arg.filter(|_| matches!(fate, Fate::Taken | Fate::Moved));
                self.literal_in(expr, fate, moving, parts, taken);
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                let element = match self.ty(expr).kind {
                    TyKind::Array { element, .. } => Some(*element),
                    _ => None,
                };
                let moves = self.slot_owns(&element);
                let part = self.part(element, fate);
                // An element read from a fresh struct in a conditional's array
                // arm or in a nested row leaves the struct unreleased (#108).
                let rows = self.in_rows;
                let parts = elements
                    .iter()
                    .chain(fill.as_deref())
                    .map(|element| match self.unreleased_root(element, part).filter(|_| rows) {
                        Some(root) => (root, Fate::Kept, false),
                        None => (element, part, moves),
                    })
                    .collect();
                let rows = std::mem::replace(&mut self.in_rows, true);
                // The elements of an array a `take` argument consumes move
                // on with the argument, as a struct literal's fields do.
                let taken = taken_arg.filter(|_| matches!(fate, Fate::Taken | Fate::Moved));
                self.literal_in(expr, fate, moving, parts, taken);
                self.in_rows = rows;
            }
            // A field read through a struct conditional of fresh calls that
            // a view binding keeps leaves the chosen struct unreleased
            // (#108).
            ExprKind::Member { .. }
                if fate == Fate::Bound
                    && self.view
                    && self.fresh_root(expr).is_some_and(|root| matches!(strip_unsafe(root).kind, ExprKind::Conditional { .. })) =>
            {
                if let Some(root) = self.fresh_root(expr) {
                    self.keep_fresh_roots(root);
                }
            }
            // A projection reads part of its base; the rest is released.
            ExprKind::Member { base, name } => {
                // A field or field chain of a fresh struct taken by an owning
                // `take` formal while other owned fields remain (#110).
                if fate == Fate::Taken {
                    if let Some(root) = self.taken_chain_root(expr) {
                        if let Some(at) = taken_through.or_else(|| self.numbers.get(&(expr as *const Expr as usize)).copied()) {
                            self.visit(root, Fate::Unreleased(at));
                            return;
                        }
                    }
                }
                // The same field moved into a literal a `take` argument
                // consumes, and a field of a conditional of fresh calls the
                // argument is or moves into such a literal, leave their
                // structs unreleased with the argument (#110).
                if let Some(at) = taken_arg {
                    if fate == Fate::Moved {
                        if let Some(root) = self.taken_chain_root(expr) {
                            self.visit(root, Fate::Unreleased(at));
                            return;
                        }
                    }
                    if matches!(fate, Fate::Taken | Fate::Moved) && self.leaves_rest(base, name) {
                        if let ExprKind::Conditional { condition, then_value, else_value } = &strip_unsafe(base).kind {
                            if self.is_fresh_call(then_value) && self.is_fresh_call(else_value) {
                                self.visit(condition, Fate::Lent);
                                self.visit(then_value, Fate::Unreleased(at));
                                self.visit(else_value, Fate::Unreleased(at));
                                return;
                            }
                        }
                    }
                }
                let projected = self.projected(expr, fate, || self.leaves_rest(base, name));
                self.moving = moving.map(|below| below.map(|below| format!(".{name}{below}")));
                self.visit(base, projected);
            }
            ExprKind::Index { base, index } => {
                let fate = self.projected(expr, fate, || true);
                self.moving = moving.map(|_| None);
                self.visit(base, fate);
                self.visit(index, Fate::Lent);
            }
            ExprKind::Lambda { .. } => {}
            _ => crate::own::for_each_child(expr, |child| self.visit(child, Fate::Lent)),
        }
    }

    /// True when `expr` is a call (not a type conversion) whose result is a
    /// fresh value.
    fn is_fresh_call(&self, expr: &Expr) -> bool {
        let expr = strip_unsafe(expr);
        matches!(expr.kind, ExprKind::Call { .. }) && !self.sema.type_casts.contains(&(expr as *const Expr as usize))
    }

    /// True when a value of `ty` may hold a view or a pointer into other
    /// storage.
    fn keeps_view(&self, ty: &Ty) -> bool {
        ty.is_unknown() || self.types.reaches_storage(ty, true)
    }

    /// The fate of the base of a projection whose own fate is `fate`: kept
    /// where the binding keeps a view the projection reads, nothing to
    /// release where the projected value moves out and `residual` says the
    /// rest owns nothing, released otherwise.
    fn projected(&self, expr: &Expr, fate: Fate, residual: impl Fn() -> bool) -> Fate {
        let ty = self.ty(expr);
        match fate {
            Fate::Bound | Fate::Retained | Fate::Kept if self.keeps_view(&ty) => Fate::Kept,
            Fate::Bound | Fate::Moved | Fate::Taken if self.owning(&ty) && !residual() => Fate::Moved,
            Fate::Unknown => Fate::Unknown,
            _ => Fate::Lent,
        }
    }

    /// Visits an intrinsic's argument, whatever its syntactic form.
    fn visit_any(&mut self, arg: &crate::ast::IntrinsicArg, fate: Fate) {
        if let crate::ast::IntrinsicArg::Expr(expr) = arg {
            self.visit(expr, fate);
        }
    }

    /// The fate of each formal of a call, receiver first, or nothing when
    /// the type table cannot name the callee.
    fn argument_fates(&self, callee: &Expr, type_args: &[crate::ast::Type], args: &[crate::ast::Arg]) -> Vec<Fate> {
        let Some(signature) = self.signature(callee) else {
            return Vec::new();
        };
        if signature.modes.len() != signature.params.len() {
            return Vec::new();
        }
        let receiver = usize::from(matches!(strip_unsafe(callee).kind, ExprKind::Member { .. }));
        let names: Vec<String> = signature.type_params.iter().map(|param| param.name.clone()).collect();
        let argument = |index: usize| -> Option<&Expr> { index.checked_sub(receiver).and_then(|at| args.get(at)).map(|arg| &arg.value) };
        let receiver_expr = match &strip_unsafe(callee).kind {
            ExprKind::Member { base, .. } => Some(&**base),
            _ => None,
        };
        // The concrete type a type parameter stands for at this call: an
        // explicit type argument, or the type of an argument whose formal is
        // that parameter.
        let instantiate = |name: &str| -> Option<Ty> {
            let index = names.iter().position(|known| known == name)?;
            if let Some(written) = type_args.get(index) {
                let ty = crate::types::resolve_ty(written, &[], self.types);
                return (!ty.is_unknown()).then_some(ty);
            }
            signature.params.iter().enumerate().find_map(|(at, formal)| match &formal.kind {
                TyKind::Param(param) if param == name => {
                    let value = if at < receiver { receiver_expr } else { argument(at) }?;
                    let ty = self.ty(value);
                    (!ty.is_unknown()).then_some(ty)
                }
                _ => None,
            })
        };
        signature
            .params
            .iter()
            .zip(&signature.modes)
            .map(|(formal, mode)| {
                let formal = match &formal.kind {
                    TyKind::Param(name) => instantiate(name),
                    _ if crate::types::contains_param(formal) => None,
                    _ => Some(formal.clone()),
                };
                match (mode, formal) {
                    (Mode::Take, Some(formal)) if owns(self.types, &formal) => Fate::Taken,
                    (Mode::Take, Some(_)) => Fate::Lent,
                    (Mode::Take, None) => Fate::Unknown,
                    _ => Fate::Lent,
                }
            })
            .collect()
    }

    /// For each formal of a call, receiver first, whether it is declared
    /// with no mode or `const`.
    fn plain_lends(&self, callee: &Expr) -> Vec<bool> {
        self.signature(callee)
            .map(|signature| signature.modes.iter().map(|mode| matches!(mode, Mode::None | Mode::Const)).collect())
            .unwrap_or_default()
    }

    /// The signature of a call's callee: a function of this module, an
    /// imported one, a qualified one, or the function a dot call names.
    fn signature(&self, callee: &Expr) -> Option<&crate::types::FuncSig> {
        let name = match &strip_unsafe(callee).kind {
            ExprKind::Name(name) => name.clone(),
            // A dot call names a module or imported function with the
            // receiver as its first formal, unless the receiver has a field
            // of that name (a call through a function-typed field).
            ExprKind::Member { base, name } => {
                if let TyKind::Struct(record, _) = &self.ty(base).kind {
                    if self.types.struct_fields(record).is_some_and(|fields| fields.iter().any(|(field, _)| field == name)) {
                        return None;
                    }
                }
                name.clone()
            }
            ExprKind::Qualified(qualified) => {
                let (last, path) = qualified.segments.split_last()?;
                return self.types.function(&path.join("."), last);
            }
            _ => return None,
        };
        if let Some(found) = self.types.function(&self.module.name, &name) {
            return Some(found);
        }
        let import = self.module.imports.iter().find(|import| import.local == name && !import.poisoned)?;
        self.types.function(&import.module, &import.original)
    }
}

/// What may account for a lent fresh owner of `fate` besides one release.
fn allow(fate: Fate) -> Allow {
    match fate {
        Fate::Kept => Allow::Retained,
        Fate::Unreleased(call) => Allow::Unslotted(call),
        _ => Allow::Release,
    }
}

/// The slots a plan gives one position of an initializer.
#[derive(Default)]
struct Slots {
    /// The most releases any owned slot there gets; `None` with no owned slot.
    released: Option<usize>,
    /// A retained slot is there.
    retained: bool,
    /// An adopted slot is there.
    adopted: bool,
    /// Any slot is there.
    any: bool,
    /// The positions below an owned slot there that are emptied, `""` for
    /// the whole value: what moved on.
    cleared: Vec<String>,
}


/// The expression below any `unsafe` wrappers.
fn strip_unsafe(mut expr: &Expr) -> &Expr {
    while let ExprKind::Unsafe(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

/// The source pre-order number of every node of an initializer expression.
fn preorder(value: &Expr) -> HashMap<usize, u32> {
    fn visit(expr: &Expr, numbers: &mut HashMap<usize, u32>) {
        let next = numbers.len() as u32;
        numbers.insert(expr as *const Expr as usize, next);
        crate::own::for_each_child(expr, |child| visit(child, numbers));
    }
    let mut numbers = HashMap::new();
    visit(value, &mut numbers);
    numbers
}
