//! Generic instantiation and copy obligations.
//!
//! A generic body is checked once and monomorphized: codegen emits one copy per
//! distinct instantiation. This module names those copies and the copy
//! obligations a generic body owes, so codegen can consume them without reading
//! the source tree again.

use std::collections::HashSet;

use crate::span::Span;
use crate::types::{PlacePathStep, Ty, TyKind};

/// One concrete instantiation of a generic function.
///
/// A generic body is checked once; every call that instantiates it produces an
/// instance, and codegen emits one copy per distinct instance.
///
/// The type arguments are checked types rather than rendered spellings so
/// codegen can substitute them into the body's parameter and local types. A
/// function-typed argument such as `func(i32): i32` is a signature that a
/// string spelling alone cannot rebuild.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Instance {
    /// The generic function's name.
    pub function: String,
    /// The concrete type arguments, in declaration order.
    pub args: Vec<Ty>,
}

impl Instance {
    /// The key that identifies this instance uniquely.
    ///
    /// Two calls with the same function and the same type arguments share one
    /// emitted copy, so the key is the deduplication identity codegen uses.
    pub fn dedupe_key(&self) -> String {
        let rendered: Vec<String> = self.args.iter().map(dedupe_arg).collect();
        format!("{}<{}>", self.function, rendered.join(", "))
    }
}

/// Renders a type argument so a closure site is part of the key.
///
/// A closure type's rendered signature alone does not identify its site, so two
/// lambdas with the same signature would share a key. The site id is included
/// here so distinct closures stay distinct, and a closure specialized for an
/// enclosing instance carries that instance's key too, so two enclosing
/// specializations of one site stay distinct as well.
fn dedupe_arg(ty: &Ty) -> String {
    match &ty.kind {
        TyKind::Closure(closure) => crate::types::closure_key(closure),
        _ => ty.display(),
    }
}

/// One concrete instantiation of a generic struct.
///
/// A generic struct's fields are laid out per distinct argument list, so each
/// instantiation has its own emitted C struct. The instance records the struct
/// name and its concrete type arguments so codegen can emit and deduplicate it.
///
/// The arguments are kept as checked types rather than rendered spellings
/// because the emitter substitutes them into the declaration's field types; a
/// nested argument such as `Pair<i32>` is a structured type that a string
/// spelling alone cannot reproduce.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StructInstance {
    /// The struct's name as declared.
    pub name: String,
    /// The concrete type arguments, in declaration order.
    pub args: Vec<Ty>,
}

impl StructInstance {
    /// The key that identifies this instance uniquely.
    ///
    /// Two uses with the same struct and the same type arguments share one
    /// emitted type, so the key is the deduplication identity codegen uses.
    pub fn dedupe_key(&self) -> String {
        let rendered: Vec<String> = self.args.iter().map(Ty::display).collect();
        format!("{}<{}>", self.name, rendered.join(", "))
    }
}

/// A copy a generic body must perform at each instantiation.
///
/// A writable lend parameter instantiated with a duplicable type binds a copy
/// instead of a lend, so the body records the obligation here and the checker
/// discharges it against each concrete instance. The instance key names the
/// instantiation site so a diagnostic can point at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyObligation {
    /// The generic function that carries the obligation.
    pub function: String,
    /// The instantiation the obligation was discharged for.
    pub instance: String,
    /// The parameter whose value must be copied.
    pub parameter: String,
    /// The concrete duplicable type bound at the instantiation.
    pub ty: String,
}

/// A later use that forces a maybe-owning store to stay a copy.
///
/// A generic body that stores a type parameter's value into a destination and
/// then uses the source again is honest only when the instance's type argument
/// is duplicable: an owning argument moves the source, so the later use would
/// read a moved value. The checker records the duty at the conflicting use and
/// the per-instance audit reports the concrete spelling's diagnostic when the
/// substituted type is not duplicable: `E10020` for a whole-binding move, and
/// `E10025` when only a member path moved and the use names the whole binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresDuplicable {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The unique IR spelling of the binding whose later use conflicts.
    pub binding: String,
    /// The binding's declared type, substituted per instance by the audit.
    ///
    /// A base-overridden binding (a for-in borrow element or a capture) has no
    /// local entry to look up, so the record carries the type itself.
    pub ty: Ty,
    /// True when every conflicting maybe-owning move is a member path and the
    /// conflicting use names the whole binding.
    ///
    /// The concrete spelling reports that whole-binding use of a partially
    /// moved value as `E10025`; a whole-binding move keeps `E10020`.
    pub partial: bool,
    /// The conflicting moved paths at this later use, one per maybe-moved
    /// place the use can observe.
    ///
    /// The audit substitutes the root and projects each moved path so a
    /// duplicable member of an owning generic root stays a copy. An empty path
    /// is a whole-binding move and judges the whole substituted type.
    pub paths: Vec<Vec<crate::types::PlacePathStep>>,
    /// The destinations of the maybe-owning moves that consumed the paths.
    ///
    /// A concrete source moved into a maybe-owning destination moves only at
    /// an owning instance. The audit substitutes each destination and skips
    /// the duty when none can own, because a view destination copies.
    pub destinations: Vec<Ty>,
    /// True when a conflicting move had no maybe-target destination.
    ///
    /// A destination-less move (a take argument, a field store, a return)
    /// moves at every owning instance; the duty keeps the strict judgment even
    /// when another move of the same path was a view copy.
    pub strict_destination: bool,
    /// The conflicting use, for the body-site diagnostic.
    pub span: Span,
}

