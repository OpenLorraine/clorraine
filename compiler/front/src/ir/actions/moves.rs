//! Canonical move-fact schema for the concrete plan.
//!
//! The ownership operations record what a body releases, saves and stores.
//! These read-only facts record how each moving site moves: its source, the
//! storage it empties, any runtime alias capture, and the strategy the
//! emitter must spell. The concrete planner fills the facts from the same
//! analysis that fills the operations, and the verifier cross-checks them.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::UnaryOp;
use crate::ir::concrete::{for_each_operand, OperandSite, Position};
use crate::ir::{Function, Place, PlaceBase, Projection, Statement, TempId, Terminator, Value, ValueKind};

use super::analysis::{
    value_reads_alias, value_reads_base, value_reads_named_binding, value_reads_raw_deref,
};
use super::{ArmEntry, ConditionalPlan, Operation, SlotId, Target};

/// One place or target a move reads or empties.
#[derive(Clone, Debug, PartialEq)]
pub enum MoveSource {
    /// A named or temporary place.
    Place(Place),
    /// A compiler temporary.
    Temp(TempId),
    /// Storage addressed through an operand site.
    Pointee(OperandSite),
    /// A projection chain over another source.
    Projection {
        /// The root source.
        base: Box<MoveSource>,
        /// The projection steps, outermost last.
        steps: Vec<Projection>,
    },
}

/// Whether a moving store or read needs a runtime address comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct AliasCapture {
    /// The operand site whose address is captured at run time.
    pub captured: OperandSite,
    /// The storage the captured address may name.
    pub target: MoveSource,
    /// True when the capture names a consumed range of a conditional move.
    pub consumed_range: bool,
}

/// The store form chosen for a moving conditional or raw alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConditionalForm {
    /// A statement-per-arm branch store.
    Branch,
    /// An expression-form ternary or comma store.
    Expression,
    /// A direct call-arm assignment whose destination the caller supplies.
    CallArm,
    /// Save the old value, store, and compare addresses on the raw-alias
    /// path.
    CompareAddresses,
}

/// The move strategy of one moving site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveStrategy {
    /// Transfer directly without a save slot.
    Direct,
    /// The old value is saved in the given slot before the store.
    Saved {
        /// The save slot number within the site.
        slot: u32,
    },
    /// A moving conditional with the chosen form.
    Conditional {
        /// The conditional store form.
        form: ConditionalForm,
    },
    /// An arm-local move whose destination is a literal or another value.
    ArmLocal {
        /// True when the arm destination is a literal.
        literal: bool,
    },
    /// Copy the source and then empty it.
    CopyThenEmpty,
}

/// The move fact at one operand site.
#[derive(Clone, Debug, PartialEq)]
pub struct MovePlan {
    /// The storage the move reads.
    pub source: MoveSource,
    /// The storage the move empties, in order.
    pub empties: Vec<MoveSource>,
    /// The runtime address capture, when the move needs one.
    pub alias: Option<AliasCapture>,
    /// The strategy the emitter spells.
    pub strategy: MoveStrategy,
}

/// How a discarded value is evaluated and emitted at its concrete type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardForm {
    /// An ordinary discarded value with no destination.
    Value,
    /// A statement-local destination for a non-fixed-array value.
    Destination,
    /// A hidden destination for a fixed-array value.
    FixedArrayDestination,
}

/// The move fact at one module-initializer occurrence or slot.
#[derive(Clone, Debug, PartialEq)]
pub struct InitMove {
    /// The initializer occurrence number.
    pub occurrence: u32,
    /// The initializer slot, when the move belongs to one.
    pub slot: Option<SlotId>,
    /// The storage the move reads.
    pub source: MoveSource,
    /// The storage the move empties, in order.
    pub empties: Vec<MoveSource>,
    /// The runtime address capture, when the move needs one.
    pub alias: Option<AliasCapture>,
    /// The strategy the emitter spells.
    pub strategy: MoveStrategy,
}



