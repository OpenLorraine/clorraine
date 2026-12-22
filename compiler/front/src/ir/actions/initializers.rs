//! Ownership decisions of module initializers.
//!
//! A module-level binding has no lowered function body: each initializer
//! expression is evaluated by the module's init function, one binding after
//! another in initialization order. Every value it makes is concrete, because
//! a module-level binding is never generic, and no binding owns storage, so
//! every owned value an initializer makes is a temporary.
//!
//! The plan names each temporary that bears an owner by a stable slot: the
//! binding, the expression that creates it (numbered in source pre-order) and
//! its number within that expression. A slot is either kept for the program
//! (the storage a view binding points into), adopted by its consumer (a value
//! passed to a `take` formal, or a text copy a template takes over), or owned
//! by the initializer, which releases it exactly once: newest first right
//! after the binding's store, or, when the binding may still reach what its
//! temporaries own (a view, a pointer, a handle), at the end of the module's
//! initialization, newest first across the module. A temporary lent to a call
//! inside a consumed argument has no owner of its own and gets no slot.
//!
//! The plan also records the declared modes of every call's formals, the
//! operands it evaluates into slots of their own ahead of later operands,
//! every position of a slot it empties because the value there moved on,
//! and, per expression occurrence, its concrete type and how a value of it
//! is released.

use std::collections::{BTreeMap, BTreeSet, HashMap};

mod kept;
mod type_args;
mod walk;

use super::moves::{InitMove, MoveSource, MoveStrategy};
use super::recipes::{self, RecipeId, RecipeTable};
use crate::ast::{Expr, ExprKind, Item};
use crate::ops::Mode;
use crate::load::{Loaded, Module};
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::span::Span;
use crate::types::{Ty, TyKind};

/// One expression of an initializer.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// The expression's concrete type.
    pub ty: Ty,
    /// How a value of the type is released, or `None` when it owns nothing.
    pub release: Option<RecipeId>,
    /// The declared modes of a named call's arguments, receiver first for a
    /// dot call, when the callee is a declared function.
    pub modes: Option<Vec<Mode>>,
}

/// Stable identity of one owner-bearing slot of a module initializer.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId {
    /// The declaring module.
    pub module: String,
    /// The binding whose initializer holds the slot.
    pub global: String,
    /// The expression that creates it, numbered from zero in source
    /// pre-order within the initializer.
    pub occurrence: u32,
    /// Numbered from zero within that expression, in creation order.
    pub slot: u32,
}

/// What the initializer does with the value a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    /// Backing storage the stored value points into; kept for the program and
    /// never released.
    Retained,
    /// Passed to a `take` formal or moved into its consumer; never released by
    /// the initializer.
    Adopted,
    /// An owned temporary the initializer releases exactly once.
    Owned,
}

/// Why a slot exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotOrigin {
    /// The value of an owning expression.
    Binding,
    /// A temporary read through a projection: its remaining fields.
    Residual,
    /// A call argument evaluated into its own slot before the call, in
    /// argument order.
    Pin,
}

/// One owner-bearing slot.
#[derive(Clone, Debug, PartialEq)]
pub struct InitSlot {
    /// Its identity.
    pub id: SlotId,
    /// Why it exists.
    pub origin: SlotOrigin,
    /// What the initializer does with it.
    pub kind: SlotKind,
    /// The expression whose value it holds.
    pub span: Span,
    /// Its concrete type.
    pub ty: Ty,
    /// How it is released: `Some` exactly for an `Owned` slot.
    pub recipe: Option<RecipeId>,
}

/// How a call of an initializer reaches its callee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    /// A declared function, including a dot call of one.
    Named,
    /// A func-typed value: a global, a field, a call result.
    Indirect,
    /// A lambda expression called in place.
    Closure,
}

/// One call of an initializer whose callee has formals.
#[derive(Clone, Debug, PartialEq)]
pub struct InitCall {
    /// The call expression.
    pub span: Span,
    /// The call expression's number in the initializer's source pre-order.
    pub occurrence: u32,
    /// How it reaches its callee.
    pub kind: CallKind,
    /// The leading formals a dot receiver fills: 0 or 1.
    pub receiver_offset: u32,
    /// Every formal's declared mode, in formal order, receiver first.
    pub modes: Vec<Mode>,
    /// The expression each formal receives, in formal order, receiver
    /// first; a receiver spelled as a binding path has none.
    pub arguments: Vec<Option<Span>>,
    /// The formal types, receiver first, with the call's explicit type
    /// arguments applied, where they are known.
    pub formals: Vec<Ty>,
}

