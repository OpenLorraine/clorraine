//! Which calls get a copy of an array and which the array itself.
//!
//! An argument is evaluated before the later ones, so the lowering copies an
//! array that one of them may change. A function that hands out a view of its
//! parameter, or its address, has to get the array itself: the copy ends with the
//! statement. Only the called function's body says which of the two it is, so the
//! choice waits until every body is lowered.

use std::collections::BTreeMap;

use super::OwnershipOutput;
use crate::ir::array_params::arguments::{self, Needs};
use crate::ir::array_params::Program;
use crate::ir::concrete;
use crate::load::Loaded;
use crate::sema::SemaOutput;

/// Puts the array in the place of its copy where a call needs it.
///
/// The instances of a generic function share their body. One that needs the array
/// decides for all of them.
pub(super) fn settle(loaded: &Loaded, sema: &SemaOutput, output: &mut OwnershipOutput) {
    let open: Vec<bool> = output.functions.iter().map(|function| !arguments::copied(function).is_empty()).collect();
    if !open.contains(&true) {
        return;
    }
    let mut needs: BTreeMap<(usize, u32), Needs> = BTreeMap::new();
    {
        let Ok(bodies) = concrete::prepare(loaded, sema, output) else {
            return;
        };
        let context = concrete::Context { types: &sema.table, lifted: output.monomorphization.lifted_specializations(), loaded: Some(loaded) };
        let program = Program::new(&context, &output.functions, &bodies, &sema.closures, &output.deleter_identities).undecided();
        for (at, body) in bodies.bodies().iter().enumerate().filter(|(_, body)| open[body.function()]) {
            for (temp, need) in arguments::needs(&program, at) {
                let known = needs.entry((body.function(), temp)).or_insert(need);
                *known = need.max(*known);
            }
        }
    }
    let mut arrays: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for ((function, temp), need) in needs {
        if need != Needs::Values {
            arrays.entry(function).or_default().push(temp);
        }
    }
    for (function, temps) in arrays {
        arguments::pass_arrays(&mut output.functions[function], &temps);
    }
}