/// A value-consuming move through a borrowed element view at the body site.
///
/// A `for (borrow e in xs)` element aliases the iterable's element, so moving
/// its value or a member out of it is the v1 element-move limit in the
/// concrete spelling. While the element's type is still a parameter the
/// checker cannot see whether the moved place owns, so it records this duty;
/// the per-instance audit substitutes the binding's type, projects the
/// recorded path, and reports the same limit once the moved place owns. A
/// duplicable or view-typed substitution copies and stays accepted, exactly
/// as the concrete spelling does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresElementMove {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The borrowed element binding's declared type, substituted per instance.
    ///
    /// The binding is a loop element alias, which has no local entry to look
    /// up, so the record carries the type itself.
    pub ty: Ty,
    /// The projection path from the binding to the moved place.
    pub path: Vec<PlacePathStep>,
    /// The move site, for the diagnostic span.
    pub span: Span,
}

/// A view return whose elision candidates include a type parameter.
///
/// The declaration cannot count a `borrow T` as a view-like lend candidate
/// until the instance supplies T: a fixed array or a slice is a candidate, an
/// owning aggregate is not. The duty carries every candidate's declared type
/// and the parameter the returned view derives from; the instance substitutes
/// the types, counts the lend candidates, and reports the frozen view-return
/// rule once when the count or the derivation is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresViewReturnCandidates {
    /// The generic function whose view return owes the judgment.
    pub function: String,
    /// The non-`take` view-return candidates, with their declared types.
    pub candidates: Vec<(String, Ty)>,
    /// The parameter the returned view derives from, when every return names
    /// the same one; `None` for a mixed derivation.
    pub returned: Option<String>,
    /// The parameter and member path of every direct returned view.
    ///
    /// A return that reads a `static str` field needs no lend candidate even
    /// when the borrowed type is an owning aggregate: the instance substitutes
    /// the root and projects the path to prove the static storage. An empty
    /// list is a return whose path the expression walk cannot name.
    pub returns: Vec<(String, Vec<crate::types::PlacePathStep>)>,
    /// The declared return type.
    ///
    /// A return typed with a type parameter is a view only at the instances
    /// whose argument substitutes to an elided view; every other instance
    /// needs no lend candidate.
    pub return_ty: Ty,
    /// The frame-local binding an owned type-parameter return widens at a
    /// view instance.
    ///
    /// The declaration cannot reject the local move because an owning
    /// instance is legal; the audit reports the concrete `E10035` at the view
    /// instances.
    pub local_owner: Option<String>,
    /// True when the type-parameter return reads a fresh owned temporary.
    ///
    /// A fresh temporary has no local name and no parameter source; a view
    /// instance reports the concrete one-candidate rule.
    pub fresh_return: bool,
    /// The function name's span, where the view-return rule reports.
    pub span: Span,
}

/// A nullable conditional arm whose declaration-site flow already proved it
/// non-null.
///
/// The destination may still mention a type parameter, so the possible-null
/// rule is deferred to the instance. Flow narrowing does not depend on the
/// substitution: an arm the declaration already narrowed with `!= null` is
/// non-null in every instance, and the instance must not report it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresConditionalArmNarrowing {
    /// The generic function whose conditional defers the judgment.
    pub function: String,
    /// The then arm's span, which identifies the site with the function.
    pub then_span: Span,
    /// The else arm's span, which identifies the site with the function.
    pub else_span: Span,
    /// True when the then arm's place is narrowed at the declaration site.
    pub then_narrowed: bool,
    /// True when the else arm's place is narrowed at the declaration site.
    pub else_narrowed: bool,
}

/// A `len` operand whose declared type still names a type parameter.
///
/// The declaration cannot tell whether an instance is a length-bearing type or
/// a scalar; the per-instance audit substitutes the operand type and reports
/// `E10200` for a scalar. A `cstring` substitution also keeps the possible-null
/// requirement unless the declaration's flow already narrowed the operand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresLenOperand {
    /// The generic function whose `len` operand defers the judgment.
    pub function: String,
    /// The operand type as written at the declaration.
    pub ty: Ty,
    /// The operand's span, which identifies the site with the function.
    pub span: Span,
    /// True when the declaration's flow already narrowed the operand.
    pub narrowed: bool,
    /// The written binding name, when the operand names one.
    pub base: Option<String>,
}