/// One source leaf of a value, with fresh markers pointing at the value's own
/// operand site so a fresh projection cannot be mistaken for a raw pointee.
fn source_of(value: &Value, site: &OperandSite) -> MoveSource {
    fn walk(value: &Value, site: &OperandSite, root: &OperandSite) -> MoveSource {
        match &value.kind {
            ValueKind::Place(place) => MoveSource::Place(place.clone()),
            ValueKind::Temp(temp) => MoveSource::Temp(*temp),
            ValueKind::Materialize {
                temp: Some(temp),
                destination: None,
                ..
            } => MoveSource::Temp(*temp),
            ValueKind::Materialize {
                destination: Some(place),
                ..
            } => MoveSource::Place(place.clone()),
            ValueKind::Unary {
                op: UnaryOp::Deref,
                ..
            } => {
                let mut operand = site.clone();
                operand.path.push(0);
                MoveSource::Pointee(operand)
            }
            ValueKind::Member { base, name } => {
                let mut child = site.clone();
                child.path.push(0);
                MoveSource::Projection {
                    base: Box::new(walk(base, &child, root)),
                    steps: vec![Projection::Field(name.clone())],
                }
            }
            ValueKind::Index { base, index } => {
                let mut base_site = site.clone();
                base_site.path.push(0);
                let step = match &index.kind {
                    ValueKind::Int(number) if *number >= 0 => Projection::Element(Some(*number as usize)),
                    _ => Projection::Element(None),
                };
                MoveSource::Projection {
                    base: Box::new(walk(base, &base_site, root)),
                    steps: vec![step],
                }
            }
            _ => MoveSource::Pointee(root.clone()),
        }
    }
    walk(value, site, site)
}

/// The leaf root of a projection source.
fn source_root(source: &MoveSource) -> &MoveSource {
    match source {
        MoveSource::Projection { base, .. } => source_root(base),
        other => other,
    }
}

impl MoveSource {
    /// True when the source reaches existing storage rather than a fresh
    /// destination marker at `site`.
    pub fn is_storage_at(&self, site: &OperandSite) -> bool {
        match self {
            MoveSource::Place(_) | MoveSource::Temp(_) => true,
            MoveSource::Pointee(found) => found != site,
            MoveSource::Projection { .. } => match source_root(self) {
                MoveSource::Place(_) | MoveSource::Temp(_) => true,
                MoveSource::Pointee(found) => found != site,
                MoveSource::Projection { .. } => unreachable!("a projection root is a leaf"),
            },
        }
    }

    /// True when the source reads a raw pointee.
    pub fn moves_pointee_at(&self, site: &OperandSite) -> bool {
        match self {
            MoveSource::Pointee(found) => found != site,
            MoveSource::Projection { .. } => match source_root(self) {
                MoveSource::Pointee(found) => found != site,
                _ => false,
            },
            _ => false,
        }
    }

    /// True when the source names projected storage.
    pub fn is_projected_place(&self) -> bool {
        match self {
            MoveSource::Projection { .. } => true,
            MoveSource::Place(place) => {
                !place.projections.is_empty()
                    || matches!(place.base, PlaceBase::DerefTemp { .. })
            }
            _ => false,
        }
    }
}

impl MovePlan {
    /// True when the value reads existing storage rooted at a place, a
    /// temporary, a materialized root or a raw pointee.
    pub fn has_storage_root(&self, site: &OperandSite) -> bool {
        self.source.is_storage_at(site)
    }

    /// True when the value is a projection chain rooted at a raw dereference.
    pub fn moves_pointee(&self, site: &OperandSite) -> bool {
        self.source.moves_pointee_at(site)
    }

    /// True when the value names projected storage.
    pub fn is_projected_place(&self) -> bool {
        self.source.is_projected_place()
    }

