//! The declarations of slice views, structs and closures, in an order C accepts.
//!
//! Each of them is a C struct that can name the others. A by-value member and the
//! element of an array need the other type complete; a pointer and a parameter or
//! result of a function pointer need only its name. Every struct has a forward
//! typedef ahead of all of them, so its name is always there. A slice gets its
//! name from its own typedef, so that has to come first; where a slice and a
//! struct need each other, the slice gets a forward typedef as well.

use std::collections::{BTreeMap, HashMap};

use clc_ir::plan::CaptureKind;
use clc_ir::types::graph::Graph;
use clc_ir::types::Ty;

use super::super::ctree::expr::{CExpr, PrefixToken};
use super::super::ctree::ident::{CIdent, CTypeName, Helper};
use super::super::ctree::item::{CItem, CMember, Storage};
use super::super::ctree::stmt::CStmt;
use super::super::ctree::ty::{CDeclarator, CType, Need};
use super::super::render::runtime_call;
use super::super::types::{declared_type, environment_parameter, function_type, struct_name};
use super::super::{substitute_in, Emitter};
use super::prelude::{view_members, zero_view};
use super::struct_units::dependency_order;

/// One type the unit declares.
struct TypeDeclaration {
    /// The name the unit writes for the type.
    name: CTypeName,
    /// The members of its C struct.
    members: Vec<CMember>,
    /// What it stands for, which decides how it is written.
    form: Form,
}

/// The kinds of declared types.
enum Form {
    /// The view of a slice whose element has this type key.
    Slice(String),
    /// A struct of the program.
    Struct,
    /// The callable of a capturing lambda, with its environment struct.
    Closure { environment: CIdent, captures: Vec<CMember> },
}

impl TypeDeclaration {
    /// Calls `visit` for every type name the declaration spells.
    fn needs(&self, visit: &mut impl FnMut(&CTypeName, Need)) {
        let captures = match &self.form {
            Form::Closure { captures, .. } => captures.as_slice(),
            Form::Slice(_) | Form::Struct => &[],
        };
        for member in captures.iter().chain(&self.members) {
            member.needs(visit);
        }
    }

    fn is_slice(&self) -> bool {
        matches!(self.form, Form::Slice(_))
    }
}

/// The order to write `declarations` in, and for each whether it is a slice that
/// needs a forward typedef.
///
/// The order is the input order wherever that is valid. Every slice on a cycle is
/// split into a forward typedef and a definition, which leaves only the edges
/// that need it complete. Declarations that need each other complete have no
/// valid order; they keep the input order.
fn declaration_order(declarations: &[TypeDeclaration]) -> (Vec<usize>, Vec<bool>) {
    let index: HashMap<&str, usize> = declarations.iter().enumerate().map(|(at, declaration)| (declaration.name.as_str(), at)).collect();
    let graph = |split: &[bool]| {
        let mut graph = Graph::new(declarations.len());
        for (at, declaration) in declarations.iter().enumerate() {
            declaration.needs(&mut |name, need| {
                let Some(&other) = index.get(name.as_str()) else { return };
                // A name is there early for all but a slice in one piece.
                let named_first = !declarations[other].is_slice() || split[other];
                if other != at && !(need == Need::Name && named_first) {
                    graph.add_edge(at, other);
                }
            });
        }
        graph
    };
    let whole = graph(&vec![false; declarations.len()]);
    let mut split = vec![false; declarations.len()];
    for component in whole.components() {
        if whole.is_cyclic(&component) {
            for at in component {
                split[at] = declarations[at].is_slice();
            }
        }
    }
    let order = dependency_order(&if split.contains(&true) { graph(&split) } else { whole });
    (order, split)
}

