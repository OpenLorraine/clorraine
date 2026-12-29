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

pub(crate) mod arguments;
pub(crate) mod effects;
mod flow;
mod writes;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use super::concrete::{self, for_each_operand, ConcreteBody, ConcreteProgram, OperandSite, Origin};
use super::{Function, Place, PlaceBase, Statement, TempId, ValueKind};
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
    /// The copy of an array that this temporary holds, while it is open whether
    /// the call gets the copy or the array.
    Copy(TempId),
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
#[derive(Clone, Default)]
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
    /// The arrays whose address the body stores or turns into a number.
    exposed: Vec<Root>,
    /// What a value may name that is stored in the module's own memory, or an
    /// address that became a number: it outlives every caller.
    lasting: Vec<Root>,
    /// What a value may name that the body itself stores in memory that is not
    /// its own.
    outlives: Vec<Root>,
}

impl ArrayUse {
    /// Adds what `other` knows; true when something is new.
    fn add(&mut self, other: ArrayUse) -> bool {
        let grew = [
            add(&mut self.written, other.written),
            add(&mut self.returned, other.returned),
            add(&mut self.stored, other.stored),
            add(&mut self.hidden, other.hidden),
            add(&mut self.leaving, other.leaving),
            add(&mut self.exposed, other.exposed),
            add(&mut self.lasting, other.lasting),
            add(&mut self.outlives, other.outlives),
        ];
        grew.contains(&true)
    }

    /// True when something that outlives the body names the copy in `temp`. What
    /// a called function stores through a pointer or a lambda may stay in a
    /// variable of the body.
    fn keeps_copy(&self, temp: TempId) -> bool {
        let copy = Root::Array(Outer::Copy(temp));
        [&self.returned, &self.stored, &self.lasting, &self.outlives].into_iter().any(|roots| roots.contains(&copy))
    }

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

    /// True when the address of the array parameter `name` leaves the body as a
    /// pointer or a number.
    pub(crate) fn exposes(&self, name: &str) -> bool {
        self.exposed.iter().any(|root| matches!(root, Root::Array(Outer::Param(param)) if param == name))
    }
}

/// Adds `more` to `known`; true when one of them is new.
fn add<T: PartialEq>(known: &mut Vec<T>, more: Vec<T>) -> bool {
    let before = known.len();
    for one in more {
        if !known.contains(&one) {
            known.push(one);
        }
    }
    known.len() > before
}

/// The calls that get an array itself, although a later argument has an effect.
///
/// Each call is named by the temporary that holds the copy of the array: in the
/// function with this index and at this instance, or in the initializers of a
/// module.
#[derive(Debug, Default)]
pub struct PassedArrays {
    pub(crate) functions: BTreeMap<(usize, String), BTreeSet<TempId>>,
    pub(crate) initializers: BTreeMap<String, BTreeSet<TempId>>,
}

impl PassedArrays {
    /// The temporaries of one body.
    pub(crate) fn of(&self, body: &ConcreteBody) -> BTreeSet<TempId> {
        let key = (body.function(), body.key().unwrap_or_default().to_owned());
        self.functions.get(&key).cloned().unwrap_or_default()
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
    /// Which calls get the array itself in place of the copy that they were
    /// lowered with; `None` while that is open.
    passed: Option<&'p PassedArrays>,
    answers: RefCell<Answers>,
}

/// What is known about the bodies.
#[derive(Default)]
struct Answers {
    /// The answers so far. Between two questions each one is final.
    uses: BTreeMap<usize, Rc<ArrayUse>>,
    /// The bodies that used the answer of a body.
    users: BTreeMap<usize, BTreeSet<usize>>,
    /// The bodies to ask again, because an answer that they used has grown.
    stale: BTreeSet<usize>,
    /// The bodies that are being asked, the innermost last.
    asking: Vec<usize>,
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
        Self { context, functions, bodies, closures, deleters, index, lambdas, passed: None, answers: RefCell::default() }
    }

