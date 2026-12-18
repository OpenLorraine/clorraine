//! C code generation: the emitter for the single C99 translation unit.
//!
//! The emitter consumes the loaded program, the types the type stage computed,
//! and the generic instantiations the ownership stage collected, and writes one
//! C translation unit: a profile shim, the declaration surface, the generated
//! module initializers, the function bodies, and the `int main(void)` entry
//! stub. Every emission decision is deterministic: the same source, profile,
//! and flags produce byte-identical C.
//!
//! The module is a thin driver over focused submodules: [`types`] owns the C
//! type surface and naming, [`expr`] owns expressions and runtime guards, and
//! [`function`] owns statements, the cleanup ladder, and function bodies.

use std::collections::{BTreeMap, BTreeSet};

use clc_front::backend::ast::{EnumDecl, FuncDecl, StructDecl};
use clc_front::backend::ir;
use clc_front::backend::ir::{BodyPlan, ConcreteBody, ConcreteProgram, PlanView, SiteIndex};
use clc_front::backend::profile::Profile;
use clc_front::backend::{Lowered, Modules, Ownership, Reports, Sema, Sources};
use clc_front::backend::types::Ty;

use cleanup::Action;
use types::Spelling;

mod arms;
mod array_arms;
mod calls;
mod checks;
mod cleanup;
mod control;
mod drop;
mod expr;
mod function;
mod guards;
mod helpers;
mod init;
mod names;
mod plan;
mod program;
mod render;
mod setup;
mod types;
mod updates;

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support;

pub use names::escape_c_name;
pub(crate) use names::c_string_body;
pub(crate) use names::{member_c_name, member_path, sanitize_identifier};
pub(in crate::codegen) use names::{substitute_in, type_param_names};

/// Everything the emitter needs about one function with a body.
pub(super) struct FuncInfo<'a> {
    /// Dotted module the function is declared in.
    pub(super) module: String,
    /// The declaration, including the body.
    pub(super) decl: &'a FuncDecl,
}

/// Everything the emitter needs about one module-level binding.
pub(super) struct GlobalInfo {
    /// Dotted module the binding is declared in.
    pub(super) module: String,
    /// Binding name.
    pub(super) name: String,
    /// The checked type.
    pub(super) ty: Ty,
    /// True for a `volatile let`, which becomes a C `volatile` global.
    pub(super) volatile: bool,
}