/// The emptying of a position an owned slot holds, written right after the
/// binding's store: the stored view keeps that position's storage while the
/// slot's release frees the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitClear {
    /// The slot whose position is emptied.
    pub slot: SlotId,
    /// The emptied position below the slot, spelled `.field` and `[index]`.
    pub path: String,
    /// The conditional arm the emptying runs on, by its arm steps below the
    /// conditional; empty when it always runs.
    pub guard: Vec<u32>,
}

/// An operand the initializer evaluates into a slot of its own before the
/// later operands of its construct, which could observe or change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitPin {
    /// The pinned expression, by its number in source pre-order; `None` for
    /// an operand with no expression of its own (a receiver spelled as a
    /// binding path).
    pub occurrence: Option<u32>,
    /// The owned slot the pinned copy holds: the copy takes over the storage
    /// the operand read, whose positions are emptied. `None` when the
    /// initializer releases nothing the copy holds.
    pub slot: Option<SlotId>,
}

/// A position of a slot of the init function emptied because a store moved
/// the value there into other storage, whether or not the initializer
/// releases the slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitEmptying {
    /// The expression whose value the slot holds, by its number in source
    /// pre-order.
    pub occurrence: Option<u32>,
    /// The emptied position below the slot, spelled `.field` and `[index]`
    /// (`[?]` for a run-time index); empty for the whole value.
    pub path: String,
    /// The conditional arm the emptying runs on, by its arm steps below the
    /// conditional; empty when it always runs.
    pub guard: Vec<u32>,
}

/// The end of the old value an owned conditional field or element store
/// keeps in a save while its chosen arm moves in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitSave {
    /// How many of the initializer's emptyings run before it.
    pub after: usize,
    /// The field's or element's type.
    pub ty: Ty,
    /// The conditional arm it runs on, by its arm steps below the
    /// conditional; empty when it always runs.
    pub guard: Vec<u32>,
    /// The initializer expression stored through the save, by its number in
    /// source pre-order, when it has one: the conditional a field or element
    /// store moves in, or the arm read that may be the destination itself.
    pub occurrence: Option<u32>,
    /// True when the save is released; false when it is emptied instead,
    /// where an arm reading a position of storage or a whole fixed array may
    /// be the destination itself and the save then repeats the value the
    /// destination keeps.
    pub released: bool,
}

/// The ownership decisions of one module-level binding's initializer.
#[derive(Clone, Debug)]
pub struct InitializerPlan {
    /// The module the binding is declared in.
    pub module: String,
    /// The binding's name.
    pub global: String,
    /// True when the destination keeps view storage, so the values the
    /// initializer owns are retained for the program instead of released.
    pub retains: bool,
    /// True when the initializer's owners are released at the end of the init
    /// function rather than right after its own store.
    pub keeps_owners: bool,
    occurrences: BTreeMap<usize, Occurrence>,
    numbers: HashMap<usize, u32>,
    numbered: BTreeMap<u32, usize>,
    slots: Vec<InitSlot>,
    registered: Vec<SlotId>,
    releases: Vec<SlotId>,
    calls: Vec<InitCall>,
    clears: Vec<InitClear>,
    saves: Vec<InitSave>,
    kept: Vec<InitClear>,
    pins: Vec<InitPin>,
    unpinned: Vec<Option<u32>>,
    bound: Vec<u32>,
    emptyings: Vec<InitEmptying>,
    type_args: Vec<(Span, Vec<Ty>)>,
    moves: BTreeMap<(u32, Option<SlotId>), InitMove>,
}

impl InitializerPlan {
    /// The source pre-order number, the `occurrence` of its slot ids, of the
    /// initializer expression at the address `expression` (the identity the
    /// checker keys its expression records by).
    pub fn occurrence_number(&self, expression: usize) -> Option<u32> {
        self.numbers.get(&expression).copied()
    }

    /// The move fact recorded for an initializer occurrence or owner slot,
    /// when the initializer lowering emitted a move for it.
    pub fn move_at(&self, occurrence: u32, slot: Option<&SlotId>) -> Option<&InitMove> {
        self.moves.get(&(occurrence, slot.cloned()))
    }

