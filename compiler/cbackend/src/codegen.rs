//! C code generation: the emitter for the single C99 translation unit.
//!
//! The emitter consumes the declaration records, the lowered bodies with their
//! concrete types, and the ownership plan, and writes one C translation unit: a
//! profile shim, the declaration surface, the generated module initializers, the
//! function bodies, and the `int main(void)` entry stub. Every emission decision
//! is deterministic: the same source, profile, and flags produce byte-identical C.
//!
//! The module is a thin driver over focused submodules: [`ctree`] owns the tree
//! of the C, its names and the printer, [`types`] the C types of a value,
//! [`expr`] expressions and runtime checks, and [`function`] statements, the
//! cleanup ladder, and function bodies.

use std::collections::{BTreeMap, BTreeSet};

use clc_ir::{decls, graph};
use clc_ir::concrete::{ConcreteBody, SiteIndex};
use clc_ir::decls::Program;
use clc_ir::diag::Diagnostics;
use clc_ir::plan::BodyPlan;
use clc_ir::profile::Profile;
use clc_ir::types::Ty;

use cleanup::Action;
use ctree::expr::CExpr;
use ctree::ident::CIdent;
use ctree::sink::Sink;
use types::Spelling;

mod arms;
mod array_arms;
mod calls;
mod checks;
mod cleanup;
mod control;
/// The typed C tree and its single printer.
pub mod ctree;
mod drop;
mod expr;
mod function;
mod helpers;
mod names;
mod plan;
mod program;
mod render;
mod setup;
pub(crate) mod types;
mod updates;

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support;

pub use ctree::ident::escape_c_name;
pub(in crate::codegen) use names::substitute_in;

/// One cleanup activation that is currently emitting.
///
/// The frame records which scope's cleanup is running and which action of the
/// scope's list is emitting, so a re-entry into the same scope from inside a
/// deferred copy runs only the actions older than the running one.
#[derive(Clone, Copy)]
pub(super) struct CleanupFrame {
    /// The scope whose cleanup is running.
    pub(super) scope: usize,
    /// Index of the action currently emitting in the scope's action list.
    pub(super) position: usize,
}

