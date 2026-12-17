//! Loop-shape queries, loop exit states, and value materialization helpers.

use super::super::*;
use crate::ir::value_needs_guards;

impl<'a, 'd> FunctionChecker<'a, 'd> {
    /// True when a block already holds at least one statement.
    ///
    /// A loop header must be empty for a structured C loop: any statement there
    /// runs once per test, which the printed `while`/`for` header cannot carry.
    pub(super) fn block_has_statements(&self, block: BlockId) -> bool {
        !self.builder.function().blocks[block].statements.is_empty()
    }

    /// Makes a finished loop flat when its body made a flat loop.
    ///
    /// The emitter prints a flat loop's labelled blocks after the walk that
    /// reaches them, so inside a structured C loop they would land outside
    /// it and the outer loop would lose its body. A loop whose body made a
    /// flat loop since `before` therefore takes the flat form as well, and a
    /// flat loop counts toward every loop around it.
    pub(super) fn settle_loop_shape(&mut self, head: BlockId, before: usize) {
        if self.flat_loops > before {
            self.builder.set_branch_shape(head, BranchShape::Plain);
        }
        if self.builder.is_plain_branch(head) {
            self.flat_loops += 1;
        }
    }

    /// The block whose terminator is the loop's test, for the shape: the
    /// current block when the condition settled a conditional's run-time arm
    /// index on the arm's own path (`settles` is the count before the
    /// condition was lowered), and otherwise the loop head, whose shape a
    /// condition that branched on its own way has always taken.
    pub(super) fn loop_test(&self, head: BlockId, settles: usize) -> BlockId {
        if self.arm_settles > settles {
            self.builder.current()
        } else {
            head
        }
    }

    /// The shape of a loop whose test ends the block `test`: a condition
    /// that branched on its own way to the test spans several blocks, which
    /// a C loop header cannot hold, so the loop keeps the flat form.
    pub(super) fn loop_test_shape(
        &self,
        kind: LoopKind,
        body: BlockId,
        exit: BlockId,
        header: BlockId,
        test: BlockId,
        check_test_statements: bool,
    ) -> BranchShape {
        if test == header {
            self.loop_shape(kind, body, exit, header, check_test_statements)
        } else {
            BranchShape::Plain
        }
    }

    /// The structured shape of a loop, or `Plain` when C cannot print it.
    ///
    /// A loop whose condition needs a runtime guard is still structured: the
    /// emitter prints a `while (1)` header and moves the guard and the test
    /// into the body. Only a loop whose header block carries statements, which
    /// a C loop header cannot hold, keeps the flat label-and-`goto` form.
    pub(super) fn loop_shape(
        &self,
        kind: LoopKind,
        body: BlockId,
        exit: BlockId,
        header: BlockId,
        check_test_statements: bool,
    ) -> BranchShape {
        if self.block_has_statements(header) && !check_test_statements {
            BranchShape::Plain
        } else {
            BranchShape::Loop {
                kind,
                body,
                exit,
                step: None,
            }
        }
    }

    /// True when a materialized operand stores the value itself.
    ///
    /// The materialize's assignment copies the value into its temporary, so
    /// the temporary owns that value's storage: descending into it would give
    /// an owned call result a second temporary, and both owners would release
    /// the same storage. A conditional supplies the stored value from the arm
    /// it selects, so it is stored wholesale exactly when every arm is; a
    /// projection is not stored wholesale — only the selected part is — so
    /// its root still needs its own owner and the walk descends it.
    /// True when a three-clause `for` step can print in the C `for` header.
    ///
    /// The step is a comma-separated list of C expressions, so it can only
    /// carry plain assignments whose right-hand side needs no runtime guard. A
    /// step that fails this test keeps the flat label-and-`goto` loop, where
    /// its statements and guards print in their own block.
    pub(super) fn for_step_is_structured(&self, step_block: BlockId) -> bool {
        self.builder.function().blocks[step_block]
            .statements
            .iter()
            .all(|instr| match &instr.statement {
                Statement::Assign { target, value } => {
                    // An owning target needs the ordinary pre-drop, which is a
                    // statement and cannot live in the compact C `for`
                    // header. A target that may own after substitution takes
                    // the same safe path.
                    // A fixed array has no C assignment or value-return
                    // form: the ordinary store supplies the hidden
                    // destination argument or the element copy, which the
                    // compact header cannot carry.
                    !self.owns_drop(&target.ty)
                        && !self.maybe_owns(&target.ty)
                        && !target.ty.is_fixed_array()
                        && !self.literal_fields_need_stores(value)
                        && !value_needs_guards(value)
                        && !matches!(value.kind, ValueKind::ArrayLit { .. })
                }
                Statement::Adopt { .. } => false,
                Statement::Nop => true,
                _ => false,
            })
    }
}

/// Joins the loop-entry state with the state of every `break` edge.
pub(super) fn join_breaks(entry: FlowState, frame: &ExitFrame) -> FlowState {
    if frame.saw_break {
        FunctionChecker::merge(entry, frame.break_state.clone())
    } else {
        entry
    }
}

/// True when a loop condition is the literal `true`.
///
/// Such a loop can only leave through a `break` or a `return`, never through a
/// false condition, so its condition edge does not reach the code after it.
pub(super) fn condition_is_true(condition: &Expr) -> bool {
    matches!(condition.kind, ExprKind::Bool(true))
}

/// The state that reaches the code after a loop.
///
/// `condition_exit` is the state after the condition was evaluated at the head:
/// it is what reaches the code after the loop when the condition is false,
/// including any move the condition made. The exit joins that state with every
/// `break` edge. When the body always terminates and the condition is the
/// literal `true`, the loop cannot leave through its condition, so the only
/// reachable exits are the `break` edges; their join is used directly, because
/// the last body path is not the state of every break. `post` is unused in that
/// case and kept out so a break-only path cannot hide another break path's
/// moves or loans.
pub(super) fn loop_exit_state(
    condition_exit: FlowState,
    _post: FlowState,
    body_terminated: bool,
    condition_always_true: bool,
    frame: &ExitFrame,
) -> FlowState {
    if body_terminated && condition_always_true {
        if frame.saw_break {
            frame.break_state.clone()
        } else {
            condition_exit
        }
    } else {
        join_breaks(condition_exit, frame)
    }
}