    /// The program once it is known which calls get the array itself.
    pub(crate) fn decided(self, passed: &'p PassedArrays) -> Self {
        Self { passed: Some(passed), ..self }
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

    /// The body that a call of `callee` at `site` of `graph` reaches, when the
    /// name is a declared function's. `body` is the prepared form of `graph`.
    pub(crate) fn callee(&self, body: &ConcreteBody, graph: &Function, callee: &str, site: &OperandSite) -> Option<usize> {
        let key = body.call_type_args(site).map(concrete::instance_key).unwrap_or_default();
        let (module, decl) = concrete::resolve_callee(self.context.loaded?, &graph.module, callee)?;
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
    /// A body that is asked while it is being asked, because functions call each
    /// other, answers with what is known so far. When its answer grows, those
    /// that used it are asked again, until no answer grows.
    pub(crate) fn of(&self, at: usize) -> Rc<ArrayUse> {
        let known = self.answers.borrow().uses.contains_key(&at);
        if !known {
            self.ask(at);
        }
        if self.answers.borrow().asking.is_empty() {
            loop {
                let next = self.answers.borrow_mut().stale.pop_first();
                match next {
                    Some(stale) => self.ask(stale),
                    None => break,
                }
            }
        }
        let mut answers = self.answers.borrow_mut();
        if let Some(&user) = answers.asking.last() {
            answers.users.entry(at).or_default().insert(user);
        }
        answers.uses.get(&at).cloned().unwrap_or_default()
    }

    /// Asks a body, with the present answers of those that it calls, and adds
    /// what is new to its answer.
    fn ask(&self, at: usize) {
        {
            let mut answers = self.answers.borrow_mut();
            answers.uses.entry(at).or_default();
            answers.asking.push(at);
        }
        let found = flow::of(self, at);
        let mut answers = self.answers.borrow_mut();
        answers.asking.pop();
        let mut answer = (*answers.uses.get(&at).cloned().unwrap_or_default()).clone();
        if answer.add(found) {
            answers.uses.insert(at, Rc::new(answer));
            let users = answers.users.get(&at).cloned().unwrap_or_default();
            answers.stale.extend(users);
        }
    }
}

/// The element of a fixed array, or the type itself.
fn innermost(ty: &Ty) -> Ty {
    match &ty.kind {
        TyKind::Array { element, .. } if ty.is_fixed_array() => (**element).clone(),
        _ => ty.clone(),
    }
}

/// True when an object of type `part` can be a part of an object of type
/// `whole`, or hold one. Numbers of one size are the same to a pointer that was
/// cast, and a byte can be a part of anything.
fn shares(types: &TypeTable, part: &Ty, whole: &Ty) -> bool {
    let number = |ty: &Ty| matches!(ty.kind, TyKind::Scalar(_) | TyKind::Enum(_));
    let size = |ty: &Ty| types.size_of(ty);
    let same = |one: &Ty, other: &Ty| one.kind == other.kind || (number(one) && number(other) && (size(one) == size(other) || size(one) == Some(1) || size(other) == Some(1)));
    let (part, whole) = (innermost(part), innermost(whole));
    holds(types, &whole, &|ty| same(ty, &part)) || holds(types, &part, &|ty| same(ty, &whole))
}

/// True when a view or a pointer in a value of type `ty` can name an array of
/// type `array` or a part of it. A text lies in bytes, a slice in elements of its
/// type; a pointer may have been cast.
pub(crate) fn can_name(types: &TypeTable, ty: &Ty, array: &Ty) -> bool {
    contains(types, ty, &|ty| match &ty.kind {
        TyKind::Str | TyKind::CString => holds(types, array, &|ty| matches!(ty.kind, TyKind::Scalar(_)) && types.size_of(ty) == Some(1)),
        TyKind::Raw(_) | TyKind::Closure(_) | TyKind::Param(_) | TyKind::Unknown => true,
        TyKind::Array { element, .. } => ty.is_slice() && shares(types, element, array),
        _ => false,
    })
}

/// True when a value of type `ty`, or what it owns, has a pointer.
pub(crate) fn holds_pointers(types: &TypeTable, ty: &Ty) -> bool {
    contains(types, ty, &|ty| matches!(ty.kind, TyKind::Raw(_)))
}

/// True when a value of type `ty` satisfies `found`, or something in it, in a
/// view of it, in its box or in its growable array.
fn contains(types: &TypeTable, ty: &Ty, found: &dyn Fn(&Ty) -> bool) -> bool {
    reaches(types, ty, true, found)
}

/// [`contains`] for what goes away with the value.
fn owns(types: &TypeTable, ty: &Ty, found: &dyn Fn(&Ty) -> bool) -> bool {
    reaches(types, ty, false, found)
}

fn reaches(types: &TypeTable, ty: &Ty, views: bool, found: &dyn Fn(&Ty) -> bool) -> bool {
    let mut seen: HashSet<Ty> = HashSet::new();
    let mut open = vec![ty.clone()];
    while let Some(ty) = open.pop() {
        if found(&ty) {
            return true;
        }
        match &ty.kind {
            TyKind::Array { element: inner, .. } | TyKind::Box(inner) if views || !ty.is_slice() => open.push((**inner).clone()),
            // The growable array keeps its elements behind a handle.
            TyKind::Struct(name, args) if name == "Array" => open.extend(args.iter().cloned()),
            TyKind::Struct(name, _) if seen.insert(ty.clone()) => {
                let fields = types.struct_fields(name).unwrap_or_default();
                open.extend(fields.iter().filter_map(|(field, _)| types.instance_field(&ty, field)));
            }
            _ => {}
        }
    }
    false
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
