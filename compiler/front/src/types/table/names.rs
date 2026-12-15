//! Lookups of module-level declarations by their simple name alone.

use super::{FuncSig, Ty, TypeTable};

impl TypeTable {
    /// The signatures of every module-level function with this simple name.
    pub fn functions_named<'t>(&'t self, name: &'t str) -> impl Iterator<Item = &'t FuncSig> + 't {
        self.functions.values().filter_map(move |fns| fns.get(name))
    }

    /// The declared types of every module-level `let` or `const` with this
    /// simple name.
    pub fn globals_named<'t>(&'t self, name: &'t str) -> impl Iterator<Item = &'t Ty> + 't {
        self.globals.values().filter_map(move |globals| globals.get(name))
    }
}
