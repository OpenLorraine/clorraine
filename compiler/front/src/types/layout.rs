//! The target ABI's type layout: the sizes an array extent must match.
//!
//! A fixed array is emitted with the extent its type carries, so an extent
//! that came from `sizeof` must equal the size the target C compiler gives the
//! type. [`TypeTable::size_of`] models the declared widths without the
//! target's alignment padding and assumes 32-bit pointers; this module
//! measures the same shapes the way the emitted C lays them out, so the extent
//! position and the value position agree on every profile.
//!
//! A [`Measure`] carries both numbers for one type. This module measures one
//! type term given the measure of every struct the term holds by value; the
//! type table supplies those, from the sizes it records while it is built or
//! from a bottom-up pass over a generic instance, so no measure recurses
//! through a chain of struct declarations.

use crate::ast::ScalarType;
use crate::profile::Profile;

use super::table::{scalar_size, TypeTable};
use super::Ty;
use super::TyKind;

/// The layout facts of one target ABI.
///
/// The compiler emits C for two families of targets: the host C ABI (64-bit
/// pointers, natural alignment) and the m68k Amiga ABI (32-bit pointers,
/// scalar alignment capped at two bytes). The declared-width scalars and the
/// emitted `usize` — an `unsigned int` — are the same on both, so only the
/// pointer size and the alignment cap vary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbiLayout {
    /// The byte size of a pointer.
    pointer: usize,
    /// The largest alignment a scalar gets.
    scalar_align_cap: usize,
}

/// The sizes of one type: its declared width and its C layout under one ABI.
///
/// `packed` sums the declared widths without padding and counts every
/// pointer as four bytes; it is the size a value-position `sizeof` folds to.
/// `size` and `align` are the emitted C type's size and alignment, which an
/// extent position and `offsetof` use. Arithmetic saturates, so a type too
/// large for any target still has a size and can be reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Measure {
    /// The declared, unpadded width.
    pub(crate) packed: usize,
    /// The C size under the ABI.
    pub(crate) size: usize,
    /// The C alignment under the ABI.
    pub(crate) align: usize,
}

impl Default for AbiLayout {
    fn default() -> Self {
        Self::host()
    }
}

impl AbiLayout {
    /// The host C ABI: 64-bit pointers and natural alignment.
    pub const fn host() -> Self {
        Self {
            pointer: 8,
            scalar_align_cap: 8,
        }
    }

    /// The m68k Amiga ABI: 32-bit pointers, two-byte scalar alignment.
    pub const fn m68k() -> Self {
        Self {
            pointer: 4,
            scalar_align_cap: 2,
        }
    }

    /// The layout of one profile.
    ///
    /// The host profile targets the host C compiler; the two Amiga profiles
    /// share the m68k ABI.
    pub fn for_profile(profile: Profile) -> Self {
        match profile {
            Profile::Host => Self::host(),
            Profile::HostedAmiga | Profile::HostedAmiga13 | Profile::Freestanding => Self::m68k(),
        }
    }

    /// The byte size of a type, when the table models its shape.
    pub fn size_of(&self, table: &TypeTable, ty: &Ty) -> Option<usize> {
        table.measure(*self, ty).map(|measure| measure.size)
    }

    /// The byte alignment of a type, when the table models its shape.
    pub fn align_of(&self, table: &TypeTable, ty: &Ty) -> Option<usize> {
        table.measure(*self, ty).map(|measure| measure.align)
    }

    /// The byte offset of one struct field under this ABI.
    ///
    /// Each preceding field starts at its own alignment and advances by its
    /// padded size, so the result is the same offset the emitted C
    /// `offsetof` reports.
    pub fn offset_of(&self, table: &TypeTable, base: &Ty, field: &str) -> Option<usize> {
        let TyKind::Struct(name, args) = &base.kind else {
            return None;
        };
        let params = table.struct_type_params(name).unwrap_or(&[]);
        let mut offset = 0usize;
        for (field_name, field_ty) in table.struct_fields(name)? {
            let field_ty = super::substitute_instance(field_ty, params, args);
            let measure = table.measure(*self, &field_ty)?;
            offset = round_up(offset, measure.align);
            if field_name == field {
                return Some(offset);
            }
            offset = offset.saturating_add(measure.size);
        }
        None
    }

