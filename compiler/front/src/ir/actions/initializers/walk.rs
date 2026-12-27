//! The evaluation walk of one module initializer.
//!
//! An initializer is lowered to a value tree and walked in evaluation order,
//! exactly as the init function evaluates it: each part is prepared where it
//! stands, a fresh owned result used by a larger expression is bound so the
//! initializer can release it, an operand a later operand could observe or
//! change is evaluated into its own slot first, and a struct literal whose
//! fields need statements is built in a slot of its own. The walk records
//! which bound values the initializer releases (in the order it takes them
//! over), which stay with the program, which belong to a callee, which
//! operands it pins, and which positions it empties because their value
//! moved into another owner.

mod literals;
mod lower;
mod order;
mod retention;
mod value;

use std::collections::{BTreeSet, HashMap};

use self::value::{collect_fill_rows, fills_element_wise, pinned, pure, view_select, Local, Role, Select, K, V};
use super::{InitClear, InitEmptying, InitPin, InitSave, InitSlot, SlotId, SlotKind, SlotOrigin};
use crate::ast::Expr;
use crate::ops::{BinaryOp, Mode};
use crate::load::{Loaded, Module};
use crate::own::OperandClass;
use crate::sema::SemaOutput;
use crate::types::{Ty, TyKind};

/// What the walk of one initializer produced.
pub(super) struct Walked {
    pub(super) slots: Vec<InitSlot>,
    /// The slots the initializer releases, in the order it took them over.
    pub(super) registered: Vec<SlotId>,
    pub(super) clears: Vec<InitClear>,
    pub(super) saves: Vec<InitSave>,
    pub(super) pins: Vec<InitPin>,
    /// The owned operands the order rule leaves in place.
    pub(super) unpinned: Vec<Option<u32>>,
    /// The expressions stored into a local at their own position for a
    /// reason other than a pin.
    pub(super) bound: Vec<u32>,
    /// Every emptied position, of owned slots and of the others.
    pub(super) emptyings: Vec<InitEmptying>,
}

/// Walks the initializer `value` of binding `global` of `module`.
pub(super) fn walk(
    loaded: &Loaded,
    sema: &SemaOutput,
    module: &Module,
    global: &str,
    declared: &Ty,
    value: &Expr,
) -> Walked {
    let mut walker = Walker {
        loaded,
        sema,
        module,
        global,
        numbers: super::preorder(value),
        per_occurrence: HashMap::new(),
        slots: Vec::new(),
        registered: Vec::new(),
        clears: Vec::new(),
        saves: Vec::new(),
        pins: Vec::new(),
        unpinned: std::cell::RefCell::new(BTreeSet::new()),
        bound: BTreeSet::new(),
        emptyings: Vec::new(),
        locals: Vec::new(),
        next_id: 0,
        retain: sema.table.stores_view_storage(declared),
        select: Select::Whole,
        fill_rows: BTreeSet::new(),
    };
    let lowered = walker.lower(value, Role::Value);
    walker.binding(declared, lowered);
    Walked {
        slots: walker.slots,
        registered: walker.registered,
        clears: walker.clears,
        saves: walker.saves,
        pins: walker.pins,
        unpinned: walker.unpinned.into_inner().into_iter().collect(),
        bound: walker.bound.into_iter().collect(),
        emptyings: walker.emptyings,
    }
}

/// The state of one initializer's walk.
struct Walker<'w> {
    loaded: &'w Loaded,
    sema: &'w SemaOutput,
    module: &'w Module,
    global: &'w str,
    /// The source pre-order number of each expression, by address.
    numbers: HashMap<usize, u32>,
    /// The next slot number of each occurrence.
    per_occurrence: HashMap<u32, u32>,
    slots: Vec<InitSlot>,
    /// The owned slots, in the order the initializer takes them over.
    registered: Vec<SlotId>,
    clears: Vec<InitClear>,
    saves: Vec<InitSave>,
    pins: Vec<InitPin>,
    /// The owned operands the order rule would pin but leaves in place,
    /// because a copy could not take over everything they hold.
    unpinned: std::cell::RefCell<BTreeSet<Option<u32>>>,
    /// The expressions stored into a local at their own position for a
    /// reason other than a pin.
    bound: BTreeSet<u32>,
    emptyings: Vec<InitEmptying>,
    /// The slots of the init function the walk has made.
    locals: Vec<Local>,
    /// The identity the next lowered node takes.
    next_id: usize,
    /// The destination keeps the storage its value points into.
    retain: bool,
    /// The part of the destination's literal the binding stores.
    select: Select,
    /// The array literals an array fill stores element by element.
    fill_rows: BTreeSet<usize>,
}

