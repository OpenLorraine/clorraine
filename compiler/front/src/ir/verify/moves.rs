//! Move facts: presence and agreement with the planned operations and graph.
//!
//! The planner records how each moving site gets its value and what it
//! empties. This check derives the obligations from the graph and the planned
//! operations and rejects a missing or contradictory fact.

use std::collections::BTreeSet;

use super::{Invariant, Violation};
use crate::ir::actions::{
    ArmEntry, BodyPlan, ConditionalForm, ConditionalPlan, DiscardForm, MovePlan, MoveSource,
    MoveStrategy, Operation, Target,
};
use crate::ir::concrete::{for_each_operand, OperandSite, Position, Slots};
use crate::ir::{Function, PlaceBase, Statement, Value, ValueKind};
use crate::own::OwnershipOutput;

/// The standard report position of one operand site.
fn position(site: &OperandSite) -> String {
    match site.position {
        Position::Statement(index) => format!("block {} statement {}", site.block, index),
        Position::Terminator => format!("block {} terminator", site.block),
    }
}

fn violation(function: &str, site: &OperandSite) -> Violation {
    Violation {
        invariant: Invariant::InvalidMove,
        function: function.to_owned(),
        position: position(site),
    }
}

/// The operations recorded at an arm site in the given plan.
fn operations_at<'a>(plan: &'a BodyPlan, site: &OperandSite) -> Option<&'a [Operation]> {
    if let Some(ops) = plan.operations(site) {
        return Some(ops);
    }
    plan.conditional_sites()
        .into_iter()
        .filter_map(|root| plan.conditional(root))
        .flat_map(|plan| plan.arms.iter())
        .find(|arm| arm.arm == *site)
        .map(|arm| arm.operations.as_slice())
}

/// The move source of a save slot: a synthetic temporary id above every real
/// compiler temporary, distinct for each slot.
fn saved_slot_source(slot: u32) -> MoveSource {
    MoveSource::Temp(u32::MAX - slot)
}

/// Converts a clear target into its source, matching the planner's record.
fn target_source(target: &Target) -> MoveSource {
    match target {
        Target::Place(place) => MoveSource::Place(place.clone()),
        Target::Temp(temp) => MoveSource::Temp(*temp),
        Target::Pointee(site) => MoveSource::Pointee(site.clone()),
        Target::Saved(slot) => saved_slot_source(*slot),
    }
}