    /// Every move fact the initializer plan holds, in key order.
    pub fn moves(&self) -> std::collections::btree_map::Values<'_, (u32, Option<SlotId>), InitMove> {
        self.moves.values()
    }

    /// Removes a move fact, for a test that corrupts the plan.
    #[doc(hidden)]
    pub fn forget_move(&mut self, occurrence: u32, slot: Option<&SlotId>) -> Option<InitMove> {
        self.moves.remove(&(occurrence, slot.cloned()))
    }

    /// The move facts, for a test that changes one.
    #[doc(hidden)]
    pub fn moves_mut(&mut self) -> &mut BTreeMap<(u32, Option<SlotId>), InitMove> {
        &mut self.moves
    }

    /// The type arguments the call at `call` instantiates its generic callee
    /// with when it writes none; empty for any other call.
    pub fn call_type_args(&self, call: Span) -> &[Ty] {
        self.type_args
            .iter()
            .find(|(span, _)| *span == call)
            .map(|(_, args)| args.as_slice())
            .unwrap_or_default()
    }

    /// How the value of the expression numbered `occurrence` in source
    /// pre-order is released: `None` when it owns nothing, or when the
    /// initializer has no such expression.
    pub fn release_at(&self, occurrence: u32) -> Option<RecipeId> {
        let expression = self.numbered.get(&occurrence)?;
        self.occurrences.get(expression)?.release
    }

    /// Every occurrence the plan holds.
    pub fn occurrences(&self) -> std::collections::btree_map::Values<'_, usize, Occurrence> {
        self.occurrences.values()
    }

    /// Every owner-bearing slot, in creation order.
    pub fn slots(&self) -> &[InitSlot] {
        &self.slots
    }

    /// The `Owned` slots released right after the binding's store, in release
    /// order (newest first); empty when the binding keeps its owners.
    pub fn releases(&self) -> &[SlotId] {
        &self.releases
    }

    /// The releases after the binding's store, for a test that changes them.
    #[doc(hidden)]
    pub fn releases_mut(&mut self) -> &mut Vec<SlotId> {
        &mut self.releases
    }

    /// The slots, for a test that changes what one of them is.
    #[doc(hidden)]
    pub fn slots_mut(&mut self) -> &mut Vec<InitSlot> {
        &mut self.slots
    }

    /// The emptied positions, for a test that removes one.
    #[cfg(test)]
    pub(crate) fn clears_mut(&mut self) -> &mut Vec<InitClear> {
        &mut self.clears
    }

    /// The per-expression records, for a test that changes one.
    #[cfg(test)]
    pub(crate) fn records_mut(&mut self) -> Records<'_> {
        Records {
            occurrences: &mut self.occurrences,
            calls: &mut self.calls,
            pins: &mut self.pins,
            unpinned: &mut self.unpinned,
            emptyings: &mut self.emptyings,
            saves: &mut self.saves,
        }
    }

    /// Every call whose callee has formals, in evaluation order.
    pub fn calls(&self) -> &[InitCall] {
        &self.calls
    }

    /// The `Owned` slots in the order the initializer takes them over.
    pub fn registered(&self) -> &[SlotId] {
        &self.registered
    }

    /// The owned positions of fresh values a view binding's stored value
    /// keeps, read from the binding's own expression (the member and element
    /// chain down to the fresh value): each must be emptied before the
    /// fresh value is released.
    pub fn kept(&self) -> &[InitClear] {
        &self.kept
    }

    /// The positions of owned slots the initializer empties, in the order it
    /// empties them: a source whose value moved into another owned slot, and
    /// a read position a view binding keeps.
    pub fn clears(&self) -> &[InitClear] {
        &self.clears
    }

    /// The save releases of the owned conditional field stores, in order
    /// among the emptyings.
    pub fn saves(&self) -> &[InitSave] {
        &self.saves
    }

    /// The operands evaluated into slots of their own ahead of later
    /// operands, in evaluation order.
    pub fn pins(&self) -> &[InitPin] {
        &self.pins
    }

    /// The owned operands the order rule would pin but leaves in place,
    /// because a copy could not take over everything they hold, by their
    /// numbers in source pre-order.
    pub fn unpinned(&self) -> &[Option<u32>] {
        &self.unpinned
    }

    /// The expressions the walk stores into a local of the init function
    /// at their own position for a reason other than the order rule's pin,
    /// by their numbers in source pre-order: what they read is read there.
    pub(crate) fn bound(&self) -> &[u32] {
        &self.bound
    }

    /// Every position of a slot of the init function a store empties because
    /// it moved the value there into other storage, in the order the stores
    /// run: those of owned slots (also among the [`Self::clears`]) and those
    /// of slots the initializer releases nothing of (inside an argument a
    /// `take` formal consumes, storage a view binding keeps). The emptyings
    /// of kept positions after the binding's store are not among them.
    pub fn emptyings(&self) -> &[InitEmptying] {
        &self.emptyings
    }
}

