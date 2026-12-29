//! Which fixed-array parameters a body copies when it is entered.
//!
//! A lend of a duplicable value binds a copy. C passes an array as the address
//! of the caller's storage, so a body that changes such a parameter, or that
//! changes other memory while it can still read the parameter, works on a copy
//! of its own. Every other body reads the caller's storage: no program can tell
//! the difference. The body alone decides, whoever calls it.

use std::collections::BTreeSet;

use super::{BodyPlan, ParameterForm};
use crate::ir::array_params::effects::Effects;
use crate::ir::array_params::{named_parameters, Program};

/// Records in each plan the parameters that its body copies.
pub(super) fn plan(program: &Program<'_, '_>, plans: &mut [BodyPlan]) {
    let copied: Vec<(usize, BTreeSet<usize>)> = {
        let by_pointer = |at: usize, position: usize| plans[at].parameter_forms().get(position) == Some(&ParameterForm::ByPointer);
        let mut effects = Effects::new(program, &by_pointer);
        let mut copied = Vec::new();
        for at in 0..program.bodies.bodies().len() {
            let arrays = program.arrays(at);
            if arrays.is_empty() {
                continue;
            }
            let used = program.of(at);
            let graph = program.graph(at);
            let named = named_parameters(graph);
            let copies = |position: &usize| {
                let name = &graph.params[*position].name;
                // A view or an address that leaves a body which does not change
                // the parameter names the caller's storage.
                let handed_out = used.lets_out(name) || used.exposes(name);
                !used.lets_out(name) && used.changes(name) || (!handed_out && named.contains(name) && effects.write(at))
            };
            let found: BTreeSet<usize> = arrays.into_iter().filter(copies).collect();
            if !found.is_empty() {
                copied.push((at, found));
            }
        }
        copied
    };
    for (at, found) in copied {
        plans[at].set_copied_parameters(found);
    }
}