    /// True when the strategy preserves the old value in a save or staging
    /// slot.
    pub fn is_saved(&self) -> bool {
        matches!(self.strategy, MoveStrategy::Saved { .. })
    }

    /// The conditional store form, when this value is a conditional move.
    pub fn conditional_form(&self) -> Option<ConditionalForm> {
        match self.strategy {
            MoveStrategy::Conditional { form } => Some(form),
            _ => None,
        }
    }
}

/// The move source of a save slot: a synthetic temporary id above every real
/// compiler temporary, distinct for each slot.
fn saved_slot_source(slot: u32) -> MoveSource {
    MoveSource::Temp(TempId::MAX - slot)
}

/// Converts a planned operation target into the source it names.
fn target_source(target: &Target) -> MoveSource {
    match target {
        Target::Place(place) => MoveSource::Place(place.clone()),
        Target::Temp(temp) => MoveSource::Temp(*temp),
        Target::Pointee(site) => MoveSource::Pointee(site.clone()),
        Target::Saved(slot) => saved_slot_source(*slot),
    }
}

/// The planned arm operations at `site`, when `site` is a conditional arm.
fn arm_operations<'a>(
    conditionals: &'a BTreeMap<OperandSite, ConditionalPlan>,
    site: &OperandSite,
) -> Option<&'a [Operation]> {
    conditionals
        .values()
        .flat_map(|plan| plan.arms.iter())
        .find(|arm| arm.arm == *site)
        .map(|arm| arm.operations.as_slice())
}

/// The conditional form chosen for a conditional site.
fn conditional_form(value: &Value, conditionals: Option<&ConditionalPlan>) -> ConditionalForm {
    let Some(plan) = conditionals else {
        return ConditionalForm::Expression;
    };
    if plan
        .arms
        .iter()
        .any(|arm| arm.entry == ArmEntry::RestoreWhenSameAddress)
    {
        return ConditionalForm::CompareAddresses;
    }
    if matches!(value.kind, ValueKind::Conditional { .. }) {
        return ConditionalForm::Branch;
    }
    ConditionalForm::Expression
}

/// Records a move fact for the value operand site `site`.
fn value_move_fact(
    value: &Value,
    site: &OperandSite,
    ops: &[Operation],
    conditionals: &BTreeMap<OperandSite, ConditionalPlan>,
) -> MovePlan {
    let source = source_of(value, site);
    let empties: Vec<MoveSource> = ops
        .iter()
        .filter_map(|op| match op {
            Operation::Clear { target } => Some(target_source(target)),
            _ => None,
        })
        .collect();
    let saved_slot = ops.iter().find_map(|op| match op {
        Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
        _ => None,
    });
    let conditional = conditionals.get(site);
    let in_arm = arm_operations(conditionals, site).is_some();
    let strategy = if let Some(form) = conditional.map(|plan| conditional_form(value, Some(plan))) {
        MoveStrategy::Conditional { form }
    } else if let Some(slot) = saved_slot {
        MoveStrategy::Saved { slot }
    } else if in_arm {
        match &value.kind {
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                MoveStrategy::ArmLocal { literal: true }
            }
            ValueKind::Call { .. }
            | ValueKind::ClosureCall { .. }
            | ValueKind::Text { .. }
            | ValueKind::Conditional { .. } => MoveStrategy::ArmLocal { literal: false },
            _ if source.is_storage_at(site) || source.moves_pointee_at(site) => {
                MoveStrategy::CopyThenEmpty
            }
            _ => MoveStrategy::Direct,
        }
    } else if matches!(value.kind, ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. }) {
        MoveStrategy::ArmLocal { literal: true }
    } else if !empties.is_empty() || source.moves_pointee_at(site) {
        MoveStrategy::CopyThenEmpty
    } else {
        MoveStrategy::Direct
    };
    let alias = if conditionals.get(site).is_some_and(|plan| plan.consumed_range) {
        Some(AliasCapture {
            captured: site.clone(),
            target: source.clone(),
            consumed_range: true,
        })
    } else if ops
        .iter()
        .any(|op| matches!(op, Operation::CompareAddresses { .. }))
    {
        let target = ops
            .iter()
            .find_map(|op| match op {
                Operation::CompareAddresses { target, .. } => Some(target_source(target)),
                _ => None,
            })
            .unwrap_or_else(|| source.clone());
        Some(AliasCapture {
            captured: site.clone(),
            target,
            consumed_range: false,
        })
    } else {
        None
    };
    MovePlan {
        source,
        empties,
        alias,
        strategy,
    }
}

