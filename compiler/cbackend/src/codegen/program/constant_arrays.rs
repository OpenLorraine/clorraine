//! Constant array template spelling for eligible fixed-array values.

use std::collections::BTreeSet;

use clc_front::backend::ast::ScalarType;
use clc_front::backend::ir::{Value, ValueKind};
use clc_front::backend::profile::Profile;
use clc_front::backend::types::{scalar_bits, Ty, TyKind};

use super::super::ctree::ident::CIdent;
use super::super::types::declarator;
use super::super::Emitter;

use super::init_helpers::guard_free_constant;

impl<'a> Emitter<'a> {
    /// Emits the read-only data for an eligible constant scalar array and
    /// returns its C name.
    ///
    /// The shape is deliberately narrow: one fixed extent, a 2- or 4-byte
    /// scalar leaf, a complete explicit list of guard-free constant values,
    /// at least 16 elements and 64 bytes, and a non-volatile binding on a
    /// non-freestanding profile. A 1-byte leaf keeps the stores because the
    /// measured template costs more instructions than GCC's packed byte
    /// stores. The declaration is a block-scope `static const`, so the same
    /// helper serves a module initializer and a function-local table; the
    /// caller copies the bytes into the writable destination.
    ///
    /// `local_taken` names the C spellings of the current function's locals
    /// and parameters. A function-local template shares their scope, so its
    /// name must also avoid them; the module path passes an empty set because
    /// no user local is in scope in an init function.
    ///
    /// Every other shape returns `None` and keeps the existing store path.
    pub(in crate::codegen) fn emit_constant_array_template_data(
        &mut self,
        ty: &Ty,
        value: &Value,
        volatile: bool,
        local_taken: &BTreeSet<String>,
    ) -> Option<CIdent> {
        if volatile || matches!(self.profile, Profile::Freestanding) {
            return None;
        }
        let TyKind::Array { element, extents } = &ty.kind else {
            return None;
        };
        if extents.len() != 1 {
            return None;
        }
        let extent = extents[0]?;
        if extent < 16 {
            return None;
        }
        let element_ty = element.as_ref();
        let TyKind::Scalar(
            scalar @ (ScalarType::I16
            | ScalarType::I32
            | ScalarType::U16
            | ScalarType::U32
            | ScalarType::Usize
            | ScalarType::Isize),
        ) = element_ty.kind
        else {
            return None;
        };
        let element_size = scalar_bits(scalar) as usize / 8;
        let bytes = extent.checked_mul(element_size)?;
        if bytes < 64 {
            return None;
        }
        let ValueKind::ArrayLit {
            elements,
            fill: None,
        } = &value.kind
        else {
            return None;
        };
        if elements.len() != extent {
            return None;
        }
        if !elements.iter().all(|element| {
            guard_free_constant(element) && super::super::expr::constant_integer(element).is_some()
        }) {
            return None;
        }
        // A user `ffi` declaration is a literal C symbol, and a block-scope
        // template with the same spelling would shadow it inside a function.
        // Advance the counter until the reserved prefix is free.
        let mut name = format!("__cl_ctmpl_{}", self.init_templates);
        while self.is_taken_symbol(&name) || local_taken.contains(&name) {
            self.init_templates += 1;
            name = format!("__cl_ctmpl_{}", self.init_templates);
        }
        self.init_templates += 1;
        let array_ty = Ty::array(element.as_ref().clone(), vec![Some(extent)]);
        let declaration = declarator(&array_ty, &name, self.types);
        let values: Vec<String> = elements
            .iter()
            .map(|element| self.store_text(element, element_ty))
            .collect();
        self.push(&format!("    static const {declaration} = {{"));
        for row in values.chunks(8) {
            self.push(&format!("        {},", row.join(", ")));
        }
        self.push("    };");
        Some(CIdent::generated(&name, |_| false))
    }

}