/// The move source a value names at its operand site, derived from the graph.
fn expected_source(value: &Value, site: &OperandSite) -> MoveSource {
    fn walk(value: &Value, site: &OperandSite, root: &OperandSite) -> MoveSource {
        match &value.kind {
            ValueKind::Place(place) => MoveSource::Place(place.clone()),
            ValueKind::Temp(temp) => MoveSource::Temp(*temp),
            ValueKind::Unary {
                op: crate::ops::UnaryOp::Deref,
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
                    steps: vec![crate::ir::Projection::Field(name.clone())],
                }
            }
            ValueKind::Index { base, index } => {
                let mut base_site = site.clone();
                base_site.path.push(0);
                let step = match &index.kind {
                    ValueKind::Int(number) if *number >= 0 => {
                        crate::ir::Projection::Element(Some(*number as usize))
                    }
                    _ => crate::ir::Projection::Element(None),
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

/// The root place a pointer expression names, when it names one.
fn pointer_root_place(value: &Value) -> Option<&crate::ir::Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place),
        ValueKind::Member { base, .. } | ValueKind::Index { base, .. } => pointer_root_place(base),
        ValueKind::Unary {
            op: crate::ops::UnaryOp::Deref,
            operand,
        }
        | ValueKind::Unary {
            op: crate::ops::UnaryOp::AddressOf,
            operand,
        } => pointer_root_place(operand),
        _ => None,
    }
}

/// The save slot a statement's right side fact takes from its root site.
fn statement_saved_slot(
    graph: &Function,
    plan: &BodyPlan,
    site: &OperandSite,
) -> Option<u32> {
    let Position::Statement(index) = site.position else {
        return None;
    };
    let instr = graph.blocks.get(site.block)?.statements.get(index)?;
    let value_path: Vec<u32> = match &instr.statement {
        Statement::Assign { .. } | Statement::Adopt { .. } if site.path == [0] => vec![0],
        Statement::StorePointer { pointer, .. }
            if site.path == [1] && pointer_root_place(pointer).is_some() =>
        {
            vec![1]
        }
        _ => return None,
    };
    if site.path != value_path {
        return None;
    }
    let root = OperandSite {
        block: site.block,
        position: site.position,
        path: Vec::new(),
    };
    plan.operations(&root)?.iter().find_map(|op| match op {
        Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
        _ => None,
    })
}

/// The value-level strategy the graph and operations require at `site`.
fn expected_strategy(
    value: &Value,
    site: &OperandSite,
    source: &MoveSource,
    ops: &[Operation],
    empties: &[MoveSource],
    plan: &BodyPlan,
    graph: &Function,
) -> MoveStrategy {
    if let Some(conditional) = plan.conditional(site) {
        return MoveStrategy::Conditional {
            form: expected_form(conditional),
        };
    }
    let saved = ops.iter().find_map(|op| match op {
        Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
        _ => None,
    });
    let in_arm = plan.conditional_sites().into_iter().any(|root| {
        plan.conditional(root).is_some_and(|conditional| {
            conditional.arms.iter().any(|arm| arm.arm == *site)
        })
    });
    let mut strategy = if let Some(slot) = saved {
        MoveStrategy::Saved { slot }
    } else if in_arm {
        match &value.kind {
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                MoveStrategy::ArmLocal { literal: true }
            }
            ValueKind::Call { .. }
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
    if let Some(slot) = statement_saved_slot(graph, plan, site) {
        if !matches!(strategy, MoveStrategy::Conditional { .. }) {
            strategy = MoveStrategy::Saved { slot };
        }
    }
    strategy
}

/// The expected conditional form of a planned conditional value.
fn expected_form(conditionals: &ConditionalPlan) -> ConditionalForm {
    if conditionals
        .arms
        .iter()
        .any(|arm| arm.entry == ArmEntry::RestoreWhenSameAddress)
    {
        ConditionalForm::CompareAddresses
    } else {
        ConditionalForm::Branch
    }
}

/// Checks one move fact against its graph value and planned operations.
fn check_fact(
    function: &str,
    site: &OperandSite,
    value: Option<&Value>,
    plan: &BodyPlan,
    fact: &MovePlan,
    graph: &Function,
) -> Result<(), Violation> {
    let ops = operations_at(plan, site).unwrap_or(&[]);
    if let Some(value) = value {
        let source = expected_source(value, site);
        if fact.source != source {
            return Err(violation(function, site));
        }
        let expected_empties: Vec<MoveSource> = ops
            .iter()
            .filter_map(|op| match op {
                Operation::Clear { target } => Some(target_source(target)),
                _ => None,
            })
            .collect();
        if fact.empties != expected_empties {
            return Err(violation(function, site));
        }
        let expected = expected_strategy(value, site, &source, ops, &expected_empties, plan, graph);
        if fact.strategy != expected {
            return Err(violation(function, site));
        }
        if let Some(alias) = &fact.alias {
            if alias.captured != *site {
                return Err(violation(function, site));
            }
            if alias.consumed_range {
                let consumed = plan
                    .conditional(site)
                    .is_some_and(|conditional| conditional.consumed_range);
                if !consumed || alias.target != source {
                    return Err(violation(function, site));
                }
            } else if let Some(compare) = ops.iter().find_map(|op| match op {
                Operation::CompareAddresses { target, .. } => Some(target_source(target)),
                _ => None,
            }) {
                if alias.target != compare {
                    return Err(violation(function, site));
                }
            } else if !matches!(alias.target, MoveSource::Place(_)) {
                return Err(violation(function, site));
            }
        }
        if plan
            .conditional(site)
            .is_some_and(|conditional| conditional.consumed_range)
            && !fact
                .alias
                .as_ref()
                .is_some_and(|alias| alias.consumed_range && alias.target == source)
        {
            return Err(violation(function, site));
        }
        if let Some(compare) = ops.iter().find_map(|op| match op {
            Operation::CompareAddresses { target, .. } => Some(target_source(target)),
            _ => None,
        }) {
            if !fact
                .alias
                .as_ref()
                .is_some_and(|alias| !alias.consumed_range && alias.target == compare)
            {
                return Err(violation(function, site));
            }
        }
    } else {
        // Every planned clear must be named in the fact's empties.
        for op in ops {
            if let Operation::Clear { target } = op {
                let source = target_source(target);
                if !fact.empties.iter().any(|emptied| emptied == &source) {
                    return Err(violation(function, site));
                }
            }
        }
        // A save or stage slot must select the saved strategy, unless the
        // site's own conditional strategy keeps its per-arm work.
        if !matches!(fact.strategy, MoveStrategy::Conditional { .. }) {
            if let Some(slot) = ops.iter().find_map(|op| match op {
                Operation::SaveOld { slot, .. } | Operation::Stage { slot, .. } => Some(*slot),
                _ => None,
            }) {
                if !matches!(fact.strategy, MoveStrategy::Saved { slot: found } if found == slot) {
                    return Err(violation(function, site));
                }
            }
        }
        // A compare operation needs a recorded alias capture.
        if ops
            .iter()
            .any(|op| matches!(op, Operation::CompareAddresses { .. }))
            && fact.alias.is_none()
        {
            return Err(violation(function, site));
        }
    }
    Ok(())
}

/// True for a struct literal with a fixed array in it that a call or a
/// conditional makes: C can only store such a field, so the literal is built
/// in a destination, whether or not it owns something to release.
fn is_built_by_stores(value: &Value, value_type: &impl Fn(&Value) -> crate::types::Ty) -> bool {
    fn element(value: &Value, value_type: &impl Fn(&Value) -> crate::types::Ty) -> bool {
        match &value.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                element(then_value, value_type) || element(else_value, value_type)
            }
            _ => is_built_by_stores(value, value_type),
        }
    }
    let ValueKind::StructLit { fields, .. } = &value.kind else {
        return false;
    };
    fields.iter().any(|(_, field)| match &field.kind {
        ValueKind::Call { .. } | ValueKind::Conditional { .. } => value_type(field).is_fixed_array(),
        ValueKind::ArrayLit { elements, fill } => {
            elements.iter().chain(fill.as_deref()).any(|value| element(value, value_type))
        }
        _ => is_built_by_stores(field, value_type),
    })
}