/// True when a statement's value child is its primary move operand.
fn statement_value(instr: &crate::ir::Instr) -> Option<&Value> {
    match &instr.statement {
        Statement::Assign { value, .. } => Some(value),
        Statement::Adopt { value, .. } => Some(value),
        Statement::Discard { value } => Some(value),
        Statement::MoveOutValue { value } => Some(value),
        _ => None,
    }
}

/// Records statement-level store facts for the right side, its save/stage
/// strategy and the alias capture the emitter spells from.
fn annotate_store(
    root: &OperandSite,
    value: &Value,
    target: Option<&Place>,
    ops: &[Operation],
    out: &mut BTreeMap<OperandSite, MovePlan>,
) {
    let mut value_site = root.clone();
    value_site.path.push(0);
    let Some(fact) = out.get_mut(&value_site) else {
        return;
    };
    if ops
        .iter()
        .any(|op| matches!(op, Operation::Stage { .. } | Operation::SaveOld { .. }))
    {
        if let Some(slot) = ops.iter().find_map(|op| match op {
            Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
            _ => None,
        }) {
            if !matches!(fact.strategy, MoveStrategy::Conditional { .. }) {
                fact.strategy = MoveStrategy::Saved { slot };
            }
        }
    }
    if let Some(target) = target {
        let precise = value_reads_base(value, target)
            || value_reads_alias(value)
            || value_reads_raw_deref(value);
        if precise && fact.alias.is_none() {
            fact.alias = Some(AliasCapture {
                captured: value_site.clone(),
                target: MoveSource::Place(target.clone()),
                consumed_range: false,
            });
        }
    }
}

fn pointer_root_place(value: &Value) -> Option<&Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place),
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => pointer_root_place(base),
        ValueKind::Unary {
            op: UnaryOp::Deref,
            operand,
        }
        | ValueKind::Unary {
            op: UnaryOp::AddressOf,
            operand,
        } => pointer_root_place(operand),
        _ => None,
    }
}

