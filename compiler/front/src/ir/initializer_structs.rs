//! The generic structs that only module initializers name.
//!
//! The instantiation set holds the instances the checked bodies and signatures
//! use. A constant or an initializer can measure one more (`sizeof(W<u8>)`) or
//! cast to a pointer to it, and the C it is written in names that struct. The
//! instances found here are recorded beside the set and not in it, so no
//! diagnostic depends on them.

use std::collections::HashSet;

use super::concrete::for_each_operand;
use super::decls::{Declarations, StructInstance};
use super::{Function, ValueKind};
use crate::own::OwnershipOutput;
use crate::types::{contains_param, instance_over_cap, substitute_instance, view_element, Ty, TyKind, MAX_INSTANCES};

/// Records the instances the initializer bodies name outside the instantiation
/// set: those whose definition C needs, in the order they are found, and those
/// it needs only the name of.
pub(super) fn collect(declarations: &mut Declarations, ownership: &OwnershipOutput) {
    let known: HashSet<&StructInstance> = ownership.monomorphization.struct_instances().iter().collect();
    let mut found = Found::default();
    for function in ownership.initializer_functions.values() {
        for ty in spelled_types(function) {
            found.add(declarations, &known, ty);
        }
    }
    found.named.retain(|instance| !found.in_defined.contains(instance));
    declarations.initializer_structs = found.defined;
    declarations.initializer_struct_names = found.named;
}

/// The types the C of `function` spells: those of its locals and temporaries,
/// the ones it measures, and the targets of its casts.
fn spelled_types(function: &Function) -> Vec<&Ty> {
    let mut types: Vec<&Ty> = function.locals.iter().map(|local| &local.ty).chain(&function.temps).collect();
    for_each_operand(function, |_, value| match &value.kind {
        ValueKind::SizeOf(ty) | ValueKind::OffsetOf { ty, .. } => types.push(ty),
        ValueKind::Cast { .. } => types.push(&value.ty),
        _ => {}
    });
    types
}

/// The instances found so far, each list in the order of discovery.
#[derive(Default)]
struct Found {
    defined: Vec<StructInstance>,
    named: Vec<StructInstance>,
    /// The instances of each list, for the question whether one is in it.
    in_defined: HashSet<StructInstance>,
    in_named: HashSet<StructInstance>,
    /// The types already walked, with or without a result.
    walked: HashSet<Ty>,
}

impl Found {
    /// Adds what the declaration of an object of type `ty` needs.
    ///
    /// The walk follows only what has to be complete, but that can grow without
    /// end in accepted source (a field that takes a fixed array of a larger
    /// instance). A walk that passes an instantiation bound adds nothing.
    fn add(&mut self, declarations: &Declarations, known: &HashSet<&StructInstance>, ty: &Ty) {
        if !self.walked.insert(ty.clone()) {
            return;
        }
        let (defined, named) = (self.defined.len(), self.named.len());
        let mut open = Vec::new();
        needs(ty, true, &mut open);
        while let Some((instance, complete)) = open.pop() {
            let Some(decl) = declarations.structs.get(&instance.name) else { continue };
            if known.contains(&instance) || self.in_defined.contains(&instance) {
                continue;
            }
            if !complete {
                if self.in_named.insert(instance.clone()) {
                    self.named.push(instance);
                }
                continue;
            }
            if self.defined.len() - defined >= MAX_INSTANCES || instance_over_cap(&instance.args).is_some() {
                for instance in self.defined.drain(defined..) {
                    self.in_defined.remove(&instance);
                }
                for instance in self.named.drain(named..) {
                    self.in_named.remove(&instance);
                }
                return;
            }
            for field in &decl.fields {
                needs(&substitute_instance(&field.ty, &decl.type_params, &instance.args), true, &mut open);
            }
            self.in_defined.insert(instance.clone());
            self.defined.push(instance);
        }
    }
}

/// Lists the generic instances a declaration of type `ty` names, each with
/// whether C needs it complete: an object does, and the element of a fixed array
/// wherever the array is written; a pointer, a slice and a function type need
/// only the name.
fn needs(ty: &Ty, complete: bool, found: &mut Vec<(StructInstance, bool)>) {
    match &ty.kind {
        TyKind::Struct(name, args) if !args.is_empty() && !contains_param(ty) => {
            found.push((StructInstance { name: name.clone(), args: args.clone() }, complete));
        }
        TyKind::Array { element, .. } if ty.is_fixed_array() => needs(element, true, found),
        TyKind::Array { .. } => needs(&view_element(ty), false, found),
        TyKind::Raw(inner) => needs(inner, false, found),
        TyKind::Func(signature) => {
            for param in &signature.params {
                needs(&param.ty, false, found);
            }
            needs(&signature.returns, false, found);
        }
        _ => {}
    }
}