/// The per-expression records of one initializer plan, for a test that
/// changes one.
#[cfg(test)]
pub(crate) struct Records<'r> {
    pub(crate) occurrences: &'r mut BTreeMap<usize, Occurrence>,
    pub(crate) calls: &'r mut Vec<InitCall>,
    pub(crate) pins: &'r mut Vec<InitPin>,
    pub(crate) unpinned: &'r mut Vec<Option<u32>>,
    pub(crate) emptyings: &'r mut Vec<InitEmptying>,
    pub(crate) saves: &'r mut Vec<InitSave>,
}

/// The initializer plans of every module, in initialization order, and the
/// owners each module releases when its initialization ends.
pub(super) struct Planned {
    pub(super) initializers: Vec<InitializerPlan>,
    pub(super) modules: Vec<(String, Vec<SlotId>)>,
}

/// Plans every module-level initializer, in module and binding
/// initialization order.
///
/// # Errors
///
/// A handle released in an initializer whose deleter cannot be named is a
/// planning error naming the module and the binding.
pub(super) fn plan(
    loaded: &Loaded,
    sema: &SemaOutput,
    ownership: &OwnershipOutput,
    builder: &recipes::Builder<'_>,
    table: &mut RecipeTable,
) -> Result<Planned, super::PlanningError> {
    let mut initializers = Vec::new();
    let mut modules = Vec::new();
    let ir_moves = initializer_ir_moves(ownership);
    for module_name in module_order(loaded) {
        let Some(module) = loaded.module(&module_name) else {
            continue;
        };
        let mut survivors = Vec::new();
        for (name, value) in global_order(loaded, module) {
            let global = sema.table.global(&module.name, &name).cloned().unwrap_or_else(Ty::unknown);
            let retains = sema.table.stores_view_storage(&global);
            let keeps_owners = retains
                || ownership.launders_view_pointers
                || global.is_unknown()
                || sema.table.is_lend_capable(&global);
            let mut occurrences = BTreeMap::new();
            let mut stack = vec![value];
            while let Some(expr) = stack.pop() {
                let ty = expr_type(sema, expr);
                let release = owned_recipe(sema, builder, table, &ty)
                    .map_err(|handle| deleter_error(&module.name, &name, &handle))?;
                let modes = match &expr.kind {
                    ExprKind::Call { callee, .. } => callee_modes(loaded, module, callee),
                    _ => None,
                };
                occurrences.insert(expr as *const Expr as usize, Occurrence { ty, release, modes });
                crate::own::for_each_child(expr, |child| stack.push(child));
            }
            let walk::Walked { mut slots, registered, clears, saves, pins, unpinned, bound, emptyings } = walk::walk(loaded, sema, module, &name, &global, value);
            let calls = collect_calls(loaded, sema, module, value);
            for slot in &mut slots {
                if slot.kind == SlotKind::Owned {
                    slot.recipe = owned_recipe(sema, builder, table, &slot.ty)
                        .map_err(|handle| deleter_error(&module.name, &name, &handle))?;
                }
            }
            let releases = if keeps_owners {
                survivors.extend(registered.iter().cloned());
                Vec::new()
            } else {
                registered.iter().rev().cloned().collect()
            };
            let kept = kept::positions(sema, &module.name, &name, &global, value);
            let type_args = type_args::inferred(loaded, sema, module, value);
            let numbers = preorder(value);
            let moves = ir_moves
                .get(&(module.name.clone(), name.clone()))
                .cloned()
                .unwrap_or_default();
            initializers.push(InitializerPlan {
                numbered: numbers.iter().map(|(expression, number)| (*number, *expression)).collect(),
                numbers,
                module: module.name.clone(),
                global: name,
                retains,
                keeps_owners,
                occurrences,
                slots,
                registered,
                releases,
                calls,
                clears,
                saves,
                kept,
                pins,
                unpinned,
                bound,
                emptyings,
                type_args,
                moves,
            });
        }
        survivors.reverse();
        modules.push((module.name.clone(), survivors));
    }
    Ok(Planned { initializers, modules })
}

