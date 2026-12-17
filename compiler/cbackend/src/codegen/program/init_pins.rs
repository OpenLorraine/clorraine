//! Initializer pinning, updates and fixed literal materialization.


use clc_front::backend::ast::UnaryOp;
use clc_front::backend::ir::{
    Place, PlaceBase, Value, ValueKind,
};
use clc_front::backend::own::{pin_positions, OperandClass};

use super::super::types::declarator;
use super::super::Emitter;

use super::init_helpers::{init_fill_binds, init_operand_is_pure, init_operand_pinned, rebuilt, value_address};

impl<'a> Emitter<'a> {
    /// Stores an impure operand once into an init local.
    pub(super) fn store_impure_init_operand(&mut self, value: &Value, guard: Option<&str>) -> Value {
        if init_operand_is_pure(value) {
            return value.clone();
        }
        let zero = self.empty_state(&value.ty);
        let (_, local) = self.materialize_init_local(value, guard, &zero);
        local
    }

    /// The order classes of a construct's operands, before the walk prepares
    /// them.
    ///
    /// Every statement a later operand's walk emits runs ahead of the
    /// construct itself, so a later operand is judged by its whole value.
    pub(super) fn init_operand_classes(&self, operands: &[&Value]) -> Vec<OperandClass> {
        operands
            .iter()
            .map(|operand| self.classify_value(operand))
            .collect()
    }

    /// True when the walk could store an operand the order rule pins.
    ///
    /// A fixed-array value has no C assignment form, and its storage does not
    /// move; a value of unknown type has no declarator. An owned operand the
    /// initializer would take over stays in place where its plan leaves it
    /// unpinned: a copy could not take over everything it holds. A lazily
    /// evaluated position asks before anything is emitted; the pin itself is
    /// the plan's.
    pub(super) fn init_pin_applies(&self, value: &Value) -> bool {
        let ty = self.substitute(&value.ty);
        let unregistered = self.init_retain_owners || self.init_skip_owner_binding;
        !ty.is_fixed_array()
            && !ty.is_unknown()
            && (unregistered || !self.init_plan.is_some_and(|plan| plan.unpinned().contains(&value.occurrence)))
    }