/// The expected discard form of one discarded value.
fn expected_discard(
    value: &Value,
    ty: &crate::types::Ty,
    plan: &BodyPlan,
    site: &OperandSite,
    value_type: &impl Fn(&Value) -> crate::types::Ty,
) -> DiscardForm {
    let mut value_site = site.clone();
    value_site.path.push(0);
    let destination_ops = plan.operations(site).is_some_and(|ops| {
        ops.iter().any(|op| match op {
            Operation::Store { target: Target::Pointee(_), .. }
            | Operation::Release { target: Target::Pointee(_), .. } => true,
            _ => false,
        })
    }) || plan.conditional(&value_site).is_some()
        || is_built_by_stores(value, value_type);
    let fixed_call = ty.is_fixed_array()
        && matches!(
            value.kind,
            ValueKind::Call { .. }
        );
    if fixed_call || (destination_ops && ty.is_fixed_array()) {
        DiscardForm::FixedArrayDestination
    } else if destination_ops {
        DiscardForm::Destination
    } else {
        DiscardForm::Value
    }
}

/// Checks every move and discard fact of one planned body.
pub(super) fn check_body(
    function: &str,
    graph: &Function,
    plan: &BodyPlan,
    slots: &Slots<'_, '_>,
) -> Result<(), Violation> {
    let mut failure: Option<Violation> = None;
    for_each_operand(graph, |site, value| {
        if failure.is_some() {
            return;
        }
        let Some(fact) = plan.move_plan(site) else {
            failure = Some(violation(function, site));
            return;
        };
        if let Err(error) = check_fact(function, site, Some(value), plan, fact, graph) {
            failure = Some(error);
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    let mut roots = BTreeSet::new();
    for block_index in 0..graph.blocks.len() {
        let block = &graph.blocks[block_index];
        for (index, instr) in block.statements.iter().enumerate() {
            let site = OperandSite {
                block: block_index,
                position: Position::Statement(index),
                path: Vec::new(),
            };
            if let Some(ops) = plan.operations(&site) {
                if !ops.iter().all(|op| matches!(op, Operation::NoWork)) {
                    roots.insert(site.clone());
                }
            }
            // The C of a place has no spelling for an element nobody named; it
            // would move element zero.
            if let Statement::Move { source: place, .. } | Statement::MoveOut { place } = &instr.statement {
                if place.projections.iter().any(|step| matches!(step, crate::ir::Projection::Element(None))) {
                    return Err(violation(function, &site));
                }
            }
            if let Statement::Discard { value } = &instr.statement {
                let Some(form) = plan.discard_form(&site) else {
                    return Err(violation(function, &site));
                };
                let ty = slots.value_type(value);
                let expected = expected_discard(value, &ty, plan, &site, &|value| slots.value_type(value));
                if form != expected {
                    return Err(violation(function, &site));
                }
            }
        }
        let root = OperandSite {
            block: block_index,
            position: Position::Terminator,
            path: Vec::new(),
        };
        if plan
            .operations(&root)
            .is_some_and(|ops| !ops.iter().all(|op| matches!(op, Operation::NoWork)))
        {
            roots.insert(root);
        }
    }
    for site in roots {
        let Some(fact) = plan.move_plan(&site) else {
            return Err(violation(function, &site));
        };
        check_fact(function, &site, None, plan, fact, graph)?;
    }
    Ok(())
}

/// Checks that the initializer plan carries the move facts its IR bodies emit
/// and that each fact matches the graph statement it records.
pub(super) fn check_initializers(
    ownership: &OwnershipOutput,
    plan: &crate::ir::actions::ActionPlan,
) -> Result<(), Violation> {
    type MoveParts = (MoveSource, Vec<MoveSource>, MoveStrategy);

    fn push_move(
        moves_by_span: &mut Vec<((crate::span::FileId, u32, u32), Vec<MoveParts>)>,
        key: (crate::span::FileId, u32, u32),
        parts: MoveParts,
    ) {
        if let Some((_, list)) = moves_by_span.iter_mut().find(|(known, _)| *known == key) {
            list.push(parts);
        } else {
            moves_by_span.push((key, vec![parts]));
        }
    }

    fn expected_moves(
        module: &str,
        function: &Function,
    ) -> std::collections::BTreeMap<String, Vec<MoveParts>> {
        let mut moves_by_span: Vec<((crate::span::FileId, u32, u32), Vec<MoveParts>)> = Vec::new();
        let mut stores: Vec<(String, (crate::span::FileId, u32, u32))> = Vec::new();
        for block in &function.blocks {
            for instr in &block.statements {
                let key = (instr.span.file, instr.span.start, instr.span.end);
                match &instr.statement {
                    Statement::MoveOut { place } => {
                        let source = MoveSource::Place(place.clone());
                        push_move(
                            &mut moves_by_span,
                            key,
                            (source.clone(), vec![source], MoveStrategy::Direct),
                        );
                    }
                    Statement::MoveOutValue { value } => {
                        let source = match &value.kind {
                            ValueKind::Place(place) => MoveSource::Place(place.clone()),
                            ValueKind::Temp(temp) => MoveSource::Temp(*temp),
                            _ => continue,
                        };
                        push_move(
                            &mut moves_by_span,
                            key,
                            (source.clone(), vec![source], MoveStrategy::Direct),
                        );
                    }
                    Statement::Move { source, .. } => {
                        let source = MoveSource::Place(source.clone());
                        push_move(
                            &mut moves_by_span,
                            key,
                            (source.clone(), vec![source], MoveStrategy::CopyThenEmpty),
                        );
                    }
                    Statement::Assign { target, .. } => {
                        if let PlaceBase::Global(id) = &target.base {
                            if id.module == module {
                                stores.push((id.name.clone(), key));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut expected = std::collections::BTreeMap::new();
        for (global, key) in stores {
            if let Some(position) = moves_by_span.iter().position(|(known, _)| *known == key) {
                let (_, moves) = moves_by_span.remove(position);
                expected.insert(global, moves);
            }
        }
        expected
    }

    let mut planned: std::collections::BTreeMap<(String, String), Vec<&crate::ir::actions::InitMove>> =
        std::collections::BTreeMap::new();
    for init in plan.initializers() {
        for fact in init.moves() {
            planned
                .entry((init.module.clone(), init.global.clone()))
                .or_default()
                .push(fact);
        }
    }
    for (module, function) in &ownership.initializer_functions {
        let expected_module = expected_moves(module, function);
        for ((known_module, global), facts) in &planned {
            if known_module != module {
                continue;
            }
            let expected = expected_module
                .get(global)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let label = format!("{module}::{global}");
            if facts.len() != expected.len() {
                let index = facts.len().min(expected.len());
                return Err(Violation {
                    invariant: Invariant::InvalidMove,
                    function: label,
                    position: format!("initializer 0 slot {index}"),
                });
            }
            for (index, (fact, (source, empties, strategy))) in
                facts.iter().zip(expected.iter()).enumerate()
            {
                let Some(slot) = &fact.slot else {
                    return Err(Violation {
                        invariant: Invariant::InvalidMove,
                        function: label,
                        position: format!("initializer 0 slot {index}"),
                    });
                };
                let key_ok = slot.module == *module
                    && slot.global == *global
                    && slot.occurrence == 0
                    && slot.slot == index as u32
                    && fact.occurrence == 0
                    && fact.source == *source
                    && fact.empties == *empties
                    && fact.alias.is_none()
                    && fact.strategy == *strategy;
                if !key_ok {
                    return Err(Violation {
                        invariant: Invariant::InvalidMove,
                        function: label,
                        position: format!(
                            "initializer {} slot {}",
                            fact.occurrence, slot.slot
                        ),
                    });
                }
            }
        }
        // Every expected move must have a matching planned fact, including a
        // global whose initializer plan carries no move map entry.
        for (global, moves) in &expected_module {
            let facts = planned
                .get(&(module.clone(), global.clone()))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if facts.len() != moves.len() {
                let index = facts.len().min(moves.len());
                return Err(Violation {
                    invariant: Invariant::InvalidMove,
                    function: format!("{module}::{global}"),
                    position: format!("initializer 0 slot {index}"),
                });
            }
        }
    }
    Ok(())
}