/// Fills the move facts of every operand site of the planned body.
pub(super) fn fill(
    graph: &Function,
    sites: &BTreeMap<OperandSite, Vec<Operation>>,
    conditionals: &BTreeMap<OperandSite, ConditionalPlan>,
) -> (BTreeMap<OperandSite, MovePlan>, AuxFacts) {
    let mut out: BTreeMap<OperandSite, MovePlan> = BTreeMap::new();
    for_each_operand(graph, |site, value| {
        let ops: &[Operation] = sites
            .get(site)
            .map(Vec::as_slice)
            .or_else(|| arm_operations(conditionals, site))
            .unwrap_or(&[]);
        out.insert(site.clone(), value_move_fact(value, site, ops, conditionals));
    });
    for (block_id, block) in graph.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            let root = OperandSite {
                block: block_id,
                position: Position::Statement(index),
                path: Vec::new(),
            };
            let ops = sites.get(&root).map(Vec::as_slice).unwrap_or(&[]);
            match &instr.statement {
                Statement::Assign { target, value } => {
                    annotate_store(&root, value, Some(target), ops, &mut out);
                }
                Statement::Adopt { value, .. } => {
                    annotate_store(&root, value, None, ops, &mut out);
                }
                Statement::StorePointer { pointer, value } => {
                    if let Some(base) = pointer_root_place(pointer) {
                        let mut value_site = root.clone();
                        value_site.path.push(1);
                        // A pointer store's value is child 1; annotate through
                        // the pointer root target.
                        let Some(fact) = out.get_mut(&value_site) else {
                            continue;
                        };
                        let precise = value_reads_base(value, base)
                            || value_reads_alias(value)
                            || value_reads_raw_deref(value);
                        if ops.iter().any(|op| matches!(op, Operation::SaveOld { .. } | Operation::Stage { .. })) {
                            let slot = ops
                                .iter()
                                .find_map(|op| match op {
                                    Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
                                    _ => None,
                                })
                                .unwrap_or(0);
                            if !matches!(fact.strategy, MoveStrategy::Conditional { .. }) {
                                fact.strategy = MoveStrategy::Saved { slot };
                            }
                        }
                        if precise && fact.alias.is_none() {
                            fact.alias = Some(AliasCapture {
                                captured: value_site.clone(),
                                target: MoveSource::Place(base.clone()),
                                consumed_range: false,
                            });
                        }
                    }
                }
                Statement::Move { source, .. } => {
                    let mut empties: Vec<MoveSource> = ops
                        .iter()
                        .filter_map(|op| match op {
                            Operation::Clear { target } => Some(target_source(target)),
                            _ => None,
                        })
                        .collect();
                    if empties.is_empty() {
                        empties.push(MoveSource::Place(source.clone()));
                    }
                    let strategy = if ops.iter().any(|op| matches!(op, Operation::SaveOld { .. })) {
                        MoveStrategy::Saved { slot: 0 }
                    } else if ops.iter().any(|op| matches!(op, Operation::Store { transfer: true, .. })) {
                        MoveStrategy::CopyThenEmpty
                    } else {
                        MoveStrategy::Direct
                    };
                    let alias = ops.iter().find_map(|op| match op {
                        Operation::CompareAddresses { target, .. } => Some(AliasCapture {
                            captured: root.clone(),
                            target: target_source(target),
                            consumed_range: false,
                        }),
                        _ => None,
                    });
                    out.insert(
                        root.clone(),
                        MovePlan {
                            source: MoveSource::Place(source.clone()),
                            empties,
                            alias,
                            strategy,
                        },
                    );
                }
                _ => {}
            }
            if matches!(instr.statement, Statement::Move { .. }) {
                continue;
            }
            let root_ops = sites.get(&root).map(Vec::as_slice).unwrap_or(&[]);
            if root_ops.iter().all(|op| matches!(op, Operation::NoWork)) {
                continue;
            }
            let root_clears: Vec<MoveSource> = root_ops
                .iter()
                .filter_map(|op| match op {
                    Operation::Clear { target } => Some(target_source(target)),
                    _ => None,
                })
                .collect();
            let root_saved = root_ops.iter().find_map(|op| match op {
                Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
                _ => None,
            });
            let root_alias = root_ops.iter().find_map(|op| match op {
                Operation::CompareAddresses { target, .. } => Some(AliasCapture {
                    captured: root.clone(),
                    target: target_source(target),
                    consumed_range: false,
                }),
                _ => None,
            });
            let base = if statement_value(instr).is_some() {
                let mut value_site = root.clone();
                value_site.path.push(0);
                out.get(&value_site).cloned()
            } else {
                None
            };
            let mut fact = base.unwrap_or_else(|| {
                let source = match &instr.statement {
                    Statement::StorePointer { pointer, .. } => pointer_root_place(pointer)
                        .map(|place| MoveSource::Place(place.clone()))
                        .unwrap_or_else(|| {
                            let mut site = root.clone();
                            site.path.push(0);
                            MoveSource::Pointee(site)
                        }),
                    Statement::Drop { place, .. } => MoveSource::Place(place.clone()),
                    Statement::ReleaseTemp(release) => match &release.target {
                        crate::ir::ReleaseTarget::Temp(temp) => MoveSource::Temp(*temp),
                        crate::ir::ReleaseTarget::Owner(place) => MoveSource::Place(place.clone()),
                    },
                    Statement::Call { result: Some(place), .. } => MoveSource::Place(place.clone()),
                    Statement::MoveOut { place } => MoveSource::Place(place.clone()),
                    _ => MoveSource::Pointee(root.clone()),
                };
                MovePlan {
                    source,
                    empties: Vec::new(),
                    alias: None,
                    strategy: MoveStrategy::Direct,
                }
            });
            if !root_clears.is_empty() {
                fact.empties = root_clears;
            }
            if let Some(slot) = root_saved {
                if !matches!(fact.strategy, MoveStrategy::Conditional { .. }) {
                    fact.strategy = MoveStrategy::Saved { slot };
                }
            } else if fact.strategy == MoveStrategy::Direct
                && root_ops.iter().any(|op| matches!(op, Operation::Store { transfer: true, .. } | Operation::Clear { .. }))
            {
                fact.strategy = MoveStrategy::CopyThenEmpty;
            }
            if fact.alias.is_none() {
                fact.alias = root_alias;
            }
            out.insert(root, fact);
        }
        if let Terminator::Return { value: Some(_), .. } = &block.terminator {
            let root = OperandSite {
                block: block_id,
                position: Position::Terminator,
                path: Vec::new(),
            };
            let root_ops = sites.get(&root).map(Vec::as_slice).unwrap_or(&[]);
            if root_ops.iter().all(|op| matches!(op, Operation::NoWork)) {
                continue;
            }
            let mut value_site = root.clone();
            value_site.path.push(0);
            let Some(mut fact) = out.get(&value_site).cloned() else {
                continue;
            };
            let clears: Vec<MoveSource> = root_ops
                .iter()
                .filter_map(|op| match op {
                    Operation::Clear { target } => Some(target_source(target)),
                    _ => None,
                })
                .collect();
            if !clears.is_empty() {
                fact.empties = clears;
            }
            if let Some(slot) = root_ops.iter().find_map(|op| match op {
                Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
                _ => None,
            }) {
                if !matches!(fact.strategy, MoveStrategy::Conditional { .. }) {
                    fact.strategy = MoveStrategy::Saved { slot };
                }
            }
            if fact.alias.is_none() {
                fact.alias = root_ops.iter().find_map(|op| match op {
                    Operation::CompareAddresses { target, .. } => Some(AliasCapture {
                        captured: root.clone(),
                        target: target_source(target),
                        consumed_range: false,
                    }),
                    _ => None,
                });
            }
            out.insert(root, fact);
        }
    }
    let mut reads_target = BTreeSet::new();
    let mut self_reads_target_set = BTreeSet::new();
    let mut reads_base = BTreeSet::new();
    for (block_id, block) in graph.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            let root = OperandSite {
                block: block_id,
                position: Position::Statement(index),
                path: Vec::new(),
            };
            let target = match &instr.statement {
                Statement::Assign { target, .. } => Some(target),
                Statement::StorePointer { pointer, .. } => pointer_root_place(pointer),
                _ => None,
            };
            let value = match &instr.statement {
                Statement::Assign { value, .. } => Some(value),
                Statement::StorePointer { value, .. } => Some(value),
                _ => None,
            };
            if let (Some(target), Some(value)) = (target, value) {
                let base = value_reads_base(value, target);
                let precise = base || value_reads_alias(value) || value_reads_raw_deref(value);
                let broad = precise || (matches!(instr.statement, Statement::Assign { .. }) && value_reads_named_binding(value));
                let mut value_site = root.clone();
                value_site.path.push(if matches!(instr.statement, Statement::Assign { .. }) { 0 } else { 1 });
                for site in [&root, &value_site] {
                    if broad {
                        reads_target.insert(site.clone());
                    }
                    if precise {
                        self_reads_target_set.insert(site.clone());
                    }
                    if base {
                        reads_base.insert(site.clone());
                    }
                }
            }
        }
    }
    let mut aux = aux_facts(graph);
    aux.reads_target = reads_target;
    aux.self_reads_target = self_reads_target_set;
    aux.reads_base = reads_base;
    (out, aux)
}