/// Collects move facts from the IR initializer bodies that were lowered
/// for migrated modules. Each move statement belongs to the global binding
/// whose initializer expression shares its source span, so branch-local and
/// post-store moves stay attached to the right binding; facts are keyed by
/// the root occurrence (zero) and a synthetic slot numbered in move order.
fn initializer_ir_moves(
    ownership: &OwnershipOutput,
) -> BTreeMap<(String, String), BTreeMap<(u32, Option<SlotId>), InitMove>> {
    use crate::ir::{PlaceBase, Statement, Value, ValueKind};
    use crate::span::FileId;

    type SpanKey = (FileId, u32, u32);
    type MoveParts = (MoveSource, Vec<MoveSource>, MoveStrategy);

    fn source_of_value(value: &Value) -> Option<MoveSource> {
        match &value.kind {
            ValueKind::Place(place) => Some(MoveSource::Place(place.clone())),
            ValueKind::Temp(temp) => Some(MoveSource::Temp(*temp)),
            _ => None,
        }
    }

    fn span_key(span: Span) -> SpanKey {
        (span.file, span.start, span.end)
    }

    let mut result: BTreeMap<(String, String), BTreeMap<(u32, Option<SlotId>), InitMove>> =
        BTreeMap::new();
    for (module, function) in &ownership.initializer_functions {
        let mut moves_by_span: Vec<(SpanKey, Vec<MoveParts>)> = Vec::new();
        let mut stores: Vec<(String, SpanKey)> = Vec::new();
        for block in &function.blocks {
            for instr in &block.statements {
                let key = span_key(instr.span);
                let push_move = |parts: MoveParts, moves_by_span: &mut Vec<(SpanKey, Vec<MoveParts>)>| {
                    if let Some((_, list)) = moves_by_span.iter_mut().find(|(known, _)| *known == key) {
                        list.push(parts);
                    } else {
                        moves_by_span.push((key, vec![parts]));
                    }
                };
                match &instr.statement {
                    Statement::MoveOut { place } => {
                        let source = MoveSource::Place(place.clone());
                        push_move((source.clone(), vec![source], MoveStrategy::Direct), &mut moves_by_span);
                    }
                    Statement::MoveOutValue { value } => {
                        if let Some(source) = source_of_value(value) {
                            push_move((source.clone(), vec![source], MoveStrategy::Direct), &mut moves_by_span);
                        }
                    }
                    Statement::Move { source, .. } => {
                        let source = MoveSource::Place(source.clone());
                        push_move((source.clone(), vec![source], MoveStrategy::CopyThenEmpty), &mut moves_by_span);
                    }
                    Statement::Assign { target, .. }
                        if matches!(&target.base, PlaceBase::Global(id) if id.module == *module) =>
                    {
                        if let PlaceBase::Global(id) = &target.base {
                            stores.push((id.name.clone(), key));
                        }
                    }
                    _ => {}
                }
            }
        }
        for (global, key) in stores {
            let Some(position) = moves_by_span.iter().position(|(known, _)| *known == key) else {
                continue;
            };
            let (_, moves) = moves_by_span.remove(position);
            let mut facts = BTreeMap::new();
            for (index, (source, empties, strategy)) in moves.into_iter().enumerate() {
                let slot = SlotId {
                    module: module.clone(),
                    global: global.clone(),
                    occurrence: 0,
                    slot: index as u32,
                };
                let fact = InitMove {
                    occurrence: 0,
                    slot: Some(slot.clone()),
                    source,
                    empties,
                    alias: None,
                    strategy,
                };
                facts.insert((0, Some(slot)), fact);
            }
            result.insert((module.clone(), global), facts);
        }
    }
    result
}