/// One arm of a conditional template placeholder.
///
/// The declaration records each arm's written type and flow state, so the
/// instance audit can accept two nullable arms that the body narrowed and
/// report the one that it did not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplatePlaceholderArm {
    /// The arm's type as written at the declaration.
    pub ty: Ty,
    /// The arm's span, which identifies the site with the function.
    pub span: Span,
    /// True when the declaration's flow already narrowed the arm.
    pub narrowed: bool,
    /// The written binding or call name, for the diagnostic text.
    pub name: String,
}

/// A template placeholder whose declared type still mentions a parameter.
///
/// The declaration cannot judge formattability or nullability while the type
/// is a parameter. The instance audit substitutes the bindings, reports
/// `E10500` for a non-formattable type and `E10010` for a nullable one the
/// declaration did not narrow, and judges a conditional's arms separately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresTemplatePlaceholder {
    /// The generic function whose template defers the judgment.
    pub function: String,
    /// The placeholder type as written at the declaration.
    pub ty: Ty,
    /// The placeholder's span, which identifies the site with the function.
    pub span: Span,
    /// True when the declaration's flow already narrowed the placeholder.
    pub narrowed: bool,
    /// The written binding, call, field, or `value` name.
    pub name: String,
    /// The arms of a conditional placeholder; empty otherwise.
    pub arms: Vec<TemplatePlaceholderArm>,
}

/// A body's obligation that a lend may only be moved into an owned position
/// when the instance's type is duplicable.
///
/// A concrete lend parameter that is returned, stored, or passed to a `take`
/// position reports `E10034` directly. While the type is still a parameter the
/// checker takes the maybe-owning branch instead, so the body records this duty
/// and the per-instance audit reports the same diagnostic once the type
/// argument is known to own. A duplicable substitution is accepted, matching
/// the concrete copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresNotLend {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The lend parameter's source name, for the diagnostic text.
    pub parameter: String,
    /// The moved value's declared root type, substituted per instance by the
    /// audit.
    pub ty: Ty,
    /// The projection from the root to the moved value, applied after the
    /// substitution so a duplicable member of an owning lend stays a copy.
    pub projections: Vec<super::Projection>,
    /// True when the moved source is a writable lend (`borrow`) parameter.
    ///
    /// Only a writable lend can be the `borrow T?` out-parameter slot that
    /// the concrete rules let a nullable value move out of; a read-only
    /// (by-value or `const`) lend may never be emptied, so its duty stays
    /// strict at every substitution.
    pub writable_source: bool,
    /// True when the move's destination is a writable parameter slot.
    ///
    /// Such a store is the `borrow T?` out-slot carve-out when the instance's
    /// type argument makes the slot nullable, so the audit exempts a nullable
    /// substitution only for these duties. Every other destination — a local,
    /// a return, a `take` position — keeps the strict judgment, because a
    /// nullable lend moved into an owned position would leave the source and
    /// the destination aliasing one allocation.
    pub stores_into_slot: bool,
    /// The destination type of a maybe-target store, when known.
    ///
    /// A concrete lend moved into a maybe-owning destination is legal at a
    /// view instance: the view copies the lend, so the audit skips the duty
    /// when the substituted destination is duplicable and reports at an
    /// owning one. A move with no maybe-target destination keeps the strict
    /// judgment.
    pub destination: Option<Ty>,
    /// True when the move is a return arm rather than a store or argument.
    ///
    /// A conditional return owes one duty per lend arm, but the concrete twin
    /// reports the return site once; the audit deduplicates return-site duties
    /// and keeps the per-arm report for a take site.
    pub return_site: bool,
    /// True when the move is a raw-pointer store arm.
    ///
    /// The concrete raw store reports one lend diagnostic per store site; the
    /// audit deduplicates this flag like a return site while the take path
    /// keeps its per-arm reports.
    pub raw_store_site: bool,
    /// The move site, for the diagnostic span.
    pub span: Span,
}

/// A body's obligation that a whole store into a type-parameter borrow slot
/// may instantiate as a nullable out-slot and must not keep a foreign lend.
///
/// The declaration sees only `T`, so it cannot tell that the instance makes
/// the slot nullable. The per-instance audit substitutes the slot and source
/// types: a nullable destination reports `E10034` for a foreign non-`take`
/// lend, while a `take`, static, own-value, duplicable, or non-nullable
/// substitution keeps the ordinary rule. A capturing source whose instance
/// owns is left to the capture-move rule (`E10401`), which already reports at
/// the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresWholeOutSlotStore {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The destination slot's source name, for the diagnostic context.
    pub destination: String,
    /// The foreign source parameter's source name.
    pub source: String,
    /// The destination slot's declared type, substituted per instance.
    pub slot_ty: Ty,
    /// The stored value's declared type, substituted for the capture check.
    pub source_ty: Ty,
    /// True when the source is a lifted-lambda capture.
    pub source_is_capture: bool,
    /// True when the source parameter was declared `take`.
    ///
    /// A taken owning source is accepted at a nullable owning slot; a taken
    /// view source dies with the frame and reports `E10030` after
    /// substitution.
    pub source_is_take: bool,
    /// True when the stored source is a frame-local or fresh view.
    ///
    /// The concrete spelling reports `E10030`; a parameter-typed slot defers
    /// the same judgment until the instance shows the view substitution.
    pub source_is_local: bool,
    /// True when the source is a local copy of a parameter.
    ///
    /// A view copy reports the store `E10034`; an owned copy already reports
    /// the move at its declaration, so the store must not repeat it.
    pub source_is_copy: bool,
    /// True when the source is a writable `borrow` lend.
    ///
    /// A read-only source at a nullable owning slot is already the lend-move
    /// duty's report; a view source is duplicable, so this duty owns it.
    pub writable_source: bool,
    /// The store site.
    pub span: Span,
}