/// Auxiliary value facts the emitter reads: whether a value carries a
/// deferred fill, can be re-rendered safely, names storage, or is a stable
/// alias source.
pub(super) struct AuxFacts {
    pub(super) deferred_fills: BTreeSet<OperandSite>,
    pub(super) stable_storage: BTreeSet<OperandSite>,
    pub(super) names_storage: BTreeSet<OperandSite>,
    pub(super) stable_alias_sources: BTreeSet<OperandSite>,
    pub(super) reads_target: BTreeSet<OperandSite>,
    pub(super) self_reads_target: BTreeSet<OperandSite>,
    pub(super) reads_base: BTreeSet<OperandSite>,
}

fn has_deferred_fill(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Materialize { .. } => true,
        ValueKind::Member { base, .. } => has_deferred_fill(base),
        ValueKind::Index { base, index } => has_deferred_fill(base) || has_deferred_fill(index),
        ValueKind::Unary { operand, .. } => has_deferred_fill(operand),
        ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| has_deferred_fill(field)),
        _ => false,
    }
}

fn stable_storage(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        ValueKind::Int(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Float(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_) => true,
        ValueKind::Materialize { temp, destination, .. } => temp.is_some() || destination.is_some(),
        ValueKind::Member { base, .. } => stable_storage(base),
        ValueKind::Index { base, index } => stable_storage(base) && stable_storage(index),
        ValueKind::Unary { op, operand } => !op.is_update() && stable_storage(operand),
        ValueKind::Binary { left, right, .. } => stable_storage(left) && stable_storage(right),
        ValueKind::Cast { value, .. } => stable_storage(value),
        _ => false,
    }
}

