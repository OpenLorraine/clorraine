//! Fills and refills of compiler temporaries and named carriers.
//!
//! A materialization stores a value where it is evaluated. A carrier that a
//! loop or a re-executed guard fills again holds the previous fill, so the
//! fill releases that occupant first; the release is null-safe, so the first
//! fill releases nothing. An adopting carrier's consumer owns the value, so it
//! releases nothing. The `take` arguments the fill consumed are emptied after
//! it, on the path that evaluated it.

use super::conditionals::ArmDestination;
use super::{Operation, Planner, PlanningError, Target};
use crate::ir::concrete::{OperandSite, Position};
use crate::ir::{Place, Statement, Terminator, Value, ValueKind};

impl Planner<'_, '_, '_> {
    /// One materialization's operations.
    pub(super) fn plan_materialize(
        &mut self,
        site: &OperandSite,
        value: &Value,
    ) -> Result<Vec<Operation>, PlanningError> {
        let ValueKind::Materialize {
            temp,
            destination,
            value: inner,
            move_outs,
            value_move_outs,
            adopting,
        } = &value.kind
        else {
            return Ok(Vec::new());
        };
        let target = match (destination, temp) {
            (Some(place), _) => Target::Place(place.clone()),
            (None, Some(temp)) => Target::Temp(*temp),
            (None, None) => return Ok(Vec::new()),
        };
        let place = match (destination, temp) {
            (Some(place), _) => place.clone(),
            (_, Some(temp)) => Place {
                base: crate::ir::PlaceBase::Temp(*temp),
                projections: Vec::new(),
                ty: inner.ty.clone(),
            },
            (None, None) => return Ok(Vec::new()),
        };
        // A fill inside an expression (under a short-circuit right operand or
        // a `?:` arm) is a comma sequence: it saves nothing.
        let expression = self.expression_fills.contains(site);
        let inner_ty = self.value_type(inner);
        let mut ops = Vec::new();
        let recipe = self.decide(site, &inner.ty, &inner_ty, self.value_param_origin(inner))?;
        let owned = recipe.is_some();
        if let (Some(recipe), false) = (recipe, *adopting) {
            // A fill inside an expression whose release has no expression
            // form releases the old value by a statement before the whole
            // expression.
            if expression && !self.table.recipes.get(recipe.0 as usize).is_some_and(|found| found.expression) {
                self.hoisted.insert(site.clone());
            }
            ops.push(Operation::Release {
                target: target.clone(),
                recipe,
            });
        }
        let mut inner_site = site.path.clone();
        inner_site.push(0);
        let inner_site = Planner::operand(site, &inner_site);
        // An owned conditional carrier takes only its chosen arm, so the arm
        // sources it consumes are emptied on that arm's path. A fill written
        // as statements keeps the carrier's old value in a save while the arm
        // moves in, as every owned conditional store does.
        let mut arm_sources = Vec::new();
        let saved = owned && !expression && !inner_ty.is_fixed_array() && matches!(inner.kind, ValueKind::Conditional { .. });
        if saved {
            ops.push(Operation::SaveOld { slot: 0, target: target.clone() });
        }
        ops.push(Operation::Store {
            target: target.clone(),
            transfer: owned,
        });
        if owned && matches!(inner.kind, ValueKind::Conditional { .. }) {
            self.plan_arms(
                &inner_site,
                inner,
                ArmDestination {
                    target: Some(&target),
                    saved,
                    place: None,
                    element: false,
                    fixed_array: false,
                    // A fill written as statements builds a literal arm in an
                    // arm local, as every saved conditional store does.
                    literal_local: saved,
                    refresh: None,
                },
            );
            leaf_places(inner, &mut arm_sources);
        }
        if let (true, Some(recipe)) = (saved, recipe) {
            ops.push(Operation::ReleaseSaved { slot: 0, recipe });
        }
        // An array literal filled by statements stores its elements one by
        // one, each moving its source.
        if let (true, ValueKind::ArrayLit { elements, .. }) = (owned, &inner.kind) {
            if inner_ty.is_fixed_array() && !expression {
                self.plan_array_elements(&inner_site, Some(&place), &target, &inner_ty, elements, &mut ops)?;
            } else if inner_ty.is_fixed_array() {
                // Inside an expression the elements and rows are copied in
                // and their sources emptied in the same comma sequence; no
                // old row is released.
                self.expression_elements(&inner_site, elements, &mut ops);
            }
        }
        // A literal whose owned field moves caller storage, or that only
        // statements can fill, stores its fields one by one, each moving its
        // source.
        if let (true, ValueKind::StructLit { name, fields }) = (owned, &inner.kind) {
            if self.fill_stores_fields(name, fields) {
                if expression {
                    let saved_temps = std::mem::replace(&mut self.clear_temps, true);
                    self.source_clears(&inner_site, inner, &mut ops);
                    self.clear_temps = saved_temps;
                } else {
                    self.plan_literal_fields(&inner_site, &place, fields, &mut ops)?;
                }
            }
        }
        for place in move_outs {
            if arm_sources.iter().any(|arm| arm.base == place.base && arm.projections == place.projections) {
                continue;
            }
            let ty = self.place_type(place);
            if self.decide(site, &place.ty, &ty, self.place_param_origin(place))?.is_some() {
                ops.push(Operation::Clear {
                    target: Target::Place(place.clone()),
                });
            }
        }
        for (index, moved) in value_move_outs.iter().enumerate() {
            let ty = self.value_type(moved);
            if self.decide(site, &moved.ty, &ty, self.value_param_origin(moved))?.is_some() {
                let mut path = site.path.clone();
                path.push(1 + index as u32);
                self.source_clears(&Planner::operand(site, &path), moved, &mut ops);
            }
        }
        Ok(ops)
    }
}

