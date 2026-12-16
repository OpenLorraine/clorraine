//! Struct literals staged before their store.
//!
//! A struct literal that may read the storage it is stored into is staged
//! first, and the staged value then moves in whole. The flow check treats
//! the staging itself as no work. A literal built field by field in the
//! staging slot (one that holds a fixed-array field, which no C compound
//! literal can copy, or that writes its fields out of declaration order)
//! moves each field's source there, so those sources are checked here, from
//! the literal: every owned field that reads a temporary or a place, at any
//! depth of its nested literals, has that source emptied among the
//! operations of the site. A plan that stages the literal without its field
//! work would leave the moved value in its source as well as in the
//! destination.

use super::{Invariant, Violation};
use crate::ir::actions::{BodyPlan, Operation, Target};
use crate::ir::concrete::{OperandSite, Position, Slots};
use crate::ir::{Function, Statement, Terminator, Value, ValueKind};
use crate::types::TypeTable;

/// Checks every staged struct literal of one body.
pub(super) fn check(function: &str, graph: &Function, plan: &BodyPlan, slots: &Slots<'_, '_>, types: &TypeTable) -> Result<(), Violation> {
    for block in &graph.blocks {
        let statements = block.statements.iter().enumerate().filter_map(|(index, instr)| match &instr.statement {
            Statement::Assign { value, .. } | Statement::StorePointer { value, .. } => Some((Position::Statement(index), value)),
            _ => None,
        });
        let returned = match &block.terminator {
            Terminator::Return { value: Some(value), .. } => Some((Position::Terminator, value)),
            _ => None,
        };
        for (position, value) in statements.chain(returned) {
            let site = OperandSite { block: block.id, position, path: Vec::new() };
            let Some(operations) = plan.operations(&site) else {
                continue;
            };
            if !operations.iter().any(|op| matches!(op, Operation::Stage { .. })) {
                continue;
            }
            let ValueKind::StructLit { name, fields } = &value.kind else {
                continue;
            };
            if !built_field_by_field(name, fields, slots, types) {
                continue;
            }
            if !fields_empty_their_sources(fields, operations, slots, types) {
                return Err(Violation {
                    invariant: Invariant::MissingSourceEmptying,
                    function: function.to_owned(),
                    position: match position {
                        Position::Statement(index) => format!("block {} statement {index}", block.id),
                        Position::Terminator => format!("block {} terminator", block.id),
                    },
                });
            }
        }
    }
    Ok(())
}

/// True when every owned field among `fields` that reads a temporary or a
/// place has that source emptied by one of `operations`.
fn fields_empty_their_sources(fields: &[(String, Value)], operations: &[Operation], slots: &Slots<'_, '_>, types: &TypeTable) -> bool {
    fields.iter().all(|(_, field)| {
        if let ValueKind::StructLit { fields: inner, .. } = &field.kind {
            return fields_empty_their_sources(inner, operations, slots, types);
        }
        if !super::recipes::owns(types, &slots.value_type(field)) {
            return true;
        }
        let source = match &field.kind {
            ValueKind::Temp(temp) | ValueKind::Materialize { temp: Some(temp), .. } => Target::Temp(*temp),
            ValueKind::Place(place) => Target::Place(place.clone()),
            _ => return true,
        };
        operations.iter().any(|op| matches!(op, Operation::Clear { target } if *target == source))
    })
}

/// True when the literal `name { fields }` is built field by field: it holds
/// a fixed-array field, at any depth of its nested literals, or it writes
/// its fields out of declaration order.
fn built_field_by_field(name: &str, fields: &[(String, Value)], slots: &Slots<'_, '_>, types: &TypeTable) -> bool {
    if let Some(declared) = types.struct_fields(name) {
        let written: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
        let in_order = declared.iter().map(|(field, _)| field.as_str()).filter(|field| written.contains(field));
        if !in_order.eq(written.iter().copied()) {
            return true;
        }
    }
    fields.iter().any(|(_, field)| match &field.kind {
        ValueKind::StructLit { name, fields: inner } => built_field_by_field(name, inner, slots, types),
        _ => slots.value_type(field).is_fixed_array(),
    })
}
