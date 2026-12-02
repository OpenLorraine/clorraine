//! Facts about struct declarations, computed once per program.
//!
//! The compiler asks many questions of a type that depend on every struct it
//! reaches: how large it is, whether it holds an owner, whether it contains
//! itself. Walking the type at every question costs time in proportion to
//! the paths through it, and a cutoff on the walk's depth gives a wrong
//! answer past it. A fact is instead computed once per declaration, over the
//! whole declaration graph, by a pass that uses heap memory rather than
//! compiler stack; a concrete type is then answered from its declarations'
//! facts.
//!
//! The first fact is by-value containment ([`ByValue`]): which struct
//! declarations and which type parameters a declaration stores inline. Sizes
//! are computed in its dependency order, and a struct that contains itself by
//! value is found from it ([`cycles`]).
//!
//! The reachability facts ([`defs::FactId`]) are answered by one engine: a
//! summary per declaration and fact, computed by a worklist
//! ([`summary::TypeFacts`]), and a fold over a concrete type's term. A
//! diagnostic that names what was reached finds it at report time
//! ([`witness`]).

use std::collections::HashMap;

use super::{Ty, TyKind};

pub(crate) mod cycles;
pub(crate) mod defs;
pub(crate) mod graph;
#[cfg(test)]
pub(crate) mod reference;
pub(crate) mod summary;
#[cfg(test)]
mod engine_tests;
// No diagnostic names a node a fact reached yet; the witness search is
// exercised by its tests until one does.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) mod witness;

use graph::Worklist;

/// Which type parameters each struct declaration holds by value.
///
/// A declaration holds a parameter by value when one of its fields stores the
/// parameter inline: directly (`v: T`), in a fixed array (`xs: T[4]`), or as
/// an argument that another generic struct holds by value (`w: W<T>` with
/// `struct W<T> { v: T; }`). A `raw` pointer, a `Box`, a handle, a function
/// pointer, a view, and a slice store nothing inline, so a parameter reached
/// only through one of them is not held. The growable `Array<T>` keeps its
/// elements behind a pointer, so `Array<T>` holds no `T` by the same rule.
///
/// The fact is the least fixpoint of those rules over every declaration. It
/// is computed by a worklist: each "declaration D holds its parameter i"
/// entry rises at most once, and only the fields that read it are looked at
/// again, so the cost is linear in the declarations and their parameters
/// whatever the recursion between them, and no answer is visible before the
/// fixpoint is complete.
///
/// # Example
///
/// ```text
/// struct W<T> { v: T; }          W holds T
/// struct P<T> { p: raw T; }      P holds nothing
/// struct Q<T> { w: W<T[2]>; }    Q holds T (through W and the fixed array)
/// ```
#[derive(Debug, Default)]
pub(crate) struct ByValue {
    /// Each declaration's number, by name.
    index: HashMap<String, usize>,
    /// Each declaration's name, by number.
    names: Vec<String>,
    /// The number of the first entry of each declaration: entry
    /// `offsets[d] + i` says whether declaration `d` holds its parameter `i`.
    offsets: Vec<usize>,
    /// Each declaration's parameter count.
    arity: Vec<usize>,
    /// The value of every entry.
    held: Vec<bool>,
}

/// One struct declaration as the by-value fact reads it.
pub(crate) struct DeclFields<'a> {
    /// The declared name.
    pub(crate) name: &'a str,
    /// The written names of the declaration's type parameters, in order.
    pub(crate) params: &'a [String],
    /// The resolved field types, written in terms of the parameters.
    pub(crate) fields: Vec<&'a Ty>,
}