/// One element loop whose iterable type still mentions a type parameter.
///
/// The declaration-site check accepts an opaque iterable because its instance
/// may be a fixed array or a slice. The per-instance audit substitutes each
/// recorded instance's type arguments: a substitution that is not an array
/// reports `E10043`, and a non-borrow copy of a non-duplicable substituted
/// element reports `E10040`, exactly as the concrete spellings report. The
/// binding itself carries the substituted element through the element
/// placeholder, so an accepted instance emits the concrete element type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresIterable {
    /// The generic function whose body spells the loop.
    pub function: String,
    /// The iterable's declared type, still mentioning the parameter.
    pub ty: Ty,
    /// True when the loop binds a `borrow` element.
    pub borrow: bool,
    /// The loop's span, for the diagnostic.
    pub span: Span,
}

/// A body's obligation that a parameter-typed nullable borrow slot receives an
/// exact-typed place.
///
/// While the slot's type is still a parameter the call check cannot tell
/// whether the instance makes the slot nullable, so the body records this duty
/// and the per-instance audit applies the exact-place rule once the type
/// argument is known. A substitution that leaves the slot non-nullable is
/// accepted, matching the concrete by-value path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresOutSlotPlace {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The written argument's declared type, substituted per instance.
    pub argument: Ty,
    /// The slot parameter's declared type, substituted per instance.
    pub slot: Ty,
    /// True when the written argument is a place.
    pub place: bool,
    /// The call site, for the diagnostic span.
    pub span: Span,
}

/// A body's obligation that a parameter-typed lend slot accepts a store.
///
/// A concrete lend parameter that owns storage rejects a whole-value store,
/// because the store would release the caller's value. While the slot type is
/// still a parameter the checker records this duty instead, and the
/// per-instance audit reports the same diagnostic once a substitution owns the
/// slot. A nullable substitution is an out-parameter slot and stays exempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresStorableSlot {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The lend parameter's source name, for the diagnostic text.
    pub parameter: String,
    /// The slot's declared type, substituted per instance by the audit.
    pub ty: Ty,
    /// The store site, for the diagnostic span.
    pub span: Span,
}

/// A body's obligation that a whole-binding self-assign through a lend root is
/// judged per instance.
///
/// A concrete lend parameter that owns storage rejects `slot = slot` outright
/// — the store would release the caller's value and write the emptied source
/// back — and a concrete nullable out-slot spelling rejects it the same way.
/// While the slot's type is still a parameter the checker cannot tell which
/// rule applies, so the body records this duty and the per-instance audit
/// reports the concrete diagnostic: `E10020` for a nullable substitution and
/// `E10034` for an owning one, while a duplicable or view substitution stays
/// accepted, exactly as its concrete spelling does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresSelfAssign {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The lend parameter's source name, for the diagnostic text.
    pub parameter: String,
    /// The lend root's declared type, substituted per instance by the audit.
    pub ty: Ty,
    /// The store site, for the diagnostic span.
    pub span: Span,
}

