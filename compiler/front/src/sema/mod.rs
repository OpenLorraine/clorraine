//! Expression and statement checking.
//!
//! The name stage already proved that every reference resolves; this stage
//! gives each expression and declaration a type and reports the type errors
//! the specification assigns to this layer. It is deliberately a separate
//! scoped walk rather than a symbol graph, because the name stage does not
//! build one.
//!
//! A type the checker cannot model — a standard-library type reached through
//! an import, for example — becomes the opaque `Unknown` type, which accepts
//! every operation. That keeps the partly-implemented standard library and the
//! staged features from cascading into false diagnostics while the modeled
//! subset is checked exactly.
//!
//! Only errors that have no earlier cause are reported: the driver runs this
//! stage after a clean name pass, so a file that already failed resolution
//! never reaches here.

use std::collections::{ BTreeMap, HashMap, BTreeSet };
use std::rc::Rc;

use crate::ast::{Expr, ExprKind, FuncDecl, Item, ScalarType, Type};
use crate::consts::{ConstFolder, ConstResults};
use crate::diag::{Diagnostic, Diagnostics};
use crate::load::{DeclKind, Loaded, Module};
use crate::profile::Profile;
use crate::span::Span;
use crate::types::facts::cycles::{Cycles, Growth};
use crate::types::{ AbiLayout, CaptureInfo, CaptureMode, ClosureSite, Ty, TyKind, TypeTable, PlacePathStep };

pub(crate) mod call;
mod expr;
pub(crate) use expr::formattable;
pub(crate) use expr::intrinsic_message_type_error;
mod init_cycle;
mod items;
pub(crate) use items::too_large_on_its_own;
mod ops;
pub(crate) use ops::{
    numeric_pair_rejected, operator_spelling, ordering_pair_rejected, pointer_arithmetic, rejected_arithmetic_operand, rejected_comparison_operand,
    rejected_unary_operand, unary_operator_spelling,
};
mod stmt;

#[cfg(test)]
mod regressions;
#[cfg(test)]
mod init_tests;
#[cfg(test)]
mod tests;

/// What the type stage hands to the stage that follows it.
///
/// The program-wide type table is kept so a later stage does not rebuild it,
/// and `expr_types` maps every checked expression node to the type it was
/// given. The key is the address of the node in the loaded tree, which is
/// stable because the tree is borrowed immutably for the whole compilation;
/// this lets a later stage reuse the exact types this stage computed instead
/// of inferring them a second time.
pub struct SemaOutput {
    /// Every declared type of the program.
    pub table: TypeTable,
    /// The module constants folded so far, shared by every later constant
    /// folder of the compilation so none folds a constant twice.
    pub const_results: Rc<ConstResults>,
    /// The type of each expression node, keyed by the node's address.
    pub expr_types: HashMap<usize, Ty>,
    /// Call nodes the checker resolved as a type conversion, keyed by the
    /// node's address.
    ///
    /// The ownership stage must not re-derive whether `Direction(2)` is a cast
    /// or a call from the written name alone: a local, a module function, a
    /// global, or an import can shadow the type. The checker already applied
    /// that rule, so the lowering reads this set instead.
    pub type_casts: BTreeSet<usize>,
    /// The `assert` and `panic` calls written as dot calls (`ok.assert(m)`,
    /// `m.panic()`), keyed by the call expression's address.
    ///
    /// The checker judged each as its free form; the ownership stage lowers
    /// each as the free form too, with the receiver as the first argument.
    pub dot_intrinsic_calls: BTreeSet<usize>,
    /// Dot calls to the volatile intrinsics (`p.readVolatile8()`), keyed by
    /// the call expression's address.
    ///
    /// Each is the free form with the receiver as the address operand; the
    /// ownership stage gates and lowers it exactly as that free form.
    pub volatile_dot_calls: BTreeSet<usize>,
    /// The capture list of each capturing lambda accepted at a synchronous C
    /// hook, keyed by the call expression's address.
    ///
    /// The ownership stage materializes each closure at its argument position
    /// and builds the wrapper call from this record; the emitter names the
    /// trampoline and environment stack from it.
    pub hook_calls: BTreeMap<usize, HookCallSite>,
    /// The captured bindings of each capturing lambda, keyed by its site id.
    ///
    /// The ownership and emission stages read this instead of re-deriving the
    /// capture list and its modes from the source.
    pub closures: BTreeMap<usize, ClosureSite>,
    /// The source span of every lambda expression, keyed by its semantic site
    /// id.
    ///
    /// The emitter maps the hook support a capturing hook lambda needs to the
    /// lambda's line through its closure's site id. A lifted function carries
    /// its own lambda span, because the ownership stage numbers a
    /// capture-less lambda's site separately.
    pub lambda_spans: BTreeMap<usize, Span>,
    /// Lambda bodies that return or consume a by-value capture whose type
    /// still mentions a type parameter.
    ///
    /// The declaration cannot decide such a move: the capture copies while
    /// its type is duplicable, but an owning substitution makes the copy
    /// alias the enclosing binding, so the per-instance audit applies the
    /// concrete judgment after substitution.
    pub capture_moves: Vec<CaptureMoveRequirement>,
    /// Value-form member reads whose base is a bare type parameter.
    ///
    /// A member of an opaque base is resolved after substitution: the instance
    /// decides whether the substituted type has the member, so the read stays
    /// accepted at the declaration and the per-instance audit reports the
    /// unknown member exactly as a concrete read would.
    pub opaque_projections: Vec<OpaqueProjection>,
    /// Index reads whose base is a bare type parameter, in check order.
    ///
    /// An index of an opaque base is judged after substitution: the instance
    /// decides the row's extent for a constant index and the run-time guard,
    /// so the read stays accepted at the declaration and the per-instance
    /// audit reports the out-of-range constant exactly as a concrete read
    /// would.
    pub opaque_indexes: Vec<OpaqueIndex>,
    /// Member reads on a bare type parameter used at a concrete destination.
    ///
    /// The declaration cannot judge the read's conversion because the member's
    /// type is unresolved there; the per-instance audit resolves the member
    /// through the matching [`OpaqueProjection`] and applies the concrete
    /// conversion rule.
    pub opaque_member_uses: Vec<OpaqueMemberUse>,
    /// Values whose conversion is deferred to their instance.
    ///
    /// The written source mentions a type parameter or is the null shape, so
    /// the declaration cannot judge the conversion; the per-instance audit
    /// resolves both sides and applies the ordinary conversion (or null)
    /// judgment.
    pub opaque_conversions: Vec<OpaqueConversion>,
    /// Conditionals whose arm agreement is deferred to their instance.
    ///
    /// An arm that still names a type parameter keeps the declaration's
    /// acceptance: the substitution decides whether the two arms agree and
    /// whether a null arm reaches a non-nullable context, so the per-instance
    /// audit re-applies the conditional rule to the resolved arms.
    pub opaque_conditionals: Vec<OpaqueConditional>,
    /// Literal-null comparisons whose other operand still names a parameter.
    ///
    /// The declaration keeps the left-literal spelling legal; each instance
    /// substituting a non-null-capable sibling reports E10012 at the literal
    /// null. The right-literal `x == null` / `x != null` form is the generic
    /// narrowing idiom and is not recorded.
    pub opaque_null_comparisons: Vec<OpaqueNullComparison>,
    /// Comparisons whose operator or operand pairing is judged per instance.
    ///
    /// An operand whose type mentions a type parameter hides whether the
    /// instance supports the operator at all, whether `==` or `!=` pairs a
    /// `bool` with an integer (which TY-1 forbids), and whether an ordering
    /// pair unifies; the per-instance audit substitutes both operands and
    /// reports exactly as the concrete comparison does.
    pub opaque_comparisons: Vec<OpaqueComparison>,
    /// Arithmetic, bitwise, and shift operations with an operand whose type
    /// comes from a type parameter, judged per instance.
    ///
    /// Such an operand has no operator surface at the declaration; each
    /// instance resolves it and applies the concrete operator rule, so an
    /// instance that has no such operator reports exactly as the concrete
    /// expression does.
    pub opaque_arithmetic: Vec<OpaqueArithmetic>,
    /// Outer and inner spans for `unsafe`, `-`, and `~` around an operation
    /// whose type needs an instance. A rejected operation stays rejected
    /// through a wrapper, so a consumer cannot trust its provisional type.
    pub opaque_operation_wrappers: Vec<(Span, Span)>,
    /// Unary `-` and `~` whose operand's type comes from a type parameter,
    /// judged per instance.
    ///
    /// The declaration cannot tell whether the substituted operand is a
    /// number (for `-`) or an integer (for `~`); each instance resolves the
    /// operand and applies the concrete unary rule.
    pub opaque_unaries: Vec<OpaqueUnary>,
    /// Conditions whose operand's type comes from a type parameter, judged
    /// per instance.
    ///
    /// The declaration cannot tell whether the substituted operand is a
    /// `bool`; each instance resolves it and applies the concrete condition
    /// rule (`E10218`).
    pub opaque_conditions: Vec<OpaqueCondition>,
    /// Messages that are judged per instance, keyed by their source site.
    pub(crate) opaque_intrinsic_messages: BTreeMap<IntrinsicMessageSite, OpaqueIntrinsicMessage>,
    /// `switch` scrutinees whose type comes from a type parameter, judged per
    /// instance.
    ///
    /// The declaration cannot tell whether the substituted scrutinee is an
    /// integer, an enum, or `bool`; each instance resolves it and applies the
    /// concrete scrutinee rule (`E10222`).
    pub opaque_switches: Vec<OpaqueSwitch>,
    /// Dot calls whose receiver is a member read on an opaque base, judged
    /// per instance.
    ///
    /// The declaration cannot look the call up on the receiver; each
    /// instance resolves the receiver and applies the concrete lookup's
    /// diagnostics for a non-callable field or a name with no candidate.
    pub opaque_dot_calls: Vec<OpaqueDotCall>,
    /// Array and struct literals, and written types, in a generic function
    /// whose type mentions a type parameter, judged per instance.
    ///
    /// The declaration cannot measure a type that names a type parameter;
    /// each instance substitutes it and reports `E11202` once per site when
    /// the instance type is too large on its own.
    pub opaque_sizes: Vec<OpaqueSize>,
    /// Raw casts whose operand's type is still open at the declaration.
    ///
    /// A cast of an operand typed by a type parameter cannot tell whether the
    /// instance makes it a `Box`, so the per-instance audit substitutes the
    /// operand and reports the reserved pointee-pointer rule. A cast already
    /// typed `Box` is judged at the declaration and is not recorded.
    pub raw_casts: Vec<RawCastRequirement>,
}

/// One raw cast whose operand names a type parameter or is unresolved.
///
/// The declaration cannot reject the cast: a type-parameter instance may be
/// any type, and an unresolved operand — a member read on a parameter, an
/// index, a dereference, a conditional, or an alias of those — may resolve to
/// the box's pointee pointer only through the instance. The per-instance audit
/// resolves the recorded operand shape and applies the same reserved-to-
/// `std.mem` judgment the concrete spelling applies.
pub struct RawCastRequirement {
    /// The enclosing function's name.
    pub function: String,
    /// The written pointee type of the `raw` cast.
    pub target: Ty,
    /// The operand's span, where the concrete cast reports.
    pub span: Span,
    /// The operand's type shape, resolved after substitution.
    pub operand: RawCastOperand,
}