    /// Empties the storage an owning value's stored copy took over.
    ///
    /// The copy is the registered owner, so each init local or field of one
    /// that the value read is emptied right after the store, on the same
    /// path; a conditional empties only its chosen arm's sources. A consumer
    /// that later moves the copy then empties the only owner, and one that
    /// lends it leaves the copy's single release.
    pub(super) fn emit_init_pin_moves(&mut self, value: &Value, guard: Option<&str>) {
        if !self.init_moves_sources(value) {
            return;
        }
        if let ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } = &value.kind
        {
            let condition = self.value(condition);
            let (then_guard, else_guard) = match guard {
                Some(enclosing) => (
                    format!("{enclosing} && ({condition})"),
                    format!("{enclosing} && !({condition})"),
                ),
                None => (format!("({condition})"), format!("!({condition})")),
            };
            self.emit_init_pin_moves(then_value, Some(&then_guard));
            self.emit_init_pin_moves(else_value, Some(&else_guard));
            return;
        }
        let ty = self.substitute(&value.ty);
        match guard {
            Some(enclosing) => {
                self.push(&format!("    if ({enclosing}) {{"));
                self.emit_arm_source_moves(value, &ty);
                self.push("    }");
            }
            None => self.emit_arm_source_moves(value, &ty),
        }
    }

    /// Stores a walked operand the order rule pins, at its own position.
    ///
    /// The operand is judged by what its walk left inline: a part the walk
    /// already stored ran at its own position. `later` holds the classes of
    /// the construct's later operands. A pinned operand stores into a fresh
    /// init local; under a branch guard the store runs only on the guarded
    /// path, and an operand the walk cannot store keeps its form.
    pub(super) fn pin_init_operand(
        &mut self,
        value: Value,
        later: &[OperandClass],
        guard: Option<&str>,
    ) -> Value {
        if !init_operand_pinned(self.classify_value(&value), later) {
            return value;
        }
        let Some(pin) = self.init_pin(&value) else {
            return self.pin_init_reads(value, guard);
        };
        let zero = self.empty_state(&value.ty);
        let (_, local) = self.materialize_init_local(&value, guard, &zero);
        // A copy that holds an owned slot of the plan is its value's owner,
        // so the storage the value read moves into the copy and has one
        // owner, whatever later consumes the copy.
        if pin.slot.is_some() {
            self.emit_init_pin_moves(&value, guard);
        }
        local
    }

    /// Stores each run-time index the plan pins in the field and element
    /// chain of an owned operand left in place, or of the arms of a
    /// conditional it is, as a function body stores the index of an element
    /// it reads.
    pub(super) fn pin_init_reads(&mut self, value: Value, guard: Option<&str>) -> Value {
        match &value.kind {
            ValueKind::Member { base, name } => {
                let base = Box::new(self.pin_init_reads((**base).clone(), guard));
                rebuilt(&value, ValueKind::Member { base, name: name.clone() })
            }
            ValueKind::Index { base, index } => {
                let base = Box::new(self.pin_init_reads((**base).clone(), guard));
                let index = if self.init_pin(index).is_some() {
                    let zero = self.empty_state(&index.ty);
                    Box::new(self.materialize_init_local(index, guard, &zero).1)
                } else {
                    index.clone()
                };
                rebuilt(&value, ValueKind::Index { base, index })
            }
            // An arm's index is stored on the arm's own path, so its checks
            // run only where the source evaluates it.
            ValueKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                let condition_c = self.value(condition);
                let (then_guard, else_guard) = match guard {
                    Some(enclosing) => (format!("{enclosing} && ({condition_c})"), format!("{enclosing} && !({condition_c})")),
                    None => (format!("({condition_c})"), format!("!({condition_c})")),
                };
                let then_value = Box::new(self.pin_init_reads((**then_value).clone(), Some(&then_guard)));
                let else_value = Box::new(self.pin_init_reads((**else_value).clone(), Some(&else_guard)));
                rebuilt(&value, ValueKind::Conditional { condition: condition.clone(), then_value, else_value })
            }
            _ => value,
        }
    }

    /// True when the walk would pin some operand of a construct.
    ///
    /// A lazily evaluated position asks before anything is emitted, so its
    /// guard is structured whenever a pin would have to run under it.
    pub(super) fn init_operands_need_pins(&self, operands: &[&Value]) -> bool {
        let classes = self.init_operand_classes(operands);
        pin_positions(&classes)
            .into_iter()
            .zip(operands)
            .any(|(pinned, operand)| pinned && self.init_pin_applies(operand))
    }

    /// True when a struct literal stays one C compound literal after the walk.
    ///
    /// The walk binds a nested literal that needs statements into an init
    /// local of its own, so only the reasons that survive the walk count: a
    /// source order that differs from the declaration order, a fixed-array
    /// field, and an owned field that is a conditional or moves a raw pointee.
    pub(super) fn init_literal_stays_compound(&self, name: &str, fields: &[(String, Value)]) -> bool {
        if self.struct_literal_order_differs(name, fields) {
            return false;
        }
        !fields.iter().any(|(_, field)| {
            let field_ty = self.substitute(&field.ty);
            field_ty.is_fixed_array()
                || (self.init_carries_owner(field)
                    && (matches!(field.kind, ValueKind::Conditional { .. })
                        || super::super::function::value_moves_pointee(field)))
        })
    }

    /// Stores a value-position integer update into a fresh init local.
    ///
    /// The update fill reads and writes the place once and computes the
    /// successor in the unsigned type of the same width, so an update at the
    /// limit wraps instead of overflowing a signed C type. Under a branch
    /// guard the fill runs only on the guarded path, after the place's own
    /// guards; on the eager path the walk already emitted them.
    pub(super) fn store_init_update(&mut self, value: &Value, guard: Option<&str>) -> Value {
        let Some(update) = self.integer_update(value) else {
            return value.clone();
        };
        // The fill reads and writes the place, so a pointer an effect yields
        // is evaluated once, at the update's position, before the fill.
        let place = self.pin_init_update_place(update.place, guard);
        let update = super::super::updates::IntegerUpdate {
            place: &place,
            ..update
        };
        let ty = update.ty.clone();
        let name = self.next_init_local();
        let zero = self.empty_state(&ty);
        let fills = self.update_fill_statements(&name, &update);
        self.push(&format!(
            "    {} = {zero};",
            declarator(&ty, &name, self.types)
        ));
        match guard {
            Some(enclosing) => {
                self.push(&format!("    if ({enclosing}) {{"));
                self.emit_guards(update.place);
                for fill in fills {
                    self.push(&format!("        {fill}"));
                }
                self.push("    }");
            }
            None => {
                for fill in fills {
                    self.push(&format!("    {fill}"));
                }
            }
        }
        Value::new(
            ty.clone(),
            ValueKind::Place(Place {
                base: PlaceBase::Local(name),
                projections: Vec::new(),
                ty,
            }),
        )
    }

    /// Stores the parts of an updated place that the update fill would
    /// otherwise evaluate twice.
    ///
    /// The fill spells the place once as a read and once as a write target,
    /// so a dereferenced pointer that an effect yields (`(*p())++`) stores into
    /// an init local first. The walk already stored an impure index or view
    /// base, so the rest of the place keeps its spelling.
    pub(super) fn pin_init_update_place(&mut self, place: &Value, guard: Option<&str>) -> Value {
        match &place.kind {
            ValueKind::Unary {
                op: UnaryOp::Deref,
                operand,
            } => {
                let operand = self.pin_init_update_place(operand, guard);
                let operand = if init_operand_is_pure(&operand) && self.classify_value(&operand) != OperandClass::Effect {
                    operand
                } else {
                    let zero = self.empty_state(&operand.ty);
                    let (_, local) = self.materialize_init_local(&operand, guard, &zero);
                    local
                };
                Value::new(
                    place.ty.clone(),
                    ValueKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                )
            }
            ValueKind::Member { base, name } => Value::new(
                place.ty.clone(),
                ValueKind::Member {
                    base: Box::new(self.pin_init_update_place(base, guard)),
                    name: name.clone(),
                },
            ),
            ValueKind::Index { base, index } => Value::new(
                place.ty.clone(),
                ValueKind::Index {
                    base: Box::new(self.pin_init_update_place(base, guard)),
                    index: index.clone(),
                },
            ),
            _ => place.clone(),
        }
    }

    /// True when a value is a fixed-array literal.
    pub(super) fn is_fixed_literal(&self, value: &Value) -> bool {
        matches!(value.kind, ValueKind::ArrayLit { .. }) && self.substitute(&value.ty).is_fixed_array()
    }

    /// The elements of a fixed-array literal in source order, with each
    /// nested row literal's elements in its place.
    ///
    /// A nested row is stored element by element with the rest of the
    /// literal, so its elements order against the outer ones directly.
    pub(super) fn fixed_literal_leaves<'v>(&self, value: &'v Value, leaves: &mut Vec<&'v Value>) {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return;
        };
        for part in elements.iter().chain(fill.as_deref()) {
            if self.is_fixed_literal(part) {
                self.fixed_literal_leaves(part, leaves);
            } else {
                leaves.push(part);
            }
        }
    }

    /// For each element of a fixed-array literal, the classes of the later
    /// elements that emit statements before any element is stored.
    ///
    /// The walk's own statements (a binding, a stored operand, a pin, and,
    /// in an eager position, a runtime check) run where the element is
    /// walked; in a module array fill the fill also binds each call and
    /// conditional element ahead of the element stores. Either runs before
    /// an earlier element's inline read or effect. The order rule only asks
    /// whether some later class is not stable and whether some is an effect,
    /// so each list is that summary — a read for the first, an effect for
    /// the second — which keeps a long table linear.
    pub(super) fn fixed_literal_binders(
        &self,
        leaves: &[&Value],
        fill_row: bool,
        eager: bool,
    ) -> Vec<Vec<OperandClass>> {
        let mut binders = vec![Vec::new(); leaves.len()];
        let (mut later_unstable, mut later_effect) = (false, false);
        for position in (0..leaves.len()).rev() {
            if later_unstable {
                binders[position].push(OperandClass::Read);
            }
            if later_effect {
                binders[position].push(OperandClass::Effect);
            }
            let leaf = leaves[position];
            if self.init_value_needs_materialization(leaf)
                || (fill_row && init_fill_binds(leaf))
                || (eager && self.init_value_emits_check(leaf))
            {
                let class = self.classify_value(leaf);
                later_unstable |= class != OperandClass::Stable;
                later_effect |= class == OperandClass::Effect;
            }
        }
        binders
    }

    /// Walks a fixed-array literal whose elements are stored one by one.
    ///
    /// An element that a later element's statements could observe or change
    /// is stored at its own position first, by the same order rule as every
    /// other construct. In a module array fill each element is also prepared
    /// where it stands, so the fill's bindings keep the elements' order
    /// instead of running before every element the walk stores.
    pub(super) fn materialize_init_fixed_literal(&mut self, value: &Value, guard: Option<&str>) -> Value {
        let fill_row = self.init_fill_rows.contains(&value_address(value));
        let mut leaves = Vec::new();
        self.fixed_literal_leaves(value, &mut leaves);
        let binders = self.fixed_literal_binders(&leaves, fill_row, guard.is_none());
        let mut position = 0;
        self.walk_fixed_literal_row(value, guard, fill_row, &binders, &mut position)
    }

    /// Walks one row of a fixed-array literal; `position` counts the elements
    /// walked so far across the whole literal.
    pub(super) fn walk_fixed_literal_row(
        &mut self,
        value: &Value,
        guard: Option<&str>,
        fill_row: bool,
        binders: &[Vec<OperandClass>],
        position: &mut usize,
    ) -> Value {
        let ValueKind::ArrayLit { elements, fill } = &value.kind else {
            return self.materialize_init_value(value, guard);
        };
        let mut walked_elements = Vec::with_capacity(elements.len());
        for element in elements {
            walked_elements.push(self.walk_fixed_literal_part(element, guard, fill_row, binders, position));
        }
        let fill = fill
            .as_deref()
            .map(|fill| Box::new(self.walk_fixed_literal_part(fill, guard, fill_row, binders, position)));
        rebuilt(
            value,
            ValueKind::ArrayLit {
                elements: walked_elements,
                fill,
            },
        )
    }

    /// Walks one element or nested row of a fixed-array literal.
    pub(super) fn walk_fixed_literal_part(
        &mut self,
        part: &Value,
        guard: Option<&str>,
        fill_row: bool,
        binders: &[Vec<OperandClass>],
        position: &mut usize,
    ) -> Value {
        if self.is_fixed_literal(part) {
            return self.walk_fixed_literal_row(part, guard, fill_row, binders, position);
        }
        let walked = self.materialize_init_value(part, guard);
        let walked = if fill_row {
            self.prepare_walked_fill_value(&walked, guard)
        } else {
            walked
        };
        let later = binders.get(*position).map(Vec::as_slice).unwrap_or(&[]);
        *position += 1;
        self.pin_init_operand(walked, later, guard)
    }

    /// True when the walk would store some element of a fixed-array literal
    /// in a module array fill ahead of a later element's binding.
    ///
    /// Outside a fill every later statement is the walk's own, which the
    /// elements' own answers already report.
    pub(super) fn fixed_literal_needs_pins(&self, value: &Value) -> bool {
        if !self.is_fixed_literal(value) || !self.init_fill_rows.contains(&value_address(value)) {
            return false;
        }
        let mut leaves = Vec::new();
        self.fixed_literal_leaves(value, &mut leaves);
        // The answer structures a lazily evaluated position, whose walk runs
        // under a guard and embeds its checks.
        let binders = self.fixed_literal_binders(&leaves, true, false);
        leaves.iter().zip(&binders).any(|(leaf, later)| {
            init_operand_pinned(self.classify_value(leaf), later) && self.init_pin_applies(leaf)
        })
    }

}
