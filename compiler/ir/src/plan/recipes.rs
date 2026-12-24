//! Release recipes: how a value of each concrete type is released.
//!
//! A recipe describes the work a release does and whether that work runs inline
//! or through one generated helper. It never decides whether a release happens:
//! the planned operations do that, site by site.

use crate::types::Ty;

/// The index of one recipe in the plan's list. Only the planner makes
/// one, so an id always names a recipe some operation, record or helper of
/// the plan names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecipeId(u32);

impl RecipeId {
    /// The id of the recipe at `index` of the plan's recipe list.
    pub(crate) fn new(index: u32) -> Self {
        Self(index)
    }

    /// The position of the recipe in the plan's recipe list.
    pub fn index(&self) -> u32 {
        self.0
    }
}

/// The function that releases a handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deleter {
    /// A runtime release the C runtime provides (`FreeString`).
    Builtin(String),
    /// A Clorraine function, named by its declaring module.
    Native {
        /// The declaring module.
        module: String,
        /// The simple declaration name.
        name: String,
    },
    /// An `ffi` function, named by its C symbol.
    Ffi {
        /// The C symbol.
        name: String,
    },
}

/// What one release does.
#[derive(Clone, Debug, PartialEq)]
pub enum RecipeKind {
    /// Release a handle through its deleter and empty it.
    Handle {
        /// The deleter.
        deleter: Deleter,
    },
    /// Release a box's pointee through the box helper, then free the block.
    Box {
        /// The boxed element's recipe, or `None` when the element needs no
        /// release.
        element: Option<RecipeId>,
    },
    /// Release each owned field of a struct, in declaration order.
    Struct {
        /// The struct type.
        ty: Ty,
        /// The fields with work, with their recipes.
        fields: Vec<(String, RecipeId)>,
    },
    /// Release every element of a fixed array, one extent per level.
    FixedArray {
        /// The array type.
        ty: Ty,
        /// The extents, outermost first.
        extents: Vec<usize>,
        /// The element's recipe.
        element: RecipeId,
    },
    /// Release a growable array's elements, then its buffer, and reset its
    /// count.
    Growable {
        /// The array type.
        ty: Ty,
        /// The element's recipe, or `None` when the elements need no release.
        element: Option<RecipeId>,
        /// The recipe of the buffer field (`data`) that holds the elements.
        buffer: RecipeId,
    },
}

/// The family of a generated release helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HelperFamily {
    /// A struct helper, called with the struct's address.
    Struct,
    /// A fixed-array helper, called with the array.
    Array,
}

/// A generated release helper: its family and its type key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub struct HelperKey {
    /// The family.
    pub family: HelperFamily,
    /// The type key the helper is named with.
    pub key: String,
}

/// How a value of one concrete type is released.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// The concrete type.
    pub ty: Ty,
    /// The work.
    pub kind: RecipeKind,
    /// The helper when the type is released through a generated helper.
    pub helper: Option<HelperKey>,
    /// True when the inline release has a C expression form; a growable array
    /// whose elements need a release has none.
    pub expression: bool,
}