/// One raw cast operand whose declared type is still open.
///
/// The shape mirrors the expression operations that can hide a substituted
/// box: a member read, an index, a raw dereference, a raw pointer's pointee, a
/// conditional, and an alias of another shape. A leaf carries the checked type
/// of the subexpression; a type parameter in a leaf is substituted with the
/// caller's argument. An operation the declaration could not type stays
/// unresolved and keeps the cast accepted. The children share their sub-shapes
/// so a long alias chain stays linear in memory.
#[derive(Clone)]
pub enum RawCastOperand {
    /// A subexpression whose checked type is known, possibly a parameter.
    Type(Ty),
    /// A member read on the resolved base.
    Member(Rc<RawCastOperand>, String),
    /// An index read on the resolved base.
    Index(Rc<RawCastOperand>),
    /// A raw dereference of the resolved base.
    Deref(Rc<RawCastOperand>),
    /// A raw pointer value whose pointee shape is recorded.
    Raw(Rc<RawCastOperand>),
    /// A conditional, whose arms are resolved independently.
    Conditional(Rc<RawCastOperand>, Rc<RawCastOperand>),
    /// A local binding's recorded initializer or assigned shape.
    Alias(Rc<RawCastOperand>),
    /// An operand the declaration could not follow.
    Unknown,
}

/// One capturing lambda accepted at a synchronous C hook.
pub struct HookCall {
    /// The callback's argument position in the `ffi` call.
    pub arg: usize,
    /// The capturing closure's ephemeral type.
    pub closure: crate::types::ClosureTy,
}

/// The original `ffi` signature and accepted callbacks of one hook call.
///
/// The wrapper the ownership stage generates must forward the call unchanged,
/// so the record keeps the declared parameter types and modes and the checked
/// result type in addition to the callback list.
pub struct HookCallSite {
    /// The `ffi` C function's written name.
    pub callee: String,
    /// The declared parameter types in source order.
    pub params: Vec<Ty>,
    /// The declared parameter modes in source order.
    pub modes: Vec<crate::ast::Mode>,
    /// The checked result type in ABI terms.
    pub returns: Ty,
    /// The capturing callbacks, in argument order.
    pub callbacks: Vec<HookCall>,
}

/// A lambda body that returns or consumes a by-value capture whose
/// duplicability is still open.
pub struct CaptureMoveRequirement {
    /// The enclosing function's name.
    pub function: String,
    /// The captured binding's name.
    pub capture: String,
    /// The capture's declared type in terms of the function's type parameters.
    pub ty: Ty,
    /// The projection path from the capture to the moved place.
    ///
    /// An empty path is a whole-capture move; a path names the field or
    /// element the move selects, so the per-instance audit judges the moved
    /// place's substituted type and a duplicable projection stays a copy.
    pub path: Vec<PlacePathStep>,
    /// The store destination when the record comes from an assignment.
    ///
    /// A store only consumes its value when the destination owns it: a
    /// duplicable destination copies the value in — a view widening is the
    /// case — so the audit leaves those stores accepted. A return or a `take`
    /// argument always consumes, so its record carries no destination.
    pub dest: Option<Ty>,
    /// True when the moved capture is a borrowed one.
    ///
    /// Only a borrowed capture is moved out of the caller's storage, so only
    /// that mode is unsound at a non-nullable destination; a copy capture
    /// owns its value and follows the ordinary duplicability rule.
    pub borrow: bool,
    /// The returning or consuming site.
    pub span: Span,
}

/// One value-form member read on a bare type parameter.
///
/// The declaration cannot resolve the member: the substitution may be any
/// type, so the read records this duty and the per-instance audit resolves it
/// through the concrete type argument.
pub struct OpaqueProjection {
    /// The enclosing function's name.
    pub function: String,
    /// The base's declared type, still mentioning the parameter; unknown when
    /// the base is a local with an `origin`.
    pub ty: Ty,
    /// The member read a local base was initialized from, when the read goes
    /// through such a local (`let d = c.v; d.v`): the read's member and the
    /// span of its own recorded projection.
    ///
    /// An inferred local takes its type from its initializer, so the instance
    /// resolves that read first and walks the path from its type. The local's
    /// later assignments do not change it.
    pub origin: Option<(String, Span)>,
    /// The members the read names from the base, in order: `["v", "v"]` for
    /// `c.v.v` on `c: U`. The whole path is resolved per instance, because
    /// the declaration cannot type any step after the first.
    pub path: Vec<String>,
    /// The whole path's steps in order: each member access, and each index
    /// step between them (`c.v[1].w` is member `v`, an index, member `w`).
    ///
    /// Each step records whether it sits inside an `unsafe` wrapper. A
    /// wrapper covers only the access it wraps, so `(unsafe c.v).v` has the
    /// first access inside it and the second outside; a substituted raw
    /// pointer reached by a step outside `unsafe` still needs the gate.
    pub steps: Vec<ProjectionStep>,
    /// The whole read's span, for the diagnostic. The arithmetic, comparison,
    /// and literal audits find the projection by this exact span and the
    /// path's final member; the member-use and conditional-arm audits match
    /// its start.
    pub span: Span,
}

/// One step of an opaque read's path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectionStep {
    /// A member access, and whether it sits inside an `unsafe` wrapper.
    Member { name: String, in_unsafe: bool },
    /// An index step: whether it sits inside an `unsafe` wrapper, the index's
    /// folded constant when it has one, and the spans of the indexed value
    /// and of the index, where the concrete index rules report.
    Index {
        in_unsafe: bool,
        constant: Option<i128>,
        base: Span,
        index: Span,
    },
}

impl OpaqueProjection {
    /// A read of one member on an opaque base (or, with `origin`, on a local
    /// initialized from another such read).
    pub(crate) fn new(
        function: String,
        ty: Ty,
        origin: Option<(String, Span)>,
        member: &str,
        in_unsafe: bool,
        span: Span,
    ) -> Self {
        Self {
            function,
            ty,
            origin,
            path: vec![member.to_owned()],
            steps: vec![ProjectionStep::Member {
                name: member.to_owned(),
                in_unsafe,
            }],
            span,
        }
    }

    /// Extends the read by one member access.
    pub(crate) fn push_member(&mut self, member: &str, in_unsafe: bool) {
        self.path.push(member.to_owned());
        self.steps.push(ProjectionStep::Member {
            name: member.to_owned(),
            in_unsafe,
        });
    }

    /// Extends the read by one index step.
    pub(crate) fn push_index(&mut self, in_unsafe: bool, constant: Option<i128>, base: Span, index: Span) {
        self.steps.push(ProjectionStep::Index {
            in_unsafe,
            constant,
            base,
            index,
        });
    }

    /// Removes the read's final member access, which a dot call named.
    pub(crate) fn pop_member(&mut self) {
        if matches!(self.steps.last(), Some(ProjectionStep::Member { .. })) {
            self.steps.pop();
            self.path.pop();
        }
    }

    /// The final member of the path: the member the whole read names.
    pub fn member(&self) -> &str {
        self.path.last().map(String::as_str).unwrap_or_default()
    }
}

/// One value-form member read on a bare type parameter used at a destination.
///
/// The read's span identifies its recorded [`OpaqueProjection`], which carries
/// the base's declared type: the audit substitutes both and reports the frozen
/// conversion when the resolved member cannot reach the destination.
pub struct OpaqueMemberUse {
    /// The enclosing function's name.
    pub function: String,
    /// The member's spelling.
    pub name: String,
    /// The value's span, where the conversion report lands.
    pub span: Span,
    /// The read's own span, whose start identifies its recorded projection;
    /// it differs from `span` when the value wraps the read in `unsafe`.
    pub read: Span,
    /// The destination the read must convert to.
    pub expected: Ty,
    /// True when the read sits at a destination slot or a return, the only
    /// positions the frozen rules let the sanctioned view pointer conversion
    /// reach. Every other position reports the frozen conversion rule.
    pub sanctioned: bool,
    /// The written root binding name, when the read is rooted at one.
    ///
    /// The possible-null rule names the root binding as the concrete spelling
    /// does; a read rooted at a call or a literal has no name, so its null
    /// judgment stays with the conversion rule.
    pub base: Option<String>,
}

/// One value whose conversion is deferred to its instance.
///
/// The written source mentions a type parameter or is the null shape, so the
/// declaration cannot judge the conversion: the instance audit substitutes the
/// instance's arguments and applies the ordinary conversion (or null)
/// judgment to the resolved source and destination.
pub struct OpaqueConversion {
    /// The enclosing function's name.
    pub function: String,
    /// The written source's type.
    pub source: Ty,
    /// The destination the value must convert to.
    pub expected: Ty,
    /// The value's span.
    pub span: Span,
    /// The literal the source wrote, when it wrote one.
    ///
    /// A literal takes the destination's type exactly where its concrete twin
    /// converts, so the audit applies that judgment to the resolved
    /// destination.
    pub literal: Option<ConversionLiteral>,
    /// True when the destination is a `borrow` slot whose declared type still
    /// mentions a parameter.
    ///
    /// Its instances split: a nullable substitution belongs to the out-slot
    /// place duty, while a non-nullable one keeps the ordinary conversion
    /// report.
    pub borrow_slot: bool,
    /// Set when the value is an integer literal written as an operand next to
    /// an operand whose type is a bare type parameter; `None` for every other
    /// deferred value.
    ///
    /// Such a literal takes the parameter's type, so each instance judges it
    /// exactly where its concrete twin would: the fit at an integer instance,
    /// the `bool`/integer pairing of `==` and `!=` at a `bool` instance, and
    /// nothing at any other instance (a float compares it by value).
    pub operand: Option<LiteralOperand>,
    /// Set when the literal operand stands beside a member read on an opaque
    /// base (`c.v == 1` with `c: U`): the member's name and the span of the
    /// read's recorded projection.
    ///
    /// The destination is then that member's type at each instance, resolved
    /// through the read's projection, and `expected` is unknown.
    pub expected_member: Option<(String, Span)>,
    /// The span of the other operand of the operator the literal is an
    /// operand of, when the literal was written beside one.
    ///
    /// When an instance rejects that operand's operation without giving it a
    /// type (a `+ - * /` whose operands have no such operator), the concrete
    /// checker has no operand type to pair the literal with, so the literal's
    /// `bool` pairing report depends on that rejection and is not made.
    pub sibling: Option<Span>,
    /// True when the literal fits its own default type: `i32` for a decimal
    /// literal (judged by its negated value when it is negated), and the full
    /// unsigned 32-bit width for a hex or binary literal. Always true for a
    /// value that is not an integer literal.
    ///
    /// A literal beside an operation an instance rejects without a type keeps
    /// that default type, so this is the only fit judged there.
    pub fits_default: bool,
    /// True for the innermost `-literal` of a hex or binary literal under a
    /// further `-` (`- -0xFFFFFFFF`) written beside a bare type-parameter
    /// operand or a member read on an opaque base, whose negated value does
    /// not fit `i32`.
    ///
    /// The whole operand is no literal, so an integer or `bool` instance
    /// types it as the `i32` value it is, exactly as the concrete operand,
    /// and judges nothing here. Only a float instance judges this record:
    /// beside a float the concrete checker judges the inner negation by its
    /// value, so it reports `E10202` at that negation.
    pub float_only: bool,
}

/// The operator an integer literal is an operand of, when its type comes from
/// a type-parameter operand beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiteralOperand {
    /// `==` or `!=`: a `bool` instance rejects the integer literal (TY-1).
    Equality,
    /// Any other binary or compound-assignment operator.
    Other,
}

/// The literal a deferred conversion wrote.
///
/// The audit judges the resolved destination against the written value, so it
/// carries the value itself, not just its kind.
pub enum ConversionLiteral {
    /// An integer literal's value.
    Int(i128),
    /// A float literal's value.
    Float(f64),
}