/// The type sema gave an expression, unknown when it gave none.
fn expr_type(sema: &SemaOutput, expr: &Expr) -> Ty {
    sema.expr_types.get(&(expr as *const Expr as usize)).cloned().unwrap_or_else(Ty::unknown)
}

/// True when a value of `ty` owns storage the initializer must account for.
fn owns(sema: &SemaOutput, ty: &Ty) -> bool {
    !ty.is_unknown() && !crate::types::contains_param(ty) && recipes::needs_release(&sema.table, ty)
}

/// The recipe that releases a value of `ty`, `None` when it owns nothing, or
/// the handle whose deleter cannot be named.
fn owned_recipe(
    sema: &SemaOutput,
    builder: &recipes::Builder<'_>,
    table: &mut RecipeTable,
    ty: &Ty,
) -> Result<Option<RecipeId>, String> {
    if !owns(sema, ty) {
        return Ok(None);
    }
    let recipe = builder.recipe(table, ty);
    match table.missing_deleter.take() {
        Some(handle) => Err(handle),
        None => Ok(recipe),
    }
}

/// The planning error of a handle released in an initializer without a
/// nameable deleter.
fn deleter_error(module: &str, global: &str, handle: &str) -> super::PlanningError {
    super::PlanningError {
        function: format!("{module}::{global} (initializer)"),
        site: None,
        message: format!("the handle {handle} has no deleter to release it with"),
    }
}

/// The source pre-order number of every expression of an initializer.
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

/// Every call of an initializer whose callee has formals, in source
/// pre-order: a call is recorded before its arguments are evaluated.
fn collect_calls(loaded: &Loaded, sema: &SemaOutput, module: &Module, value: &Expr) -> Vec<InitCall> {
    fn visit(
        loaded: &Loaded,
        sema: &SemaOutput,
        module: &Module,
        numbers: &HashMap<usize, u32>,
        expr: &Expr,
        calls: &mut Vec<InitCall>,
    ) {
        if let ExprKind::Call { callee, type_args, args } = &expr.kind {
            if !sema.type_casts.contains(&(expr as *const Expr as usize)) {
                if let Some(target) = resolve_call(loaded, sema, module, callee, type_args) {
                    if !target.modes.is_empty() {
                        let receiver = match target.receiver {
                            Receiver::None => Vec::new(),
                            Receiver::Expr(base) => vec![Some(base.span)],
                            Receiver::Path => vec![None],
                        };
                        calls.push(InitCall {
                            span: expr.span,
                            occurrence: numbers.get(&(expr as *const Expr as usize)).copied().unwrap_or_default(),
                            kind: target.kind,
                            receiver_offset: u32::from(!matches!(target.receiver, Receiver::None)),
                            modes: target.modes,
                            arguments: receiver.into_iter().chain(args.iter().map(|arg| Some(arg.value.span))).collect(),
                            formals: target.formals,
                        });
                    }
                }
            }
        }
        crate::own::for_each_child(expr, |child| visit(loaded, sema, module, numbers, child, calls));
    }
    let numbers = preorder(value);
    let mut calls = Vec::new();
    visit(loaded, sema, module, &numbers, value, &mut calls);
    calls
}

