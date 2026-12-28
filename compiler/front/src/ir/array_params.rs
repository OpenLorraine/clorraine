//! What a body does with the fixed arrays it is passed.
//!
//! A lend of a duplicable value binds a copy. C passes an array as the address
//! of the caller's storage, so a body that changes such a parameter has to work
//! on a copy of its own, and no view of that copy may leave the body. The
//! questions here are which parameters a body changes, and which ones a view
//! names that it returns or stores where its caller finds it.
//!
//! The answers follow the views and pointers that the body makes, wherever they
//! are kept, and through the functions that it calls. They ignore the order of
//! the statements. A needless yes costs a copy or refuses an odd program; a
//! wrong no lets a write reach the caller or a view outlive its storage.

mod flow;
mod writes;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use super::concrete::{self, for_each_operand, ConcreteBody, ConcreteProgram, OperandSite, Origin};
use super::{Function, Place, PlaceBase, Statement, ValueKind};
use crate::own::program::DeleterRef;
use crate::span::Span;
use crate::types::{ClosureSite, Ty, TyKind, TypeTable};

/// Functions of the library's `ffi` blocks that only read what they are given.
pub(crate) const READERS: &[&str] = &["cl_write", "cl_write_line", "Write", "cl_string_len", "cl_string_ptr"];

/// True for a parameter type that C passes by address although its lend binds a
/// copy.
pub(crate) fn passes_storage(types: &TypeTable, ty: &Ty) -> bool {
    ty.is_fixed_array() && types.duplicable(ty)
}

/// True for a type whose members or elements lie outside the value itself.
pub(crate) fn leaves(ty: &Ty) -> bool {
    !ty.is_fixed_array() && !matches!(ty.kind, TyKind::Struct(..))
}

/// A variable that a body gets from outside.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outer {
    /// The parameter of this name.
    Param(String),
    /// The variable of this name that a lambda captured.
    Captured(String),
}

/// What a view or a pointer names.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Root {
    /// The array that the variable is.
    Array(Outer),
    /// What the views and pointers in the variable name.
    Behind(Outer),
}

/// What one body does with storage of its caller.
#[derive(Default, PartialEq)]
pub(crate) struct ArrayUse {
    /// The arrays that the body may write, and what it may write behind the
    /// views and pointers that it got: objects of these types.
    written: Vec<(Root, Ty)>,
    /// What a returned value may name.
    returned: Vec<Root>,
    /// What a value may name that is stored in something that the body was lent.
    stored: Vec<Root>,
    /// What a value may name that is stored where no argument leads: in what a
    /// lambda captured, or through a pointer of the module.
    hidden: Vec<Root>,
    /// Each parameter that a view names which leaves the body, with the place
    /// where it does.
    leaving: Vec<(String, Span)>,
}

impl ArrayUse {
    /// True when the body changes its array parameter `name`.
    pub(crate) fn changes(&self, name: &str) -> bool {
        self.written.iter().any(|(root, _)| matches!(root, Root::Array(Outer::Param(param)) if param == name))
    }

    /// The array parameters that a view names which leaves the body, each with
    /// the place where it does.
    pub(crate) fn leaving(&self) -> &[(String, Span)] {
        &self.leaving
    }

    /// True when a view of the array parameter `name` leaves the body.
    pub(crate) fn lets_out(&self, name: &str) -> bool {
        self.leaving.iter().any(|(param, _)| param == name)
    }
}

/// The bodies of a program, asked one at a time.
pub(crate) struct Program<'p, 'a> {
    pub(crate) context: &'p concrete::Context<'a>,
    pub(crate) functions: &'p [Function],
    pub(crate) bodies: &'p ConcreteProgram,
    closures: &'p BTreeMap<usize, ClosureSite>,
    /// The function that releases each handle.
    deleters: &'p BTreeMap<String, DeleterRef>,
    /// The declared bodies by module, name and instance.
    index: BTreeMap<(String, String, String), usize>,
    /// The bodies of each lambda.
    lambdas: BTreeMap<usize, Vec<usize>>,
    answers: RefCell<Answers>,
}