/// The translation-unit emitter.
pub(super) struct Emitter<'a> {
    /// The program's declarations and what its names stand for.
    declarations: &'a decls::Declarations,
    /// What a C type spelling reads: the program's planned parameter forms.
    types: Spelling<'a>,
    /// The program the unit is written from.
    program: Program<'a>,
    /// The selected profile.
    profile: Profile,
    /// The C written so far.
    sink: Sink,
    /// The logical path of each source file a `#line` directive named.
    line_paths: BTreeMap<clc_ir::span::FileId, std::rc::Rc<str>>,
    /// C identifiers the profile runtime and generated helpers already use.
    ///
    /// A user declaration normally emits `cl_<module>_<name>`. When that
    /// spelling is already defined by the shim or by a generated helper, the
    /// declaration gets a deterministic `__user` suffix instead, so accepted
    /// source cannot produce two conflicting C definitions.
    reserved_symbols: BTreeSet<String>,
    /// The unsuffixed C spellings of every user function and global.
    ///
    /// The collision suffix must not land on another user declaration, so the
    /// renamed candidate is checked against this set as well.
    user_symbols: BTreeSet<String>,
    /// The names of the declarations whose unsuffixed spelling an earlier one
    /// has, by module and name: `a.b` and `a_b` spell one module path, and so
    /// do `A.B` with `c` and `A` with `B_c`.
    shared_symbols: BTreeMap<(String, String), CIdent>,
    /// The initializer of every module, by the module's path.
    module_initializers: BTreeMap<String, CIdent>,
    /// The instance prefix `cl_<function>__` of every declared generic
    /// function.
    ///
    /// A user function or global whose spelling enters one of these families
    /// could meet a generic instance, so it takes the `__user` suffix.
    generic_prefixes: BTreeSet<String>,
    /// Every helper symbol the emitter writes for this program: the fixed
    /// prelude helpers, the Box helpers per element key, the zero helper of
    /// every struct unit and slice, each lifted lambda and specialization, and
    /// the hook support.
    ///
    /// The rename loops check this exact set, so a renamed candidate never
    /// lands on a real helper, while a family prefix alone never loops.
    generated_symbols: BTreeSet<String>,
    /// The C symbol of every generic function instance, keyed by the
    /// function's name and the instance's type key.
    ///
    /// Assigned once before emission, in monomorphization order, so every
    /// prototype, definition, call, and reference spells an instance alike.
    instance_symbols: BTreeMap<(String, String), CIdent>,
    /// The values of [`Self::instance_symbols`], for the exact-set checks.
    instance_symbol_set: BTreeSet<String>,
    /// The module of the body currently being emitted, for call resolution.
    pub(super) current_module: String,
    /// Generic type-parameter substitutions active while a body is emitted.
    pub(super) subst: BTreeMap<String, Ty>,
    /// The enclosing instance key active while a body is emitted.
    ///
    /// A lifted lambda in a generic body is specialized per enclosing instance;
    /// while that instance's body is emitted this names the specialization so
    /// closure values, calls, and types spell the per-instance C names.
    pub(super) instance_key: Option<String>,
    /// Unique C names already handed out in the function being emitted.
    pub(super) used_names: BTreeSet<String>,
    /// The IR body currently being emitted, when a function is open.
    pub(super) function: Option<&'a graph::Function>,
    /// Every body the unit writes, in emission order, as the front end
    /// prepared it: its origin, symbol key, substitution and slot types.
    concrete: &'a [ConcreteBody],
    /// The ownership and passing plan of each prepared body, in the same
    /// order as [`Self::concrete`].
    plans: &'a [BodyPlan],
    /// The position of each declared function's prepared body, by module and
    /// name.
    declared_bodies: BTreeMap<decls::FunctionId, usize>,
    /// The position of each generic instance's prepared body, by declared
    /// name and symbol key.
    instance_bodies: BTreeMap<(String, String), usize>,
    /// The lowered graph of each declared or generic function the prepared
    /// program writes, by module and name: the first prepared body wins.
    body_graphs: BTreeMap<decls::FunctionId, usize>,
    /// The plan of the prepared body last opened: its parameter forms and
    /// hidden result.
    pub(super) body_plan: Option<&'a BodyPlan>,
    /// The operand and statement sites of the body last opened, so a call
    /// written from the graph finds its prepared type arguments.
    pub(super) sites: SiteIndex,
    /// The site of the statement or terminator being written, whose planned
    /// operations decide its ownership work.
    pub(super) stmt_site: Option<clc_ir::concrete::OperandSite>,
    /// The planned operations of the store being written: the statement's,
    /// or a fill's while its value is stored. A nested field, element or arm
    /// store has its own and clears this one.
    pub(super) store_ops: Option<&'a [clc_ir::plan::Operation]>,
    /// The site of the return being written.
    pub(super) return_site: Option<clc_ir::concrete::OperandSite>,
    /// The prepared body last opened, whose slot types the body's
    /// declarations and temporaries use.
    pub(super) body: Option<&'a ConcreteBody>,
    /// True while emitting a front-end lowered module initializer function.
    pub(super) module_initializer: bool,
    /// C name assigned to each source local or parameter of the open function.
    pub(super) local_names: BTreeMap<String, CIdent>,
    /// Constant-array data templates handed out so far.
    ///
    /// An eligible constant scalar array emits one block-scope
    /// `__cl_ctmpl_<n>` template. The counter resets per module init function
    /// and continues across user function bodies, so each emitted name is
    /// distinct within its function.
    pub(super) init_templates: usize,
    /// Parameters rendered as a pointer because they are a writable lend of a
    /// non-duplicable struct; a member access on one dereferences first.
    pub(super) pointer_params: BTreeSet<String>,
    /// The C name under which each array parameter that the body copies is
    /// passed; its own name stands for the copy.
    pub(super) copied_params: BTreeMap<String, CIdent>,
    /// Cleanup actions of every scope of the open function, keyed by scope id.
    ///
    /// Each entry pairs an action with its registration order so a scope's
    /// drops and `defer` entries can be run in one reverse registration order.
    pub(super) scope_actions: BTreeMap<usize, Vec<(u32, Action)>>,
    /// True while a direct whole-array store whose source, read through a raw
    /// pointer, may be its destination is written: the save form compares the
    /// addresses before it empties the source.
    pub(super) raw_alias_order: bool,
    /// The exit point whose cleanup is being written: its `defer` blocks run
    /// only when the path to that point registered them.
    pub(super) cleanup_at: Option<(usize, usize)>,
    /// The exit point of each scope whose cleanup a value return writes
    /// after storing its value.
    pub(super) deferred_at: BTreeMap<usize, (usize, usize)>,
    /// The owning scopes that take a function-end ladder rung, innermost first.
    pub(super) rungs: Vec<usize>,
    /// The cleanup label number assigned to each rung scope.
    pub(super) labels: BTreeMap<usize, usize>,
    /// Rung labels an early edge (or a chain from one) actually reaches.
    ///
    /// A rung is emitted only when something jumps to it. An edge that ran its
    /// scopes inline leaves later rungs unreached, and a defined-but-unused
    /// label fails the strict build.
    pub(super) used_rung_labels: BTreeSet<usize>,
    /// True once an owned result store has been emitted inside a deferred copy.
    ///
    /// A deferred return leaves its value in the result variable; a later
    /// ordinary store that supersedes it (a deferred `break` or `continue`
    /// preempts the pending return and control reaches another `return`) must
    /// release the pending owner first. The flag limits that release to
    /// functions where such a store exists, so ordinary returns keep their
    /// unchanged shape.
    pub(super) deferred_result_store: bool,
    /// Name of the result variable, set when the function has a ladder.
    pub(super) result_var: Option<CIdent>,
    /// The open function's return type.
    pub(super) return_ty: Ty,
    /// Blocks reachable from the open function's entry.
    pub(super) reachable: BTreeSet<graph::BlockId>,
    /// Blocks already emitted during the current structured pass.
    pub(super) emitted: BTreeSet<graph::BlockId>,
    /// Blocks that need a label because a `goto` reaches them, keyed by the
    /// label namespace that needs it.
    ///
    /// The structured emitter plans these in a first pass that writes no output
    /// and then prints them in the real pass, so a forward `goto` finds a label
    /// already in place. The namespace is the active deferred copy (zero for
    /// the main-body walk): a label needed inside a copy must not make the main
    /// walk print its own unused label, and vice versa.
    pub(super) pending_labels: BTreeSet<(graph::BlockId, u32)>,
    /// How many copies of each deferred block this function has emitted.
    ///
    /// A scope's cleanup activation emits its own copy of the scope's deferred
    /// blocks, so one deferred block can be copied several times into the
    /// function. The count gives each copy its own C label namespace: the
    /// first copy keeps the plain `__cl_b<N>` spelling and later copies suffix
    /// their labels, because C labels are function-scoped.
    pub(super) defer_copies: BTreeMap<graph::BlockId, u32>,
    /// The deferred roots whose copies are currently being emitted.
    ///
    /// A copy's own return cleanup can re-enter the running scope, so a nested
    /// activation of a root already emitting would recurse forever; it is a
    /// no-op. Activations of other roots emit normally.
    pub(super) active_defers: Vec<graph::BlockId>,
    /// The cleanup activations currently emitting, innermost last.
    ///
    /// A return or edge inside a deferred copy re-enters the running scope's
    /// cleanup; the frame records which action of the scope's list is emitting,
    /// so the re-entry runs only the actions older than it — the newer ones
    /// already ran.
    pub(super) cleanup_frames: Vec<CleanupFrame>,
    /// The label namespace of the innermost deferred copy being emitted.
    ///
    /// Zero means no copy is active (plain `__cl_b<N>` labels); a copy's
    /// ordinal makes labels unique per copy.
    pub(super) label_copy: u32,
    /// The block range of the innermost deferred copy being emitted.
    ///
    /// A copy's own labels are namespaced, but a `goto` that leaves the range
    /// targets a block the main walk owns and prints, so that target keeps the
    /// main walk's plain label spelling.
    pub(super) copy_region: Option<(graph::BlockId, graph::BlockId)>,
    /// Where the end of a deferred copy jumps when the copy prints in several
    /// pieces: the label after it, and whether a jump names it.
    pub(super) copy_exit: Option<(CIdent, bool)>,
    /// Entry block of each structured loop, mapped to the branch that describes
    /// it. The entry is the branch block for a `while`/`for` and the body block
    /// for a `do ... while`, whose test lives after the body.
    pub(super) loop_entry: BTreeMap<graph::BlockId, graph::BlockId>,
    /// The live conditional stores whose saved destination may be consumed
    /// through a raw pointer.
    ///
    /// A nested materialization keeps its own save while the outer store is
    /// still live, so one optional capture loses the outer flag. The stack
    /// holds every live capture; a take sets each matching flag and range, and
    /// each store clears its own saved subrange before its arms run. A store
    /// restores the stack it found when it finishes.
    pub(super) take_capture: Vec<TakeCapture>,
    /// The destination of the owned conditional store being
    /// written: an arm whose plan takes the save again before its store does
    /// so only for this destination.
    pub(super) move_destination: Option<CExpr>,
    /// The diagnostic sink, for the large-stack-frame warning.
    diagnostics: &'a mut Diagnostics,
    /// The struct definitions this unit emits, in definition order, built
    /// once on first use.
    struct_unit_cache: std::cell::OnceCell<Vec<program::StructUnit>>,
}