/// One conditional whose arm agreement is deferred to its instance.
///
/// The declaration cannot judge a conditional whose arms still mention a type
/// parameter: the substitution decides whether the resolved arms agree. The
/// audit applies the same rule the declaration applies to concrete arms, and
/// reports the null rule when a resolved arm is the null shape in a
/// non-nullable sibling context.
pub struct OpaqueConditional {
    /// The enclosing function's name.
    pub function: String,
    /// The then arm's declared type.
    pub then_ty: Ty,
    /// The else arm's declared type.
    pub else_ty: Ty,
    /// The then arm's span, for the null-arm report.
    pub then_span: Span,
    /// The else arm's span, for the conversion and null-arm reports.
    pub else_span: Span,
    /// The then arm's final member spelling, when it is a member read.
    ///
    /// A dotted or postfix chain records one projection per segment at the
    /// same written span, so the instance resolves only the projection naming
    /// this member, never an inner prefix of a longer chain.
    pub then_member: Option<String>,
    /// The else arm's final member spelling, when it is a member read.
    pub else_member: Option<String>,
    /// The span whose start identifies the then arm's recorded read: the arm
    /// itself, or the read an `unsafe` wrapper around it holds.
    pub then_read: Span,
    /// The span whose start identifies the else arm's recorded read.
    pub else_read: Span,
    /// The then arm's written root binding, for the possible-null report.
    pub then_base: Option<String>,
    /// The else arm's written root binding, for the possible-null report.
    pub else_base: Option<String>,
    /// The whole conditional's span, for the destination conversion.
    pub span: Span,
    /// True when the conditional sits directly in a condition position.
    ///
    /// The instance audit then owns the frozen E10218 report for a non-bool
    /// settlement, exactly as the concrete twin's `require_bool` does, and
    /// suppresses the null-arm report for that site.
    pub condition: bool,
    /// True when a logical operand also judges the condition.
    ///
    /// The instance keeps the null-arm report for this shape, so the
    /// generic conditional reproduces the concrete twin's E10218 + E10012
    /// pair.
    pub judged_operand: bool,
    /// The destination the conditional must convert to, when one is known.
    ///
    /// A let, return, field, or call-argument destination is recorded here so
    /// the instance judges the resolved result exactly as the concrete twin's
    /// destination does. `None` means the conditional sits in a position with
    /// no destination of its own.
    pub expected: Option<Ty>,
    /// True when the declaration already reported a null arm at a concrete
    /// destination, so the instance must not report it a second time.
    pub null_reported: bool,
}

/// A literal-null comparison whose other operand still names a parameter.
///
/// The declaration cannot tell whether the instance's type is null-capable, so
/// the left-literal comparison stays legal there. The per-instance audit
/// substitutes the sibling and applies the concrete E10012 rule at the null
/// literal. The right-literal `x == null` / `x != null` form is the generic
/// narrowing idiom and is not recorded.
pub struct OpaqueNullComparison {
    /// The enclosing function's name.
    pub function: String,
    /// The non-null operand's declared type.
    pub other_ty: Ty,
    /// The literal null's span.
    pub null_span: Span,
}

/// One comparison whose operand types mention a type parameter, or that has
/// a member read on an opaque base as an operand.
///
/// The instance judges whether its operands support the operator and, for
/// an ordering, whether a numeric pair unifies. An integer literal operand
/// keeps its own [`OpaqueConversion`], which alone judges the literal's fit
/// and its `bool`/integer pairing, so each report has exactly one owner.
pub struct OpaqueComparison {
    /// The enclosing function's name.
    pub function: String,
    /// The comparison operator: `==`, `!=`, `<`, `<=`, `>`, or `>=`.
    pub op: crate::ast::BinaryOp,
    /// The left operand: its declared type, or a member read on an opaque
    /// base resolved per instance through its projection.
    pub left: OpaqueOperand,
    /// The right operand, in the same form.
    pub right: OpaqueOperand,
}

/// One operand of an [`OpaqueArithmetic`] operation, an
/// [`OpaqueComparison`], or an [`OpaqueUnary`].
pub struct OpaqueOperand {
    /// The operand's declared type; unknown for a member read on an opaque
    /// base.
    pub ty: Ty,
    /// The member a read on an opaque base names, with the read's own span:
    /// the instance resolves it through the [`OpaqueProjection`] recorded at
    /// exactly that span (the operand may be wider by its parentheses).
    pub member: Option<(String, Span)>,
    /// The operand's span, where a report lands.
    pub span: Span,
    /// True when the operand is an integer literal.
    ///
    /// A literal takes its sibling's type where the concrete operator gives
    /// it one, and its own conversion record judges its fit, so an instance
    /// never judges a literal operand as a written value of its declared
    /// type.
    pub literal: bool,
}

/// One unary `-` or `~` whose operand's type comes from a type parameter.
pub struct OpaqueUnary {
    /// The enclosing function's name.
    pub function: String,
    /// The operator: `UnaryOp::Neg` or `UnaryOp::BitNot`.
    pub op: crate::ast::UnaryOp,
    /// The operand: a type-parameter value, or a member read on an opaque
    /// base resolved per instance through its projection.
    pub operand: OpaqueOperand,
}

/// One place in a generic function that builds a value, or writes a type,
/// whose type mentions a type parameter: an array or struct literal
/// (`W2<T> {}`), or a type written in the signature or the body (a return
/// type, `let w: W2<T>;`, `make<W2<T>>()`, `sizeof(W2<T>)`).
pub struct OpaqueSize {
    /// The enclosing function's name.
    pub function: String,
    /// The literal, or the written type, where the report sits.
    pub span: Span,
    /// The type at the declaration, substituted per instance.
    pub ty: Ty,
    /// True for a written type, whose written parts are judged with it; a
    /// literal judges only the value it builds, since its type arguments are
    /// written types of their own.
    pub written: bool,
    /// The name of the profile whose size limit is judged.
    pub profile: &'static str,
}

/// One condition whose operand's type comes from a type parameter: the
/// condition of an `if`, a loop, a `?:`, or an `assert`, an operand of `&&`
/// or `||`, or the operand of `!`.
pub struct OpaqueCondition {
    /// The enclosing function's name.
    pub function: String,
    /// The condition operand: a type-parameter value, or a value with the
    /// type of a member read on an opaque base, resolved per instance.
    pub operand: OpaqueOperand,
    /// Span of the operation inside a transparent wrapper, or the operand's
    /// own span when the operand does not compute a recorded operation.
    pub value: Span,
}

/// A message site shared by semantic typing and the ownership flow walk.
pub(crate) type IntrinsicMessageSite = (crate::span::FileId, u32, u32);

/// One `assert` or `panic` message that needs a concrete instance.
pub(crate) struct OpaqueIntrinsicMessage {
    /// Enclosing generic function.
    pub function: String,
    /// Type, projection, and diagnostic location of the written message.
    pub operand: OpaqueOperand,
    /// Operation site inside any `unsafe` wrapper, or the message site.
    pub value: Span,
    /// Free `panic` accepts a raw pointer as a compatibility spelling.
    pub allows_raw: bool,
    /// Written name used in a possible-null diagnostic.
    pub name: String,
    /// An existing parameter-typed dot receiver must be Boolean before its
    /// instance judges the message.
    pub condition: Option<Ty>,
}

/// One `switch` whose scrutinee's type comes from a type parameter.
pub struct OpaqueSwitch {
    /// The enclosing function's name.
    pub function: String,
    /// The scrutinee: a type-parameter value, or a value with the type of a
    /// member read on an opaque base, resolved per instance.
    pub operand: OpaqueOperand,
    /// The scrutinee's span inside any `unsafe` wrapper, where the operation
    /// the scrutinee computes is recorded.
    pub value: Span,
    /// The spans of the `case` labels. An instance that rejects the
    /// scrutinee does not judge them, as the concrete `switch` does not.
    pub labels: Vec<Span>,
    /// The scrutinee's shape, when it is a call, a dot call, a conditional,
    /// a negation, an index, or an operation over such values, so each
    /// instance can type it as the concrete scrutinee is typed.
    pub shape: Option<ScrutineeShape>,
}

/// How deep a scrutinee's shape is recorded and resolved: a deeper part is
/// unknown, so the instance leaves the scrutinee unjudged rather than
/// recursing without bound.
pub const SCRUTINEE_SHAPE_DEPTH_LIMIT: usize = 256;

/// The shape of a generic `switch` scrutinee that an instance types.
///
/// Each node keeps what the instance needs to type it: a read keeps its
/// opaque operand, a call keeps its callee's declared signature, and a
/// concrete value keeps its type.
pub enum ScrutineeShape {
    /// A value with a concrete or type-parameter type.
    Typed(Ty),
    /// A member read on an opaque base, or a value whose type is a type
    /// parameter.
    Operand(OpaqueOperand),
    /// A numeric literal, which takes its sibling operand's type.
    Literal,
    /// A call of a function: its type parameters, declared parameter types,
    /// and declared return type, with the arguments' shapes. A dot call is a
    /// call with the receiver first.
    Call {
        /// The callee's type parameter names.
        type_params: Vec<String>,
        /// The callee's declared parameter types.
        params: Vec<Ty>,
        /// The callee's declared return type.
        returns: Ty,
        /// The arguments, the receiver first for a dot call.
        args: Vec<ScrutineeShape>,
    },
    /// A conditional, typed by both arms.
    Conditional(Box<ScrutineeShape>, Box<ScrutineeShape>),
    /// A `-` or `~`, typed by its operand.
    Negate(Box<ScrutineeShape>),
    /// An element of an array or view.
    Index(Box<ScrutineeShape>),
    /// An arithmetic, bitwise, or shift operation.
    Arithmetic {
        /// The operation's span, where the arithmetic audit records an
        /// instance's rejection and the type it recovers.
        span: Span,
        /// True for a shift, which takes its left operand's type.
        shift: bool,
        /// The left operand.
        left: Box<ScrutineeShape>,
        /// The right operand.
        right: Box<ScrutineeShape>,
    },
    /// A value the instance cannot type.
    Unknown,
}

impl ScrutineeShape {
    /// True when the shape's type depends on the instance.
    pub fn is_opaque(&self) -> bool {
        match self {
            Self::Typed(ty) => ty.is_param() || crate::types::contains_param(ty),
            Self::Operand(_) => true,
            Self::Literal | Self::Unknown => false,
            Self::Call { args, .. } => args.iter().any(Self::is_opaque),
            Self::Conditional(left, right) => left.is_opaque() || right.is_opaque(),
            Self::Negate(inner) | Self::Index(inner) => inner.is_opaque(),
            Self::Arithmetic { left, right, .. } => left.is_opaque() || right.is_opaque(),
        }
    }
}

/// One dot call whose receiver is a member read on an opaque base
/// (`c.v.get()`, `(c.v).get()`, or `d.get()` with `let d = c.v;`).
///
/// The instance resolves the receiver and repeats the concrete lookup: a
/// field wins (a non-callable one reports `E10309`), then a candidate
/// function; a name with no candidate at all reports `E10212`. Whether a
/// candidate accepts the receiver is not judged here.
pub struct OpaqueDotCall {
    /// The enclosing function's name.
    pub function: String,
    /// The calling module, whose own functions reach a receiver type it
    /// declares.
    pub module: String,
    /// The receiver read's member and the span of its recorded projection.
    pub receiver: (String, Span),
    /// The called name.
    pub name: String,
    /// True when the caller sees a free function of that name that takes a
    /// receiver, which the concrete lookup tries before the receiver's module.
    pub free_candidate: bool,
    /// The callee's span, where the concrete lookup reports.
    pub span: Span,
    /// True when the call is recorded as the `assert` intrinsic: an instance
    /// whose receiver has a callable field of that name cannot call it,
    /// because the call is lowered as the intrinsic at every instance.
    pub intrinsic: bool,
}

