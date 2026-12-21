//! Module initialization order.
//!
//! The generated entry stub runs each module's `cl_init_*` function before the
//! user's `main`. A module must be initialized after every module it imports or
//! names in a global initializer, transitively; independent modules break ties
//! on the dotted module name compared byte-wise, so the order is deterministic.
//! Inside one module the globals follow the same read relation read from
//! [`clc_front::backend::init_graph`], with declaration order as the tie break. A dependency
//! cycle is rejected before codegen, but the walks stay total and fall back to
//! source order rather than looping.

use std::collections::BTreeSet;

use super::Emitter;

impl<'a> Emitter<'a> {
    /// The user modules in initialization order.
    ///
    /// A module is initialized after every module it imports or names in a
    /// global initializer, transitively; independent modules break ties on the
    /// dotted name compared byte-wise, so the order is deterministic.
    pub(super) fn init_order(&self) -> Vec<String> {
        let modules: Vec<String> = self.modules.modules().keys().cloned().collect();
        let prereqs = clc_front::backend::init_graph::module_dependencies(self.modules);

        let mut order: Vec<String> = Vec::new();
        let mut done: BTreeSet<String> = BTreeSet::new();
        while order.len() < modules.len() {
            let ready = modules
                .iter()
                .filter(|name| !done.contains(*name))
                .filter(|name| {
                    prereqs
                        .get(*name)
                        .is_none_or(|deps| deps.iter().all(|dep| done.contains(dep)))
                })
                .min()
                .cloned();
            match ready {
                Some(name) => {
                    done.insert(name.clone());
                    order.push(name);
                }
                None => {
                    // A dependency cycle is E11100 before codegen; keep the
                    // emitter total by appending the rest in name order.
                    for name in &modules {
                        if !done.contains(name) {
                            done.insert(name.clone());
                            order.push(name.clone());
                        }
                    }
                }
            }
        }
        order
    }

}