/// A store into a type-parameter member whose instance decides its kind.
///
/// The declaration sees only `T`, so it cannot tell whether the selected member
/// holds a view or an owner. The body records the store and the audit
/// substitutes the root: a view destination accepts the value with the ordinary
/// instance conversion and reports the frame escape when the carrier is
/// returned, while an owned destination keeps the concrete implicit-conversion
/// judgment. The record carries the root binding only while the body is being
/// checked; the audit needs the declared type, the path, and the source.
/// One owned source a conditional opaque store may move.
///
/// The declaration sees the conditional's arms as places; each arm is judged
/// per instance. A view destination widens every arm, while an owning
/// destination keeps the concrete arm judgment: a lend parameter reports
/// `E10034`, a deeper member path reports `E10026`, and a local move is legal
/// but a later read reports `E10020`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpaqueSource {
    /// The source binding's unique IR spelling.
    pub ir: String,
    /// The source binding's source name, for the diagnostic.
    pub name: String,
    /// The projection from the source binding to the stored value.
    pub path: Vec<super::Projection>,
    /// True when the source is a non-`take` parameter.
    pub param: bool,
    /// Reads of the source after an owning-instance store.
    ///
    /// The read path distinguishes a use of the moved field (`E10020`) from a
    /// whole-value use of a partially moved struct (`E10025`).
    pub later_uses: Vec<(Span, Vec<super::Projection>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiresOpaqueStore {
    /// The generic function whose body carries the duty.
    pub function: String,
    /// The unique IR spelling of the destination root binding.
    ///
    /// The return hook compares it with the returned place's binding. The
    /// per-instance audit does not read it.
    pub root: String,
    /// The destination root's declared type, substituted per instance.
    pub ty: Ty,
    /// The projection from the root to the stored member.
    pub path: Vec<super::Projection>,
    /// The stored value's declared type, substituted per instance.
    pub value: Ty,
    /// The frame-dying backing the stored view reads.
    ///
    /// `None` when the source is caller- or module-backed and the view
    /// survives the frame. `Some(subject)` carries the diagnostic subject,
    /// already quoted for a binding, and `Some("a statement temporary")` for a
    /// value the walk cannot name.
    pub frame_owner: Option<String>,
    /// Every frame-dying backing the stored value may read.
    ///
    /// A conditional contributes one frame per arm, so a later read after any
    /// of them dies is judged. A frame with no binding names a temporary.
    pub frames: Vec<OpaqueFrame>,
    /// The owned source binding whose move waits for the instance.
    ///
    /// A store of an owned place into an opaque member moves the source at an
    /// owned destination and widens it at a view destination. The body records
    /// the source and its later reads; the audit reports the concrete
    /// moved-value error only when the instance's destination owns.
    pub source_ir: Option<String>,
    /// The owned source binding's source name, for the moved-value report.
    pub source_name: Option<String>,
    /// The projection from the owned source binding to the stored value.
    pub source_path: Vec<super::Projection>,
    /// True when the owned source is a non-take parameter.
    ///
    /// Such a source cannot be moved by the concrete rule; the audit reports
    /// `E10034` at the store when the destination owns.
    pub source_param: bool,
    /// The owned sources a conditional store may move.
    ///
    /// A simple owned place keeps `source_ir`/`source_path`; a conditional
    /// records every arm here so a view destination can exempt them all and an
    /// owning destination can report each offending arm.
    pub source_arms: Vec<OpaqueSource>,
    /// Reads of the owned source after the store, for the owned instance.
    pub later_uses: Vec<Span>,
    /// Reads of the destination after a backing's scope ends.
    pub late_uses: Vec<(Span, String)>,
    /// Writes or moves of a backing after the store.
    pub invalidations: Vec<(Span, String)>,
    /// Moves of a backing after the store, for the borrow-conflict report.
    pub moved_owner: Vec<(Span, String)>,
    /// True when a later store replaced this one's view before any read.
    ///
    /// A superseded duty keeps its owned-source judgment and any use already
    /// recorded before the overwrite, but its future view watches end.
    pub superseded: bool,
    /// True when a conditional source has a fresh owned arm.
    ///
    /// A view instance that selects the fresh arm would store a view over a
    /// statement temporary. The store reports the escape at the store when no
    /// later read already reports it.
    pub fresh_arm: bool,
    /// True when the declaration only deferred the view judgment for a
    /// type-parameter value.
    ///
    /// The ordinary maybe-owning store path still runs, so an owning instance
    /// keeps its concrete move judgment. The audit judges only the view
    /// destination and must not repeat the move report.
    pub maybe_view_only: bool,
    /// True when the store is a whole assignment to a `borrow T?` out-slot.
    ///
    /// The out-slot exemption lets the callee replace the incoming owned value;
    /// it is not a field or element store, so a caller-retained container's
    /// field escape does not apply.
    pub whole_out_slot: bool,
    /// The parameter roots a view store may copy its view from.
    ///
    /// A caller-retained container field or element cannot keep a view of a
    /// different parameter's backing: the lend is call-scoped, so the store is
    /// the field-escape rule. The roots are IR spellings for the instance
    /// audit; a root equal to the destination root is a copy within the same
    /// carrier and stays accepted.
    pub parameter_backed_sources: Vec<String>,
    /// The destination root's source name, for the field-escape report.
    pub root_name: String,
    /// True when the destination root is a slot the caller keeps.
    ///
    /// A stored frame-backed view in a caller slot escapes at the store; the
    /// audit reports it there rather than waiting for a return.
    pub caller_slot: bool,
    /// The store site, for the conversion diagnostic.
    pub store_span: Span,
    /// The return site once the destination root is returned.
    pub return_span: Option<Span>,
}

/// One frame-dying backing a stored view reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpaqueFrame {
    /// The backing binding's unique IR spelling, when it names one.
    pub binding: Option<String>,
    /// The backing binding's source name, for the conflict report.
    pub name: Option<String>,
    /// The diagnostic subject, already quoted for a binding.
    pub subject: String,
    /// The source range where the binding's scope closes.
    pub scope_end: Span,
}