/// One arithmetic, bitwise, or shift operation with an operand whose type
/// comes from a type parameter.
pub struct OpaqueArithmetic {
    /// The enclosing function's name.
    pub function: String,
    /// The operator.
    pub op: crate::ast::BinaryOp,
    /// The whole operation as an operand or a value is spanned, its
    /// parentheses included.
    pub span: Span,
    /// The left operand.
    pub left: OpaqueOperand,
    /// The right operand.
    pub right: OpaqueOperand,
    /// True when the operation sits inside `unsafe`, where pointer
    /// arithmetic is allowed; a lambda body inherits its enclosing block's.
    pub in_unsafe: bool,
    /// True when the operation is a compound assignment (`z += n`): the left
    /// operand is the target, and the result is stored back into it.
    pub compound: bool,
}

/// The arm types of one checked conditional.
///
/// A generic call types its arguments before its type arguments are inferred,
/// so a conditional argument's null arm cannot face the destination then. The
/// recorded arms let the call site attach the destination once the parameter
/// is resolved, without walking the expression a second time.
pub struct ConditionalArms {
    /// The enclosing function's name, when the conditional sits in one.
    pub function: Option<String>,
    /// The then arm's checked type.
    pub then_ty: Ty,
    /// The else arm's checked type.
    pub else_ty: Ty,
    /// The then arm's span.
    pub then_span: Span,
    /// The else arm's span.
    pub else_span: Span,
    /// The then arm's final member spelling, when it is a member read.
    ///
    /// A dotted or postfix member chain on a type parameter records one
    /// projection per segment, all at the same written span. The instance must
    /// resolve only the projection that names the arm's final member, not an
    /// inner prefix of a longer chain.
    pub then_member: Option<String>,
    /// The else arm's final member spelling, when it is a member read.
    pub else_member: Option<String>,
    /// The span whose start identifies the then arm's recorded read: the arm
    /// itself, or the read an `unsafe` wrapper around it holds.
    pub then_read: Span,
    /// The span whose start identifies the else arm's recorded read.
    pub else_read: Span,
    /// The then arm's written root binding, for the possible-null report.
    pub then_base: Option<String>,
    /// The else arm's written root binding, for the possible-null report.
    pub else_base: Option<String>,
    /// The whole conditional's span.
    pub span: Span,
    /// True when the conditional sits directly in a condition position.
    pub condition: bool,
    /// True when a logical operand also judges the condition.
    pub judged_operand: bool,
    /// The destination the conditional must convert to, when one is known.
    pub destination: Option<Ty>,
    /// True when an arm still names a type parameter, so the instance must
    /// decide the agreement.
    pub opaque: bool,
    /// True when the declaration already reported a null arm.
    pub null_reported: bool,
}

/// One index read on a bare type parameter.
///
/// The declaration cannot judge the bounds: the substitution may be any type,
/// so the read records this duty and the per-instance audit resolves it
/// through the concrete row type.
pub struct OpaqueIndex {
    /// The enclosing function's name.
    pub function: String,
    /// The base's declared type, still mentioning the parameter.
    pub ty: Ty,
    /// The constant index the source wrote, when it wrote one.
    pub constant: Option<i128>,
    /// The base's span: the non-indexable and null rules report there,
    /// exactly as the concrete spelling does.
    pub span: Span,
    /// The index's span: the constant range rule reports there.
    pub index_span: Span,
    /// The base's written root name when it is a plain binding, so the null
    /// rule names the value as the concrete spelling does.
    pub base: Option<String>,
}

/// Checks every module of the loaded program and records the result.
pub fn check(loaded: &Loaded, profile: Profile, diagnostics: &mut Diagnostics) -> SemaOutput {
    let table = TypeTable::build(loaded, AbiLayout::for_profile(profile));
    // The table keeps the simple-name key for the emitter; the collision is
    // reported here, once, at the second module's declaration. The same-module
    // duplicate is the loader's declaration error and is not repeated.
    for (name, module, span) in table.cross_module_struct_collisions() {
        diagnostics.push(
            Diagnostic::error(
                "E11101",
                format!("duplicate declaration of '{name}' in module '{module}'"),
                span,
            )
            .with_help("remove one declaration; declaration merging forbids duplicates"),
        );
    }
    for (name, module, span) in table.cross_module_handle_collisions() {
        diagnostics.push(
            Diagnostic::error(
                "E11101",
                format!("duplicate declaration of '{name}' in module '{module}'"),
                span,
            )
            .with_help("remove one declaration; declaration merging forbids duplicates"),
        );
    }
    // A global initializer cycle has no valid initialization order, so it is
    // reported before the per-module type checks that would consume the order.
    init_cycle::check(loaded, diagnostics);
    // By-value cycles are a property of the whole declaration graph, found
    // once; each struct's check reports the cycle it heads.
    let cycles = Cycles::find(&table, loaded);
    let growth = Growth::default();
    let mut expr_types: HashMap<usize, Ty> = HashMap::new();
    let mut type_casts: BTreeSet<usize> = BTreeSet::new();
    let mut dot_intrinsic_calls: BTreeSet<usize> = BTreeSet::new();
    let mut volatile_dot_calls: BTreeSet<usize> = BTreeSet::new();
    let mut closures: BTreeMap<usize, ClosureSite> = BTreeMap::new();
    let mut lambda_spans: BTreeMap<usize, Span> = BTreeMap::new();
    let mut capture_moves: Vec<CaptureMoveRequirement> = Vec::new();
    let mut opaque_projections: Vec<OpaqueProjection> = Vec::new();
    let mut opaque_indexes: Vec<OpaqueIndex> = Vec::new();
    let mut opaque_member_uses: Vec<OpaqueMemberUse> = Vec::new();
    let mut opaque_conversions: Vec<OpaqueConversion> = Vec::new();
    let mut opaque_conditionals: Vec<OpaqueConditional> = Vec::new();
    let mut opaque_null_comparisons: Vec<OpaqueNullComparison> = Vec::new();
    let mut opaque_comparisons: Vec<OpaqueComparison> = Vec::new();
    let mut opaque_arithmetic: Vec<OpaqueArithmetic> = Vec::new();
    let mut opaque_operation_wrappers: Vec<(Span, Span)> = Vec::new();
    let mut opaque_unaries: Vec<OpaqueUnary> = Vec::new();
    let mut opaque_conditions: Vec<OpaqueCondition> = Vec::new();
    let mut opaque_intrinsic_messages = BTreeMap::new();
    let mut opaque_switches: Vec<OpaqueSwitch> = Vec::new();
    let mut opaque_dot_calls: Vec<OpaqueDotCall> = Vec::new();
    let mut opaque_sizes: Vec<OpaqueSize> = Vec::new();
    let mut raw_casts: Vec<RawCastRequirement> = Vec::new();
    let mut hook_calls: BTreeMap<usize, HookCallSite> = BTreeMap::new();
    // Lambda site ids are program-global and deterministic: they count the
    // lambda expressions in source order across every module, so the same
    // program always names the same lifted function and environment.
    let mut next_closure_id = 0usize;
    // Every constant folder of the compilation shares one result table, so a
    // module constant is folded once however many modules and stages read it.
    let const_results = Rc::new(ConstResults::default());
    for module in loaded.modules.values() {
        let mut checker = Checker::new(
            module,
            &table,
            loaded,
            profile,
            diagnostics,
            next_closure_id,
            (&cycles, &growth),
            &const_results,
        );
        checker.check_module();
        next_closure_id = checker.next_closure_id;
        closures.extend(checker.closures.drain(..).map(|site| (site.id, site)));
        lambda_spans.extend(checker.lambda_spans.drain(..));
        capture_moves.extend(checker.capture_moves.drain(..));
        opaque_projections.extend(checker.opaque_projections.drain(..));
        opaque_indexes.extend(checker.opaque_indexes.drain(..));
        opaque_member_uses.extend(checker.opaque_member_uses.drain(..));
        opaque_conversions.extend(checker.opaque_conversions.drain(..));
        opaque_conditionals.extend(checker.opaque_conditionals.drain(..));
        opaque_null_comparisons.extend(checker.opaque_null_comparisons.drain(..));
        opaque_comparisons.extend(checker.opaque_comparisons.drain(..));
        opaque_arithmetic.extend(checker.opaque_arithmetic.drain(..));
        opaque_operation_wrappers.append(&mut checker.opaque_operation_wrappers);
        opaque_unaries.extend(checker.opaque_unaries.drain(..));
        opaque_conditions.extend(checker.opaque_conditions.drain(..));
        opaque_intrinsic_messages.append(&mut checker.opaque_intrinsic_messages);
        opaque_switches.extend(checker.opaque_switches.drain(..));
        opaque_dot_calls.extend(checker.opaque_dot_calls.drain(..));
        opaque_sizes.extend(checker.opaque_sizes.drain(..));
        raw_casts.extend(checker.raw_casts.drain(..));
        merge_hook_calls(&mut hook_calls, std::mem::take(&mut checker.hook_calls));
        expr_types.extend(checker.recorded.drain(..));
        type_casts.extend(std::mem::take(&mut checker.type_casts));
        dot_intrinsic_calls.extend(std::mem::take(&mut checker.dot_intrinsic_calls));
        volatile_dot_calls.extend(std::mem::take(&mut checker.volatile_dot_calls));
    }
    SemaOutput {
        table,
        const_results,
        expr_types,
        type_casts,
        dot_intrinsic_calls,
        volatile_dot_calls,
        hook_calls,
        closures,
        lambda_spans,
        capture_moves,
        opaque_projections,
        opaque_indexes,
        opaque_member_uses,
        opaque_conversions,
        opaque_conditionals,
        opaque_null_comparisons,
        opaque_comparisons,
        opaque_arithmetic,
        opaque_operation_wrappers,
        opaque_unaries,
        opaque_conditions,
        opaque_intrinsic_messages,
        opaque_switches,
        opaque_dot_calls,
        opaque_sizes,
        raw_casts,
    }
}

/// Merges a module checker's hook records into the program-wide map.
///
/// A generic body and the per-instance audit may visit one call twice; the
/// argument index identifies the callback, so a repeated visit updates the
/// closure instead of duplicating it.
fn merge_hook_calls(
    into: &mut BTreeMap<usize, HookCallSite>,
    from: BTreeMap<usize, HookCallSite>,
) {
    for (site, mut incoming) in from {
        match into.get_mut(&site) {
            Some(existing) => {
                for callback in incoming.callbacks.drain(..) {
                    if !existing
                        .callbacks
                        .iter()
                        .any(|current| current.arg == callback.arg)
                    {
                        existing.callbacks.push(callback);
                    }
                }
                existing.callbacks.sort_by_key(|callback| callback.arg);
            }
            None => {
                into.insert(site, incoming);
            }
        }
    }
}

/// A local or parameter binding: its checked type and lend-ness.
struct Binding {
    /// The type the name has.
    ty: Ty,
    /// True when the binding is a writable lend: a `borrow` parameter or a
    /// borrowed lambda capture. A store into a lend destination writes
    /// through the caller's storage, which is what makes an owning move out
    /// of a capture unsound there.
    lend: bool,
    /// The recorded shape of the latest lexically checked initializer or
    /// whole-local store whose type is unresolved.
    ///
    /// A later raw cast through the binding follows this shape after the
    /// instance substitutes its parameters, so a box reached through a local
    /// alias still meets the reserved pointee-pointer rule. The shape is shared
    /// so a chain of aliases does not duplicate the tree. The record is
    /// flow-insensitive: a branch or a later partial store does not merge its
    /// shape with this one.
    origin: Option<Rc<RawCastOperand>>,
    /// The member read on an opaque base an inferred local was initialized
    /// from, as its member and the span of its recorded projection.
    ///
    /// The local's type is that read's type at each instance, so a member read
    /// through the local is resolved from it. Unlike `origin`, an assignment
    /// never replaces it: an inferred binding's type comes from its
    /// initializer alone.
    provenance: Option<(String, Span)>,
    /// The enum type an inferred local is judged as, when its initializer is
    /// an imported or module-qualified enum member (or a value judged as
    /// one) whose recorded type stays unknown.
    ///
    /// The recorded type is what the ownership stage and the emitter read, so
    /// it is left unknown; the checker's own judgments of the local's reads
    /// use this type instead, as they would for a module-local enum.
    judged: Option<Ty>,
}

