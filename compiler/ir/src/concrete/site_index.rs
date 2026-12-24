//! The operand site of every value and statement of a lowered graph.

use crate::concrete::{OperandSite, Position};

/// The operand site of every value and statement of one lowered graph, by
/// address.
///
/// Every instance of a declaration shares its graph, so an emitter that
/// prints a value or a statement can find the site that decided it from the
/// value or statement alone.
#[derive(Clone, Debug, Default)]
pub struct SiteIndex {
    sites: std::collections::HashMap<usize, OperandSite>,
    statements: std::collections::HashMap<usize, OperandSite>,
}

impl SiteIndex {
    /// Indexes every operand and statement of `function`.
    pub fn of(function: &crate::graph::Function) -> Self {
        let mut sites = std::collections::HashMap::new();
        crate::concrete::for_each_operand(function, |site, value| {
            sites.entry(value as *const crate::graph::Value as usize).or_insert_with(|| site.clone());
        });
        let mut statements = std::collections::HashMap::new();
        for (block, instructions) in function.blocks.iter().enumerate() {
            for (index, instr) in instructions.statements.iter().enumerate() {
                statements.insert(
                    &instr.statement as *const crate::graph::Statement as usize,
                    OperandSite {
                        block,
                        position: Position::Statement(index),
                        path: Vec::new(),
                    },
                );
            }
        }
        Self { sites, statements }
    }

    /// The site of `value`, when it is an operand of the indexed graph.
    pub fn site(&self, value: &crate::graph::Value) -> Option<&OperandSite> {
        self.sites.get(&(value as *const crate::graph::Value as usize))
    }

    /// The site of `statement` itself (its empty operand path), when it is a
    /// statement of the indexed graph.
    pub fn statement(&self, statement: &crate::graph::Statement) -> Option<&OperandSite> {
        self.statements.get(&(statement as *const crate::graph::Statement as usize))
    }
}