/// One emitted specialization of a lifted lambda.
///
/// A lifted function inside a generic declaration is emitted once per enclosing
/// instance. The site names the lifted function and the type arguments are the
/// enclosing instance's arguments, so the emitter can install the same
/// substitution it installs for the declared instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiftedSpecialization {
    /// The lambda site the lifted function was created from.
    pub site: usize,
    /// The enclosing instance's concrete type arguments.
    pub args: Vec<Ty>,
}

/// The instantiation set and copy obligations of a generic program.
///
/// This is the input codegen consumes: the set of concrete function copies to
/// emit, each with a stable deduplication key, the concrete generic structs to
/// emit, the lifted-lambda specializations the generic bodies need, and the
/// copies a generic body owes. A function instance's type arguments are stored
/// as their rendered spellings because the emitter names symbols from them; a
/// struct instance keeps the checked types so the emitter can substitute them
/// into the struct's fields.
#[derive(Clone, Debug, Default)]
pub struct Monomorphization {
    instances: Vec<Instance>,
    /// The same instances as `instances`, for a constant-time duplicate test.
    known_instances: HashSet<Instance>,
    structs: Vec<StructInstance>,
    /// The same instances as `structs`, for a constant-time duplicate test:
    /// the collectors offer every type they meet, nested arguments included.
    known_structs: HashSet<StructInstance>,
    boxes: Vec<Ty>,
    /// The same element types as `boxes`, for a constant-time duplicate
    /// test: a program can box thousands of distinct elements.
    known_boxes: HashSet<Ty>,
    lifted: Vec<LiftedSpecialization>,
    obligations: Vec<CopyObligation>,
    duplicable_requirements: Vec<RequiresDuplicable>,
    element_move_requirements: Vec<RequiresElementMove>,
    not_lend_requirements: Vec<RequiresNotLend>,
    whole_out_slot_requirements: Vec<RequiresWholeOutSlotStore>,
    out_slot_requirements: Vec<RequiresOutSlotPlace>,
    storable_slot_requirements: Vec<RequiresStorableSlot>,
    self_assign_requirements: Vec<RequiresSelfAssign>,
    opaque_store_requirements: Vec<RequiresOpaqueStore>,
    iterable_requirements: Vec<RequiresIterable>,
    view_return_requirements: Vec<RequiresViewReturnCandidates>,
    conditional_narrowing_requirements: Vec<RequiresConditionalArmNarrowing>,
    len_operand_requirements: Vec<RequiresLenOperand>,
    template_placeholder_requirements: Vec<RequiresTemplatePlaceholder>,
    /// The source site the collectors are walking, which a passed
    /// instantiation bound is reported at.
    site: Span,
    /// The first instance that passed an instantiation bound, once one did.
    trip: Option<InstantiationTrip>,
    /// The instance whose body or fields the collectors are expanding, if
    /// any; a bound passed during the expansion is reported against it, not
    /// against a nested argument it happens to record first.
    expanding: Option<String>,
}

/// Where instance collection stopped: the first instance whose type arguments
/// passed an instantiation bound, or that would pass the instance count.
///
/// Recursion that wraps or doubles its type arguments on each round
/// (polymorphic recursion, a struct that names itself at a larger argument)
/// has no finite instance set. Once the collectors pass a bound they record
/// nothing more, so they end, and the ownership stage reports this trip once
/// as `E10305`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstantiationTrip {
    /// The generic function or struct whose instance passed the bound.
    pub name: String,
    /// The site the collectors were walking when it did.
    pub span: Span,
}

impl Monomorphization {
    /// Records an instance, returning true when it was not already present.
    ///
    /// Nothing is recorded (and false is returned) once an instantiation
    /// bound has been passed, or when this instance would pass one; see
    /// [`InstantiationTrip`].
    pub fn record(&mut self, instance: Instance) -> bool {
        if self.trip.is_some() || self.known_instances.contains(&instance) {
            return false;
        }
        if self.passes_bound(&instance.function, &instance.args) {
            return false;
        }
        self.known_instances.insert(instance.clone());
        self.instances.push(instance);
        true
    }

    /// Sets the source site the collectors are walking; an instance that
    /// passes a bound from here is reported at it.
    pub fn set_site(&mut self, span: Span) {
        self.site = span;
    }

    /// Sets the generic function or struct whose instance the collectors are
    /// expanding, or clears it with `None`.
    pub fn set_expanding(&mut self, name: Option<&str>) {
        self.expanding = name.map(str::to_owned);
    }

    /// True once an instance passed an instantiation bound; the collectors
    /// then stop.
    pub fn tripped(&self) -> bool {
        self.trip.is_some()
    }

    /// The first instance that passed an instantiation bound, if one did.
    pub fn trip(&self) -> Option<&InstantiationTrip> {
        self.trip.as_ref()
    }