/// True when a binding's type is open enough that a raw cast through it needs
/// the recorded operand shape.
///
/// An unresolved value has no type at all. A raw pointer whose pointee is
/// unresolved carries a shape for what a dereference yields, so an address-of
/// local can still be followed after substitution.
pub(super) fn needs_raw_cast_origin(ty: &Ty) -> bool {
    if ty.is_unknown() {
        return true;
    }
    match &ty.kind {
        TyKind::Raw(inner) => inner.is_unknown() || crate::types::contains_param(inner),
        _ => false,
    }
}

/// Checks one module against the program-wide type table.
struct Checker<'a, 'd> {
    /// Integer literals typed so far without a context and whose value does
    /// not fit their default `i32` (a hex or binary literal: wider than the
    /// full unsigned 32 bits it may use), by span. An entry is removed when a later
    /// step gives the literal a type of its own (an operand that adapts, a
    /// cast, a generic instance); the entries left when a statement or an
    /// item is checked are reported there. See [`Checker::flush_pending_defaults`].
    pending_defaults: Vec<Span>,
    /// The module being checked.
    module: &'a Module,
    /// Every loaded module, for imported-declaration lookups.
    loaded: &'a Loaded,
    /// Every declared type of the program.
    table: &'a TypeTable,
    /// Folds the constant expressions of this module.
    folder: ConstFolder<'a>,
    /// Lexical scopes from outermost to innermost.
    scopes: Vec<BTreeMap<String, Binding>>,
    /// Type parameters of the function currently being checked.
    type_params: Vec<String>,
    /// Names of the current function's type parameters that carry a callable
    /// bound. Their values are callable-only: call or pass, never store.
    callable_bound_params: Vec<String>,
    /// Name of the function currently being checked, for recursion checks.
    function_name: Option<String>,
    /// True while a module `const` initializer is being checked.
    ///
    /// `embed` is legal only in a constant context; a module-level `let`, a
    /// local `let`, and a local `const` are runtime positions.
    in_const_context: bool,
    /// True for the root expression of a condition operand.
    ///
    /// The flag is one-shot: `check_expr_inner` takes it, so a conditional
    /// reached through a value operator is a value use again. A non-bool
    /// conditional used directly as a condition keeps the frozen E10218 and
    /// does not also report its null arm; a bool conditional still reports the
    /// null arm with E10012.
    condition_root: bool,
    /// True when the condition root is also judged by a logical operand.
    ///
    /// `&&`/`||` judge each operand against the other's bool type, so the
    /// concrete twin reports E10218 and the operand's null-arm E10012. The
    /// deferred conditional carries this flag so its instance can reproduce
    /// both reports.
    condition_judged: bool,
    /// Nesting depth of `unsafe { ... }` blocks in the current expression.
    ///
    /// The type stage uses the depth only to record whether an opaque member
    /// read sits inside `unsafe`; the ownership stage still owns the concrete
    /// raw-operation diagnostics.
    unsafe_depth: u32,
    /// Return type of the function currently being checked.
    returns: Ty,
    /// `(node address, type)` for every checked expression, handed to the
    /// ownership stage.
    recorded: Vec<(usize, Ty)>,
    /// Call nodes resolved as type conversions, keyed by node address.
    type_casts: BTreeSet<usize>,
    /// Dot-call `assert` and `panic` calls lowered as their free forms.
    dot_intrinsic_calls: BTreeSet<usize>,
    /// Dot calls to the volatile intrinsics, judged as their free forms.
    volatile_dot_calls: BTreeSet<usize>,
    /// The next free lambda-site id, shared across the program's modules.
    next_closure_id: usize,
    /// The captured bindings of each capturing lambda, in site order.
    closures: Vec<ClosureSite>,
    /// The span of every lambda expression checked, with its site id.
    lambda_spans: Vec<(usize, Span)>,
    /// Lambda bodies that return or consume a by-value capture whose type
    /// still mentions a type parameter, in check order.
    capture_moves: Vec<CaptureMoveRequirement>,
    /// Value-form member reads whose base is a bare type parameter, in check
    /// order.
    opaque_projections: Vec<OpaqueProjection>,
    /// Index reads whose base is a bare type parameter, in check order.
    opaque_indexes: Vec<OpaqueIndex>,
    /// Member reads on a bare type parameter used at a destination.
    opaque_member_uses: Vec<OpaqueMemberUse>,
    /// Values whose conversion is deferred to their instance, in check order.
    opaque_conversions: Vec<OpaqueConversion>,
    /// Conditionals whose arm agreement is deferred to their instance, in
    /// check order.
    opaque_conditionals: Vec<OpaqueConditional>,
    /// Literal-null comparisons whose other operand is still open.
    opaque_null_comparisons: Vec<OpaqueNullComparison>,
    /// Comparisons whose operator or operand pairing is judged per instance.
    opaque_comparisons: Vec<OpaqueComparison>,
    /// Operations whose operator surface is judged per instance.
    opaque_arithmetic: Vec<OpaqueArithmetic>,
    /// Outer and inner spans for `unsafe`, `-`, and `~` around an operation
    /// whose type needs an instance.
    opaque_operation_wrappers: Vec<(Span, Span)>,
    /// Unary `-` and `~` whose operand is judged per instance.
    opaque_unaries: Vec<OpaqueUnary>,
    /// Conditions whose operand is judged per instance.
    opaque_conditions: Vec<OpaqueCondition>,
    /// `assert` and `panic` messages whose type is judged per instance.
    opaque_intrinsic_messages: BTreeMap<IntrinsicMessageSite, OpaqueIntrinsicMessage>,
    /// `switch` scrutinees judged per instance.
    opaque_switches: Vec<OpaqueSwitch>,
    /// Dot calls on an opaque member read, judged per instance.
    opaque_dot_calls: Vec<OpaqueDotCall>,
    /// Literals and written types in a generic function (signature or body),
    /// sized per instance.
    opaque_sizes: Vec<OpaqueSize>,
    /// Raw casts whose operand's type is still open, in check order.
    raw_casts: Vec<RawCastRequirement>,
    /// The arm types of every checked conditional, in check order.
    conditional_arms: Vec<ConditionalArms>,
    /// Maps a conditional's then arm address to its entry in
    /// [`Checker::conditional_arms`], so a call site can attach its
    /// destination after inference.
    conditional_index: HashMap<usize, usize>,
    /// The member-read expressions whose base is a view and whose spelling is
    /// `ptr`: they are the one form the frozen conversion table lets reach a
    /// `cstring` destination without a cast in the source.
    view_pointer_members: BTreeSet<usize>,
    /// The resolved parameter types and modes of each `ffi` declaration this
    /// module calls, so its declared types are validated once per declaration.
    /// The mode travels with the type: a `borrow` function parameter is the
    /// synchronous C-hook contract.
    ffi_params: BTreeMap<String, Vec<(Ty, crate::ast::Mode)>>,
    /// The capturing lambda hooks accepted at each call expression.
    hook_calls: BTreeMap<usize, HookCallSite>,
    /// The resolved result type of each `ffi` declaration this module calls,
    /// resolved once with the parameters so the ordinary conversion judgments
    /// see the result's declared type.
    ffi_results: BTreeMap<String, Ty>,
    /// The capture lists of the lambdas currently being checked, innermost
    /// last. A body write or move of a name found here is a capture error.
    lambda_captures: Vec<Vec<CaptureInfo>>,
    /// The scope depth at each lambda's entry, innermost last. A body read
    /// that resolves below the innermost floor names an enclosing lexical
    /// binding, so it is legal only when the capture list names it.
    lambda_floors: Vec<usize>,
    /// The capture names listed by each lambda currently being checked,
    /// innermost last, in every mode. A listed name stays out of the
    /// unlisted-read report even when its capture mode is itself rejected,
    /// so a `take` capture read does not add a second error.
    lambda_listed: Vec<Vec<String>>,
    /// The return type inferred for each block-bodied lambda currently being
    /// checked, innermost last. Each `return` in the body records the first
    /// non-`void` value type here, so a block body gets the same return type an
    /// expression body would.
    lambda_returns: Vec<Option<Ty>>,
    /// The capture names whose by-value move each currently checked lambda has
    /// already recorded, innermost last.
    ///
    /// A composite move site nests: the field value's walk records first and
    /// the enclosing site's walk would find the same capture again, so one
    /// record per capture keeps the site's report single.
    captured_move_records: Vec<BTreeSet<(String, Vec<PlacePathStep>)>>,
    /// Diagnostic sink.
    diagnostics: &'d mut Diagnostics,
    /// The selected profile, so profile-surface rules can be reported here.
    profile: Profile,
    /// The folder array extents resolve through.
    ///
    /// An extent must equal the C type the emitter spells, so an extent
    /// `sizeof` measures the target ABI; the value positions keep the declared
    /// widths and fold through `folder`.
    extent_folder: ConstFolder<'a>,
    /// The spans of written types already reported as too large, so a type
    /// resolved twice reports once.
    size_reports: Vec<Span>,
    /// The program's by-value cycles.
    cycles: &'a Cycles,
    /// The shared growth check of generic declarations.
    growth: &'a Growth,
}

impl<'a, 'd> Checker<'a, 'd> {
    /// Creates a checker for one module.
    fn new(
        module: &'a Module,
        table: &'a TypeTable,
        loaded: &'a Loaded,
        profile: Profile,
        diagnostics: &'d mut Diagnostics,
        next_closure_id: usize,
        recursion: (&'a Cycles, &'a Growth),
        const_results: &Rc<ConstResults>,
    ) -> Self {
        Self {
            pending_defaults: Vec::new(),
            module,
            loaded,
            table,
            folder: ConstFolder::new(table, module, loaded).sharing(Rc::clone(const_results)),
            extent_folder: ConstFolder::for_extents(table, module, loaded).sharing(Rc::clone(const_results)),
            scopes: Vec::new(),
            type_params: Vec::new(),
            callable_bound_params: Vec::new(),
            function_name: None,
            in_const_context: false,
            condition_root: false,
            condition_judged: false,
            unsafe_depth: 0,
            returns: Ty::void(),
            recorded: Vec::new(),
            type_casts: BTreeSet::new(),
            dot_intrinsic_calls: BTreeSet::new(),
            volatile_dot_calls: BTreeSet::new(),
            next_closure_id,
            closures: Vec::new(),
            lambda_spans: Vec::new(),
            capture_moves: Vec::new(),
            opaque_projections: Vec::new(),
            opaque_indexes: Vec::new(),
            opaque_member_uses: Vec::new(),
            opaque_conversions: Vec::new(),
            opaque_conditionals: Vec::new(),
            opaque_null_comparisons: Vec::new(),
            opaque_comparisons: Vec::new(),
            opaque_arithmetic: Vec::new(),
            opaque_operation_wrappers: Vec::new(),
            opaque_unaries: Vec::new(),
            opaque_conditions: Vec::new(),
            opaque_intrinsic_messages: BTreeMap::new(),
            opaque_switches: Vec::new(),
            opaque_dot_calls: Vec::new(),
            opaque_sizes: Vec::new(),
            raw_casts: Vec::new(),
            conditional_arms: Vec::new(),
            conditional_index: HashMap::new(),
            view_pointer_members: BTreeSet::new(),
            ffi_params: BTreeMap::new(),
            ffi_results: BTreeMap::new(),
            hook_calls: BTreeMap::new(),
            lambda_captures: Vec::new(),
            lambda_floors: Vec::new(),
            lambda_listed: Vec::new(),
            lambda_returns: Vec::new(),
            captured_move_records: Vec::new(),
            diagnostics,
            profile,
            size_reports: Vec::new(),
            cycles: recursion.0,
            growth: recursion.1,
        }
    }