fn names_storage(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        ValueKind::Unary { op: UnaryOp::Deref, .. } => true,
        ValueKind::Member { base, .. } => names_storage(base),
        ValueKind::Index { base, index } => {
            names_storage(base)
                && matches!(index.kind, ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_))
        }
        _ => false,
    }
}

fn stable_alias_source(value: &Value) -> bool {
    match &value.kind {
        ValueKind::Place(_) | ValueKind::Temp(_) => true,
        ValueKind::Unary { op: UnaryOp::Deref, operand } => match &operand.kind {
            ValueKind::Place(_) | ValueKind::Temp(_) => true,
            ValueKind::Unary { op: UnaryOp::AddressOf, operand } => stable_alias_source(operand),
            _ => false,
        },
        ValueKind::Member { base, .. } => stable_alias_source(base),
        ValueKind::Index { base, index } => {
            stable_alias_source(base)
                && matches!(index.kind, ValueKind::Int(_) | ValueKind::Place(_) | ValueKind::Temp(_))
        }
        _ => false,
    }
}

fn aux_facts(graph: &Function) -> AuxFacts {
    let mut deferred_fills = BTreeSet::new();
    let mut stable_storage_set = BTreeSet::new();
    let mut names_storage_set = BTreeSet::new();
    let mut stable_alias_sources = BTreeSet::new();
    for_each_operand(graph, |site, value| {
        if has_deferred_fill(value) {
            deferred_fills.insert(site.clone());
        }
        if stable_storage(value) {
            stable_storage_set.insert(site.clone());
        }
        if names_storage(value) {
            names_storage_set.insert(site.clone());
        }
        if stable_alias_source(value) {
            stable_alias_sources.insert(site.clone());
        }
    });
    AuxFacts {
        deferred_fills,
        stable_storage: stable_storage_set,
        names_storage: names_storage_set,
        stable_alias_sources,
        reads_target: BTreeSet::new(),
        self_reads_target: BTreeSet::new(),
        reads_base: BTreeSet::new(),
    }
}