impl ByValue {
    /// Computes the fact for a set of declarations.
    ///
    /// A fixed-array extent only has to be present, not known, so the fact
    /// can be computed before any extent is folded.
    pub(crate) fn compute(decls: &[DeclFields<'_>]) -> Self {
        let mut fact = ByValue::default();
        for (number, decl) in decls.iter().enumerate() {
            fact.index.insert(decl.name.to_owned(), number);
            fact.names.push(decl.name.to_owned());
            fact.offsets.push(fact.held.len());
            fact.arity.push(decl.params.len());
            fact.held.resize(fact.held.len() + decl.params.len(), false);
        }
        // Every entry a field's answer depends on lists that field, so a
        // risen entry re-evaluates only the fields that read it.
        let mut readers: Vec<Vec<(usize, usize)>> = vec![Vec::new(); fact.held.len()];
        for (number, decl) in decls.iter().enumerate() {
            for (field, ty) in decl.fields.iter().enumerate() {
                let mut read = Vec::new();
                fact.entries_read(ty, &mut read);
                for entry in read {
                    if readers[entry].last() != Some(&(number, field)) {
                        readers[entry].push((number, field));
                    }
                }
            }
        }
        let mut work = Worklist::new(fact.held.len());
        let mut found = Vec::new();
        for (number, decl) in decls.iter().enumerate() {
            for ty in &decl.fields {
                fact.raise_held(number, decl, ty, &mut work, &mut found);
            }
        }
        while let Some(entry) = work.pop() {
            for &(number, field) in &readers[entry] {
                let decl = &decls[number];
                fact.raise_held(number, decl, decl.fields[field], &mut work, &mut found);
            }
        }
        fact.held = work.into_values();
        fact
    }

    /// Raises the entries for every parameter of `decl` that the field type
    /// `ty` holds by value under the entries risen so far.
    fn raise_held(&self, number: usize, decl: &DeclFields<'_>, ty: &Ty, work: &mut Worklist, found: &mut Vec<usize>) {
        found.clear();
        self.params_held(ty, decl.params, &|entry| work.is_raised(entry), found);
        for &param in found.iter() {
            work.raise(self.offsets[number] + param);
        }
    }

    /// Collects into `out` the positions in `params` of every parameter the
    /// type term `ty` holds by value, reading the held entries through
    /// `held`.
    fn params_held(&self, ty: &Ty, params: &[String], held: &dyn Fn(usize) -> bool, out: &mut Vec<usize>) {
        match &ty.kind {
            TyKind::Param(name) => {
                if let Some(position) = params.iter().position(|param| param == name) {
                    out.push(position);
                }
            }
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                self.params_held(element, params, held, out);
            }
            TyKind::Struct(name, args) => {
                if let Some(&number) = self.index.get(name) {
                    for (position, arg) in args.iter().enumerate().take(self.arity[number]) {
                        if held(self.offsets[number] + position) {
                            self.params_held(arg, params, held, out);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Collects into `out` every entry the by-value answer of `ty` may read:
    /// one per parameter of each struct instance the term names outside a
    /// pointer, a function, or a view.
    fn entries_read(&self, ty: &Ty, out: &mut Vec<usize>) {
        match &ty.kind {
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                self.entries_read(element, out);
            }
            TyKind::Struct(name, args) => {
                if let Some(&number) = self.index.get(name) {
                    out.extend(self.offsets[number]..self.offsets[number] + self.arity[number]);
                }
                for arg in args {
                    self.entries_read(arg, out);
                }
            }
            _ => {}
        }
    }

    /// True when the declaration `name` holds its parameter at `position` by
    /// value. An unknown declaration or position holds nothing.
    pub(crate) fn holds(&self, name: &str, position: usize) -> bool {
        self.index.get(name).is_some_and(|&number| {
            position < self.arity[number] && self.held[self.offsets[number] + position]
        })
    }

    /// Collects into `out` the struct declarations the type term `ty` holds
    /// by value directly: a struct it names inline, and the structs named
    /// inline by the arguments that struct holds by value. Declarations those
    /// structs hold through their own fields are not included, so a chain of
    /// declarations is followed one step per declaration.
    ///
    /// # Example
    ///
    /// ```text
    /// W<A>[2]     with W holding T      gives  W, A
    /// P<A>        with P holding none   gives  P
    /// raw A, Box<A>, Array<A>           give   nothing, nothing, Array
    /// ```
    pub(crate) fn decls_held<'s>(&'s self, ty: &Ty, out: &mut Vec<&'s str>) {
        match &ty.kind {
            TyKind::Array { element, extents } if extents.iter().all(Option::is_some) => {
                self.decls_held(element, out);
            }
            TyKind::Struct(name, args) => {
                if let Some(&number) = self.index.get(name) {
                    out.push(&self.names[number]);
                    for (position, arg) in args.iter().enumerate().take(self.arity[number]) {
                        if self.held[self.offsets[number] + position] {
                            self.decls_held(arg, out);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A type-parameter atom.
    fn param(name: &str) -> Ty {
        Ty {
            kind: TyKind::Param(name.to_owned()),
            nullable: false,
        }
    }

    /// Computes the fact for `(name, params, fields)` triples.
    fn fact(decls: &[(&str, Vec<String>, Vec<Ty>)]) -> ByValue {
        let decls: Vec<DeclFields<'_>> = decls
            .iter()
            .map(|(name, params, fields)| DeclFields {
                name,
                params,
                fields: fields.iter().collect(),
            })
            .collect();
        ByValue::compute(&decls)
    }

    /// The parameter list `[T]`.
    fn t() -> Vec<String> {
        vec!["T".to_owned()]
    }

    #[test]
    fn a_parameter_is_held_inline_and_through_held_arguments() {
        let fact = fact(&[
            ("W", t(), vec![param("T")]),
            ("P", t(), vec![Ty::raw(param("T"))]),
            ("Q", t(), vec![Ty::struct_with("W", vec![Ty::array(param("T"), vec![Some(2)])])]),
            ("R", t(), vec![Ty::struct_with("P", vec![param("T")])]),
            ("S", t(), vec![Ty::array(param("T"), vec![None])]),
            ("B", t(), vec![Ty::boxed(param("T"))]),
        ]);
        assert!(fact.holds("W", 0));
        assert!(!fact.holds("P", 0));
        assert!(fact.holds("Q", 0));
        assert!(!fact.holds("R", 0));
        assert!(!fact.holds("S", 0), "a slice stores its elements elsewhere");
        assert!(!fact.holds("B", 0));
        assert!(!fact.holds("W", 1), "a position past the parameters holds nothing");
        assert!(!fact.holds("Missing", 0));
    }

    #[test]
    fn the_fixpoint_is_exact_under_recursion_whatever_the_declaration_order() {
        // `A` holds `T` only through `B`, which is declared later and itself
        // depends on `A` through a pointer and on `W` by value.
        let fact = fact(&[
            ("A", t(), vec![Ty::struct_with("B", vec![param("T")])]),
            ("B", t(), vec![Ty::raw(Ty::struct_with("A", vec![param("T")])), Ty::struct_with("W", vec![param("T")])]),
            ("W", t(), vec![param("T")]),
            ("L", t(), vec![Ty::boxed(Ty::struct_with("L", vec![Ty::struct_with("L", vec![param("T")])]))]),
        ]);
        assert!(fact.holds("A", 0));
        assert!(fact.holds("B", 0));
        assert!(!fact.holds("L", 0), "polymorphic recursion through a Box holds nothing");
    }

    #[test]
    fn the_held_declarations_follow_held_arguments_one_step() {
        let fact = fact(&[
            ("W", t(), vec![param("T")]),
            ("P", t(), vec![Ty::raw(param("T"))]),
            ("A", Vec::new(), vec![Ty::i32_ty()]),
            ("C", Vec::new(), vec![Ty::struct_("A")]),
        ]);
        let mut out = Vec::new();
        fact.decls_held(&Ty::array(Ty::struct_with("W", vec![Ty::struct_("C")]), vec![Some(2)]), &mut out);
        assert_eq!(out, vec!["W", "C"], "C's own field A is C's dependency, not the term's");
        out.clear();
        fact.decls_held(&Ty::struct_with("P", vec![Ty::struct_("A")]), &mut out);
        assert_eq!(out, vec!["P"]);
        out.clear();
        fact.decls_held(&Ty::raw(Ty::struct_("A")), &mut out);
        fact.decls_held(&Ty::boxed(Ty::struct_("A")), &mut out);
        assert!(out.is_empty());
    }
}
