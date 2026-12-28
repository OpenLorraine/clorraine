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

    /// The types that the `raw` pointers of the modules point at.
    pub(crate) fn module_pointers(&self) -> impl Iterator<Item = &Ty> {
        self.globals.values().flat_map(|globals| globals.values()).filter_map(|ty| match &ty.kind {
            super::TyKind::Raw(inner) => Some(&**inner),
            _ => None,
        })
    }

    /// True when some module-level binding can hold a `raw` pointer, through
    /// which any function may reach storage whose address was taken.
    pub fn a_module_holds_pointers(&self) -> bool {
        self.globals.iter().any(|(module, globals)| {
            globals.iter().any(|(name, ty)| {
                self.can_hold_pointer(ty) && !self.fixed_addresses.contains(&(module.clone(), name.clone()))
            })
        })
    }
}