/// What is known about the bodies.
#[derive(Default)]
struct Answers {
    /// The answers so far. Those of the bodies in `open` can still grow.
    uses: BTreeMap<usize, Rc<ArrayUse>>,
    /// The bodies that the present round has asked.
    open: BTreeSet<usize>,
    /// The bodies whose answers an earlier round of this question used.
    again: BTreeSet<usize>,
    /// True while a round runs.
    running: bool,
    /// True when an answer grew in this round.
    grew: bool,
}

impl<'p, 'a> Program<'p, 'a> {
    pub(crate) fn new(context: &'p concrete::Context<'a>, functions: &'p [Function], bodies: &'p ConcreteProgram, closures: &'p BTreeMap<usize, ClosureSite>, deleters: &'p BTreeMap<String, DeleterRef>) -> Self {
        let mut index = BTreeMap::new();
        let mut lambdas: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (at, body) in bodies.bodies().iter().enumerate() {
            match body.origin() {
                Origin::Declared { module, name } | Origin::Instance { module, name, .. } => {
                    index.entry((module.clone(), name.clone(), body.key().unwrap_or_default().to_owned())).or_insert(at);
                }
                Origin::Lifted { site, .. } => lambdas.entry(*site).or_default().push(at),
            }
        }
        Self { context, functions, bodies, closures, deleters, index, lambdas, answers: RefCell::default() }
    }

    pub(crate) fn body(&self, at: usize) -> &'p ConcreteBody {
        &self.bodies.bodies()[at]
    }

    pub(crate) fn graph(&self, at: usize) -> &'p Function {
        &self.functions[self.body(at).function()]
    }

    /// The positions of the parameters of a body that are arrays which their
    /// lend copies.
    pub(crate) fn arrays(&self, at: usize) -> Vec<usize> {
        let types = self.body(at).param_types();
        (0..types.len()).filter(|&position| passes_storage(self.context.types, &types[position])).collect()
    }

    /// The body that a call of `callee` at `site` of the body `at` reaches, when
    /// the name is a declared function's.
    pub(crate) fn callee(&self, at: usize, callee: &str, site: &OperandSite) -> Option<usize> {
        let key = self.body(at).call_type_args(site).map(concrete::instance_key).unwrap_or_default();
        let (module, decl) = concrete::resolve_callee(self.context.loaded?, &self.graph(at).module, callee)?;
        self.index.get(&(module.name.clone(), decl.name.clone(), key)).copied()
    }

    /// The bodies of the lambda that a value of `ty` is, when its type says so.
    pub(crate) fn lambda_bodies(&self, ty: &Ty) -> &[usize] {
        match &ty.kind {
            TyKind::Closure(closure) => self.lambda(closure.id),
            _ => &[],
        }
    }

    /// The bodies of the lambda written at `site`.
    pub(crate) fn lambda(&self, site: usize) -> &[usize] {
        self.lambdas.get(&site).map(Vec::as_slice).unwrap_or_default()
    }

    /// The bodies that run when a value of `ty` is released, and whether a
    /// foreign function of the program does.
    pub(crate) fn releases(&self, ty: &Ty) -> (Vec<usize>, bool) {
        let (mut bodies, mut foreign) = (Vec::new(), false);
        let mut seen: HashSet<Ty> = HashSet::new();
        let mut open = vec![ty.clone()];
        while let Some(ty) = open.pop() {
            match &ty.kind {
                TyKind::Handle(name) => {
                    let Some(deleter) = self.deleters.get(name) else {
                        continue;
                    };
                    if deleter.ffi {
                        // The library's own only give memory back.
                        let library = self.context.loaded.and_then(|loaded| loaded.module(&deleter.module)).is_some_and(|module| module.embedded);
                        foreign |= !library;
                    } else {
                        bodies.extend(self.index.get(&(deleter.module.clone(), deleter.name.clone(), String::new())));
                    }
                }
                TyKind::Array { element, .. } if ty.is_fixed_array() => open.push((**element).clone()),
                TyKind::Box(inner) => open.push((**inner).clone()),
                TyKind::Struct(name, args) if seen.insert(ty.clone()) => {
                    open.extend(args.iter().cloned());
                    let fields = self.context.types.struct_fields(name).unwrap_or_default();
                    open.extend(fields.iter().filter_map(|(field, _)| self.context.types.instance_field(&ty, field)));
                }
                _ => {}
            }
        }
        (bodies, foreign)
    }

    /// The use that a body makes of its caller's storage.
    ///
    /// Functions that call each other start with no use at all and are asked in
    /// rounds, each body once in a round, until no answer grows.
    pub(crate) fn of(&self, at: usize) -> Rc<ArrayUse> {
        if self.answers.borrow().running {
            return self.ask(at);
        }
        if let Some(known) = self.answers.borrow().uses.get(&at) {
            return known.clone();
        }
        self.answers.borrow_mut().running = true;
        let mut asked = BTreeSet::new();
        let found = loop {
            let found = self.ask(at);
            let mut answers = self.answers.borrow_mut();
            asked.extend(std::mem::take(&mut answers.open));
            if !std::mem::take(&mut answers.grew) {
                break found;
            }
            // The next round asks each of them again.
            answers.again = asked.clone();
        };
        let mut answers = self.answers.borrow_mut();
        answers.running = false;
        answers.again.clear();
        found
    }

    /// The answer of a body in the present round.
    fn ask(&self, at: usize) -> Rc<ArrayUse> {
        let (known, asked) = {
            let mut answers = self.answers.borrow_mut();
            let known = answers.uses.get(&at).cloned();
            // An answer of an earlier question is final.
            let last = known.is_some() && !answers.again.contains(&at);
            (known, last || !answers.open.insert(at))
        };
        if let (Some(known), true) = (&known, asked) {
            return known.clone();
        }
        if known.is_none() {
            self.answers.borrow_mut().uses.insert(at, Rc::default());
        }
        let found = Rc::new(flow::of(self, at));
        let mut answers = self.answers.borrow_mut();
        if answers.uses.get(&at) != Some(&found) {
            answers.grew = true;
            answers.uses.insert(at, found.clone());
        }
        found
    }
}