/// A user enum with its declaration.
pub(super) struct EnumInfo<'a> {
    /// The declaration.
    pub(super) decl: &'a EnumDecl,
    /// Each member's folded value, in declaration order.
    ///
    /// A member use is emitted as its value, never as a C macro: a macro named
    /// `<Enum>_<Member>` would rewrite every later token of that spelling, a
    /// header's own macro of the same name, a local, or another enum's member.
    pub(super) values: Vec<(String, i128)>,
}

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
    /// The checked and lowered program.
    program: Lowered<'a>,
    /// The loaded modules.
    modules: Modules<'a>,
    /// The type facts the type stage computed, with the program's planned
    /// parameter forms.
    types: Spelling<'a>,
    /// The checker's per-expression records.
    sema: Sema<'a>,
    /// The generic instantiations and lowered bodies the ownership stage built.
    ownership: Ownership<'a>,
    /// The source map, for `#line` paths and line numbers.
    sources: Sources<'a>,
    /// The selected profile.
    profile: Profile,
    /// The output buffer.
    out: String,
    /// User functions keyed by `(module, name)`.
    functions: BTreeMap<(String, String), FuncInfo<'a>>,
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
    instance_symbols: BTreeMap<(String, String), String>,
    /// The values of [`Self::instance_symbols`], for the exact-set checks.
    instance_symbol_set: BTreeSet<String>,
    /// `ffi` signatures keyed by their declaring module and name.
    ///
    /// The module is part of the key so a module-qualified call reaches that
    /// module's declaration; a simple name still resolves through the caller's
    /// module, its imports, or a unique declaration elsewhere.
    ffi_functions: BTreeMap<(String, String), &'a clc_front::backend::ast::FuncSignature>,
    /// The module of the body currently being emitted, for call resolution.
    pub(super) current_module: String,
    /// Module-level bindings keyed by their module and simple name.
    globals: BTreeMap<ir::GlobalId, GlobalInfo>,
    /// User structs keyed by name.
    structs: BTreeMap<String, &'a StructDecl>,
    /// User enums keyed by name.
    enums: BTreeMap<String, EnumInfo<'a>>,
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
    pub(super) function: Option<&'a ir::Function>,
    /// Every body the unit writes, in emission order, as the front end
    /// prepared it: its origin, symbol key, substitution and slot types.
    concrete: &'a [ConcreteBody],
    /// The ownership and passing plan of each prepared body, in the same
    /// order as [`Self::concrete`].
    plans: &'a [BodyPlan],
    /// The position of each declared function's prepared body, by module and
    /// name.
    declared_bodies: BTreeMap<(String, String), usize>,
    /// The position of each generic instance's prepared body, by declared
    /// name and symbol key.
    instance_bodies: BTreeMap<(String, String), usize>,
    /// The lowered graph of each declared or generic function the prepared
    /// program writes, by module and name: the first prepared body wins.
    body_graphs: BTreeMap<(String, String), usize>,
    /// The plan of the prepared body last opened: its parameter forms and
    /// hidden result.
    pub(super) body_plan: Option<&'a BodyPlan>,
    /// The operand and statement sites of the body last opened, so a call
    /// written from the graph finds its prepared type arguments.
    pub(super) sites: SiteIndex,
    /// The site of the statement or terminator being written, whose planned
    /// operations decide its ownership work.
    pub(super) stmt_site: Option<clc_front::backend::ir::OperandSite>,
    /// True while emitting a statement or terminator value whose eager checks
    /// the front end already lowered to `Statement::Check`. The guard walk
    /// then keeps only the checks in conditionally evaluated arms, whose
    /// lowering stays deferred until the branch lowering handles them.
    pub(super) eager_guards: bool,
    /// The planned operations of the store being written: the statement's,
    /// or a fill's while its value is stored. A nested field, element or arm
    /// store has its own and clears this one.
    pub(super) store_ops: Option<&'a [clc_front::backend::ir::Operation]>,
    /// The site of the return being written.
    pub(super) return_site: Option<clc_front::backend::ir::OperandSite>,
    /// The program's plan: its initializers and module releases.
    pub(super) action: Option<PlanView<'a>>,
    /// The plan of the module initializer being written.
    pub(super) init_plan: Option<&'a clc_front::backend::ir::InitializerPlan>,
    /// The prepared body last opened, whose slot types the body's
    /// declarations and temporaries use.
    ///
    /// A temporary created in a generic body for a value the declaration
    /// cannot type (the selected member of a conditional take, for example)
    /// has the type the front end resolved from the value that fills it, so
    /// its declaration, its drop and its move-outs use the instance's shape.
    pub(super) body: Option<&'a ConcreteBody>,
    /// C name assigned to each source local or parameter of the open function.
    pub(super) local_names: BTreeMap<String, String>,
    /// Init locals handed out in the module initializer being emitted.
    ///
    /// A module initializer stores operands it must not re-evaluate into
    /// `__cl_itmp<N>` locals; the counter resets per init function, so the
    /// numbering is stable per function.
    pub(super) init_locals: usize,
    /// Constant-array data templates handed out so far.
    ///
    /// An eligible constant scalar array emits one block-scope
    /// `__cl_ctmpl_<n>` template. The counter resets per module init function
    /// and continues across user function bodies, so each emitted name is
    /// distinct within its function.
    pub(super) init_templates: usize,
    /// The owning init locals of the current init function, in the order
    /// they were taken over, each with the initializer expression, by its
    /// number in source pre-order, whose value it holds, and the local's
    /// type.
    pub(super) init_owners: Vec<(String, Option<u32>, Ty)>,
    /// The init local and the position each move-out statement empties.
    pub(super) init_move_outs: BTreeMap<String, (String, String)>,
    /// Move-out statements for retained view projections discovered while
    /// walking a nested initializer operand; they run after the global store.
    pub(super) init_pending_move_outs: Vec<String>,
    /// The initializer expression, by its number in source pre-order, whose
    /// value each init local of the current init function holds.
    pub(super) init_local_occurrences: BTreeMap<String, Option<u32>>,
    /// The position in `init_owners` of the binding being written's first
    /// owner.
    pub(super) init_slot_base: usize,
    /// The init local that holds each owned slot the module's initializers
    /// took over, with the recipe the plan releases the slot with and the
    /// local's type.
    pub(super) init_slot_owners: Vec<(clc_front::backend::ir::SlotId, String, Option<clc_front::backend::ir::RecipeId>, Ty)>,
    /// The recipes the initializer's plan records for the value the shared
    /// store core is storing and the values stored inside it, which its
    /// releases take: an initializer has no per-store operations. `None`
    /// outside such a store.
    pub(super) init_store: Option<Vec<clc_front::backend::ir::RecipeId>>,
    /// Init locals that hold a store-needing struct literal.
    ///
    /// A view destination that reads one member of such a literal moves the
    /// member out after the store and registers the local for release, so the
    /// residual sibling fields free while the view keeps the member's storage.
    pub(super) init_literal_locals: BTreeSet<String>,
    /// The store-needing literals created for the current global initializer.
    ///
    /// A view destination registers every one of them for release after the
    /// read member is moved out, so nested literals do not leak their residual
    /// fields.
    pub(super) init_global_literals: Vec<(String, Ty)>,
    /// True while the current global's initializer feeds a view destination.
    ///
    /// A view keeps the storage it points into for the program's lifetime, so
    /// the owned values of such an initializer are retained rather than
    /// released; every other destination copies its bytes and releases its
    /// temporaries.
    pub(super) init_retain_owners: bool,
    /// The call-result init locals of the current global initializer.
    ///
    /// The materializing walk may bind a fixed-array call result before the
    /// projection chain sees it. Marking the local lets the chain register that
    /// local for release and empty the selected position.
    pub(in crate::codegen) init_call_locals: BTreeSet<String>,
    /// The stored position of the current global initializer's view value.
    ///
    /// A view destination can store one constant position of a literal while
    /// its sibling fill rows release; the selection travels with the
    /// initializer walk so only unselected backing is registered for release.
    pub(in crate::codegen) init_select: program::ViewSelect,
    /// True while an argument a `take` parameter consumes is prepared.
    ///
    /// The callee frees a consumed value, so nothing in the argument's own
    /// subtree records an owner; the values flow into the callee unreleased
    /// here, exactly as the base behaved before the release pass existed.
    pub(super) init_skip_owner_binding: bool,
    /// True while a module initializer's walked literal fields are stored.
    ///
    /// The initializer walk already emitted each operand's runtime guards at
    /// the operand's source position. The fixed-array store core would emit
    /// them again, so this flag suppresses the second copy for that path.
    pub(super) init_walked_guards: bool,
    /// True while the stores about to run may reuse guards the walk already
    /// emitted.
    ///
    /// The module initializer walk emits each operand's runtime guards at the
    /// operand's source position. The store core would emit them again, so this
    /// flag suppresses the second copy for a whole module array fill and for a
    /// module struct-literal field. A conditional arm is never walked, so the
    /// store core clears the flag for arm stores; every set is saved and
    /// restored around its walk.
    pub(super) init_fill_guards_emitted: bool,
    /// The array literals of the module array fill being prepared, by
    /// address.
    ///
    /// The fill binds each call and conditional element of these literals
    /// into an init local before any element is stored, so the walk prepares
    /// their elements at their own positions and stores an earlier element
    /// that a later binding could reorder. The set is filled only while one
    /// fill's value is walked.
    pub(super) init_fill_rows: BTreeSet<usize>,
    /// Materializations whose fill was already emitted as a statement.
    ///
    /// A loop condition whose right `&&` operand carries a conditional
    /// receiver fills the receiver's temporary before the test. The renderer
    /// then reads the temporary instead of embedding the fill a second time.
    pub(super) prefilled_materializations: BTreeSet<ir::TempId>,
    /// Values rendered through a bound local instead of their own expression.
    ///
    /// The loop split freezes a conditional's condition into a boolean local
    /// before filling an arm. The final test reads the same local, so a fill
    /// that changes the condition cannot select the other, unfilled arm.
    pub(super) value_aliases: BTreeMap<usize, String>,
    /// Nesting depth of the conditional arms being prefilled in a loop test.
    ///
    /// A conditional nested inside an outer arm cannot freeze its condition
    /// at the outer scope: the declaration would live in the branch but the
    /// test reads it outside. Such a nested conditional keeps its inline
    /// guarded spelling.
    pub(super) prefill_branch_depth: usize,
    /// The temporary a flat loop's branch tests, while its header block is
    /// emitted: the condition stored into it splits like a structured loop
    /// header's (see `emit_split_condition_store`).
    pub(super) split_condition_temp: Option<clc_front::backend::ir::TempId>,
    /// Parameters rendered as a pointer because they are a writable lend of a
    /// non-duplicable struct; a member access on one dereferences first.
    pub(super) pointer_params: BTreeSet<String>,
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
    pub(super) result_var: Option<String>,
    /// The open function's return type.
    pub(super) return_ty: Ty,
    /// Blocks reachable from the open function's entry.
    pub(super) reachable: BTreeSet<ir::BlockId>,
    /// Blocks already emitted during the current structured pass.
    pub(super) emitted: BTreeSet<ir::BlockId>,
    /// Blocks that need a label because a `goto` reaches them, keyed by the
    /// label namespace that needs it.
    ///
    /// The structured emitter plans these in a first pass that writes no output
    /// and then prints them in the real pass, so a forward `goto` finds a label
    /// already in place. The namespace is the active deferred copy (zero for
    /// the main-body walk): a label needed inside a copy must not make the main
    /// walk print its own unused label, and vice versa.
    pub(super) pending_labels: BTreeSet<(ir::BlockId, u32)>,
    /// How many copies of each deferred block this function has emitted.
    ///
    /// A scope's cleanup activation emits its own copy of the scope's deferred
    /// blocks, so one deferred block can be copied several times into the
    /// function. The count gives each copy its own C label namespace: the
    /// first copy keeps the plain `__cl_b<N>` spelling and later copies suffix
    /// their labels, because C labels are function-scoped.
    pub(super) defer_copies: BTreeMap<ir::BlockId, u32>,
    /// The deferred roots whose copies are currently being emitted.
    ///
    /// A copy's own return cleanup can re-enter the running scope, so a nested
    /// activation of a root already emitting would recurse forever; it is a
    /// no-op. Activations of other roots emit normally.
    pub(super) active_defers: Vec<ir::BlockId>,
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
    pub(super) copy_region: Option<(ir::BlockId, ir::BlockId)>,
    /// Entry block of each structured loop, mapped to the branch that describes
    /// it. The entry is the branch block for a `while`/`for` and the body block
    /// for a `do ... while`, whose test lives after the body.
    pub(super) loop_entry: BTreeMap<ir::BlockId, ir::BlockId>,
    /// True while a planning pass runs; it suppresses output but records the
    /// labels the real pass needs.
    pub(super) suppress_output: bool,
    /// The live conditional stores whose saved destination may be consumed
    /// through a raw pointer.
    ///
    /// A nested materialization keeps its own save while the outer store is
    /// still live, so one optional capture loses the outer flag. The stack
    /// holds every live capture; a take sets each matching flag and range, and
    /// each store clears its own saved subrange before its arms run. A store
    /// restores the stack it found when it finishes.
    pub(super) take_capture: Vec<TakeCapture>,
    /// The C text of the destination of the owned conditional store being
    /// written: an arm whose plan takes the save again before its store does
    /// so only for this destination.
    pub(super) move_destination: Option<String>,
    /// The diagnostic sink, for the large-stack-frame warning.
    reports: Reports<'a>,
    /// The struct definitions this unit emits, in definition order, built
    /// once on first use.
    struct_unit_cache: std::cell::OnceCell<Vec<program::StructUnit>>,
}