impl Walker<'_> {
    // -- slots of the init function --------------------------------------------

    /// Binds `value` into a new slot of the init function. The slot holds
    /// the value's owner when it has one; the initializer takes it over
    /// unless the destination keeps it or a callee takes it.
    fn bind(&mut self, value: &V, origin: SlotOrigin) -> V {
        if origin != SlotOrigin::Pin {
            if let Some(at) = value.at {
                self.bound.insert(at.occurrence);
            }
        }
        let call = matches!(value.kind, K::Call { .. });
        self.locals.push(Local {
            slot: value.slot,
            registered: false,
            call,
            literal: false,
            ty: value.ty.clone(),
            at: value.at,
        });
        let local = self.locals.len() - 1;
        if !self.retain && !value.moved && self.owns(&value.ty) {
            self.register(local, origin);
        }
        // A fixed array has no C assignment: an owned one read from a slot
        // is copied in and the position it was read from emptied.
        if value.ty.is_fixed_array() && self.owns(&value.ty) {
            if let Some((source, path)) = self.local_path(value) {
                self.moved_out_of(source, path, Vec::new());
            }
        }
        let mut read = self.node(K::Local(local), value.ty.clone(), None);
        read.at = value.at;
        read.moved = value.moved;
        read
    }

    /// Makes the initializer release the owner `local` holds.
    fn register(&mut self, local: usize, origin: SlotOrigin) {
        if self.locals[local].registered {
            return;
        }
        self.locals[local].registered = true;
        let slot = match self.locals[local].slot {
            Some(slot) => {
                self.slots[slot].kind = SlotKind::Owned;
                slot
            }
            None => {
                let (at, ty) = (self.locals[local].at, self.locals[local].ty.clone());
                let slot = self.push_slot(at, &ty, origin, SlotKind::Owned);
                self.locals[local].slot = Some(slot);
                slot
            }
        };
        self.registered.push(self.slots[slot].id.clone());
    }

    /// Records the emptying of `path` below `local`, when the initializer
    /// releases the local; storage nobody releases needs no emptying.
    fn clear(&mut self, local: usize, path: String) {
        self.clear_on(local, path, Vec::new());
    }

    /// Records the emptying of `path` below `local` on the conditional arm
    /// `guard` because a store moved the value there into other storage:
    /// the init function empties it whether or not the initializer releases
    /// the local.
    fn moved_out_of(&mut self, local: usize, path: String, guard: Vec<u32>) {
        self.emptyings.push(InitEmptying {
            occurrence: self.locals[local].at.map(|at| at.occurrence),
            path: path.clone(),
            guard: guard.clone(),
        });
        self.clear_on(local, path, guard);
    }

    /// [`Self::clear`] on the conditional arm `guard`.
    fn clear_on(&mut self, local: usize, path: String, guard: Vec<u32>) {
        if !self.locals[local].registered {
            return;
        }
        if let Some(slot) = self.locals[local].slot {
            self.clears.push(InitClear { slot: self.slots[slot].id.clone(), path, guard });
        }
    }

    /// Empties the sources the chosen arm of an owned conditional moves
    /// into its destination, each on its own arm: a nested conditional on
    /// the arm below it, a read of a slot by emptying that position, a
    /// literal through each owned field and a fixed array through each owned
    /// element. With the destination's old value in a save, an arm reading a
    /// position of a slot, or a whole fixed-array slot, first compares its
    /// address with the destination's and empties the save where they are
    /// the same.
    fn arm_moves(&mut self, value: &V, guard: Vec<u32>, saved: bool) {
        match &value.kind {
            K::Cond { then_value, else_value, .. } => {
                for (step, arm) in [(1, then_value), (2, else_value)] {
                    let mut inner = guard.clone();
                    inner.push(step);
                    self.arm_moves(arm, inner, saved);
                }
            }
            K::Local(_) | K::Member { .. } | K::Index { .. } => {
                if let Some((local, path)) = self.local_path(value) {
                    if saved && (!path.is_empty() || value.ty.is_fixed_array()) {
                        self.saves.push(InitSave {
                            after: self.clears.len(),
                            ty: value.ty.clone(),
                            occurrence: value.at.map(|at| at.occurrence),
                            guard: guard.clone(),
                            released: false,
                        });
                    }
                    self.moved_out_of(local, path, guard);
                }
            }
            K::Lit { fields, .. } => {
                for (_, field) in fields {
                    if self.owns(&field.ty) {
                        self.arm_moves(field, guard.clone(), false);
                    }
                }
            }
            // An element is stored on its own: a conditional element keeps
            // the old element in a save of its own on this arm.
            K::Arr { elements, fill } => {
                for element in elements.iter().chain(fill.as_deref()) {
                    if !self.owns(&element.ty) {
                        continue;
                    }
                    if let K::Cond { .. } = &element.kind {
                        self.conditional_store_moves(element, guard.clone());
                    } else {
                        self.arm_moves(element, guard.clone(), false);
                    }
                }
            }
            _ => {}
        }
    }

    /// Moves an owned conditional on the arm `guard` into storage that keeps
    /// its old value in a save: the chosen arm's sources are emptied on its
    /// path, then the save is released.
    fn conditional_store_moves(&mut self, value: &V, guard: Vec<u32>) {
        self.arm_moves(value, guard.clone(), true);
        self.saves.push(InitSave {
            after: self.clears.len(),
            ty: value.ty.clone(),
            occurrence: value.at.map(|at| at.occurrence),
            guard,
            released: true,
        });
    }

    // -- the binding -----------------------------------------------------------

    /// Evaluates the binding's value as the init function stores it.
    fn binding(&mut self, declared: &Ty, value: V) {
        // A fixed-array binding is filled element by element; a constant
        // table of integers owns nothing either way.
        if declared.is_fixed_array() && fills_element_wise(&value) {
            self.array_fill(value);
            return;
        }
        self.select = view_select(&value);
        let walked = self.materialize(&value, false);
        self.select = Select::Whole;
        let (_, move_outs) = self.retain_view_member_root(&walked, true, false);
        for (local, path) in move_outs {
            self.clear(local, path);
        }
    }

    /// Evaluates a fixed-array binding element by element.
    fn array_fill(&mut self, value: V) {
        collect_fill_rows(&value, &mut self.fill_rows);
        let walked = self.materialize(&value, false);
        self.fill_rows.clear();
        let prepared = self.prepare_fill(&walked, false);
        let prepared = self.retain_view_array_fill_root(&prepared);
        let move_outs = self.retain_view_array_roots(&prepared);
        for (local, path) in move_outs {
            self.clear(local, path);
        }
    }

    // -- the materializing walk ------------------------------------------------

    /// Evaluates one value where it stands and returns what the store reads
    /// in its place. `guarded` is set inside a lazily evaluated part (a
    /// conditional's arm, a short-circuit right side), which runs only on the
    /// path that chooses it.
    fn materialize(&mut self, value: &V, guarded: bool) -> V {
        match &value.kind {
            K::Call {
                callable,
                args,
                modes,
                formals,
            } => {
                let operands: Vec<&V> = callable.as_deref().into_iter().chain(args).collect();
                let classes: Vec<OperandClass> = operands.iter().map(|operand| self.classify(operand)).collect();
                let callable = callable.as_deref().map(|inner| {
                    let walked = self.materialize(inner, guarded);
                    Box::new(self.pin(walked, &classes[1..]))
                });
                let first = usize::from(callable.is_some());
                let mut written = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    let widened = formals
                        .as_ref()
                        .and_then(|formals| formals.get(index))
                        .is_some_and(|formal| self.widens_owned_text(&arg.ty, formal));
                    let consumed = !widened && modes.as_ref().and_then(|modes| modes.get(index)) == Some(&Mode::Take);
                    let walked = self.materialize(arg, guarded);
                    let walked = if self.retain && !walked.moved {
                        let (retained, moves) = self.retain_view_member_root(&walked, true, guarded);
                        for (local, path) in moves {
                            self.clear(local, path);
                        }
                        retained
                    } else {
                        walked
                    };
                    if consumed {
                        self.consume_sources(&walked, &[]);
                    }
                    written.push(self.pin(walked, &classes[first + index + 1..]));
                }
                let rewritten = V {
                    kind: K::Call {
                        callable,
                        args: written,
                        modes: modes.clone(),
                        formals: formals.clone(),
                    },
                    ..value.clone()
                };
                if value.ty.is_fixed_array() || self.result_binds(&value) {
                    return self.bind(&rewritten, SlotOrigin::Binding);
                }
                rewritten
            }
            K::Intrinsic { name, args } => {
                let classes: Vec<OperandClass> = args.iter().map(|arg| self.classify(arg)).collect();
                let mut walked_args = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    let walked = self.materialize(arg, guarded);
                    let walked = if self.retain && !walked.moved {
                        let (retained, moves) = self.retain_view_member_root(&walked, true, guarded);
                        for (local, path) in moves {
                            self.clear(local, path);
                        }
                        retained
                    } else {
                        walked
                    };
                    walked_args.push(self.pin(walked, &classes[index + 1..]));
                }
                if name == "slice" {
                    for arg in &mut walked_args {
                        if !pure(arg) && !arg.ty.is_fixed_array() {
                            *arg = self.bind(arg, SlotOrigin::Binding);
                        }
                    }
                }
                V {
                    kind: K::Intrinsic { name: name.clone(), args: walked_args },
                    ..value.clone()
                }
            }
            K::Index { base, index } => {
                let index_class = [self.classify(index)];
                let base = self.materialize(base, guarded);
                let base = if base.ty.is_fixed_array() {
                    base
                } else {
                    let base = self.store_impure(&base);
                    self.pin(base, &index_class)
                };
                let index = self.materialize(index, guarded);
                let index = self.store_impure(&index);
                V {
                    kind: K::Index { base: Box::new(base), index: Box::new(index) },
                    ..value.clone()
                }
            }
            K::Member { base, name } => V {
                kind: K::Member { base: Box::new(self.materialize(base, guarded)), name: name.clone() },
                ..value.clone()
            },
            K::Unary { op, operand } => {
                let operand = self.materialize(operand, guarded);
                if op.is_update() {
                    let read = self.bind(&operand, SlotOrigin::Binding);
                    return V { ty: value.ty.clone(), ..read };
                }
                V {
                    kind: K::Unary { op: *op, operand: Box::new(operand) },
                    ..value.clone()
                }
            }
            K::Binary { op, left, right } => {
                let lazy = matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr);
                if lazy && self.needs_materialization(right) {
                    // The right side runs only when the left side decides,
                    // and the result reads a slot.
                    self.materialize(left, guarded);
                    self.materialize(right, true);
                    let result = self.node(K::Scalar(None), value.ty.clone(), None);
                    return self.bind(&result, SlotOrigin::Binding);
                }
                let right_class = [self.classify(right)];
                let left = self.materialize(left, guarded);
                let left = if matches!(op, BinaryOp::Div | BinaryOp::Rem) { self.store_impure(&left) } else { left };
                let left = if lazy { left } else { self.pin(left, &right_class) };
                let right = if lazy {
                    (**right).clone()
                } else {
                    let right = self.materialize(right, guarded);
                    if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                        self.store_impure(&right)
                    } else {
                        right
                    }
                };
                V {
                    kind: K::Binary { op: *op, left: Box::new(left), right: Box::new(right) },
                    ..value.clone()
                }
            }
            K::Cast { inner } => {
                let inner = self.materialize(inner, guarded);
                let inner = self.store_impure(&inner);
                V {
                    kind: K::Cast { inner: Box::new(inner) },
                    ..value.clone()
                }
            }
            K::Cond {
                condition,
                then_value,
                else_value,
            } => {
                let outer = std::mem::replace(&mut self.select, Select::Whole);
                let condition = self.materialize(condition, guarded);
                if !self.needs_materialization(then_value) && !self.needs_materialization(else_value) {
                    return V {
                        kind: K::Cond {
                            condition: Box::new(condition),
                            then_value: then_value.clone(),
                            else_value: else_value.clone(),
                        },
                        ..value.clone()
                    };
                }
                let condition = self.bind(&condition, SlotOrigin::Binding);
                let then_select = match &outer {
                    Select::Whole => view_select(then_value),
                    other => other.clone(),
                };
                let else_select = match &outer {
                    Select::Whole => view_select(else_value),
                    other => other.clone(),
                };
                self.select = then_select;
                let then_value = self.materialize(then_value, true);
                self.select = else_select;
                let else_value = self.materialize(else_value, true);
                self.select = Select::Whole;
                V {
                    kind: K::Cond {
                        condition: Box::new(condition),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                    ..value.clone()
                }
            }
            K::Arr { .. } if value.ty.is_fixed_array() => self.fixed_literal(value, guarded),
            K::Arr { elements, fill } => {
                let elements = elements.iter().map(|element| self.materialize(element, guarded)).collect();
                let fill = fill.as_deref().map(|fill| Box::new(self.materialize(fill, guarded)));
                V {
                    kind: K::Arr { elements, fill },
                    ..value.clone()
                }
            }
            K::Lit { name, fields } => self.struct_literal(value, name, fields, guarded),
            K::Template(pieces) => {
                let effectful: Vec<bool> = pieces.iter().map(|piece| piece.as_ref().is_some_and(|inner| !pure(inner))).collect();
                let last_effect = effectful.iter().rposition(|effect| *effect);
                let mut walked_pieces = Vec::new();
                for (index, piece) in pieces.iter().enumerate() {
                    let Some(inner) = piece else {
                        walked_pieces.push(None);
                        continue;
                    };
                    let walked = self.materialize(inner, guarded);
                    let ty = &walked.ty;
                    let text = ty.is_param()
                        || ty.is_unknown()
                        || matches!(ty.kind, TyKind::Str | TyKind::StaticStr)
                        || matches!(&ty.kind, TyKind::Handle(name) if name == "String");
                    if text {
                        // An owned source is the initializer's to release even
                        // at a view destination; the template takes over the
                        // text copied from it.
                        let source = if pure(&walked) {
                            walked
                        } else {
                            let saved = std::mem::replace(&mut self.retain, false);
                            let stored = self.bind(&walked, SlotOrigin::Binding);
                            self.retain = saved;
                            stored
                        };
                        if !value.moved {
                            self.push_slot(inner.at, &Ty::handle("String"), SlotOrigin::Binding, SlotKind::Adopted);
                        }
                        walked_pieces.push(Some(source));
                    } else if effectful[index] || last_effect.is_some_and(|last| index < last) {
                        walked_pieces.push(Some(self.bind(&walked, SlotOrigin::Binding)));
                    } else {
                        walked_pieces.push(Some(walked));
                    }
                }
                let walked = V {
                    kind: K::Template(walked_pieces),
                    ..value.clone()
                };
                if !self.retain && !value.moved && self.owns(&value.ty) {
                    return self.bind(&walked, SlotOrigin::Binding);
                }
                walked
            }
            _ => value.clone(),
        }
    }

    /// True when an owned result used by a larger expression binds so the
    /// initializer releases it.
    fn result_binds(&self, value: &V) -> bool {
        !self.retain && !value.moved && self.owns(&value.ty)
    }

    /// Stores an operand with effects once.
    fn store_impure(&mut self, value: &V) -> V {
        if pure(value) {
            return value.clone();
        }
        self.bind(value, SlotOrigin::Binding)
    }

    /// Evaluates an operand a later operand could observe or change into a
    /// slot of its own. An owned value copied this way moves the storage it
    /// read into the copy, which becomes its only owner. An owned value a
    /// copy cannot take over stays in place, and the reads inside it that a
    /// later operand could change are stored instead, as a function body
    /// stores the index of an element it reads.
    fn pin(&mut self, value: V, later: &[OperandClass]) -> V {
        if !pinned(self.classify(&value), later) || !self.pin_applies(&value) {
            return value;
        }
        if !self.pin_copies(&value) {
            return self.pin_reads(value, later);
        }
        let unregistered = self.retain || value.moved;
        let read = self.bind(&value, SlotOrigin::Pin);
        let slot = match read.kind {
            K::Local(local) if self.locals[local].registered => self.locals[local].slot.map(|slot| self.slots[slot].id.clone()),
            _ => None,
        };
        self.pins.push(InitPin { occurrence: value.at.map(|at| at.occurrence), slot });
        if !unregistered && self.owns(&value.ty) {
            self.pin_moves(&value);
        }
        read
    }

    /// Stores each run-time index, in the field and element chain of an
    /// owned operand left in place, that a later operand could change.
    fn pin_reads(&mut self, value: V, later: &[OperandClass]) -> V {
        match value.kind {
            K::Member { base, name } => V {
                kind: K::Member { base: Box::new(self.pin_reads(*base, later)), name },
                ..value
            },
            K::Index { base, index } => {
                let base = Box::new(self.pin_reads(*base, later));
                let index = if pinned(self.classify(&index), later) {
                    let read = self.bind(&index, SlotOrigin::Pin);
                    self.pins.push(InitPin { occurrence: index.at.map(|at| at.occurrence), slot: None });
                    Box::new(read)
                } else {
                    index
                };
                V { kind: K::Index { base, index }, ..value }
            }
            K::Cond { condition, then_value, else_value } => V {
                kind: K::Cond {
                    condition,
                    then_value: Box::new(self.pin_arm_reads(*then_value, later)),
                    else_value: Box::new(self.pin_arm_reads(*else_value, later)),
                },
                ..value
            },
            kind => V { kind, ..value },
        }
    }

    /// Stores each run-time index of a conditional arm's field and element
    /// chain, and of its nested conditionals' arms, that a later operand
    /// could change. The arm reads it when it is evaluated, inside the
    /// expression; it is stored instead on the arm's own path, after the
    /// arm's base, so an index that traps (a remainder, an element read)
    /// traps exactly where the source evaluates it.
    fn pin_arm_reads(&mut self, value: V, later: &[OperandClass]) -> V {
        match value.kind {
            K::Member { base, name } => V {
                kind: K::Member { base: Box::new(self.pin_arm_reads(*base, later)), name },
                ..value
            },
            K::Index { base, index } => {
                let base = Box::new(self.pin_arm_reads(*base, later));
                let class = self.classify(&index);
                let index = if class != OperandClass::Stable && pinned(class, later) {
                    let read = self.bind(&index, SlotOrigin::Pin);
                    self.pins.push(InitPin { occurrence: index.at.map(|at| at.occurrence), slot: None });
                    Box::new(read)
                } else {
                    index
                };
                V { kind: K::Index { base, index }, ..value }
            }
            K::Cond { condition, then_value, else_value } => V {
                kind: K::Cond {
                    condition,
                    then_value: Box::new(self.pin_arm_reads(*then_value, later)),
                    else_value: Box::new(self.pin_arm_reads(*else_value, later)),
                },
                ..value
            },
            kind => V { kind, ..value },
        }
    }

    /// True when the walk can store an operand the order rule pins: not a
    /// value of unknown type or an array of owners, and, for an owned value the
    /// initializer would take over, either a copy that can take over
    /// everything it holds or a run-time index inside it to store instead.
    /// An owned operand left entirely in place is recorded.
    fn pin_applies(&self, value: &V) -> bool {
        if value.ty.is_unknown() || value.ty.is_fixed_array() && self.owns(&value.ty) {
            return false;
        }
        if self.pin_copies(value) || self.reads_changeable_index(value) {
            return true;
        }
        self.unpinned.borrow_mut().insert(value.at.map(|at| at.occurrence));
        false
    }

    /// True when the walk pins an operand by storing a copy of it: a value
    /// that owns nothing or that the initializer does not take over, or one
    /// whose copy can take over everything it holds.
    fn pin_copies(&self, value: &V) -> bool {
        !self.owns(&value.ty) || self.retain || value.moved || self.pin_takes_over(value)
    }

    /// True when the field and element chain of a value, or of an arm of a
    /// conditional it is, reads a run-time index that is not stable.
    fn reads_changeable_index(&self, value: &V) -> bool {
        match &value.kind {
            K::Member { base, .. } => self.reads_changeable_index(base),
            K::Index { base, index } => self.classify(index) != OperandClass::Stable || self.reads_changeable_index(base),
            K::Cond { then_value, else_value, .. } => self.arm_reads_index(then_value) || self.arm_reads_index(else_value),
            _ => false,
        }
    }

    /// True when a conditional arm's field and element chain, or a nested
    /// conditional's arm, reads a run-time index that is not stable.
    fn arm_reads_index(&self, value: &V) -> bool {
        match &value.kind {
            K::Member { base, .. } => self.arm_reads_index(base),
            K::Index { base, index } => self.classify(index) != OperandClass::Stable || self.arm_reads_index(base),
            K::Cond { then_value, else_value, .. } => self.arm_reads_index(then_value) || self.arm_reads_index(else_value),
            _ => false,
        }
    }

    /// True when a stored copy of an owned value can become the only owner
    /// of everything it holds.
    fn pin_takes_over(&self, value: &V) -> bool {
        match &value.kind {
            K::Lit { fields, .. } => fields.iter().all(|(_, field)| !self.owns(&field.ty) || self.pin_field_moves(field)),
            K::Null => true,
            K::Cond {
                condition,
                then_value,
                else_value,
            } => {
                self.pin_takes_over(then_value)
                    && self.pin_takes_over(else_value)
                    && (self.classify(condition) == OperandClass::Stable
                        || (!self.pin_has_sources(then_value) && !self.pin_has_sources(else_value)))
            }
            _ => false,
        }
    }

    fn pin_field_moves(&self, field: &V) -> bool {
        match &field.kind {
            K::Lit { .. } => self.pin_takes_over(field),
            K::Null | K::Call { .. } | K::Template(_) | K::Intrinsic { .. } => true,
            _ => self.local_projection(field),
        }
    }

    fn pin_has_sources(&self, value: &V) -> bool {
        match &value.kind {
            K::Lit { fields, .. } => fields.iter().any(|(_, field)| self.owns(&field.ty) && self.pin_has_sources(field)),
            K::Cond { then_value, else_value, .. } => self.pin_has_sources(then_value) || self.pin_has_sources(else_value),
            _ => self.local_projection(value),
        }
    }

    /// Empties the storage a pinned owned copy took over.
    fn pin_moves(&mut self, value: &V) {
        if !self.pin_has_sources(value) {
            return;
        }
        if let K::Cond { then_value, else_value, .. } = &value.kind {
            self.pin_moves(then_value);
            self.pin_moves(else_value);
            return;
        }
        self.source_moves(value);
    }

    /// Empties the storage a stored value read: a slot or a position of one,
    /// and each owned field of a literal.
    fn source_moves(&mut self, value: &V) {
        if matches!(value.kind, K::Null) {
            return;
        }
        match &value.kind {
            K::Local(_) | K::Member { .. } | K::Index { .. } => {
                if let Some(pushed) = self.projected_conditional(value) {
                    self.consume_sources(&pushed, &[]);
                    return;
                }
                if let Some((local, path)) = self.local_path(value) {
                    self.moved_out_of(local, path, Vec::new());
                }
            }
            K::Lit { fields, .. } => {
                for (_, field) in fields {
                    if self.owns(&field.ty) {
                        self.source_moves(field);
                    }
                }
            }
            K::Cond { .. } => self.consume_sources(value, &[]),
            _ => {}
        }
    }

    /// Records the storage a consumed value moves out of its sources.
    /// Conditional arms run on their own paths; owned literal fields and array
    /// elements move into the aggregate; a projection moves its field out of
    /// the fresh root the initializer keeps.
    fn consume_sources(&mut self, value: &V, guard: &[u32]) {
        match &value.kind {
            K::Cond {
                then_value,
                else_value,
                ..
            } => {
                for (step, arm) in [(1, then_value), (2, else_value)] {
                    let mut inner = guard.to_vec();
                    inner.push(step);
                    self.consume_sources(arm, &inner);
                }
            }
            K::Lit { fields, .. } => {
                for (_, field) in fields {
                    if self.owns(&field.ty) {
                        self.consume_sources(field, guard);
                    }
                }
            }
            K::Arr { elements, fill } => {
                for element in elements.iter().chain(fill.as_deref()) {
                    if self.owns(&element.ty) {
                        self.consume_sources(element, guard);
                    }
                }
            }
            K::Member { .. } => {
                if let Some(pushed) = self.projected_conditional(value) {
                    self.consume_sources(&pushed, guard);
                    return;
                }
                if let Some((local, path)) = self.local_path(value) {
                    self.moved_out_of(local, path, guard.to_vec());
                }
            }
            K::Local(_) | K::Index { .. } => {
                if let Some((local, path)) = self.local_path(value) {
                    self.moved_out_of(local, path, guard.to_vec());
                }
            }
            _ => {}
        }
    }

    /// The slot a value reads and the position below it, when it reads one.
    fn local_path(&self, value: &V) -> Option<(usize, String)> {
        match &value.kind {
            K::Local(local) => Some((*local, String::new())),
            K::Member { base, name } => self.local_path(base).map(|(local, path)| (local, format!("{path}.{name}"))),
            K::Index { base, index } => {
                let step = match index.kind {
                    K::Scalar(Some(position)) => format!("[{position}]"),
                    _ => "[?]".to_owned(),
                };
                self.local_path(base).map(|(local, path)| (local, format!("{path}{step}")))
            }
            _ => None,
        }
    }

}