/// The expression under any `unsafe` prefixes.
fn strip_unsafe(mut expr: &Expr) -> &Expr {
    while let ExprKind::Unsafe(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

/// What a call reaches.
struct CallTarget<'e> {
    kind: CallKind,
    /// The formal modes, receiver first.
    modes: Vec<Mode>,
    /// The formal types, receiver first, where they are known.
    formals: Vec<Ty>,
    /// The dot receiver that fills the first formal.
    receiver: Receiver<'e>,
}

/// The receiver of a call.
#[derive(Clone, Copy)]
enum Receiver<'e> {
    /// No receiver: the arguments fill the formals from the first.
    None,
    /// A receiver expression, evaluated before the arguments like one.
    Expr(&'e Expr),
    /// A receiver spelled as a binding path, which only reads the binding.
    Path,
}

/// Resolves a call's callee: a lambda called in place, a func-typed binding
/// or field, a declared or `ffi` function (directly, through a module path,
/// or as a dot call on a receiver), or any other func-typed value.
fn resolve_call<'e>(
    loaded: &Loaded,
    sema: &SemaOutput,
    module: &Module,
    callee: &'e Expr,
    type_args: &[crate::ast::Type],
) -> Option<CallTarget<'e>> {
    let callee_ty = expr_type(sema, callee);
    let signature = |ty: &Ty| match &ty.kind {
        TyKind::Func(signature) => Some((
            signature.params.iter().map(|param| param.mode).collect::<Vec<_>>(),
            signature.params.iter().map(|param| param.ty.clone()).collect::<Vec<_>>(),
        )),
        _ => None,
    };
    let target = |kind, (modes, formals): (Vec<Mode>, Vec<Ty>), receiver| CallTarget {
        kind,
        modes,
        formals,
        receiver,
    };
    if let ExprKind::Lambda { .. } = &strip_unsafe(callee).kind {
        return Some(target(CallKind::Closure, signature(&callee_ty).unwrap_or_default(), Receiver::None));
    }
    // A func-typed module binding, or a func-typed field of one, is the
    // callable itself.
    let global = match &callee.kind {
        ExprKind::Name(name) => crate::init_graph::resolve_name_global(loaded, module, name),
        ExprKind::Qualified(name) => crate::init_graph::resolve_global(loaded, module, name),
        _ => None,
    };
    if let Some(global) = global {
        let declared = sema.table.global(&global.module, &global.name).cloned();
        let field_ty = global.fields.iter().fold(declared, |ty, field| ty.and_then(|ty| sema.table.instance_field(&ty, field)));
        let found = signature(&callee_ty).or_else(|| field_ty.as_ref().and_then(signature));
        if let Some(found) = found {
            return Some(target(CallKind::Indirect, found, Receiver::None));
        }
    }
    // A func-typed field read off any other value is the callable too.
    if let ExprKind::Member { base, name } = &callee.kind {
        let field_ty = sema.table.instance_field(&expr_type(sema, base), name);
        if let Some(found) = signature(&callee_ty).or_else(|| field_ty.as_ref().and_then(signature)) {
            return Some(target(CallKind::Indirect, found, Receiver::None));
        }
    }
    let named = match &callee.kind {
        ExprKind::Name(name) => declared(loaded, sema, module, name, type_args).map(|found| (found, Receiver::None)),
        ExprKind::Qualified(path) if path.segments.len() >= 2 => {
            let last = path.segments.last().map(String::as_str).unwrap_or_default();
            match module_prefix(loaded, &path.segments) {
                Some(split) if split + 1 == path.segments.len() => loaded
                    .module(&path.segments[..split].join("."))
                    .and_then(|target| declared_in(sema, target, last, type_args))
                    .map(|found| (found, Receiver::None)),
                // A path whose module prefix ends early, or that starts at a
                // binding, is a dot call on that binding.
                _ => declared(loaded, sema, module, last, type_args).map(|found| (found, Receiver::Path)),
            }
        }
        ExprKind::Member { base, name } => {
            declared(loaded, sema, module, name, type_args).map(|found| (found, Receiver::Expr(base.as_ref())))
        }
        _ => None,
    };
    if let Some((found, receiver)) = named {
        return Some(target(CallKind::Named, found, receiver));
    }
    signature(&callee_ty).map(|found| target(CallKind::Indirect, found, Receiver::None))
}

/// The modes and formal types of a declared or `ffi` function `name` of the
/// module or one it imports.
fn declared(
    loaded: &Loaded,
    sema: &SemaOutput,
    module: &Module,
    name: &str,
    type_args: &[crate::ast::Type],
) -> Option<(Vec<Mode>, Vec<Ty>)> {
    if let Some(found) = declared_in(sema, module, name, type_args) {
        return Some(found);
    }
    let binding = module.import(name)?;
    declared_in(sema, loaded.module(&binding.module)?, &binding.original, type_args)
}

