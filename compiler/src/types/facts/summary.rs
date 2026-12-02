//! Per-declaration summaries and the concrete fold.
//!
//! A summary says, for one struct declaration and one fact, whether the
//! declaration satisfies the fact whatever its type arguments are (`holds`),
//! and otherwise which facts of which arguments would make it satisfy the
//! fact (`depends`). Summaries are computed for every declaration at once by
//! a worklist: a field's contribution is evaluated against the summaries
//! known so far, and when a summary grows, only the fields that read it are
//! evaluated again. Each summary grows at most once per entry, so the work is
//! linear in the declarations, their fields, and the number of facts and
//! parameters, however the declarations recurse; and no answer is visible
//! before the worklist is empty.
//!
//! A concrete type is then answered by folding its term with the summaries:
//! the fold recurses only into the term's own arguments, never into fields,
//! so its depth is bounded by the written-type and instance limits.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
use std::cell::Cell;

use super::defs::{step, FactId, Step};
use super::super::Ty;

/// Adds one to a test-only work counter of a [`TypeFacts`]; outside tests it
/// does nothing.
macro_rules! count {
    ($facts:expr, $field:ident) => {
        #[cfg(test)]
        {
            let mut counters = $facts.counters.get();
            counters.$field += 1;
            $facts.counters.set(counters);
        }
    };
}

/// What one declaration answers for one fact.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    /// True when the declaration satisfies the fact for any arguments.
    pub(crate) holds: bool,
    /// The `(fact, parameter)` pairs whose answer for the argument at that
    /// position makes the declaration satisfy the fact, in order.
    pub(crate) depends: Vec<(FactId, usize)>,
    /// The field whose contribution first made `holds` true.
    pub(crate) first: Option<usize>,
    /// For each entry of `depends`, at the same position, the field whose
    /// contribution first produced it.
    pub(crate) depends_first: Vec<usize>,
}

/// One struct declaration as the engine reads it.
pub(crate) struct DeclInput<'a> {
    /// The declared name.
    pub(crate) name: &'a str,
    /// The written names of its type parameters, in order.
    pub(crate) params: &'a [String],
    /// Its field types in declaration order, written in terms of the
    /// parameters.
    pub(crate) fields: Vec<&'a Ty>,
    /// True when it is an overlay type (it declares a `volatile` field).
    pub(crate) overlay: bool,
}

/// The work an engine did, counted so tests can check it grows linearly.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    /// Summary entries that became true.
    pub(crate) rises: usize,
    /// Field contributions evaluated, the first time and again.
    pub(crate) evaluations: usize,
    /// Term nodes folded, in summaries and in concrete queries.
    pub(crate) folds: usize,
    /// Generic instances a `Box` rule search visited.
    pub(crate) witness_instances: usize,
}