    /// Checks every declaration of the module.
    fn check_module(&mut self) {
        for item in &self.module.items {
            self.check_item(item);
        }
        // The conditional sites are complete once every body has been checked,
        // including the destinations a call site attached after inference, so
        // the deferred sites are recorded here in source order.
        for arms in self.conditional_arms.drain(..) {
            if !arms.opaque {
                continue;
            }
            let Some(function) = arms.function else {
                continue;
            };
            self.opaque_conditionals.push(OpaqueConditional {
                function,
                then_ty: arms.then_ty,
                else_ty: arms.else_ty,
                then_span: arms.then_span,
                else_span: arms.else_span,
                then_member: arms.then_member,
                else_member: arms.else_member,
                then_read: arms.then_read,
                else_read: arms.else_read,
                then_base: arms.then_base,
                else_base: arms.else_base,
                span: arms.span,
                condition: arms.condition,
                judged_operand: arms.judged_operand,
                expected: arms.destination,
                null_reported: arms.null_reported,
            });
        }
    }

    /// Checks one top-level declaration, then reports the decimal literals in
    /// it that kept their `i32` default without fitting it.
    fn check_item(&mut self, item: &Item) {
        let mark = self.pending_defaults.len();
        self.check_item_inner(item);
        self.flush_pending_defaults(mark);
    }

    /// Records an integer literal typed without a context whose value does
    /// not fit its default type, unless the same literal is already recorded.
    pub(super) fn record_pending_default(&mut self, span: Span) {
        if !self.pending_defaults.contains(&span) {
            self.pending_defaults.push(span);
        }
    }

    /// Releases a cast operand's literal from its default `i32` check.
    ///
    /// A cast converts a value of its operand's type, so a literal operand may
    /// use the full unsigned 32 bits (`u32(3000000000)`), and a negated
    /// literal wraps as the cast's runtime conversion does
    /// (`u32(-2147483649)`). A literal whose magnitude is above `u32::MAX`,
    /// in either direction, has no 32-bit value to convert and keeps the
    /// default check, which reports `E10202` at it.
    pub(super) fn clear_cast_operand_default(&mut self, value: &crate::ast::Expr) {
        let within_32_bits = crate::types::int_literal_value(value)
            .is_none_or(|literal| literal.unsigned_abs() <= u128::from(u32::MAX));
        if within_32_bits {
            self.clear_pending_default(value.span);
        }
    }

    /// Removes a literal's entry: something later gave it a type of its own,
    /// which decides (and reports) its fit.
    pub(super) fn clear_pending_default(&mut self, span: Span) {
        self.pending_defaults.retain(|recorded| *recorded != span);
    }

    /// Reports `E10202` for every literal recorded since `mark` that kept its
    /// default `i32` type and has no other error, and forgets them.
    ///
    /// Statements and items call this with the length the list had when they
    /// started, so a statement inside an expression (a lambda's block) reports
    /// only its own literals and leaves an enclosing operand that has not yet
    /// adapted to its sibling alone.
    pub(super) fn flush_pending_defaults(&mut self, mark: usize) {
        let unfit: Vec<Span> = self.pending_defaults.drain(mark..).collect();
        for span in unfit {
            // Another check already rejected this literal (a conversion, a
            // constant index out of range); one report is enough.
            if self.diagnostics.has_any_error_at(span) {
                continue;
            }
            self.error(
                "E10202",
                "literal does not fit 'i32'",
                "use a wider type or a hex/binary form",
                span,
            );
        }
    }

    /// Checks one top-level declaration.
    fn check_item_inner(&mut self, item: &Item) {
        match item {
            Item::Func(decl) => self.check_function(decl),
            Item::Struct(decl) => self.check_struct(decl),
            Item::Enum(decl) => self.check_enum(decl),
            Item::GlobalLet(decl) => {
                self.check_global(&decl.ty, &decl.value, false, decl.name_span)
            }
            Item::GlobalConst(decl) => {
                self.check_global(&decl.ty, &decl.value, true, decl.name_span)
            }
            // A `comptime` body is frozen syntax whose semantics are staged
            // out, so it reports its staged-feature code. Handles and FFI
            // signatures are checked by later work; their signatures are
            // already in the type table.
            Item::Comptime(decl) => self.error(
                "E90001",
                "'comptime' semantics are not yet implemented",
                "remove the comptime declaration or wait for the staged feature",
                decl.name_span,
            ),
            // FFI signatures face TY-4 at the declaration, not at the first
            // call: an unused nullable scalar parameter or return is still an
            // invalid declaration.
            Item::Ffi(block) => {
                for signature in &block.decls {
                    // Resolve each written type once here, then cache the
                    // result: the lazy call-site path must not resolve the same
                    // declaration again and repeat its extent diagnostic.
                    let mut params = Vec::with_capacity(signature.params.len());
                    for param in &signature.params {
                        let ty = self.resolve_type(&param.ty);
                        self.check_nullable_type(&ty, param.ty.span);
                        params.push((ty, param.mode));
                    }
                    self.ffi_params.insert(signature.name.clone(), params);
                    let returns = self.resolve_type(&signature.returns);
                    self.check_nullable_type(&returns, signature.returns.span);
                    let result = if returns.nullable
                        && !crate::borrow::is_nullable_capable(&returns)
                    {
                        Ty::unknown()
                    } else {
                        Self::ffi_abi_result(returns)
                    };
                    self.ffi_results.insert(signature.name.clone(), result);
                }
            }
            Item::Handle(_) | Item::Intrinsic(_) => {}
        }
    }

    /// Enters (or, with an empty list, leaves) the type parameters of the
    /// generic declaration being checked.
    ///
    /// Both constant folders see the same parameters, so an extent or a
    /// label that measures a type parameter is not constant, and a struct of
    /// the parameter's name never stands in for it.
    fn set_type_params(&mut self, params: Vec<String>) {
        self.folder.set_type_params(&params);
        self.extent_folder.set_type_params(&params);
        self.type_params = params;
    }

    /// Checks a function declaration, its type parameters, and its body.
    fn check_function(&mut self, decl: &FuncDecl) {
        if decl.exported && !decl.type_params.is_empty() {
            self.error(
                "E10302",
                format!("generic '{}' cannot be exported", decl.name),
                "write a concrete exported wrapper",
                decl.name_span,
            );
        }
        self.push_scope();
        self.set_type_params(decl.type_params.iter().map(|p| p.name.clone()).collect());
        self.callable_bound_params = decl
            .type_params
            .iter()
            .filter(|param| param.bound.is_some())
            .map(|param| param.name.clone())
            .collect();
        self.function_name = Some(decl.name.clone());
        for param in &decl.params {
            let ty = self.resolve_type(&param.ty);
            self.check_nullable_type(&ty, param.name_span);
            self.check_overlay_value(&ty, param.name_span);
            let lend = param.mode == crate::ast::Mode::Borrow;
            self.declare_with_lend(&param.name, ty, lend);
        }
        self.returns = self.resolve_type(&decl.returns);
        let returns = self.returns.clone();
        self.check_nullable_type(&returns, decl.name_span);
        self.check_overlay_value(&returns, decl.name_span);
        self.check_block(&decl.body);
        self.function_name = None;
        self.set_type_params(Vec::new());
        self.callable_bound_params.clear();
        self.pop_scope();
    }

    /// Resolves an AST type in the current type-parameter scope, folding its
    /// array extents and checking the rest of its constant-shaped parts.
    ///
    /// A type whose extent is present but not constant is already reported as
    /// `E10224`, so it becomes the opaque type instead of cascading into an
    /// array-extent error.
    fn resolve_type(&mut self, ty: &Type) -> Ty {
        self.resolve_type_at(ty, false)
    }

    /// Resolves a type written in a type-argument position.
    ///
    /// An explicit call type argument is such a position, so it is checked
    /// against the nullability rule at its own node and every node beneath it,
    /// exactly as a nested type argument in a declaration is.
    fn resolve_type_argument(&mut self, ty: &Type) -> Ty {
        self.resolve_type_at(ty, true)
    }

    /// The shared resolver, marked with the position the type sits at.
    fn resolve_type_at(&mut self, ty: &Type, argument: bool) -> Ty {
        let valid = if argument {
            self.validate_type_argument(ty)
        } else {
            self.validate_type(ty)
        };
        if !valid {
            return Ty::unknown();
        }
        let table = self.table;
        let type_params = &self.type_params;
        let folder = &mut self.extent_folder;
        let module = self.module;
        let resolved = crate::types::resolve_ty_with_alias(
            ty,
            type_params,
            table,
            &mut |expr| folder.integer_at(expr, Some(ScalarType::Usize)),
            &mut |name| module.import(name).map(|binding| binding.original.clone()),
            module.embedded && module.name == "std.mem",
        );
        self.reject_fixed_array_sequence(&resolved, ty.span);
        self.check_written_size(ty, &resolved);
        // A type written in a generic function (signature or body) that names
        // a type parameter is measured at each instance.
        if crate::types::contains_param(&resolved) {
            self.record_opaque_size(&resolved, ty.span, true);
        }
        // The built-in `String` handle is heap-backed: its drop and view use
        // `FreeString`/`cl_string_ptr`/`cl_string_len`, which the freestanding
        // runtime does not provide. The built-in `Box<T>` is also heap-backed
        // and has no freestanding allocator. Reject either type there rather
        // than emit C that cannot link.
        if self.profile == Profile::Freestanding && mentions_box(&resolved) {
            self.error(
                "E11200",
                "'Box' is not available on profile 'freestanding'",
                "the freestanding profile has no heap; use a plain value or a raw pointer",
                ty.span,
            );
        } else if self.profile == Profile::Freestanding && mentions_heap_string(&resolved) {
            self.error(
                "E11200",
                "'String' is not available on profile 'freestanding'",
                "the freestanding profile has no heap; use a plain string",
                ty.span,
            );
        }
        resolved
    }

    /// Reports `E90000` for a growable sequence whose element is a fixed array.
    ///
    /// The check runs on the resolved `Array<...>` type, so a type built by a
    /// generic call's substitution is caught as well as a written annotation.
    /// The version 1 container stores its elements by value through a pointer,
    /// so a fixed-array element would need a pointer-to-array declaration and
    /// per-dimension indexing that the container API does not emit yet. A
    /// scalar, handle, struct, slice, or nested growable element is accepted.
    fn reject_fixed_array_sequence(&mut self, ty: &Ty, span: Span) {
        let TyKind::Struct(name, args) = &ty.kind else {
            return;
        };
        if name != "Array" {
            return;
        }
        for arg in args {
            if arg.is_fixed_array() {
                self.error(
                    "E90000",
                    format!("'{}' is not yet supported", arg.display()),
                    "wrap the elements in a struct; a fixed-array element is staged",
                    span,
                );
            } else {
                self.reject_fixed_array_sequence(arg, span);
            }
        }
    }

    /// Reports `E10207` when a value of `ty` reaches an overlay type.
    ///
    /// An overlay type is reached only through a `raw` pointer, so this follows
    /// arrays and struct fields but stops at `raw`. The array case matters
    /// because an array of overlay values is itself a by-value local.
    fn check_overlay_value(&mut self, ty: &Ty, span: Span) {
        if let Some(name) = self.table.overlay_reached(ty) {
            self.error(
                "E10207",
                format!("overlay type '{name}' cannot be used by value"),
                "access it through a `raw` pointer inside `unsafe`",
                span,
            );
        }
    }

    /// Declares a name in the innermost scope.
    fn declare(&mut self, name: &str, ty: Ty) {
        self.declare_with_lend(name, ty, false);
    }