    /// The measure of one type term.
    ///
    /// `structs` supplies the measure of each struct type the term holds by
    /// value; the term itself is folded here, which recurses only as deep as
    /// the written or instantiated term.
    pub(crate) fn term(&self, ty: &Ty, structs: &mut dyn FnMut(&Ty) -> Option<Measure>, table: &TypeTable) -> Option<Measure> {
        match &ty.kind {
            TyKind::Void => Some(Measure {
                packed: 0,
                size: 0,
                align: 1,
            }),
            TyKind::Scalar(scalar) => {
                let size = scalar_size(*scalar)?;
                Some(Measure {
                    packed: size,
                    size,
                    align: size.min(self.scalar_align_cap).max(1),
                })
            }
            TyKind::Raw(_) | TyKind::Func(_) | TyKind::Handle(_) | TyKind::Box(_) => Some(self.pointer_measure(4)),
            // A `cstring` is the bare C string pointer; its declared width is
            // the view's pointer and length.
            TyKind::CString => Some(self.pointer_measure(8)),
            // The emitted `str` view is a pointer-and-length struct.
            TyKind::Str | TyKind::StaticStr => Some(self.view_measure()),
            // An enum's storage is its declared backing scalar.
            TyKind::Enum(name) => {
                let backing = table.enum_backing(name)?;
                if matches!(backing.kind, TyKind::Enum(_)) {
                    // A backing is stored only when it is an integer scalar;
                    // this guard keeps a hand-built table from looping.
                    return None;
                }
                self.term(backing, structs, table)
            }
            TyKind::Array { element, extents } => {
                // An omitted extent is a slice view: a pointer and a length,
                // whatever the element and later extents are.
                if extents.iter().any(Option::is_none) {
                    return Some(self.view_measure());
                }
                let element = self.term(element, structs, table)?;
                let count = extents
                    .iter()
                    .flatten()
                    .fold(1usize, |count, extent| count.saturating_mul(*extent));
                Some(Measure {
                    packed: element.packed.saturating_mul(count),
                    size: element.size.saturating_mul(count),
                    align: element.align,
                })
            }
            TyKind::Struct(..) => structs(ty),
            _ => None,
        }
    }

    /// The measure of a struct whose fields, already substituted, are laid
    /// out in declaration order.
    ///
    /// Each field starts at its own alignment, and the whole struct is padded
    /// to its largest field alignment, exactly as the emitted C struct is;
    /// the declared width sums the fields without padding.
    pub(crate) fn fields<'t>(
        &self,
        fields: impl IntoIterator<Item = &'t Ty>,
        structs: &mut dyn FnMut(&Ty) -> Option<Measure>,
        table: &TypeTable,
    ) -> Option<Measure> {
        let mut packed = 0usize;
        let mut offset = 0usize;
        let mut max_align = 1usize;
        for field in fields {
            let measure = self.term(field, structs, table)?;
            packed = packed.saturating_add(measure.packed);
            max_align = max_align.max(measure.align);
            offset = round_up(offset, measure.align).saturating_add(measure.size);
        }
        Some(Measure {
            packed,
            size: round_up(offset, max_align),
            align: max_align,
        })
    }

    /// The measure of a pointer-sized value whose declared width is
    /// `packed`.
    fn pointer_measure(&self, packed: usize) -> Measure {
        Measure {
            packed,
            size: self.pointer,
            align: self.pointer.min(self.scalar_align_cap).max(1),
        }
    }

    /// The measure of a view: a byte pointer and a `usize` length.
    fn view_measure(&self) -> Measure {
        let pointer_align = self.pointer.min(self.scalar_align_cap).max(1);
        let length_align = 4usize.min(self.scalar_align_cap).max(1);
        let align = pointer_align.max(length_align);
        let size = round_up(round_up(self.pointer, length_align).saturating_add(4), align);
        debug_assert_eq!(scalar_size(ScalarType::Usize), Some(4));
        Measure {
            packed: 8,
            size,
            align,
        }
    }
}

/// Rounds a byte offset up to an alignment, saturating at the top of the
/// range.
fn round_up(offset: usize, align: usize) -> usize {
    let align = align.max(1);
    let remainder = offset % align;
    if remainder == 0 {
        offset
    } else {
        offset.saturating_add(align - remainder)
    }
}