/// The modes and formal types of a function or `ffi` signature `name`
/// declared in `module`; a generic function's formals take the call's
/// explicit type arguments.
fn declared_in(sema: &SemaOutput, module: &Module, name: &str, type_args: &[crate::ast::Type]) -> Option<(Vec<Mode>, Vec<Ty>)> {
    module.items.iter().find_map(|item| match item {
        Item::Func(decl) if decl.name == name => {
            let formals = sema
                .table
                .function(&module.name, name)
                .map(|signature| {
                    let names: Vec<String> = signature.type_params.iter().map(|param| param.name.clone()).collect();
                    if type_args.is_empty() || names.is_empty() {
                        return signature.params.clone();
                    }
                    let args: Vec<Ty> =
                        type_args.iter().map(|written| crate::types::resolve_ty(written, &[], &sema.table)).collect();
                    signature.params.iter().map(|ty| crate::types::substitute_instance(ty, &names, &args)).collect()
                })
                .unwrap_or_default();
            Some((decl.params.iter().map(|param| param.mode).collect(), formals))
        }
        Item::Ffi(block) => block
            .decls
            .iter()
            .find(|decl| decl.name == name)
            .map(|decl| (decl.params.iter().map(|param| param.mode).collect(), Vec::new())),
        _ => None,
    })
}

/// The length of the longest leading module path of `segments`.
fn module_prefix(loaded: &Loaded, segments: &[String]) -> Option<usize> {
    (1..segments.len()).rev().find(|split| loaded.has_module(&segments[..*split].join(".")))
}

/// The declared parameter modes of a named callee: a function of the module
/// or one it imports.
fn callee_modes(loaded: &Loaded, module: &Module, callee: &Expr) -> Option<Vec<Mode>> {
    let ExprKind::Name(name) = &callee.kind else {
        return None;
    };
    let declared = |module: &Module, name: &str| {
        module.items.iter().find_map(|item| match item {
            Item::Func(decl) if decl.name == name => Some(decl.params.iter().map(|param| param.mode).collect()),
            _ => None,
        })
    };
    if let Some(modes) = declared(module, name) {
        return Some(modes);
    }
    let binding = module.import(name)?;
    declared(loaded.module(&binding.module)?, &binding.original)
}

/// The modules in initialization order: each after every module it imports
/// or names in a global initializer, independent modules by name.
fn module_order(loaded: &Loaded) -> Vec<String> {
    let modules: Vec<String> = loaded.modules.keys().cloned().collect();
    let prereqs = crate::init_graph::module_dependencies(loaded);
    let mut order: Vec<String> = Vec::new();
    let mut done: BTreeSet<String> = BTreeSet::new();
    while order.len() < modules.len() {
        let ready = modules
            .iter()
            .filter(|name| !done.contains(*name))
            .filter(|name| prereqs.get(*name).is_none_or(|deps| deps.iter().all(|dep| done.contains(dep))))
            .min()
            .cloned();
        match ready {
            Some(name) => {
                done.insert(name.clone());
                order.push(name);
            }
            None => {
                // A cycle is rejected before planning; stay total.
                for name in &modules {
                    if done.insert(name.clone()) {
                        order.push(name.clone());
                    }
                }
            }
        }
    }
    order
}

/// One module's bindings in initialization order: each after the bindings
/// of the module it reads, declaration order otherwise.
fn global_order<'m>(loaded: &Loaded, module: &'m Module) -> Vec<(String, &'m Expr)> {
    let entries: Vec<(String, &'m Expr)> = module
        .items
        .iter()
        .filter_map(|item| match item {
            Item::GlobalLet(decl) => Some((decl.name.clone(), &decl.value)),
            Item::GlobalConst(decl) => Some((decl.name.clone(), &decl.value)),
            _ => None,
        })
        .collect();
    if entries.len() < 2 {
        return entries;
    }
    let index: BTreeMap<&str, usize> =
        entries.iter().enumerate().map(|(position, (name, _))| (name.as_str(), position)).collect();
    let mut reads: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); entries.len()];
    for (position, (_, value)) in entries.iter().enumerate() {
        for (read_module, name) in crate::init_graph::global_reads(loaded, module, value) {
            if read_module != module.name {
                continue;
            }
            if let Some(&source) = index.get(name.as_str()) {
                if source != position {
                    reads[position].insert(source);
                }
            }
        }
    }
    let mut done = vec![false; entries.len()];
    let mut order = Vec::with_capacity(entries.len());
    for _ in 0..entries.len() {
        let Some(pick) = (0..entries.len())
            .filter(|position| !done[*position])
            .find(|position| reads[*position].iter().all(|source| done[*source]))
            .or_else(|| (0..entries.len()).find(|position| !done[*position]))
        else {
            break;
        };
        done[pick] = true;
        order.push(entries[pick].clone());
    }
    order
}
