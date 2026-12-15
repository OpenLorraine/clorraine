//! The operand site of every value of a lowered graph.

use crate::ir::concrete::OperandSite;

/// The operand site of every value of one lowered graph, by address.
///
/// Every instance of a declaration shares its graph, so an emitter that
/// prints a value can find the site that decided it from the value alone.
#[derive(Clone, Debug, Default)]
pub struct SiteIndex {
    sites: std::collections::HashMap<usize, OperandSite>,
}

impl SiteIndex {
    /// Indexes every operand of `function`.
    pub fn of(function: &crate::ir::Function) -> Self {
        let mut sites = std::collections::HashMap::new();
        crate::ir::concrete::for_each_operand(function, |site, value| {
            sites.entry(value as *const crate::ir::Value as usize).or_insert_with(|| site.clone());
        });
        Self { sites }
    }

    /// The site of `value`, when it is an operand of the indexed graph.
    pub fn site(&self, value: &crate::ir::Value) -> Option<&OperandSite> {
        self.sites.get(&(value as *const crate::ir::Value as usize))
    }
}