/// The runtime alias record of one conditional store's saved destination.
#[derive(Clone)]
pub(super) struct TakeCapture {
    /// The boolean local that records whether an aliasing take ran.
    pub(super) flag: String,
    /// The destination address the take may have consumed.
    ///
    /// The value is a C address expression, not an lvalue: a fixed-array
    /// parameter is already the array address and cannot take its own
    /// address, while a scalar destination is rendered as `&(lvalue)`.
    pub(super) address: String,
    /// The saved copy's base address.
    pub(super) save_base: String,
    /// The saved copy's byte count, which is also the destination's extent.
    pub(super) save_bytes: String,
    /// The first byte of the save that the take consumed.
    pub(super) offset: String,
    /// The number of bytes the take consumed.
    pub(super) length: String,
}

/// Emits the whole translation unit for a successful compilation.
///
/// The emitter reports the large-stack-frame warning as it emits each function
/// body, so the driver renders it together with the front-end diagnostics.
///
/// `concrete` lists the bodies to write, in emission order, each with its
/// symbol key, its substitution and the concrete types of its slots; `plan`
/// holds each body's plan (its parameter forms among them) and the passing
/// form of every other formal the program spells.
pub fn emit(
    program: Lowered<'_>,
    concrete: &ConcreteProgram,
    plan: PlanView<'_>,
    profile: Profile,
    reports: Reports<'_>,
) -> String {
    let emitter = Emitter::new(program, concrete.bodies(), plan.bodies(), Some(plan), plan.forms(), profile, reports);
    emitter.run()
}