    /// Records a trip at the current site and returns true when a new
    /// instance of `name` with `args` would pass an instantiation bound: its
    /// type arguments are too deep or too large, or the program would have
    /// more than [`crate::types::MAX_INSTANCES`] instances.
    fn passes_bound(&mut self, name: &str, args: &[Ty]) -> bool {
        let count = self.instances.len() + self.structs.len();
        if count < crate::types::MAX_INSTANCES && crate::types::instance_over_cap(args).is_none() {
            return false;
        }
        self.trip = Some(InstantiationTrip {
            name: self.expanding.clone().unwrap_or_else(|| name.to_owned()),
            span: self.site,
        });
        true
    }

    /// Every distinct instance recorded so far.
    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    /// Records a struct instance, returning true when it was not already
    /// present.
    ///
    /// Like [`Self::record`], nothing is recorded once an instantiation bound
    /// has been passed, or when this instance would pass one.
    pub fn record_struct(&mut self, instance: StructInstance) -> bool {
        if self.trip.is_some() || self.known_structs.contains(&instance) {
            return false;
        }
        if self.passes_bound(&instance.name, &instance.args) {
            return false;
        }
        self.known_structs.insert(instance.clone());
        self.structs.push(instance);
        true
    }

    /// Every distinct struct instance recorded so far.
    pub fn struct_instances(&self) -> &[StructInstance] {
        &self.structs
    }

    /// Records one `Box<T>` element type, returning true when it was new.
    ///
    /// The emitter generates one allocation and one drop helper per element
    /// type, so the set is deduplicated by the concrete element.
    pub fn record_box(&mut self, element: Ty) -> bool {
        if !self.known_boxes.insert(element.clone()) {
            return false;
        }
        self.boxes.push(element);
        true
    }

    /// Every distinct `Box<T>` element type recorded so far.
    pub fn boxes(&self) -> &[Ty] {
        &self.boxes
    }

    /// Records a lifted-lambda specialization, returning true when it was not
    /// already present.
    pub fn record_lifted(&mut self, specialization: LiftedSpecialization) -> bool {
        if self.lifted.iter().any(|known| known == &specialization) {
            return false;
        }
        self.lifted.push(specialization);
        true
    }

    /// Every distinct lifted-lambda specialization recorded so far.
    pub fn lifted_specializations(&self) -> &[LiftedSpecialization] {
        &self.lifted
    }

    /// Records a loop over a still-opaque iterable.
    pub fn require_iterable(&mut self, requirement: RequiresIterable) {
        self.iterable_requirements.push(requirement);
    }

    /// Every recorded opaque-iterable duty.
    pub fn iterable_requirements(&self) -> &[RequiresIterable] {
        &self.iterable_requirements
    }

    /// Records a view-return candidate duty the body owes its instances.
    pub fn require_view_return(&mut self, requirement: RequiresViewReturnCandidates) {
        self.view_return_requirements.push(requirement);
    }

    /// Every recorded view-return candidate duty.
    pub fn view_return_requirements(&self) -> &[RequiresViewReturnCandidates] {
        &self.view_return_requirements
    }

    /// Records a narrowed conditional arm the instance audit must respect.
    pub fn require_conditional_narrowing(&mut self, requirement: RequiresConditionalArmNarrowing) {
        self.conditional_narrowing_requirements.push(requirement);
    }

    /// Every recorded conditional-arm narrowing duty.
    pub fn conditional_narrowing_requirements(&self) -> &[RequiresConditionalArmNarrowing] {
        &self.conditional_narrowing_requirements
    }

    /// Records a `len` operand the instance audit must judge.
    pub fn require_len_operand(&mut self, requirement: RequiresLenOperand) {
        self.len_operand_requirements.push(requirement);
    }

    /// Every recorded `len` operand duty.
    pub fn len_operand_requirements(&self) -> &[RequiresLenOperand] {
        &self.len_operand_requirements
    }

    /// Records a template placeholder the instance audit must judge.
    pub fn require_template_placeholder(&mut self, requirement: RequiresTemplatePlaceholder) {
        self.template_placeholder_requirements.push(requirement);
    }

    /// Every recorded template placeholder duty.
    pub fn template_placeholder_requirements(&self) -> &[RequiresTemplatePlaceholder] {
        &self.template_placeholder_requirements
    }

    /// Records a copy obligation the generic body owes.
    pub fn require_copy(&mut self, obligation: CopyObligation) {
        self.obligations.push(obligation);
    }

    /// Every copy obligation recorded so far.
    pub fn obligations(&self) -> &[CopyObligation] {
        &self.obligations
    }

    /// Records a later-use duplicability duty the generic body owes.
    pub fn require_duplicable(&mut self, requirement: RequiresDuplicable) {
        self.duplicable_requirements.push(requirement);
    }

    /// Every duplicability duty recorded so far.
    pub fn duplicable_requirements(&self) -> &[RequiresDuplicable] {
        &self.duplicable_requirements
    }

    /// Records a borrowed-element move the body owes an instance judgment for.
    pub fn require_element_move(&mut self, requirement: RequiresElementMove) {
        self.element_move_requirements.push(requirement);
    }

    /// Every borrowed-element move duty recorded so far.
    pub fn element_move_requirements(&self) -> &[RequiresElementMove] {
        &self.element_move_requirements
    }