/// The runtime alias record of one conditional store's saved destination.
#[derive(Clone)]
pub(super) struct TakeCapture {
    /// The boolean local that records whether an aliasing take ran.
    pub(super) flag: CIdent,
    /// The destination address the take may have consumed.
    ///
    /// The value is a C address expression, not an lvalue: a fixed-array
    /// parameter is already the array address and cannot take its own
    /// address, while a scalar destination is rendered as `&(lvalue)`.
    pub(super) address: CExpr,
    /// The saved copy's base address.
    pub(super) save_base: CExpr,
    /// The saved copy's byte count, which is also the destination's extent.
    pub(super) save_bytes: CExpr,
    /// The first byte of the save that the take consumed.
    pub(super) offset: CIdent,
    /// The number of bytes the take consumed.
    pub(super) length: CIdent,
}

/// Emits the whole translation unit for a successful compilation.
///
/// The emitter reports the large-stack-frame warning as it emits each function
/// body, so the driver renders it together with the front-end diagnostics.
///
/// C that nests deeper than `nesting` levels stops the compiler with an
/// internal error; the driver passes [`ctree::print::MAX_NESTING`].
pub fn emit(program: Program<'_>, profile: Profile, diagnostics: &mut Diagnostics, nesting: u32) -> String {
    let mut emitter = Emitter::new(program, profile, diagnostics);
    emitter.sink = ctree::sink::Sink::new(nesting);
    emitter.run()
}