    /// Declares a name in the innermost scope, marking a writable lend.
    fn declare_with_lend(&mut self, name: &str, ty: Ty, lend: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_owned(),
                Binding {
                    ty,
                    lend,
                    origin: None,
                    provenance: None,
                    judged: None,
                },
            );
        }
    }

    /// Declares a name whose initializer's type is unresolved.
    ///
    /// The origin shape lets a later raw cast follow the initializer after
    /// substitution; every other use keeps the unresolved type.
    fn declare_with_origin(&mut self, name: &str, ty: Ty, origin: Rc<RawCastOperand>) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_owned(),
                Binding {
                    ty,
                    lend: false,
                    origin: Some(origin),
                    provenance: None,
                    judged: None,
                },
            );
        }
    }

    /// Declares a binding whose type and origin are unresolved.
    ///
    /// The lend flag is separate: a copy capture passes `false` while a
    /// write-borrow capture passes `true`, exactly as an ordinary capture
    /// declaration does.
    fn declare_with_lend_origin(
        &mut self,
        name: &str,
        ty: Ty,
        lend: bool,
        origin: Rc<RawCastOperand>,
    ) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_owned(),
                Binding {
                    ty,
                    lend,
                    origin: Some(origin),
                    provenance: None,
                    judged: None,
                },
            );
        }
    }

    /// Records the member read an inferred local's initializer is, so later
    /// member reads through the local resolve from its type per instance.
    fn set_binding_provenance(&mut self, name: &str, provenance: (String, Span)) {
        if let Some(binding) = self.scopes.last_mut().and_then(|scope| scope.get_mut(name)) {
            binding.provenance = Some(provenance);
        }
    }

    /// Records the enum type an inferred local in the innermost scope is
    /// judged as.
    fn set_binding_judged(&mut self, name: &str, judged: Ty) {
        if let Some(binding) = self.scopes.last_mut().and_then(|scope| scope.get_mut(name)) {
            binding.judged = Some(judged);
        }
    }

    /// The enum type the innermost binding of `name` is judged as, when it
    /// has one.
    fn binding_judged(&self, name: &str) -> Option<Ty> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return binding.judged.clone();
            }
        }
        None
    }

    /// The member read the innermost binding of `name` was initialized from,
    /// when it is an inferred local whose initializer is such a read.
    fn binding_provenance(&self, name: &str) -> Option<(String, Span)> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return binding.provenance.clone();
            }
        }
        None
    }

    /// The recorded initializer or store shape of a binding, when it has one.
    fn binding_origin(&self, name: &str) -> Option<Rc<RawCastOperand>> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return binding.origin.clone();
            }
        }
        None
    }

    /// Replaces a binding's recorded shape after a whole-local store.
    ///
    /// A later raw cast through the binding follows the latest lexically
    /// checked value. The record is flow-insensitive, so a store inside a
    /// branch replaces the shape for every later read and a partial store does
    /// not update it.
    fn set_binding_origin(&mut self, name: &str, origin: Rc<RawCastOperand>) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(binding) = scope.get_mut(name) {
                binding.origin = Some(origin);
                return;
            }
        }
    }

    /// True when a name resolves to a writable lend binding.
    fn binding_lends(&self, name: &str) -> bool {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return binding.lend;
            }
        }
        false
    }

    /// Enters a new lexical scope.
    fn push_scope(&mut self) {
        self.scopes.push(BTreeMap::new());
    }

    /// Leaves the innermost lexical scope.
    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    /// Reports an error diagnostic.
    fn error(&mut self, code: &'static str, message: impl Into<String>, help: &str, span: Span) {
        self.diagnostics
            .push(Diagnostic::error(code, message, span).with_help(help));
    }

    /// The depth of the innermost scope that binds `name`, if any.
    ///
    /// Scope depth grows inward from the function scope. The capture check
    /// compares a read's binding depth with the innermost lambda's floor: a
    /// binding below the floor belongs to an enclosing function or lambda and
    /// must appear in the reading lambda's capture list.
    fn name_scope_depth(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(depth, scope)| scope.contains_key(name).then_some(depth))
    }

    /// Checks a condition operand, marking the condition context.
    ///
    /// A non-bool conditional in this position keeps the frozen E10218 and
    /// does not also report its null arm; a bool conditional still reports the
    /// null arm with E10012.
    pub(super) fn check_condition_value(&mut self, condition: &Expr) -> Ty {
        self.condition_root = true;
        self.condition_judged = false;
        let ty = self.check_value(condition, None);
        self.condition_root = false;
        self.condition_judged = false;
        ty
    }

    /// Checks a condition operand that a logical operator also judges.
    ///
    /// The concrete twin reports E10218 for a non-bool condition and the
    /// operand judge's E10012 for a null arm; the deferred conditional records
    /// the second flag so its instance reproduces the same pair.
    pub(super) fn check_judged_condition_value(&mut self, condition: &Expr) -> Ty {
        self.condition_root = true;
        self.condition_judged = true;
        let ty = self.check_value(condition, None);
        self.condition_root = false;
        self.condition_judged = false;
        ty
    }


    /// The capture mode of `name` in the innermost enclosing lambda that
    /// captures it, if any.
    ///
    /// The innermost capture wins so a nested lambda's own capture shadows an
    /// enclosing lambda's capture of the same spelling.
    fn capture_mode(&self, name: &str) -> Option<CaptureMode> {
        for captures in self.lambda_captures.iter().rev() {
            if let Some(info) = captures.iter().find(|info| info.name == name) {
                return Some(info.mode);
            }
        }
        None
    }

    /// True when a capture entry names a module-level binding.
    ///
    /// A module-level name — a `let`, a `const`, a function, a type, an
    /// imported name, or any other module declaration — is visible inside a
    /// lambda without capture, so listing it is meaningless. A lexical
    /// binding of the same spelling wins, exactly as it does for a name read.
    fn name_is_module_binding(&self, name: &str) -> bool {
        if self.name_scope_depth(name).is_some() {
            return false;
        }
        self.module.decl(name).is_some() || self.module.import(name).is_some()
    }

    /// Reports a capture entry the enclosing scope cannot carry.
    ///
    /// A module-level binding needs no capture, so the entry reports
    /// `E10406` and the fix is to use the name directly. Inside a nested
    /// lambda, an entry for a name below the enclosing lambda's floor travels
    /// through that lambda's environment, so the enclosing capture list must
    /// carry the name; the report reuses `E10405` and the fix is to add it
    /// there. Returns `true` when the entry was reported, so the caller skips
    /// it.
    fn check_capture_entry(&mut self, name: &str, span: Span) -> bool {
        if self.name_is_module_binding(name) {
            self.error(
                "E10406",
                format!("module-level '{name}' needs no capture"),
                "use the name directly",
                span,
            );
            return true;
        }
        if let Some(&floor) = self.lambda_floors.last() {
            if self.name_scope_depth(name).is_some_and(|depth| depth < floor) {
                self.error(
                    "E10405",
                    format!("lambda reads '{name}' without listing it"),
                    &format!("add '{name}' to the capture list"),
                    span,
                );
                return true;
            }
        }
        false
    }

    /// Reports `E10402` when a lambda body writes a capture that is not a
    /// `[borrow x]` capture.
    fn reject_capture_write(&mut self, target: &Expr) {
        let Some(root) = place_root_name(target) else {
            return;
        };
        // A step past a raw pointer writes the pointee, not the captured
        // binding (`p.f = v` with a copied `p: raw S`).
        if self.place_crosses_raw(target) {
            return;
        }
        if matches!(
            self.capture_mode(root),
            Some(CaptureMode::Copy | CaptureMode::ReadOnlyBorrow)
        ) {
            self.error(
                "E10402",
                format!("cannot write captured '{root}' without '[borrow {root}]'"),
                "add the borrow capture",
                target.span,
            );
        }
    }

    /// Records the returned type of the block-bodied lambda being checked.
    ///
    /// The first non-`void` `return` value fixes the lambda's return type; a
    /// block with no value `return` stays `void`. A `return` from an enclosing
    /// function, not inside a block-bodied lambda, is ignored.
    fn record_lambda_return(&mut self, ty: &Ty) {
        if let Some(slot) = self.lambda_returns.last_mut() {
            if slot.is_none() && !ty.is_void() {
                *slot = Some(ty.clone());
            }
        }
    }

    /// Reports `E10404` when a capturing closure reaches a storage position.
    ///
    /// A closure owns a stack environment valid only for its synchronous call,
    /// so binding, storing, returning, or capturing one has no meaning.
    fn reject_ephemeral_storage(&mut self, ty: &Ty, span: Span) {
        if ty.is_closure() {
            self.error(
                "E10404",
                "closures are ephemeral and cannot be stored, returned, or captured",
                "pass the lambda directly",
                span,
            );
        }
    }

    /// The type a name reference has.
    ///
    /// A lexical binding wins, then a module declaration, then an import. An
    /// imported name is opaque unless the import targets a known program
    /// function, whose signature is available through the type table.
    fn name_type(&self, name: &str) -> Ty {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return binding.ty.clone();
            }
        }
        if let Some(decl) = self.module.decl(name) {
            match decl.kind {
                DeclKind::Func => {
                    return self
                        .table
                        .function(&self.module.name, name)
                        .map(|signature| Ty::func(signature.ty()))
                        .unwrap_or_else(Ty::unknown);
                }
                DeclKind::Global | DeclKind::Const => {
                    return self
                        .table
                        .global(&self.module.name, name)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                }
                DeclKind::Enum => return Ty::enum_(name),
                DeclKind::Handle => return Ty::handle(name),
                DeclKind::Struct | DeclKind::Intrinsic | DeclKind::Ffi => {}
            }
        }
        if let Some(binding) = self.module.import(name) {
            if binding.poisoned {
                return Ty::unknown();
            }
            // The import's original name is the binding: an imported function
            // is typed by its signature and an imported module-level value by
            // its own declared type, so a same-named binding elsewhere never
            // stands in for the imported one.
            if let Some(signature) = self.table.function(&binding.module, &binding.original) {
                return Ty::func(signature.ty());
            }
            return self
                .table
                .global(&binding.module, &binding.original)
                .cloned()
                .unwrap_or_else(Ty::unknown);
        }
        Ty::unknown()
    }

    /// True when a name reads as a value rather than as a type name.
    ///
    /// A lexical binding, function, global, or import shadows a type of the
    /// same spelling; struct, enum, and handle names are types only.
    fn name_is_value(&self, name: &str) -> bool {
        if self.scopes.iter().rev().any(|scope| scope.contains_key(name)) {
            return true;
        }
        match self.module.decl(name) {
            Some(decl) => matches!(
                decl.kind,
                DeclKind::Func
                    | DeclKind::Global
                    | DeclKind::Const
                    | DeclKind::Ffi
                    | DeclKind::Intrinsic
            ),
            None => self.module.import(name).is_some(),
        }
    }

    /// True when the built-in `Box<T>` is the active meaning of the name.
    ///
    /// A type parameter, a declared struct/enum/handle, or an import alias
    /// named `Box` shadows the built-in exactly as it shadows `String`. The
    /// built-in checks (arity, element rules, construction rejection) run only
    /// when no such declaration is in scope.
    pub(super) fn builtin_box_active(&self) -> bool {
        // The embedded library's own `Box<T>` always means the built-in, so a
        // user struct named `Box` cannot retype the standard-library API.
        if self.module.embedded && self.module.name == "std.mem" {
            return true;
        }
        if let Some(binding) = self.module.import("Box") {
            // Importing the built-in `Box` keeps it active; importing another
            // type under the name `Box` is the ordinary shadowing case.
            return binding.module == "std.mem" && binding.original == "Box";
        }
        !self.type_params.iter().any(|param| param == "Box")
            && !self.table.is_struct("Box")
            && !self.table.is_enum("Box")
            && !self.table.is_handle("Box")
    }

    /// True when a written name denotes the built-in `Box`.
    ///
    /// A direct `Box` and an import alias such as `import { Box as B }` both
    /// name it; a user import that merely binds another type under the spelling
    /// `Box` does not.
    pub(super) fn is_box_name(&self, name: &str) -> bool {
        match self.module.import(name) {
            Some(binding) => binding.module == "std.mem" && binding.original == "Box",
            None => name == "Box",
        }
    }

    /// True when a place's path reaches a `raw` value before its last step,
    /// so a write through it writes the pointee rather than the root
    /// binding: `p.f` with `p: raw S`, `h.ptr.f` with a `raw` field `ptr`.
    /// A path whose types cannot be followed is not judged as crossing.
    fn place_crosses_raw(&self, target: &Expr) -> bool {
        let mut steps = Vec::new();
        let mut current = target;
        let root = loop {
            match &current.kind {
                ExprKind::Name(name) => break name.as_str(),
                ExprKind::Qualified(name) => {
                    let Some((first, rest)) = name.segments.split_first() else {
                        return false;
                    };
                    steps.extend(rest.iter().rev().map(|field| Some(field.as_str())));
                    break first.as_str();
                }
                ExprKind::Member { base, name } => {
                    steps.push(Some(name.as_str()));
                    current = base;
                }
                ExprKind::Index { base, .. } => {
                    steps.push(None);
                    current = base;
                }
                ExprKind::Unsafe(inner) => current = inner,
                _ => return false,
            }
        };
        let Some(mut ty) = self
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(root))
            .map(|binding| binding.ty.clone())
        else {
            return false;
        };
        // The steps were collected outermost first.
        for step in steps.iter().rev() {
            if matches!(ty.kind, TyKind::Raw(_)) {
                return true;
            }
            ty = match step {
                Some(field) => match self.table.instance_field(&ty, field) {
                    Some(field_ty) => field_ty,
                    None => return false,
                },
                None => match &ty.kind {
                    TyKind::Array { .. } => ty.iterated_element(),
                    _ => return false,
                },
            };
        }
        false
    }

    /// True when the name is bound in a lexical scope.
    ///
    /// A local binding shadows a module-level function of the same spelling,
    /// so a call must resolve through the binding rather than the function.
    fn is_local(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .rev()
            .any(|scope| scope.contains_key(name))
    }

    /// The type a call-shaped name denotes when it is a type name, if any.
    ///
    /// Used to turn `Point(0)`, `E(x)`, and `File(0)` into casts.
    fn callee_type(&self, callee: &crate::ast::Expr) -> Option<Ty> {
        let name = match &callee.kind {
            crate::ast::ExprKind::Name(name) => name,
            crate::ast::ExprKind::Qualified(qualified) if qualified.segments.len() == 1 => {
                &qualified.segments[0]
            }
            _ => return None,
        };
        if self.name_is_value(name) {
            return None;
        }
        // A type parameter of the enclosing function names a type too, and it
        // shadows a declaration of the same name; the cast check rejects it.
        if self.type_params.iter().any(|param| param == name) {
            return Some(Ty {
                kind: TyKind::Param(name.clone()),
                nullable: false,
            });
        }
        if self.table.is_struct(name) {
            return Some(Ty::struct_(name));
        }
        if self.table.is_enum(name) {
            return Some(Ty::enum_(name));
        }
        if self.table.is_handle(name) {
            return Some(Ty::handle(name));
        }
        if self.is_box_name(name) && self.builtin_box_active() {
            return Some(Ty::boxed(Ty::unknown()));
        }
        None
    }

    /// The signature of a free function visible in this module.
    fn free_function(&self, name: &str) -> Option<crate::types::FuncSig> {
        if let Some(signature) = self.table.function(&self.module.name, name) {
            return Some(signature.clone());
        }
        let binding = self.module.import(name)?;
        if binding.poisoned {
            return None;
        }
        self.table
            .function(&binding.module, &binding.original)
            .cloned()
    }

    /// The module that declares a struct type.
    ///
    /// A dot call on a value can reach a method-shaped free function exported
    /// from the type's own module, even when the caller imported only the type.
    /// The program-wide type table stores the simple name, so the declaring
    /// module is recovered from the loaded items.
    fn struct_module(&self, name: &str) -> Option<&'a str> {
        for module in self.loaded.modules.values() {
            for item in &module.items {
                if let crate::ast::Item::Struct(decl) = item {
                    if decl.name == name {
                        return Some(module.name.as_str());
                    }
                }
            }
        }
        None
    }

    /// The written signature of an `ffi` function declared in this module.
    ///
    /// An `ffi` declaration is not registered in the type table: its C
    /// prototype crosses by ABI types, so a check that needs the declared
    /// parameter list reads the written signature here. A name reached
    /// through an import has no `ffi` declaration: the declarations resolve
    /// within their own module.
    fn ffi_signature(&self, name: &str) -> Option<&'a crate::ast::FuncSignature> {
        self.module.items.iter().find_map(|item| match item {
            crate::ast::Item::Ffi(block) => block
                .decls
                .iter()
                .find(|signature| signature.name == name),
            _ => None,
        })
    }

    /// The kind of the declaration a name resolves to in this module.
    ///
    /// A module declaration wins, then an import; a name with no visible
    /// declaration has no kind. The kind tells a compiler-known intrinsic
    /// declaration from a user or `ffi` function that shadows its spelling.
    fn visible_decl_kind(&self, name: &str) -> Option<DeclKind> {
        if let Some(decl) = self.module.decl(name) {
            return Some(decl.kind);
        }
        let binding = self.module.import(name)?;
        if binding.poisoned {
            return None;
        }
        self.loaded
            .modules
            .get(&binding.module)?
            .decl(&binding.original)
            .map(|decl| decl.kind)
    }

    /// The function a module path written here reaches.
    ///
    /// A private function of another module is not reached, so it does not
    /// take the place of a binding's field with the same dotted name.
    fn path_function(&self, module: &str, name: &str) -> Option<&'a crate::types::FuncSig> {
        self.table.function(module, name).filter(|_| self.loaded.path_reaches(&self.module.name, module, name))
    }

    /// The kind of a declaration reached through a module path.
    ///
    /// The own module answers from its declaration table. A standard module's
    /// compiler intrinsic is known from the intrinsic table because the
    /// embedded source may not be loaded as a user module. A loaded module
    /// answers from its own declarations, which covers a cross-module `ffi`
    /// function.
    fn qualified_decl_kind(&self, module: &str, name: &str) -> Option<DeclKind> {
        if module == self.module.name {
            return self.module.decl(name).map(|decl| decl.kind);
        }
        if let Some(target) = self.loaded.module(module) {
            if let Some(decl) = target.decl(name) {
                return Some(decl.kind);
            }
        }
        if crate::stdlib::is_standard_module(module)
            && crate::stdlib::is_compiler_intrinsic(name)
        {
            return Some(DeclKind::Intrinsic);
        }
        None
    }

    /// The `ffi` signature a module path names.
    fn qualified_ffi_signature(
        &self,
        module: &str,
        name: &str,
    ) -> Option<&'a crate::ast::FuncSignature> {
        let loaded: &'a Loaded = self.loaded;
        let target = loaded.module(module)?;
        target.items.iter().find_map(|item| match item {
            crate::ast::Item::Ffi(block) => {
                block.decls.iter().find(|signature| signature.name == name)
            }
            _ => None,
        })
    }
}