/// True when an object of type `ty`, or a part of it, satisfies `found`.
pub(crate) fn holds(types: &TypeTable, ty: &Ty, found: &dyn Fn(&Ty) -> bool) -> bool {
    // Each type is looked at once: a few nested structs can hold millions of
    // fields.
    let mut seen: HashSet<Ty> = HashSet::new();
    let mut open = vec![ty.clone()];
    while let Some(ty) = open.pop() {
        if matches!(ty.kind, TyKind::Param(_) | TyKind::Unknown) || found(&ty) {
            return true;
        }
        match &ty.kind {
            TyKind::Array { element, .. } if ty.is_fixed_array() => open.push((**element).clone()),
            TyKind::Struct(name, _) if seen.insert(ty.clone()) => {
                let Some(fields) = types.struct_fields(name) else {
                    return true;
                };
                for (field, _) in fields {
                    match types.instance_field(&ty, field) {
                        Some(ty) => open.push(ty),
                        None => return true,
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// The parameters that a body names.
pub(crate) fn named_parameters(graph: &Function) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    let mut name = |place: &Place| {
        if let PlaceBase::Param(name) = &place.base {
            named.insert(name.clone());
        }
    };
    for_each_operand(graph, |_, value| {
        if let ValueKind::Place(place) = &value.kind {
            name(place);
        }
    });
    // Where the type may own, a generic body moves what it reads.
    for instr in graph.blocks.iter().flat_map(|block| &block.statements) {
        if let Statement::Move { source, .. } = &instr.statement {
            name(source);
        }
    }
    named
}