impl Planner<'_, '_, '_> {
    /// True when an owned literal field moves from caller storage: a place,
    /// a temporary, a dereference, a projection of one, or a nested literal
    /// or conditional carrying one. An adopting carrier is compiler storage its consumer
    /// already owns, so the literal keeps its compound form for it.
    fn hands_over_storage(&self, value: &Value) -> bool {
        if !self.owns(&self.value_type(value)) {
            return false;
        }
        if super::analysis::arm_has_storage_root(value) {
            return !matches!(value.kind, ValueKind::Materialize { adopting: true, .. });
        }
        match &value.kind {
            ValueKind::StructLit { fields, .. } => fields.iter().any(|(_, field)| self.hands_over_storage(field)),
            ValueKind::ArrayLit { elements, fill } => {
                elements.iter().chain(fill.as_deref()).any(|element| self.hands_over_storage(element))
            }
            ValueKind::Conditional {
                then_value, else_value, ..
            } => self.hands_over_storage(then_value) || self.hands_over_storage(else_value),
            _ => false,
        }
    }

    /// The emptying of the sources of an array literal's elements and rows
    /// stored inside an expression, in element order.
    fn expression_elements(&mut self, site: &OperandSite, elements: &[Value], ops: &mut Vec<Operation>) {
        for (index, element) in elements.iter().enumerate() {
            let mut path = site.path.clone();
            path.push(index as u32);
            let element_site = Planner::operand(site, &path);
            let start = ops.len();
            match &element.kind {
                ValueKind::ArrayLit { elements: row, .. } => self.expression_elements(&element_site, row, ops),
                // A conditional row copies its chosen arm on that arm's path.
                ValueKind::Conditional { .. } if self.value_type(element).is_fixed_array() => {
                    if self.owns(&self.value_type(element)) {
                        self.plan_arms(
                            &element_site,
                            element,
                            ArmDestination {
                                target: None,
                                saved: false,
                                place: None,
                                element: false,
                                fixed_array: false,
                                literal_local: false,
                                refresh: None,
                            },
                        );
                    }
                }
                ValueKind::Conditional { .. } | ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => {}
                _ => {
                    if self.owns(&self.value_type(element)) {
                        let saved = std::mem::replace(&mut self.clear_temps, true);
                        self.source_clears(&element_site, element, ops);
                        self.clear_temps = saved;
                    }
                }
            }
            self.record_part(&element_site, start, ops.len());
        }
    }

    /// True when a literal filling a carrier is stored field by field: it
    /// writes its fields out of declaration order, an owned field moves
    /// caller storage, a fixed-array field is not a literal of plain values,
    /// or a nested literal field is itself stored field by field.
    pub(super) fn fill_stores_fields(&self, name: &str, fields: &[(String, Value)]) -> bool {
        if let Some(declared) = self.types.struct_fields(name) {
            let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
            let in_order: Vec<&str> =
                declared.iter().map(|(field, _)| field.as_str()).filter(|field| written.contains(field)).collect();
            if written != in_order {
                return true;
            }
        }
        fields.iter().any(|(_, field)| {
            let ty = self.value_type(field);
            if ty.is_fixed_array() {
                let element = ty.iterated_element();
                let plain = !matches!(element.kind, crate::types::TyKind::Struct(..) | crate::types::TyKind::Str | crate::types::TyKind::StaticStr)
                    && matches!(&field.kind, ValueKind::ArrayLit { elements, fill }
                        if !element.is_fixed_array() && !elements.iter().chain(fill.as_deref()).any(|element| self.hands_over_storage(element)));
                if !plain {
                    return true;
                }
            }
            if self.hands_over_storage(field) {
                return true;
            }
            matches!(&field.kind, ValueKind::StructLit { name, fields } if self.fill_stores_fields(name, fields))
        })
    }

    /// True when a fill inside an expression releases the carrier's old
    /// value before it evaluates the new one: an owned or field-stored
    /// conditional, a literal stored field by field, or a fixed-array value
    /// other than a call. Any other value is evaluated first.
    pub(super) fn expression_fill_releases_first(&self, inner: &Value) -> bool {
        let ty = self.value_type(inner);
        match &inner.kind {
            ValueKind::Conditional { then_value, else_value, .. } => {
                !ty.is_fixed_array() && (self.owns(&ty) || self.struct_conditional_needs_stores(&ty, then_value, else_value))
                    || ty.is_fixed_array()
            }
            ValueKind::StructLit { name, fields } => self.fill_stores_fields(name, fields),
            ValueKind::Call { .. } | ValueKind::ClosureCall { .. } => false,
            _ => ty.is_fixed_array(),
        }
    }

    /// The materializations the emitter fills inside an expression.
    ///
    /// The emitter writes a statement's operands as statements before the
    /// statement, except the operands that run only sometimes: the right
    /// operand of `&&` and `||`, and the arms of a `?:` that is not stored
    /// arm by arm. Those are written inside the expression, with every fill
    /// they contain. An owned, fixed-array or field-stored conditional at a
    /// store's value, a statement fill's value or a statement-stored literal
    /// part is stored arm by arm, and its arms are written as statements.
    pub(super) fn expression_fills(&self) -> std::collections::BTreeSet<OperandSite> {
        let mut out = std::collections::BTreeSet::new();
        for (block_id, block) in self.graph.blocks.iter().enumerate() {
            for (index, instr) in block.statements.iter().enumerate() {
                let roots: Vec<bool> = match &instr.statement {
                    Statement::Assign { .. } | Statement::Adopt { .. } | Statement::Discard { .. } => vec![true],
                    Statement::StorePointer { .. } => vec![false, true],
                    _ => Vec::new(),
                };
                // A loop condition split into its own temporary evaluates the
                // right operand of its `&&` as statements, under a test of the
                // left operand.
                if let (
                    Statement::Assign { target, value },
                    Terminator::Branch {
                        condition,
                        shape: crate::ir::BranchShape::Plain,
                        ..
                    },
                ) = (&instr.statement, &block.terminator)
                {
                    let split = target.projections.is_empty()
                        && matches!((&target.base, &condition.kind), (crate::ir::PlaceBase::Temp(stored), ValueKind::Temp(tested)) if stored == tested);
                    if let (true, ValueKind::Binary { op: crate::ast::BinaryOp::LogicalAnd, left, right }) = (split, &value.kind) {
                        if crate::ir::value_has_materialize(right) {
                            for (step, operand) in [(0u32, left.as_ref()), (1, right.as_ref())] {
                                let site = OperandSite {
                                    block: block_id,
                                    position: Position::Statement(index),
                                    path: vec![0, step],
                                };
                                self.mark_fills(&site, operand, false, false, &mut out);
                            }
                            continue;
                        }
                    }
                }
                let operands = crate::ir::concrete::statement_operands(&instr.statement);
                for (root, value) in operands.into_iter().enumerate() {
                    let site = OperandSite {
                        block: block_id,
                        position: Position::Statement(index),
                        path: vec![root as u32],
                    };
                    self.mark_fills(&site, value, false, roots.get(root).copied().unwrap_or(false), &mut out);
                }
            }
            // A `while` test whose right `&&` operand fills a carrier is
            // written as two break tests, the right operand's fills as
            // statements between them.
            if let Terminator::Branch {
                condition,
                shape: crate::ir::BranchShape::Loop {
                    kind: crate::ir::LoopKind::While,
                    ..
                },
                ..
            } = &block.terminator
            {
                if let ValueKind::Binary { op: crate::ast::BinaryOp::LogicalAnd, left, right } = &condition.kind {
                    if crate::ir::value_has_materialize(right) {
                        for (step, operand) in [(0u32, left.as_ref()), (1, right.as_ref())] {
                            let site = OperandSite {
                                block: block_id,
                                position: Position::Terminator,
                                path: vec![0, step],
                            };
                            self.mark_fills(&site, operand, false, false, &mut out);
                        }
                        continue;
                    }
                }
            }
            let store_root = matches!(block.terminator, Terminator::Return { .. });
            for (root, value) in crate::ir::concrete::terminator_operands(&block.terminator).into_iter().enumerate() {
                let site = OperandSite {
                    block: block_id,
                    position: Position::Terminator,
                    path: vec![root as u32],
                };
                self.mark_fills(&site, value, false, store_root, &mut out);
            }
        }
        out
    }

    /// Marks the expression fills at and below `value`: `expression` when
    /// the value is written inside an expression, `root` when it is a store's
    /// value written by statements.
    fn mark_fills(
        &self,
        site: &OperandSite,
        value: &Value,
        expression: bool,
        root: bool,
        out: &mut std::collections::BTreeSet<OperandSite>,
    ) {
        let child = |index: usize| {
            let mut path = site.path.clone();
            path.push(index as u32);
            Planner::operand(site, &path)
        };
        let children = crate::ir::concrete::value_children(value);
        match &value.kind {
            ValueKind::Materialize { .. } => {
                if expression {
                    out.insert(site.clone());
                }
                for (index, nested) in children.into_iter().enumerate() {
                    self.mark_fills(&child(index), nested, expression, index == 0 && !expression, out);
                }
            }
            ValueKind::Conditional {
                then_value, else_value, ..
            } => {
                let ty = self.value_type(value);
                let per_arm = root
                    && !expression
                    && (self.owns(&ty)
                        || ty.is_fixed_array()
                        || self.struct_conditional_needs_stores(&ty, then_value, else_value));
                for (index, nested) in children.into_iter().enumerate() {
                    if index == 0 {
                        self.mark_fills(&child(index), nested, expression, false, out);
                    } else {
                        self.mark_fills(&child(index), nested, expression || !per_arm, per_arm, out);
                    }
                }
            }
            ValueKind::Binary {
                op: crate::ast::BinaryOp::LogicalAnd | crate::ast::BinaryOp::LogicalOr,
                ..
            } => {
                for (index, nested) in children.into_iter().enumerate() {
                    self.mark_fills(&child(index), nested, expression || index == 1, false, out);
                }
            }
            ValueKind::StructLit { .. } | ValueKind::ArrayLit { .. } => {
                for (index, nested) in children.into_iter().enumerate() {
                    self.mark_fills(&child(index), nested, expression, root && !expression, out);
                }
            }
            _ => {
                for (index, nested) in children.into_iter().enumerate() {
                    self.mark_fills(&child(index), nested, expression, false, out);
                }
            }
        }
    }
}

/// The places the leaf arms of a conditional name through constant
/// projections.
fn leaf_places(value: &Value, out: &mut Vec<Place>) {
    match &value.kind {
        ValueKind::Conditional {
            then_value,
            else_value,
            ..
        } => {
            leaf_places(then_value, out);
            leaf_places(else_value, out);
        }
        _ => out.extend(super::exits::projected_place(value)),
    }
}