/// Every fact's summary of every struct declaration of one program, and the
/// answers to concrete queries made so far.
#[derive(Default)]
pub(crate) struct TypeFacts {
    /// Each declaration's number, by name.
    index: HashMap<String, usize>,
    /// Each declaration's parameter names.
    params: Vec<Vec<String>>,
    /// The names of the overlay declarations.
    overlays: HashSet<String>,
    /// The summaries, `FactId::COUNT` per declaration.
    summaries: Vec<Summary>,
    /// Concrete answers, by fact and type.
    cache: RefCell<HashMap<(FactId, Ty), bool>>,
    /// The first `Box` rule violation of a type, kept by the witness search
    /// for every node on the path to it whose own search would find the same
    /// one wherever it starts; any search may reuse it.
    pub(crate) box_violations: RefCell<HashMap<Ty, (&'static str, String)>>,
    /// The answer of a `Box` rule search that holds only for a search that
    /// starts at that type (one that met a cycle back to it, or stopped at its
    /// instance budget); reused only by a query for that type.
    pub(crate) box_violations_at_root: RefCell<HashMap<Ty, Option<(&'static str, String)>>>,
    /// The overlay a type reaches, by type, as the overlay check names it.
    pub(crate) overlay_names: RefCell<HashMap<Ty, Option<String>>>,
    /// The work counted so far.
    #[cfg(test)]
    pub(crate) counters: Cell<Counters>,
}

/// One field contribution: what a field type says about its declaration.
#[derive(Default)]
struct Contribution {
    /// The field satisfies the fact whatever the arguments are.
    holds: bool,
    /// The `(fact, parameter)` pairs that would make it satisfy the fact.
    depends: Vec<(FactId, usize)>,
}

impl TypeFacts {
    /// Computes every summary of `decls` by a worklist to the least fixpoint.
    pub(crate) fn compute(decls: &[DeclInput<'_>]) -> Self {
        let mut facts = TypeFacts::default();
        for (number, decl) in decls.iter().enumerate() {
            facts.index.insert(decl.name.to_owned(), number);
            facts.params.push(decl.params.to_vec());
            if decl.overlay {
                facts.overlays.insert(decl.name.to_owned());
            }
        }
        facts.summaries = vec![Summary::default(); decls.len() * FactId::COUNT];
        // A unit of work is one field of one declaration under one fact; its
        // readers are the units whose evaluation consulted a summary.
        let mut field_base = Vec::with_capacity(decls.len());
        let mut units = 0usize;
        for decl in decls {
            field_base.push(units);
            units += decl.fields.len() * FactId::COUNT;
        }
        let unit_of = |decl: usize, fact: FactId, field: usize| field_base[decl] + field * FactId::COUNT + fact.index();
        let mut unit_info = vec![(0usize, FactId::ALL[0], 0usize); units];
        for (number, decl) in decls.iter().enumerate() {
            for field in 0..decl.fields.len() {
                for fact in FactId::ALL {
                    unit_info[unit_of(number, fact, field)] = (number, fact, field);
                }
            }
        }
        let mut readers: Vec<Vec<usize>> = vec![Vec::new(); facts.summaries.len()];
        let mut registered: Vec<Vec<usize>> = vec![Vec::new(); units];
        let mut queued = vec![true; units];
        let mut pending: Vec<(usize, FactId, usize)> = Vec::with_capacity(units);
        for (number, decl) in decls.iter().enumerate().rev() {
            for field in (0..decl.fields.len()).rev() {
                for fact in FactId::ALL {
                    pending.push((number, fact, field));
                }
            }
        }
        let mut consulted = Vec::new();
        let mut seen = HashSet::new();
        while let Some((number, fact, field)) = pending.pop() {
            let unit = unit_of(number, fact, field);
            queued[unit] = false;
            count!(facts, evaluations);
            let mut contribution = Contribution::default();
            consulted.clear();
            seen.clear();
            facts.contribute(
                fact,
                decls[number].fields[field],
                &facts.params[number],
                &mut contribution,
                &mut consulted,
                &mut seen,
            );
            for &summary in &consulted {
                if !registered[unit].contains(&summary) {
                    registered[unit].push(summary);
                    readers[summary].push(unit);
                }
            }
            let target = number * FactId::COUNT + fact.index();
            if facts.merge(target, contribution, field) {
                for &reader in &readers[target] {
                    if !queued[reader] {
                        queued[reader] = true;
                        pending.push(unit_info[reader]);
                    }
                }
            }
        }
        facts
    }

    /// Adds a contribution to a summary; returns true when the summary grew.
    fn merge(&mut self, target: usize, contribution: Contribution, field: usize) -> bool {
        let summary = &mut self.summaries[target];
        let mut grew = false;
        if contribution.holds && !summary.holds {
            summary.holds = true;
            summary.first = Some(field);
            grew = true;
            count!(self, rises);
        }
        for entry in contribution.depends {
            if let Err(position) = summary.depends.binary_search(&entry) {
                summary.depends.insert(position, entry);
                summary.depends_first.insert(position, field);
                grew = true;
                count!(self, rises);
            }
        }
        grew
    }

    /// Folds one field term of a declaration with parameters `params` into
    /// `out`, recording in `consulted` every summary read.
    ///
    /// A fact that follows a struct's type arguments as well as its fields
    /// meets an argument twice, once through the declaration's dependency on
    /// it and once directly; `seen` holds the `(fact, subterm)` pairs this
    /// field has already folded, by the subterm's address, so each is folded
    /// once and the work stays linear in the size of the written term.
    fn contribute(
        &self,
        fact: FactId,
        ty: &Ty,
        params: &[String],
        out: &mut Contribution,
        consulted: &mut Vec<usize>,
        seen: &mut HashSet<(FactId, *const Ty)>,
    ) {
        if !seen.insert((fact, ty as *const Ty)) {
            return;
        }
        count!(self, folds);
        match step(fact, ty, &|name| self.is_overlay(name)) {
            Step::Holds => out.holds = true,
            Step::Stop => {}
            Step::Follow(parts) => {
                for (part_fact, part) in parts {
                    self.contribute(part_fact, part, params, out, consulted, seen);
                }
            }
            Step::Param(name) => match params.iter().position(|param| param == name) {
                Some(position) => {
                    if !out.depends.contains(&(fact, position)) {
                        out.depends.push((fact, position));
                    }
                }
                None => out.holds |= fact.opaque(),
            },
            Step::Struct { name, args, also } => {
                if let Some(&number) = self.index.get(name) {
                    let target = number * FactId::COUNT + fact.index();
                    if !consulted.contains(&target) {
                        consulted.push(target);
                    }
                    let summary = &self.summaries[target];
                    out.holds |= summary.holds;
                    for &(dep_fact, position) in &summary.depends {
                        match args.get(position) {
                            Some(arg) => self.contribute(dep_fact, arg, params, out, consulted, seen),
                            None => out.holds |= dep_fact.opaque(),
                        }
                    }
                }
                for (part_fact, part) in also {
                    self.contribute(part_fact, part, params, out, consulted, seen);
                }
            }
        }
    }

    /// True when the declaration `name` is an overlay type.
    pub(crate) fn is_overlay(&self, name: &str) -> bool {
        self.overlays.contains(name)
    }

    /// The summary of declaration `name` for `fact`.
    pub(crate) fn summary(&self, name: &str, fact: FactId) -> Option<&Summary> {
        let number = *self.index.get(name)?;
        self.summaries.get(number * FactId::COUNT + fact.index())
    }

    /// Whether a concrete type satisfies `fact`.
    ///
    /// The fold recurses into the term's arguments only, as deep as the term
    /// is written or instantiated; every answer is kept.
    pub(crate) fn holds(&self, fact: FactId, ty: &Ty) -> bool {
        if let Some(&known) = self.cache.borrow().get(&(fact, ty.clone())) {
            return known;
        }
        count!(self, folds);
        let answer = match step(fact, ty, &|name| self.is_overlay(name)) {
            Step::Holds => true,
            Step::Stop => false,
            Step::Follow(parts) => parts.iter().any(|(part_fact, part)| self.holds(*part_fact, part)),
            Step::Param(_) => fact.opaque(),
            Step::Struct { name, args, also } => {
                let through_fields = self.summary(name, fact).is_some_and(|summary| {
                    summary.holds
                        || summary.depends.iter().any(|&(dep_fact, position)| match args.get(position) {
                            Some(arg) => self.holds(dep_fact, arg),
                            None => dep_fact.opaque(),
                        })
                });
                through_fields || also.iter().any(|(part_fact, part)| self.holds(*part_fact, part))
            }
        };
        self.cache.borrow_mut().insert((fact, ty.clone()), answer);
        answer
    }
}
