//! Scope drops, statement releases and returns.
//!
//! A scope drop releases its place by the place's concrete recipe; at a copy
//! instance it is an explicit no-op. A statement release frees a temporary or
//! a generated owner when its full expression ends. A return transfers an
//! owned value to the caller, so its source is emptied before the cleanup
//! runs, and the statement temporaries it carries are released after the
//! value is read.

use super::analysis::{arm_has_storage_root, value_moves_pointee};
use super::{CleanupStep, ExitCleanup, Operation, Planner, PlanningError, Target};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::origins::ProgramPoint;
use crate::ir::Statement;
use crate::ir::{Place, Release, ReleaseTarget, Value, ValueKind};

impl Planner<'_, '_, '_> {
    /// The effective cleanup of every scope exit of the body.
    ///
    /// An early exit is announced by a `ScopeExit` marker per scope it leaves;
    /// a normal exit is recorded where the lowering left the scope, after its
    /// `ScopeEnd` marker when it has one. Each exit's cleanup runs the `defer`
    /// blocks the path reached (the runs the lowering recorded there, up to
    /// the next scope's exit) and releases every drop the scope registers,
    /// all in reverse registration order. A drop registered past the exit's
    /// point holds an empty slot on that path, so its null-safe release frees
    /// nothing; releasing it keeps one cleanup per scope that every exit
    /// shares, while an unreached `defer` would run code the path never
    /// reached.
    pub(super) fn plan_cleanups(&self) -> Vec<ExitCleanup> {
        let graph = self.graph;
        let origins = crate::ir::origins::of(graph);
        let mut exits: Vec<(ProgramPoint, crate::ir::ScopeId, Option<OperandSite>)> = Vec::new();
        let site = |block: usize, index: usize| OperandSite {
            block,
            position: Position::Statement(index),
            path: Vec::new(),
        };
        for (block_id, block) in graph.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                if let Statement::ScopeExit { scope } = &instr.statement {
                    exits.push((ProgramPoint { block: block_id, index: index + 1 }, *scope, Some(site(block_id, index))));
                }
            }
        }
        for exit in &origins.scope_exits {
            let marker = exit.at.index.checked_sub(1).and_then(|before| {
                match graph.blocks.get(exit.at.block)?.statements.get(before)?.statement {
                    Statement::ScopeEnd { scope } if scope == exit.scope => Some(site(exit.at.block, before)),
                    _ => None,
                }
            });
            exits.push((exit.at, exit.scope, marker));
        }
        // Each scope drop's first registration, by scope and order.
        let mut registrations: std::collections::BTreeMap<(crate::ir::ScopeId, u32), OperandSite> =
            std::collections::BTreeMap::new();
        for (block_id, block) in graph.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                if let Statement::Drop { scope, order, .. } = &instr.statement {
                    registrations.entry((*scope, *order)).or_insert_with(|| site(block_id, index));
                }
            }
        }
        exits.sort_by_key(|(at, scope, _)| (*at, *scope));
        exits.dedup_by_key(|(at, scope, _)| (*at, *scope));
        let mut cleanups = Vec::with_capacity(exits.len());
        for (position, (at, scope, marker)) in exits.iter().enumerate() {
            let statements = &graph.blocks[at.block].statements;
            // The cleanup ends at the next marker or the next exit's start.
            let mut end = statements.len();
            for (index, instr) in statements.iter().enumerate().skip(at.index) {
                if matches!(instr.statement, Statement::ScopeExit { .. } | Statement::ScopeEnd { .. }) {
                    end = index;
                    break;
                }
            }
            if let Some((next, _, _)) = exits.get(position + 1) {
                if next.block == at.block && next.index > at.index {
                    end = end.min(next.index);
                }
            }
            let mut steps: Vec<(u32, CleanupStep)> = registrations
                .iter()
                .filter(|((dropped, _), _)| dropped == scope)
                .map(|((_, order), registered)| (*order, CleanupStep::Drop(registered.clone())))
                .collect();
            for run in &origins.defer_runs {
                if run.scope != *scope || run.at.block != at.block || run.at.index < at.index || run.at.index > end {
                    continue;
                }
                if let Some((block, end)) = defer_body(graph, *scope, run.order) {
                    steps.push((run.order, CleanupStep::Defer { order: run.order, block, end }));
                }
            }
            steps.sort_by_key(|(order, _)| std::cmp::Reverse(*order));
            steps.dedup_by(|later, earlier| later.1 == earlier.1);
            cleanups.push(ExitCleanup {
                scope: *scope,
                at: *at,
                marker: marker.clone(),
                steps: steps.into_iter().map(|(_, step)| step).collect(),
            });
        }
        cleanups
    }

    /// A scope drop: release the place by its recipe, or no work.
    pub(super) fn plan_drop(&mut self, site: &OperandSite, place: &Place) -> Result<Vec<Operation>, PlanningError> {
        let ty = self.place_type(place);
        Ok(match self.release(site, &ty)? {
            Some(recipe) => vec![Operation::Release {
                target: Target::Place(place.clone()),
                recipe,
            }],
            None => Vec::new(),
        })
    }

    /// A statement release of a temporary or a generated owner.
    pub(super) fn plan_release(
        &mut self,
        site: &OperandSite,
        release: &Release,
    ) -> Result<Vec<Operation>, PlanningError> {
        let (target, ty) = self.release_target(release);
        Ok(match self.release(site, &ty)? {
            Some(recipe) => vec![Operation::Release { target, recipe }],
            None => Vec::new(),
        })
    }

    /// The storage a release names and its concrete type.
    fn release_target(&self, release: &Release) -> (Target, crate::types::Ty) {
        match &release.target {
            ReleaseTarget::Temp(temp) => {
                let recorded = self.slots.substitute(&release.ty);
                let ty = if recorded.is_unknown() {
                    self.slots.temp_type(*temp)
                } else {
                    recorded
                };
                (Target::Temp(*temp), ty)
            }
            ReleaseTarget::Owner(place) => (Target::Place(place.clone()), self.place_type(place)),
        }
    }

    /// A return: empty the owned source the caller now owns, then release the
    /// statement temporaries the return carries, newest first.
    pub(super) fn plan_return(
        &mut self,
        site: &OperandSite,
        value: Option<&Value>,
        releases: &[Release],
    ) -> Result<Vec<Operation>, PlanningError> {
        let mut ops = Vec::new();
        if let Some(value) = value {
            let value_site = Planner::operand(site, &[0]);
            self.plan_return_value(site, value, !releases.is_empty(), &mut ops)?;
            self.record_part(&value_site, 0, ops.len());
        }
        for release in releases {
            let (target, ty) = self.release_target(release);
            if let Some(recipe) = self.release(site, &ty)? {
                ops.push(Operation::Release { target, recipe });
            }
        }
        Ok(ops)
    }

    /// The store of a returned value into the result, with the emptying of
    /// its sources: see [`Self::plan_return`].
    fn plan_return_value(
        &mut self,
        site: &OperandSite,
        value: &Value,
        has_releases: bool,
        ops: &mut Vec<Operation>,
    ) -> Result<(), PlanningError> {
        let ret = self.slots.substitute(&self.graph.ret);
        if self.owns(&ret) {
            let source = self.value_type(value);
            if ret.is_fixed_array() && self.owns(&source) {
                // A fixed-array value is written into the caller's result
                // directly; a conditional does so on each arm's path.
                let value_site = Planner::operand(site, &[0]);
                let result = Target::Pointee(site.clone());
                let recipe = self.decide(site, &self.graph.ret.clone(), &ret, false)?;
                if matches!(value.kind, ValueKind::Conditional { .. }) {
                    let mut leaves = Vec::new();
                    super::discards::conditional_leaves(&value_site, value, &mut leaves);
                    let mut arms = Vec::new();
                    for (arm_site, arm) in leaves {
                        let mut operations = Vec::new();
                        let outer_parts = self.begin_arm_parts();
                        self.fixed_return_value(&arm_site, arm, &ret, recipe, &result, &mut operations)?;
                        self.end_arm_parts(&arm_site, outer_parts);
                        arms.push(super::ArmPlan {
                            arm: arm_site,
                            entry: super::ArmEntry::Transfer,
                            operations,
                            fields: Vec::new(),
                            inner: Vec::new(),
                        });
                    }
                    self.conditionals.insert(value_site, super::ConditionalPlan { arms, consumed_range: false });
                } else {
                    self.fixed_return_value(&value_site, value, &ret, recipe, &result, ops)?;
                }
            } else if let (true, false, ValueKind::Conditional { .. }) =
                (self.owns(&source), ret.is_fixed_array(), &value.kind)
            {
                // An owned conditional is stored into the result like an
                // owned conditional assignment: the result's old value is
                // saved, the chosen arm moves in, and the save is
                // released. A literal arm is built in an arm local field by
                // field, so an owned conditional field saves and releases
                // the field as a literal statement does.
                if let Some(recipe) = self.decide(site, &self.graph.ret.clone(), &ret, false)? {
                    let result = Target::Pointee(site.clone());
                    ops.push(Operation::SaveOld { slot: 0, target: result.clone() });
                    self.plan_arms(
                        &Planner::operand(site, &[0]),
                        value,
                        super::conditionals::ArmDestination {
                            target: Some(&result),
                            saved: true,
                            place: None,
                            element: false,
                            fixed_array: false,
                            literal_local: true,
                            refresh: None,
                        },
                    );
                    ops.push(Operation::Store { target: result, transfer: true });
                    ops.push(Operation::ReleaseSaved { slot: 0, recipe });
                }
            } else if self.owns(&source) {
                // A return through a result variable (a body with cleanup,
                // or a fixed-array result), one that stores the value in a
                // local so the statement releases can run after it is
                // read, or a literal stored field by field moves every
                // source it read, temporaries included.
                let saved = self.clear_temps;
                let value_site = Planner::operand(site, &[0]);
                match &value.kind {
                    // A literal stored field by field is built in the
                    // result variable or a return local, and each field is
                    // stored as a literal statement stores it (#323): an
                    // owned conditional field saves and releases the
                    // field, and a fixed-array field releases its empty
                    // storage before the store.
                    ValueKind::StructLit { name, fields } if self.literal_needs_stores(name, fields) => {
                        self.clear_temps = true;
                        let local = Target::Pointee(value_site.clone());
                        ops.push(Operation::Store { target: local.clone(), transfer: true });
                        self.plan_literal_fields_at(&value_site, None, &local, fields, ops)?;
                    }
                    _ => {
                        self.clear_temps = self.has_result_variable(&ret) || has_releases;
                        self.source_clears(&value_site, value, ops);
                    }
                }
                self.clear_temps = saved;
            }
        }
        Ok(())
    }

    /// The emptying of a returned or stored source: a place, a projection of
    /// storage, a raw read's pointee, or the owned fields of a literal.
    pub(super) fn return_source_clears(&mut self, site: &OperandSite, value: &Value, ops: &mut Vec<Operation>) {
        if value_moves_pointee(value) {
            ops.push(Operation::Clear {
                target: Target::Pointee(site.clone()),
            });
            return;
        }
        match &value.kind {
            ValueKind::Place(place) => ops.push(Operation::Clear {
                target: Target::Place(place.clone()),
            }),
            // A temporary needs emptying only when the body releases it later;
            // one nothing releases simply hands its value over.
            ValueKind::Temp(temp) | ValueKind::Materialize { temp: Some(temp), .. } => {
                if self.clear_temps || self.temp_is_released(*temp) {
                    ops.push(Operation::Clear {
                        target: Target::Temp(*temp),
                    });
                }
            }
            ValueKind::Member { .. } | ValueKind::Index { .. } if arm_has_storage_root(value) => {
                match projected_place(value) {
                    Some(place) => ops.push(Operation::Clear {
                        target: Target::Place(place),
                    }),
                    None => ops.push(Operation::Clear {
                        target: Target::Pointee(site.clone()),
                    }),
                }
            }
            // An array literal moves each owned element's source as it
            // stores it, a temporary included.
            ValueKind::ArrayLit { elements, fill } => {
                let saved = std::mem::replace(&mut self.clear_temps, true);
                for (index, element) in elements.iter().chain(fill.as_deref()).enumerate() {
                    if self.owns(&self.value_type(element)) {
                        let mut path = site.path.clone();
                        path.push(index as u32);
                        self.source_clears(&Planner::operand(site, &path), element, ops);
                    }
                }
                self.clear_temps = saved;
            }
            ValueKind::StructLit { fields, .. } => {
                for (index, (_, field)) in fields.iter().enumerate() {
                    let field_ty = self.value_type(field);
                    if self.owns(&field_ty) {
                        let mut path = site.path.clone();
                        path.push(index as u32);
                        let field_site = Planner::operand(site, &path);
                        self.source_clears(&field_site, field, ops);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The block ranges of a body's `defer` bodies.
pub(super) struct DeferRanges {
    ranges: Vec<(crate::ir::BlockId, crate::ir::BlockId)>,
    /// True when some deferred body jumps out of its own range.
    out_edge: bool,
    /// True when some deferred body returns a value.
    stores_result: bool,
}

impl DeferRanges {
    /// The ranges every `Defer` registration of `graph` names.
    pub(super) fn of(graph: &crate::ir::Function) -> Self {
        let mut ranges = Vec::new();
        for block in &graph.blocks {
            for instr in &block.statements {
                if let Statement::Defer { block, end, .. } = &instr.statement {
                    if !ranges.contains(&(*block, *end)) {
                        ranges.push((*block, *end));
                    }
                }
            }
        }
        let inside = |root: crate::ir::BlockId, end: crate::ir::BlockId| {
            graph.blocks.iter().filter(move |block| block.id >= root && block.id < end)
        };
        let out_edge = ranges.iter().any(|&(root, end)| {
            inside(root, end).any(|block| {
                matches!(block.terminator, crate::ir::Terminator::Goto(target) if target < root || target >= end)
            })
        });
        let stores_result = ranges.iter().any(|&(root, end)| {
            inside(root, end)
                .any(|block| matches!(&block.terminator, crate::ir::Terminator::Return { value: Some(_), .. }))
        });
        Self {
            ranges,
            out_edge,
            stores_result,
        }
    }

    /// True when `block` belongs to a deferred body.
    fn contains(&self, block: crate::ir::BlockId) -> bool {
        self.ranges.iter().any(|&(root, end)| block >= root && block < end)
    }
}

impl Planner<'_, '_, '_> {
    /// The superseded-result release of the value return in `block`.
    ///
    /// A body with no `defer` that can preempt a stored result supersedes
    /// nothing, and a result type that owns nothing has nothing to release.
    pub(super) fn plan_result_continuation(
        &mut self,
        site: &OperandSite,
        block: crate::ir::BlockId,
        defers: &DeferRanges,
    ) -> Result<Option<super::ResultContinuation>, PlanningError> {
        let gate = if defers.contains(block) || defers.out_edge {
            super::SupersedeGate::Always
        } else if defers.stores_result {
            super::SupersedeGate::AfterDeferredStore
        } else {
            return Ok(None);
        };
        let ret = self.slots.substitute(&self.graph.ret);
        let recorded = self.graph.ret.clone();
        Ok(self
            .decide(site, &recorded, &ret, false)?
            .map(|recipe| super::ResultContinuation { recipe, gate }))
    }
}

impl Planner<'_, '_, '_> {
    /// The work of writing one fixed-array value into the caller's result: a
    /// value with storage is copied by the byte-copy store, which releases
    /// the result's old elements first (none, unless a `defer` stored one),
    /// then moves the source; a literal stores its elements, each moving its
    /// source; a call writes the result itself.
    fn fixed_return_value(
        &mut self,
        site: &OperandSite,
        value: &Value,
        ret: &crate::types::Ty,
        recipe: Option<super::RecipeId>,
        result: &Target,
        ops: &mut Vec<Operation>,
    ) -> Result<(), PlanningError> {
        match &value.kind {
            ValueKind::Place(_)
            | ValueKind::Member { .. }
            | ValueKind::Index { .. }
            | ValueKind::Temp(_)
            | ValueKind::Materialize { .. } => {
                if let Some(recipe) = recipe {
                    ops.push(Operation::Release { target: result.clone(), recipe });
                }
                ops.push(Operation::Store { target: result.clone(), transfer: true });
                let saved = std::mem::replace(&mut self.clear_temps, true);
                self.source_clears(site, value, ops);
                self.clear_temps = saved;
            }
            ValueKind::ArrayLit { elements, .. } => {
                self.plan_array_elements(site, None, result, ret, elements, ops)?;
            }
            _ => ops.push(Operation::Store { target: result.clone(), transfer: true }),
        }
        Ok(())
    }

    /// True when a value return stores into the result by statements before
    /// it evaluates the value: a fixed-array result, a literal stored field
    /// by field, an owned conditional or a struct conditional stored per arm.
    /// The superseded result is then released before the value's operands
    /// run, and after them otherwise.
    pub(super) fn return_stores_first(&self, value: &Value) -> bool {
        let ret = self.slots.substitute(&self.graph.ret);
        ret.is_fixed_array()
            || match &value.kind {
                ValueKind::StructLit { name, fields } => self.literal_needs_stores(name, fields),
                ValueKind::Conditional {
                    then_value, else_value, ..
                } => self.owns(&ret) || self.struct_conditional_needs_stores(&ret, then_value, else_value),
                _ => false,
            }
    }

    /// True when the body's value returns go through a result variable: it
    /// has cleanup, or it returns a fixed array.
    pub(super) fn has_result_variable(&self, ret: &crate::types::Ty) -> bool {
        ret.is_fixed_array()
            || self.graph.blocks.iter().any(|block| {
                block.statements.iter().any(|instr| matches!(instr.statement, Statement::Drop { .. } | Statement::Defer { .. }))
            })
    }

    /// True when the body releases temporary `temp` at a statement or a
    /// return.
    pub(super) fn temp_is_released(&self, temp: crate::ir::TempId) -> bool {
        let releases = |release: &Release| matches!(release.target, ReleaseTarget::Temp(released) if released == temp);
        self.graph.blocks.iter().any(|block| {
            block.statements.iter().any(|instr| matches!(&instr.statement, Statement::ReleaseTemp(release) if releases(release)))
                || matches!(&block.terminator, crate::ir::Terminator::Return { releases: list, .. } if list.iter().any(releases))
        })
    }
}

/// The place a member and element chain over a place names, when the chain
/// uses constant elements and fields only.
pub(super) fn projected_place(value: &Value) -> Option<Place> {
    match &value.kind {
        ValueKind::Place(place) => Some(place.clone()),
        ValueKind::Temp(temp)
        | ValueKind::Materialize {
            temp: Some(temp),
            destination: None,
            ..
        } => Some(Place {
            base: crate::ir::PlaceBase::Temp(*temp),
            projections: Vec::new(),
            ty: value.ty.clone(),
        }),
        ValueKind::Materialize {
            destination: Some(place),
            ..
        } => Some(place.clone()),
        ValueKind::Member { base, name } => {
            let mut place = projected_place(base)?;
            place.projections.push(crate::ir::Projection::Field(name.clone()));
            place.ty = value.ty.clone();
            Some(place)
        }
        // A run-time index held in a temporary names its element through the
        // temporary.
        ValueKind::Index { base, index } => {
            let projection = match index.kind {
                ValueKind::Int(constant) => crate::ir::Projection::Element(usize::try_from(constant).ok()),
                ValueKind::Temp(temp) => crate::ir::Projection::ElementTemp(temp),
                _ => return None,
            };
            let mut place = projected_place(base)?;
            place.projections.push(projection);
            place.ty = value.ty.clone();
            Some(place)
        }
        _ => None,
    }
}

/// The deferred body a scope registered with `order`.
fn defer_body(
    graph: &crate::ir::Function,
    scope: crate::ir::ScopeId,
    order: u32,
) -> Option<(crate::ir::BlockId, crate::ir::BlockId)> {
    graph.blocks.iter().find_map(|block| {
        block.statements.iter().find_map(|instr| match &instr.statement {
            Statement::Defer {
                block,
                scope: registered,
                order: registered_order,
                end,
            } if *registered == scope && *registered_order == order => Some((*block, *end)),
            _ => None,
        })
    })
}