impl<'a> Emitter<'a> {
    /// The planned synchronous FFI hook wrappers, in lowering order.
    pub(super) fn hooks(&self) -> &'a [ir::HookPlan] {
        self.action.map(|plan| plan.hooks()).unwrap_or(&[])
    }

    /// The planned capturing closure site `site`, when the program has one.
    pub(super) fn closure(&self, site: usize) -> Option<&'a ir::ClosurePlan> {
        self.action.and_then(|plan| plan.closure(site))
    }

    /// The planned invocation form of the call `value`.
    pub(super) fn call_form(&self, value: &ir::Value) -> Option<&'a ir::CallForm> {
        let site = self.sites.site(value)?;
        self.body_plan?.call_form(site)
    }

    /// The planned C names of the closure value `value`.
    pub(super) fn closure_form(&self, value: &ir::Value) -> Option<&'a ir::ClosureForm> {
        let site = self.sites.site(value)?;
        self.body_plan?.closure_form(site)
    }

    /// The planned invocation form of the call statement being written.
    pub(super) fn statement_call_form(&self) -> Option<&'a ir::CallForm> {
        self.body_plan?.call_form(self.stmt_site.as_ref()?)
    }

    /// Records the emitter's own symbols for this program, before emission.
    ///
    /// The instance families come from every declared generic function; the
    /// exact helper set comes from what the program will emit.
    fn collect_generated_symbols(&mut self) {
        self.generic_prefixes = self
            .functions
            .values()
            .filter(|info| !info.decl.type_params.is_empty())
            .map(|info| format!("cl_{}__", info.decl.name))
            .collect();
        self.generated_symbols = self.generated_helper_symbols();
    }
}