    /// Records a lend move the body owes an instance judgment for.
    pub fn require_not_lend(&mut self, requirement: RequiresNotLend) {
        self.not_lend_requirements.push(requirement);
    }

    /// Every lend-move duty recorded so far.
    pub fn not_lend_requirements(&self) -> &[RequiresNotLend] {
        &self.not_lend_requirements
    }

    /// Records a whole out-slot store duty the generic body owes.
    pub fn require_whole_out_slot_store(&mut self, requirement: RequiresWholeOutSlotStore) {
        self.whole_out_slot_requirements.push(requirement);
    }

    /// Every whole out-slot store duty recorded so far.
    pub fn whole_out_slot_store_requirements(&self) -> &[RequiresWholeOutSlotStore] {
        &self.whole_out_slot_requirements
    }

    /// Records an out-slot place duty the generic body owes.
    pub fn require_out_slot(&mut self, requirement: RequiresOutSlotPlace) {
        self.out_slot_requirements.push(requirement);
    }

    /// Every out-slot place duty recorded so far.
    pub fn out_slot_requirements(&self) -> &[RequiresOutSlotPlace] {
        &self.out_slot_requirements
    }

    /// Records a lend-slot store duty the generic body owes.
    pub fn require_storable_slot(&mut self, requirement: RequiresStorableSlot) {
        self.storable_slot_requirements.push(requirement);
    }

    /// Every lend-slot store duty recorded so far.
    pub fn storable_slot_requirements(&self) -> &[RequiresStorableSlot] {
        &self.storable_slot_requirements
    }

    /// Records a whole-binding self-assign duty the generic body owes.
    pub fn require_self_assign(&mut self, requirement: RequiresSelfAssign) {
        self.self_assign_requirements.push(requirement);
    }

    /// Every whole-binding self-assign duty recorded so far.
    pub fn self_assign_requirements(&self) -> &[RequiresSelfAssign] {
        &self.self_assign_requirements
    }

    /// Records a store into a type-parameter member.
    pub fn require_opaque_store(&mut self, requirement: RequiresOpaqueStore) {
        self.opaque_store_requirements.push(requirement);
    }

    /// Every opaque-member store duty recorded so far.
    pub fn opaque_store_requirements(&self) -> &[RequiresOpaqueStore] {
        &self.opaque_store_requirements
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::span::SourceMap;

    /// `count` nested `W` around `i32`.
    fn wrapped(count: usize) -> Ty {
        let mut ty = Ty::i32_ty();
        for _ in 0..count {
            ty = Ty::struct_with("W", vec![ty]);
        }
        ty
    }

    fn instance(args: Vec<Ty>) -> Instance {
        Instance {
            function: "g".to_owned(),
            args,
        }
    }

    #[test]
    fn should_trip_at_the_site_of_the_first_instance_past_a_bound_and_record_nothing_after() {
        let mut mono = Monomorphization::default();
        let mut sources = SourceMap::new();
        let file = sources.add_file("t.clo".to_owned(), "0123456789".to_owned());
        let first = Span::new(file, 1, 2);
        let crossing = Span::new(file, 5, 9);
        mono.set_site(first);
        assert!(mono.record(instance(vec![wrapped(95)])));
        assert!(!mono.tripped());
        mono.set_site(crossing);
        assert!(!mono.record(instance(vec![wrapped(96)])), "past the depth bound");
        let trip = mono.trip().expect("tripped");
        assert_eq!(trip.name, "g");
        assert_eq!(trip.span, crossing);
        // After the trip nothing more is recorded, even a small instance.
        assert!(!mono.record(instance(vec![Ty::i32_ty()])));
        assert!(!mono.record_struct(StructInstance {
            name: "W".to_owned(),
            args: vec![Ty::i32_ty()],
        }));
        assert_eq!(mono.instances().len(), 1);
        assert_eq!(mono.struct_instances().len(), 0);
        assert_eq!(mono.trip().expect("tripped").span, crossing, "the first trip stays");
    }

    #[test]
    fn should_trip_when_the_program_would_pass_the_instance_count() {
        let mut mono = Monomorphization::default();
        for index in 0..crate::types::MAX_INSTANCES {
            let recorded = mono.record_struct(StructInstance {
                name: format!("S{index}"),
                args: vec![Ty::i32_ty()],
            });
            assert!(recorded, "instance {index} is within the count");
        }
        assert!(!mono.tripped());
        assert!(!mono.record(instance(vec![Ty::i32_ty()])));
        assert_eq!(mono.trip().expect("tripped").name, "g");
    }

    #[test]
    fn should_not_record_a_duplicate() {
        let mut mono = Monomorphization::default();
        assert!(mono.record(instance(vec![Ty::i32_ty()])));
        assert!(!mono.record(instance(vec![Ty::i32_ty()])));
        assert!(!mono.tripped());
        assert_eq!(mono.instances().len(), 1);
    }
}