impl<'a> Emitter<'a> {
    /// The planned synchronous FFI hook wrappers, in lowering order.
    pub(super) fn hooks(&self) -> &'a [clc_ir::plan::HookPlan] {
        self.program.plan.hooks()
    }

    /// The planned capturing closure site `site`, when the program has one.
    pub(super) fn closure(&self, site: usize) -> Option<&'a clc_ir::plan::ClosurePlan> {
        self.program.plan.closure(site)
    }

    /// The planned invocation form of the call `value`.
    pub(super) fn call_form(&self, value: &graph::Value) -> Option<&'a clc_ir::plan::CallForm> {
        let site = self.sites.site(value)?;
        self.body_plan?.call_form(site)
    }

    /// The planned lambda and signature of the closure value `value`.
    pub(super) fn closure_form(&self, value: &graph::Value) -> Option<&'a clc_ir::plan::ClosureForm> {
        let site = self.sites.site(value)?;
        self.body_plan?.closure_form(site)
    }

    /// The planned invocation form of the call statement being written.
    pub(super) fn statement_call_form(&self) -> Option<&'a clc_ir::plan::CallForm> {
        self.body_plan?.call_form(self.stmt_site.as_ref()?)
    }

    /// Records the emitter's own symbols for this program, before emission.
    ///
    /// The instance families come from every declared generic function; the
    /// exact helper set comes from what the program will emit.
    fn collect_generated_symbols(&mut self) {
        self.generic_prefixes = self
            .declarations
            .functions
            .values()
            .filter(|decl| !decl.type_params.is_empty())
            .map(|decl| CIdent::instance_symbol(&decl.id.name, "", |_| false, |_| false).as_str().to_owned())
            .collect();
        self.generated_symbols = self.generated_helper_symbols();
    }
}