impl Emitter<'_> {
    /// Writes the forward typedefs, then every slice view, struct and closure
    /// after the types it needs.
    ///
    /// The input order puts the slices whose element is no array of structs
    /// before the structs, and the other slices and the closures behind them.
    pub(in crate::codegen) fn emit_type_declarations(&mut self) {
        let (rows, plain): (Vec<_>, Vec<_>) =
            self.slice_element_types().into_iter().partition(|(_, element)| self.slice_row_needs_definition(element));
        let mut declarations: Vec<TypeDeclaration> = plain.iter().map(|(key, element)| self.slice_declaration(key, element)).collect();
        declarations.extend(self.struct_declarations());
        declarations.extend(rows.iter().map(|(key, element)| self.slice_declaration(key, element)));
        declarations.extend(self.closure_declarations());
        let (order, split) = declaration_order(&declarations);

        let structs = declarations.iter().filter(|declaration| matches!(declaration.form, Form::Struct));
        let slices = declarations.iter().zip(&split).filter(|(_, split)| **split).map(|(declaration, _)| declaration);
        // An instance that is only named is never defined.
        let named = self.declarations.initializer_struct_names.iter();
        let named = named.map(|instance| struct_name(&Ty::struct_with(instance.name.clone(), instance.args.clone())));
        let names = structs.map(|declaration| declaration.name.clone()).chain(named).chain(slices.map(|declaration| declaration.name.clone()));
        let forward: Vec<CItem> = names.map(|name| CItem::forward_typedef(CIdent::type_tag(&name))).collect();
        if !forward.is_empty() {
            self.items(forward);
            self.item(&CItem::blank());
        }

        let mut declarations: Vec<Option<TypeDeclaration>> = declarations.into_iter().map(Some).collect();
        let mut zero_slices = Vec::new();
        for (position, &at) in order.iter().enumerate() {
            let Some(TypeDeclaration { name, members, form }) = declarations[at].take() else { continue };
            let tag = CIdent::type_tag(&name);
            match form {
                Form::Slice(key) => {
                    self.item(&if split[at] { CItem::inline_structure(tag, members) } else { CItem::inline_typedef_structure(tag, members) });
                    zero_slices.push(zero_view(CIdent::helper(Helper::ZeroSlice(&key)), name));
                    // Slices in a row keep their helpers behind the last of them.
                    let next = order.get(position + 1).and_then(|&next| declarations[next].as_ref());
                    if !next.is_some_and(TypeDeclaration::is_slice) {
                        self.items(std::mem::take(&mut zero_slices));
                        self.item(&CItem::blank());
                    }
                }
                Form::Struct => self.items([CItem::structure(tag, members), zero_struct(&name), CItem::blank()]),
                Form::Closure { environment, captures } => {
                    self.items([CItem::structure(environment, captures), CItem::typedef_structure(tag, members), CItem::blank()]);
                }
            }
        }
    }

    /// The view of a slice over `element`, whose type key is `key`.
    ///
    /// The element pointer is mutable so a store through a writable view
    /// compiles. A read-only view is protected by the ownership checks, not by C
    /// `const`, because the same type is shared by both lend kinds. The pointer
    /// carries the row extents of a multi-extent element (`T (*ptr)[M]`), so an
    /// indexed access yields a whole row.
    fn slice_declaration(&self, key: &str, element: &Ty) -> TypeDeclaration {
        let pointer = CDeclarator::named(declared_type(&Ty::raw(element.clone()), self.types), CIdent::runtime("ptr"));
        TypeDeclaration { name: CTypeName::slice(key), members: view_members(pointer), form: Form::Slice(key.to_owned()) }
    }

    /// Every emitted struct, those a struct holds by value ahead of it.
    fn struct_declarations(&self) -> Vec<TypeDeclaration> {
        let declaration = |unit: &super::StructUnit| {
            let members = unit.fields.iter().map(|(name, ty, volatile)| {
                CMember::new(CDeclarator::named(declared_type(ty, self.types), CIdent::member(name)), *volatile)
            });
            TypeDeclaration { name: unit.name.clone(), members: members.collect(), form: Form::Struct }
        };
        self.struct_units().iter().map(declaration).collect()
    }

    /// The environment and two-word callable structs of every capturing lambda.
    ///
    /// The environment holds one field per recorded capture: the copied value
    /// for a `Copy` capture, or a pointer to the captured place for a borrow.
    /// The callable pairs the lifted function pointer with an environment
    /// pointer. A lambda in a generic body gets one pair per enclosing
    /// instance, named with the instance key, so the environment a creation
    /// site builds matches the specialized function it passes to.
    fn closure_declarations(&self) -> Vec<TypeDeclaration> {
        // One environment and callable struct per capturing site, or per
        // specialization when the site's enclosing instance changes the
        // capture or parameter types.
        let mut units: Vec<(usize, Option<(BTreeMap<String, Ty>, String)>)> = Vec::new();
        for emission in self.lifted_emissions() {
            if !emission.capturing {
                continue;
            }
            let key = emission.body.key().map(str::to_owned);
            units.push((emission.site, key.map(|key| (emission.body.substitution().clone(), key))));
        }
        let mut declarations = Vec::new();
        for (site, instance) in units {
            let Some(info) = self.closure(site) else {
                continue;
            };
            let subst = instance
                .as_ref()
                .map(|(subst, _)| subst.clone())
                .unwrap_or_default();
            let key = instance.as_ref().map(|(_, key)| key.as_str());
            let environment = CIdent::environment(site, key);
            let closure_name = CTypeName::closure(site, key);
            let captures = info
                .captures
                .iter()
                .map(|capture| {
                    let captured = substitute_in(&capture.ty, &subst);
                    let ty = match capture.mode {
                        CaptureKind::Copy => captured,
                        CaptureKind::ReadOnlyBorrow | CaptureKind::WriteBorrow => Ty::raw(captured),
                    };
                    CMember::new(CDeclarator::named(declared_type(&ty, self.types), CIdent::member(&capture.name)), false)
                })
                .collect();
            // The field's declarator shares the lifted function's signature
            // builder, so the environment prefix, a by-value fixed-array
            // return's hidden destination, and a nested func-typed return all
            // spell the same way on both sides.
            let params = info
                .params
                .iter()
                .map(|ty| CDeclarator::unnamed(declared_type(&substitute_in(ty, &subst), self.types)));
            let params = std::iter::once(environment_parameter(site, key)).chain(params).collect();
            let returns = substitute_in(&info.returns, &subst);
            let pointer = CType::attached_pointer(function_type(&returns, params, self.types));
            let function = CMember::new(CDeclarator::named(pointer, CIdent::runtime("fn")), false);
            let pointer = CType::attached_pointer(CType::name(CTypeName::tagged(&environment)));
            let captured = CMember::new(CDeclarator::named(pointer, CIdent::runtime("env")), false);
            declarations.push(TypeDeclaration {
                name: closure_name,
                members: vec![function, captured],
                form: Form::Closure { environment, captures },
            });
        }
        declarations
    }
}

/// The helper that returns the empty value of a struct.
///
/// The empty value is a zeroed temporary returned through a helper, exactly
/// like the view helpers: the C99-subset contract forbids the compound literal
/// an empty return would otherwise spell. The temporary is cleared with the
/// shim's `cl_zero` (a `memset`) rather than a `{0}` initializer, which the C
/// compiler would expand through every nested member: on a deep chain of
/// structs that expansion makes the build time grow with the cube of the depth.
fn zero_struct(name: &CTypeName) -> CItem {
    let helper = CIdent::helper(Helper::ZeroStruct(name.as_str()));
    let signature = CDeclarator::named(CType::function(CType::name(name.clone()), Vec::new()), helper);
    let value = || CExpr::name(CIdent::runtime("value"));
    let address = CExpr::prefix(PrefixToken::AddressOf, value());
    let body = vec![
        CStmt::declaration(4, CDeclarator::named(CType::name(name.clone()), CIdent::runtime("value")), None),
        CStmt::expression(4, runtime_call("cl_zero", vec![address])),
        CStmt::ret(4, Some(value())),
    ];
    CItem::function(Storage::StaticInline, signature, body)
}