/// True when a type mentions the heap-backed `String` handle anywhere.
///
/// Used to make the freestanding profile reject `String`, whose runtime
/// helpers live only in the host and hosted-amiga shims.
fn mentions_heap_string(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Handle(name) => name == "String",
        TyKind::Array { element, .. } => mentions_heap_string(element),
        TyKind::Raw(inner) => mentions_heap_string(inner),
        TyKind::Box(inner) => mentions_heap_string(inner),
        TyKind::Struct(_, args) => args.iter().any(mentions_heap_string),
        TyKind::Func(signature) => {
            signature
                .params
                .iter()
                .any(|param| mentions_heap_string(&param.ty))
                || mentions_heap_string(&signature.returns)
        }
        TyKind::Closure(closure) => {
            closure.params.iter().any(mentions_heap_string)
                || mentions_heap_string(&closure.returns)
        }
        _ => false,
    }
}

/// True when a `Box<T>` appears anywhere inside a type.
fn mentions_box(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Box(_) => true,
        TyKind::Array { element, .. } => mentions_box(element),
        TyKind::Raw(inner) => mentions_box(inner),
        TyKind::Struct(_, args) => args.iter().any(mentions_box),
        TyKind::Func(signature) => {
            signature.params.iter().any(|param| mentions_box(&param.ty))
                || mentions_box(&signature.returns)
        }
        TyKind::Closure(closure) => {
            closure.params.iter().any(mentions_box)
                || mentions_box(&closure.returns)
        }
        _ => false,
    }
}

/// The root name of a place expression, if it is a plain name.
///
/// `counter`, `obj.field`, and `xs[0]` all root at a name, so a capture check
/// can tell that a write or move targets a captured binding. A dotted place
/// such as `p.x` parses as a multi-segment qualified name, so its root is the
/// first segment; a module path roots at its module segment too, and no
/// capture can carry that spelling (an entry naming a module-level binding is
/// rejected), so the comparison stays safe.
pub(super) fn place_root_name(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Qualified(name) => name.segments.first().map(String::as_str),
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => place_root_name(base),
        // The wrapper is transparent to the place it wraps, so a wrapped
        // capture write is judged by the same root as the bare spelling.
        ExprKind::Unsafe(inner) => place_root_name(inner),
        _ => None,
    }
}

/// Collects every capture root a move site may consume, with the projection
/// path from each root.
///
/// `path` is the projection chain built so far, outermost step first, and a
/// root records its steps innermost first. A plain place roots at one entry; a
/// conditional selects one of its arms at run time, so both arms are walked
/// with the same chain. A struct or array literal consumes each field or
/// element value whole, so the parts start a fresh chain and a projection of
/// the literal never extends the parts' paths. A projection of a place extends
/// that place's chain, `unsafe` passes through so a wrapped place is found,
/// and a dotted qualified place contributes its later segments as field steps.
/// This mirrors the ownership stage's move targets, so the capture rules and
/// the per-instance duty judge the same places.
pub(super) fn place_move_paths<'e>(
    expr: &'e Expr,
    path: &[PlacePathStep],
    roots: &mut Vec<(&'e str, Vec<PlacePathStep>)>,
) {
    match &expr.kind {
        ExprKind::Conditional {
            then_value,
            else_value,
            ..
        } => {
            place_move_paths(then_value, path, roots);
            place_move_paths(else_value, path, roots);
        }
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                place_move_paths(&field.value, &[], roots);
            }
        }
        ExprKind::ArrayLiteral { elements, fill } => {
            for element in elements {
                place_move_paths(element, &[], roots);
            }
            if let Some(fill) = fill {
                place_move_paths(fill, &[], roots);
            }
        }
        ExprKind::Member { base, name } => {
            let mut nested = path.to_vec();
            nested.push(PlacePathStep::Field(name.clone()));
            place_move_paths(base, &nested, roots);
        }
        ExprKind::Index { base, .. } => {
            let mut nested = path.to_vec();
            nested.push(PlacePathStep::Element);
            place_move_paths(base, &nested, roots);
        }
        ExprKind::Unsafe(inner) => place_move_paths(inner, path, roots),
        _ => {
            if let Some(root) = place_root_name(expr) {
                let mut steps: Vec<PlacePathStep> = Vec::new();
                if let ExprKind::Qualified(name) = &expr.kind {
                    steps.extend(
                        name.segments
                            .iter()
                            .skip(1)
                            .cloned()
                            .map(PlacePathStep::Field),
                    );
                }
                steps.extend(path.iter().rev().cloned());
                roots.push((root, steps));
            }
        }
    }
}
