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

use clc_front::backend::ast::{EnumDecl, Expr, FuncDecl, Item, StructDecl, Type};
use clc_front::backend::ir;
use clc_front::backend::ir::{ActionPlan, BodyPlan, ConcreteBody, ConcreteProgram, ParameterForm, ParameterForms, SiteIndex};
use clc_front::backend::load::Module;
use clc_front::backend::profile::Profile;
use clc_front::backend::span::Span;
use clc_front::backend::{Lowered, Modules, Ownership, Reports, Sema, Sources};
use clc_front::backend::types::{resolve_ty, resolve_ty_folded, Ty, TyKind};

mod arms;
mod array_arms;
mod calls;
mod cleanup;
mod control;
mod drop;
mod expr;
mod function;
mod guards;
mod init;
mod plan;
mod program;
mod render;
pub mod shadow;
mod types;
mod updates;

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support;

use cleanup::Action;
use types::{declarator, function_declarator, mangle_module, type_key, Spelling};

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
    /// Lowered bodies keyed by module and function name.
    ///
    /// The drop plan looks a body up once per generic instance. A linear scan
    /// of every body would make a program with many functions quadratic, so
    /// the index is built once alongside the other program tables.
    bodies: BTreeMap<String, BTreeMap<String, &'a ir::Function>>,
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
    /// The plan of the prepared body last opened: its parameter forms and
    /// hidden result.
    pub(super) body_plan: Option<&'a BodyPlan>,
    /// The operand and statement sites of the body last opened, so a call
    /// written from the graph finds its prepared type arguments.
    pub(super) sites: SiteIndex,
    /// The site of the statement or terminator being written, whose planned
    /// operations decide its ownership work.
    pub(super) stmt_site: Option<clc_front::backend::ir::OperandSite>,
    /// The planned operations of the store being written: the statement's,
    /// or a fill's while its value is stored. A nested field, element or arm
    /// store has its own and clears this one.
    pub(super) store_ops: Option<&'a [clc_front::backend::ir::Operation]>,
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
    /// The owning init locals of the current init function, in creation order.
    ///
    /// The release pass frees them in reverse order at the init function's
    /// end; a local an untaken path left zero drops nothing.
    pub(super) init_owners: Vec<(String, Ty)>,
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
    /// Where each `defer` is registered, by scope and registration order.
    pub(super) defer_sites: BTreeMap<(usize, u32), (usize, usize)>,
    /// The immediate dominator of each block reachable from the entry.
    pub(super) idoms: Vec<Option<usize>>,
    /// The immediate dominators over the entry and every `defer` body root
    /// together, so dominance inside a deferred body is decided from the
    /// body's own root.
    pub(super) body_idoms: Vec<Option<usize>>,
    /// True while a direct whole-array store whose source, read through a raw
    /// pointer, may be its destination is written: the save form compares the
    /// addresses before it empties the source.
    pub(super) raw_alias_order: bool,
    /// The exit point whose cleanup is being written: its `defer` blocks run
    /// only when the path to that point registered them.
    pub(super) cleanup_at: Option<(usize, usize)>,
    /// The scope end whose cleanup is being written: every registration of
    /// that scope was reached there.
    pub(super) scope_end_at: Option<(usize, usize)>,
    /// The exit point running each `defer` body being written, outermost
    /// first (`None` where a shared ladder rung runs it). An exit inside a
    /// body has reached what the point running the body had reached.
    pub(super) defer_contexts: Vec<Option<(usize, usize)>>,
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
    /// True when the open function has a deferred body that leaves its own
    /// block range.
    ///
    /// Such a body runs inline at each exit edge, so its `break` or
    /// `continue` can preempt a return anywhere in the function and abandon
    /// the stored result. Every ordinary store in the function then releases
    /// a pending value first; the release is null-safe, so a path that
    /// preempted nothing stays a no-op. A function with no such defer keeps
    /// the release to the deferred-store path alone.
    pub(super) out_edge_defer: bool,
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
    /// The releases and emptyings written so far, when the debug comparison
    /// with the planned manifest is on.
    pub(super) shadow: Option<shadow::Recorder>,
    /// Releases and emptyings rendered as expression text, kept until a
    /// written line contains their text.
    pub(super) shadow_pending: std::cell::RefCell<Vec<shadow::Pending>>,
    /// How deep the current expression-form release recursion is.
    pub(super) shadow_text_depth: std::cell::Cell<usize>,
    /// The operand paths of the guarded materializations being rendered.
    pub(super) shadow_expr_path: std::cell::RefCell<Vec<Vec<u32>>>,
    /// The arm path of the expression-form owned conditionals being rendered,
    /// below the recorder's own arm (debug comparison only).
    pub(super) shadow_expr_guard: std::cell::RefCell<Vec<u32>>,
    /// The live conditional stores whose saved destination may be consumed
    /// through a raw pointer.
    ///
    /// A nested materialization keeps its own save while the outer store is
    /// still live, so one optional capture loses the outer flag. The stack
    /// holds every live capture; a take sets each matching flag and range, and
    /// each store clears its own saved subrange before its arms run. A store
    /// restores the stack it found when it finishes.
    pub(super) take_capture: Vec<TakeCapture>,
    /// The destination of the owned conditional assignment being written,
    /// as its C text and its place: a literal arm that moves part of it out
    /// takes the save again before it stores.
    pub(super) move_destination: Option<(String, ir::Place)>,
    /// The diagnostic sink, for the large-stack-frame warning.
    reports: Reports<'a>,
    /// The struct definitions this unit emits, in definition order, built
    /// once on first use.
    struct_unit_cache: std::cell::OnceCell<Vec<program::StructUnit>>,
    /// The drop helpers this unit emits, planned once on first use.
    drop_plan_cache: std::cell::OnceCell<drop::DropPlan>,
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
    plan: &ActionPlan,
    profile: Profile,
    reports: Reports<'_>,
) -> String {
    Emitter::new(program, concrete.bodies(), plan.bodies(), plan.forms(), profile, reports).run()
}

/// Writes a program and compares the releases and emptyings it writes with
/// the expected manifest `program` carries.
///
/// Returns the C text and every difference; without an expected manifest the
/// list is empty. `omit` drops the given zero-based written event before the
/// comparison, to prove the comparison is live.
pub fn emit_shadowed(
    program: Lowered<'_>,
    concrete: &ConcreteProgram,
    plan: &ActionPlan,
    profile: Profile,
    reports: Reports<'_>,
    omit: Option<usize>,
) -> (String, Vec<shadow::Difference>) {
    let Some(expected) = program.shadow() else {
        return (emit(program, concrete, plan, profile, reports), Vec::new());
    };
    let mut emitter = Emitter::new(program, concrete.bodies(), plan.bodies(), plan.forms(), profile, reports);
    emitter.shadow = Some(shadow::Recorder::new(omit));
    let (text, recorder) = emitter.run_recorded();
    let actual = recorder.map(shadow::Recorder::finish).unwrap_or_default();
    (text, shadow::compare(expected, &actual))
}

impl<'a> Emitter<'a> {
    /// Collects the program facts the emitter reads repeatedly.
    fn new(
        program: Lowered<'a>,
        concrete: &'a [ConcreteBody],
        plans: &'a [BodyPlan],
        forms: &'a ParameterForms,
        profile: Profile,
        reports: Reports<'a>,
    ) -> Self {
        let mut declared_bodies = BTreeMap::new();
        let mut instance_bodies = BTreeMap::new();
        for (position, body) in concrete.iter().enumerate() {
            match body.origin() {
                ir::Origin::Declared { module, name } => {
                    declared_bodies.entry((module.clone(), name.clone())).or_insert(position);
                }
                ir::Origin::Instance { name, .. } => {
                    instance_bodies
                        .entry((name.clone(), body.key().unwrap_or_default().to_owned()))
                        .or_insert(position);
                }
                ir::Origin::Lifted { .. } => {}
            }
        }
        let mut emitter = Self {
            program,
            modules: program.modules(),
            types: Spelling {
                table: program.types(),
                forms,
            },
            sema: program.sema(),
            ownership: program.ownership(),
            sources: program.sources(),
            profile,
            out: String::new(),
            functions: BTreeMap::new(),
            bodies: BTreeMap::new(),
            reserved_symbols: BTreeSet::new(),
            user_symbols: BTreeSet::new(),
            generic_prefixes: BTreeSet::new(),
            generated_symbols: BTreeSet::new(),
            instance_symbols: BTreeMap::new(),
            instance_symbol_set: BTreeSet::new(),
            ffi_functions: BTreeMap::new(),
            current_module: String::new(),
            globals: BTreeMap::new(),
            structs: BTreeMap::new(),
            enums: BTreeMap::new(),
            subst: BTreeMap::new(),
            instance_key: None,
            used_names: BTreeSet::new(),
            function: None,
            concrete,
            plans,
            declared_bodies,
            instance_bodies,
            body_plan: None,
            sites: SiteIndex::default(),
            stmt_site: None,
            store_ops: None,
            body: None,
            local_names: BTreeMap::new(),
            init_locals: 0,
            init_templates: 0,
            init_owners: Vec::new(),
            init_literal_locals: BTreeSet::new(),
            init_global_literals: Vec::new(),
            init_retain_owners: false,
            init_call_locals: BTreeSet::new(),
            init_select: program::ViewSelect::Whole,
            init_skip_owner_binding: false,
            init_walked_guards: false,
            init_fill_guards_emitted: false,
            init_fill_rows: BTreeSet::new(),
            prefilled_materializations: BTreeSet::new(),
            value_aliases: BTreeMap::new(),
            prefill_branch_depth: 0,
            split_condition_temp: None,
            pointer_params: BTreeSet::new(),
            scope_actions: BTreeMap::new(),
            defer_sites: BTreeMap::new(),
            idoms: Vec::new(),
            body_idoms: Vec::new(),
            raw_alias_order: false,
            cleanup_at: None,
            scope_end_at: None,
            defer_contexts: Vec::new(),
            deferred_at: BTreeMap::new(),
            rungs: Vec::new(),
            labels: BTreeMap::new(),
            used_rung_labels: BTreeSet::new(),
            deferred_result_store: false,
            out_edge_defer: false,
            result_var: None,
            return_ty: Ty::void(),
            reachable: BTreeSet::new(),
            emitted: BTreeSet::new(),
            pending_labels: BTreeSet::new(),
            defer_copies: BTreeMap::new(),
            active_defers: Vec::new(),
            cleanup_frames: Vec::new(),
            label_copy: 0,
            copy_region: None,
            loop_entry: BTreeMap::new(),
            suppress_output: false,
            shadow: None,
            shadow_pending: std::cell::RefCell::new(Vec::new()),
            shadow_text_depth: std::cell::Cell::new(0),
            shadow_expr_path: std::cell::RefCell::new(Vec::new()),
            shadow_expr_guard: std::cell::RefCell::new(Vec::new()),
            take_capture: Vec::new(),
            move_destination: None,
            reports,
            struct_unit_cache: std::cell::OnceCell::new(),
            drop_plan_cache: std::cell::OnceCell::new(),
        };
        emitter.collect();
        emitter
    }

    /// Reports one warning through the shared diagnostic sink.
    pub(super) fn warn(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.reports
            .push(clc_front::backend::diag::Diagnostic::warning(code, message, span));
    }

    /// Builds the per-program lookup tables.
    fn collect(&mut self) {
        let modules: Vec<&'a Module> = self.modules.modules().values().collect();
        for module in modules {
            for item in &module.items {
                match item {
                    Item::Func(decl) => {
                        self.user_symbols.insert(format!(
                            "cl_{}_{}",
                            mangle_module(&module.name),
                            decl.name
                        ));
                        self.functions
                            .entry((module.name.clone(), decl.name.clone()))
                            .or_insert(FuncInfo {
                                module: module.name.clone(),
                                decl,
                            });
                    }
                    Item::Struct(decl) => {
                        self.structs.entry(decl.name.clone()).or_insert(decl);
                    }
                    Item::Enum(decl) => {
                        if !self.enums.contains_key(&decl.name) {
                            let values = self.enum_member_values(module, decl);
                            self.enums.insert(
                                decl.name.clone(),
                                EnumInfo { decl, values },
                            );
                        }
                    }
                    Item::GlobalLet(decl) => {
                        self.record_global(
                            module,
                            &decl.name,
                            Some(&decl.ty),
                            &decl.value,
                            decl.volatile,
                        );
                    }
                    Item::GlobalConst(decl) => {
                        self.record_global(module, &decl.name, Some(&decl.ty), &decl.value, false);
                    }
                    Item::Ffi(block) => {
                        for signature in &block.decls {
                            self.ffi_functions
                                .entry((module.name.clone(), signature.name.clone()))
                                .or_insert(signature);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.bodies = body_index(self.ownership.functions());
        self.collect_reserved_symbols();
        self.collect_generated_symbols();
        self.assign_instance_symbols();
        self.check_ffi_collisions();
    }

    /// Rejects a user `ffi` declaration that would redeclare a runtime symbol
    /// with an incompatible prototype.
    ///
    /// An `ffi` name is a literal C symbol, so it cannot be renamed the way a
    /// user function can. Re-declaring a public stdlib prototype with the same
    /// shape is harmless and allowed; a different shape, a binding to an
    /// internal shim helper, or a name the emitter defines for this program
    /// (a generic instance, a fixed prelude helper, or an emitted Box, zero,
    /// lambda, or hook helper) would make the translation unit fail to
    /// compile. A name the compiling profile's C compilers reserve as a
    /// keyword, or its headers define as a macro of either kind, is rejected
    /// too: the keyword cannot name a function, and the macro would expand
    /// the emitted prototype. Report it at the declaration instead.
    fn check_ffi_collisions(&mut self) {
        let mut embedded: BTreeMap<String, String> = BTreeMap::new();
        for ((module, _), signature) in &self.ffi_functions {
            if self
                .modules
                .modules()
                .get(module)
                .is_some_and(|found| found.embedded)
            {
                embedded.insert(signature.name.clone(), self.ffi_signature(signature));
            }
        }
        let mut conflicts = Vec::new();
        for ((module, _), signature) in &self.ffi_functions {
            if self
                .modules
                .modules()
                .get(module)
                .is_none_or(|found| found.embedded)
            {
                continue;
            }
            // A clash with the runtime or an embedded module is cured by
            // importing that module; a clash with a symbol the compiler
            // generates for this program is not, so the help names the cause.
            // A keyword the profile's compilers reserve, or a macro its
            // headers define, breaks the emitted prototype, so each is a
            // clash of its own.
            let cause = if let Some(expected) = embedded.get(&signature.name) {
                (*expected != self.ffi_signature(signature)).then_some(RUNTIME_CLASH_HELP)
            } else if self.is_module_initializer(&signature.name) {
                Some(GENERATED_CLASH_HELP)
            } else if self.reserved_symbols.contains(&signature.name) {
                Some(RUNTIME_CLASH_HELP)
            } else if is_reserved_word(&signature.name, self.profile) {
                Some(RESERVED_WORD_HELP)
            } else if is_header_macro(&signature.name, self.profile) {
                Some(HEADER_MACRO_HELP)
            } else if is_header_declaration(&signature.name, self.profile) {
                Some(HEADER_DECLARATION_HELP)
            } else if self.mismatches_builtin(signature) {
                Some(BUILTIN_MISMATCH_HELP)
            } else if self.is_emitted_symbol(&signature.name) {
                Some(GENERATED_CLASH_HELP)
            } else {
                None
            };
            if let Some(help) = cause {
                conflicts.push((module.clone(), signature.name.clone(), signature.name_span, help));
            }
        }
        for (module, name, span, help) in conflicts {
            self.reports.push(
                clc_front::backend::diag::Diagnostic::error(
                    "E11101",
                    format!("duplicate declaration of '{name}' in module '{module}'"),
                    span,
                )
                .with_help(help),
            );
        }
    }

    /// True when a GCC compile leg of the profile has a built-in function of
    /// the binding's name whose type differs from the binding's prototype.
    fn mismatches_builtin(&self, signature: &clc_front::backend::ast::FuncSignature) -> bool {
        let returns = self.ffi_c_type(&resolve_ty(&signature.returns, &[], self.types.table));
        let params: Vec<String> = signature
            .params
            .iter()
            .map(|param| self.ffi_c_type(&resolve_ty(&param.ty, &[], self.types.table)))
            .collect();
        mismatches_builtin(&signature.name, &returns, &params, self.profile)
    }

    /// True when `symbol` is the generated initializer `cl_init_<module>` of
    /// one of the program's modules.
    fn is_module_initializer(&self, symbol: &str) -> bool {
        self.modules
            .modules()
            .values()
            .any(|module| symbol == format!("cl_init_{}", mangle_module(&module.name)))
    }

    /// Records the C names the runtime and generated helpers define.
    ///
    /// The shim scan covers its functions, typedefs, globals, and macros. The
    /// generated set adds every `cl_init_<module>` initializer and every
    /// embedded-module FFI name, because those bindings are also emitted into
    /// the same unit.
    fn collect_reserved_symbols(&mut self) {
        self.reserved_symbols = types::runtime_symbols(&format!(
            "{}{}",
            crate::shim::shim(self.profile),
            crate::shim::shim_suffix(self.profile)
        ));
        for module in self.modules.modules().values() {
            self.reserved_symbols
                .insert(format!("cl_init_{}", mangle_module(&module.name)));
        }
        for ((module, _), signature) in &self.ffi_functions {
            if self
                .modules
                .modules()
                .get(module)
                .is_some_and(|found| found.embedded)
            {
                self.reserved_symbols.insert(signature.name.clone());
            }
        }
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

    /// Assigns every generic instance its C symbol, in monomorphization order.
    ///
    /// An instance keeps the `cl_<function>__<key>` spelling unless that
    /// spelling enters a helper family, is a runtime or fixed prelude name, is
    /// an emitted helper, or was already given to an earlier instance (a
    /// generic struct's key holds `__`, so `get<Holder<i32>>` and
    /// `get__Holder<i32>` spell one symbol). Such an instance takes the
    /// `__user` suffix, grown with `_` until it misses every exact set. The
    /// order is the ownership stage's discovery order, so the result is
    /// stable for a given program.
    fn assign_instance_symbols(&mut self) {
        let mut assigned: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut taken: BTreeSet<String> = BTreeSet::new();
        for (_, name, key) in self.instance_bodies() {
            let id = (name.to_owned(), key.to_owned());
            if assigned.contains_key(&id) {
                continue;
            }
            let base = format!("cl_{}__{}", id.0, id.1);
            let symbol = if self.is_generated_spelling(&base) || taken.contains(&base) {
                let mut candidate = format!("{base}__user");
                while self.is_taken_symbol(&candidate) || taken.contains(&candidate) {
                    candidate.push('_');
                }
                candidate
            } else {
                base
            };
            taken.insert(symbol.clone());
            assigned.insert(id, symbol);
        }
        self.instance_symbol_set = taken;
        self.instance_symbols = assigned;
    }

    /// The prepared generic instances in recorded order, each with its
    /// declared name and its symbol key.
    pub(super) fn instance_bodies(&self) -> impl Iterator<Item = (&'a ConcreteBody, &'a str, &'a str)> + 'a {
        self.concrete.iter().filter_map(|body| match body.origin() {
            ir::Origin::Instance { name, .. } => Some((body, name.as_str(), body.key().unwrap_or_default())),
            _ => None,
        })
    }

    /// The C symbol of one generic function instance.
    ///
    /// Every prototype, definition, call, and reference reads the map built
    /// before emission, so they agree; an instance the map does not hold keeps
    /// the ordinary spelling.
    pub(super) fn instance_symbol(&self, function: &str, key: &str) -> String {
        self.instance_symbols
            .get(&(function.to_owned(), key.to_owned()))
            .cloned()
            .unwrap_or_else(|| format!("cl_{function}__{key}"))
    }

    /// True when a spelling belongs to the runtime, a fixed prelude helper, an
    /// emitted helper, or one of the generated helper families.
    ///
    /// The families cover the Box, zero, lambda, and hook helpers whatever the
    /// program emits, so a generic named `box_alloc` or `lambda_0` never
    /// meets a helper that only a later change to the program would add.
    fn is_generated_spelling(&self, symbol: &str) -> bool {
        self.reserved_symbols.contains(symbol)
            || FIXED_PRELUDE_HELPERS.contains(&symbol)
            || self.generated_symbols.contains(symbol)
            || GENERATED_HELPER_FAMILIES
                .iter()
                .any(|family| symbol.starts_with(family))
    }

    /// True when an unsuffixed user spelling must take the `__user` suffix.
    ///
    /// It does when it belongs to the runtime or a generated helper, or when
    /// it enters a declared generic function's instance family and so could
    /// meet one of its instances.
    fn is_reserved_symbol(&self, symbol: &str) -> bool {
        self.is_generated_spelling(symbol)
            || self
                .generic_prefixes
                .iter()
                .any(|prefix| symbol.starts_with(prefix.as_str()))
    }

    /// True when a renamed candidate is already taken.
    ///
    /// Only exact sets can take a candidate: the runtime set, the other user
    /// spellings, the `ffi` names, the fixed and emitted helpers, and the
    /// instance symbols. A family prefix is not checked here, so the suffix
    /// loop always ends, and a candidate equal to a real helper moves on
    /// (`module box; func alloc` spells the runtime's `cl_box_alloc`, and its
    /// candidate `cl_box_alloc__user` is the Box helper of a boxed struct
    /// named `user`).
    fn is_taken_symbol(&self, symbol: &str) -> bool {
        self.is_emitted_symbol(symbol)
            || self.user_symbols.contains(symbol)
            || self
                .ffi_functions
                .values()
                .any(|signature| signature.name == symbol)
    }

    /// True for an exact symbol the unit defines apart from the user's own
    /// declarations: a runtime name, a fixed prelude helper, an emitted
    /// helper, or a generic instance.
    ///
    /// An `ffi` literal cannot be renamed, so one that spells such a symbol is
    /// rejected; a family prefix alone does not count, so a helper spelling
    /// the program does not emit stays legal.
    fn is_emitted_symbol(&self, symbol: &str) -> bool {
        self.reserved_symbols.contains(symbol)
            || FIXED_PRELUDE_HELPERS.contains(&symbol)
            || self.generated_symbols.contains(symbol)
            || self.instance_symbol_set.contains(symbol)
    }
    /// The folded value of every member of `decl`, in declaration order.
    ///
    /// The sequence is folded with the declaring module's folder. The checker
    /// already rejected a non-constant or out-of-range member; the literal
    /// fallback keeps emission total if it is reached through a diagnostic
    /// path.
    fn enum_member_values(&self, module: &Module, decl: &EnumDecl) -> Vec<(String, i128)> {
        let mut folder = self.program.consts(module);
        if let Some(values) = folder.enum_member_values(&decl.name) {
            return values;
        }
        let mut next: i128 = 0;
        decl.members
            .iter()
            .map(|member| {
                let value = member
                    .value
                    .as_ref()
                    .and_then(clc_front::backend::types::int_literal_value)
                    .unwrap_or(next);
                next = value + 1;
                (member.name.clone(), value)
            })
            .collect()
    }

    fn record_global(
        &mut self,
        module: &Module,
        name: &str,
        declared: Option<&Type>,
        init: &'a Expr,
        volatile: bool,
    ) {
        self.user_symbols.insert(format!(
            "cl_{}_{}",
            mangle_module(&module.name),
            name
        ));
        let ty = declared
            .map(|ty| resolve_ty_folded(ty, &[], self.types.table, module, self.modules))
            .or_else(|| self.expr_type(init))
            .unwrap_or_else(Ty::unknown);
        self.globals
            .entry(ir::GlobalId::new(&module.name, name))
            .or_insert(GlobalInfo {
                module: module.name.clone(),
                name: name.to_owned(),
                ty,
                volatile,
            });
    }

    /// Runs the emission phases in order.
    ///
    /// Every emitted typedef precedes its uses: the fixed-width and handle
    /// typedefs come first, the enum typedefs and struct forward typedefs
    /// follow, the slice typedefs name element typedefs declared above, and
    /// the struct definitions, closure environments, prototypes, and bodies
    /// come after every type they name.
    fn run(self) -> String {
        self.run_recorded().0
    }

    /// Writes the program, returning the text and the recorder.
    fn run_recorded(mut self) -> (String, Option<shadow::Recorder>) {
        self.report_generic_collisions();
        self.emit_header();
        self.out.push_str(crate::shim::shim(self.profile));
        self.emit_typedefs();
        self.emit_enum_typedefs();
        self.emit_struct_forward_typedefs();
        self.emit_slice_typedefs();
        self.emit_struct_definitions();
        self.emit_row_slice_typedefs();
        self.emit_closure_declarations();
        self.emit_prototypes();
        self.emit_box_helpers();
        self.emit_globals();
        self.emit_init_functions();
        self.emit_bodies();
        self.emit_hook_support();
        self.emit_entry_stub();
        // The 2.0+ Workbench/icon/expansion shim follows the user program so
        // its headers' macros cannot rewrite user identifiers.
        self.emit_shim_suffix();
        (self.out, self.shadow)
    }

    /// Appends the profile's runtime suffix, each runtime file starting with
    /// its own `#line 1 "compiler/runtime/<file>"`.
    ///
    /// The suffix follows the program, so without a directive its lines would
    /// be attributed to the last source line the program mapped. A separator
    /// between files is written before the next file's directive, so every
    /// file's lines are counted from its own first line.
    fn emit_shim_suffix(&mut self) {
        for piece in crate::shim::shim_suffix_pieces(self.profile) {
            if let Some(file) = piece.file {
                if !self.out.is_empty() && !self.out.ends_with('\n') {
                    self.out.push('\n');
                }
                let path = c_string_body(&format!("compiler/runtime/{file}"));
                self.out.push_str(&format!("#line 1 \"{path}\"\n"));
            }
            self.out.push_str(piece.text);
        }
    }

    // -- shared helpers ------------------------------------------------------

    /// Appends one line to the output.
    ///
    /// A planning pass suppresses output so the structured emitter can record
    /// the label set without writing a first copy of the body.
    pub(super) fn push(&mut self, line: &str) {
        if self.suppress_output {
            return;
        }
        self.out.push_str(line);
        self.out.push('\n');
        self.shadow_commit(line);
    }

    /// The resolved type of an expression, with any active generic
    /// substitution applied.
    pub(super) fn expr_type(&self, expr: &Expr) -> Option<Ty> {
        self.sema
            .expr_types()
            .get(&(expr as *const Expr as usize))
            .cloned()
            .map(|ty| self.substitute(&ty))
    }

    /// Applies the active generic substitution to a type and marks closure
    /// types with the active instance specialization.
    pub(super) fn substitute(&self, ty: &Ty) -> Ty {
        let substituted = substitute_in(ty, &self.subst);
        self.tag_closure_instance(substituted)
    }

    /// Marks every closure type in `ty` with the active instance spelling.
    ///
    /// A closure type created in a generic instance body names its specialized
    /// callable struct, so a local or temporary that holds it matches the
    /// environment and function pointer the creation site builds. A site with
    /// no specialization for the active instance is left alone, so shared
    /// lifted functions and non-generic closures keep their names.
    fn tag_closure_instance(&self, ty: Ty) -> Ty {
        let Some(key) = self.instance_key.as_deref() else {
            return ty;
        };
        self.tag_closure_instance_with(ty, key)
    }

    /// The recursive worker of [`Self::tag_closure_instance`].
    fn tag_closure_instance_with(&self, mut ty: Ty, key: &str) -> Ty {
        match &mut ty.kind {
            TyKind::Closure(closure) => {
                if closure.instance.is_none() && self.has_lifted_specialization(closure.id, key) {
                    closure.instance = Some(key.to_owned());
                }
            }
            TyKind::Raw(inner) => {
                **inner = self.tag_closure_instance_with((**inner).clone(), key);
            }
            TyKind::Array { element, .. } => {
                **element = self.tag_closure_instance_with((**element).clone(), key);
            }
            TyKind::Struct(_, args) => {
                for arg in args {
                    *arg = self.tag_closure_instance_with(arg.clone(), key);
                }
            }
            TyKind::Func(signature) => {
                for param in &mut signature.params {
                    param.ty = self.tag_closure_instance_with(param.ty.clone(), key);
                }
                signature.returns =
                    Box::new(self.tag_closure_instance_with((*signature.returns).clone(), key));
            }
            _ => {}
        }
        ty
    }

    /// True when the lifted site is emitted for the instance named `key`.
    pub(super) fn has_lifted_specialization(&self, site: usize, key: &str) -> bool {
        self.ownership
            .lifted_specializations()
            .iter()
            .any(|specialization| {
                specialization.site == site && self.instance_typekey(&specialization.args) == key
            })
    }

    /// The empty-state initializer of a type under the selected profile.
    ///
    /// The hosted-amiga ABI declares `BPTR`, the file/lock handle type, as an
    /// integer, so a pointer constant would not convert to it. The integer
    /// constant `0` is the null value for both an integer and a pointer handle,
    /// so the hosted profile replaces the `NULL` empty state with it. The
    /// freestanding profile keeps the same spelling for consistency with the
    /// provisional ABI; every other type keeps its fixed empty state.
    pub(super) fn empty_state(&self, ty: &Ty) -> String {
        let base = types::empty_state(ty);
        if matches!(self.profile, Profile::HostedAmiga | Profile::HostedAmiga13 | Profile::Freestanding)
            && base == "NULL"
        {
            "0".to_owned()
        } else {
            base
        }
    }

    /// The null literal under the selected profile.
    ///
    /// See [`Self::empty_state`]: the hosted-amiga and freestanding ABIs use the
    /// integer constant `0` as the null spelling. The host profile keeps
    /// `NULL`, which the emitted C and its tests pin.
    pub(super) fn null_literal(&self) -> &'static str {
        if matches!(self.profile, Profile::HostedAmiga | Profile::HostedAmiga13 | Profile::Freestanding) {
            "0"
        } else {
            "NULL"
        }
    }

    /// The source line a span maps to.
    pub(super) fn line_of(&self, span: Span) -> u32 {
        self.sources.location(span.file, span.start as usize).line
    }

    /// The logical path a span belongs to.
    pub(super) fn path_of(&self, span: Span) -> &str {
        self.sources.path(span.file)
    }

    /// Writes a `#line` directive for a construct whose source is known.
    pub(super) fn emit_line_directive(&mut self, span: Span) {
        let line = self.line_of(span);
        let path = c_string_body(self.path_of(span));
        self.push(&format!("#line {line} \"{path}\""));
    }

    /// Writes the `#line` directive of the hook support a capturing hook
    /// lambda needs: the lambda expression's line.
    ///
    /// `site` is the semantic lambda site a hook callback's closure carries;
    /// every such site records its span.
    pub(super) fn emit_lambda_line_directive(&mut self, site: usize) {
        if let Some(span) = self.sema.lambda_spans().get(&site).copied() {
            self.emit_line_directive(span);
        }
    }

    /// The mangled symbol of a module-level binding.
    pub(super) fn global_symbol(&self, module: &str, name: &str) -> String {
        self.user_symbol(module, name)
    }

    /// The mangled symbol of a user function.
    pub(super) fn function_symbol(&self, module: &str, name: &str) -> String {
        self.user_symbol(module, name)
    }

    /// The C spelling of one user declaration, avoiding reserved symbols.
    ///
    /// The ordinary spelling is `cl_<module>_<name>`. If the runtime shim or a
    /// generated helper already defines that name, the declaration gets a
    /// `__user` suffix; the suffix grows until it also misses every other user
    /// declaration, so two renamed symbols cannot meet. The result is stable
    /// for a given program and does not change any non-colliding spelling.
    fn user_symbol(&self, module: &str, name: &str) -> String {
        let base = format!("cl_{}_{}", mangle_module(module), name);
        if !self.is_reserved_symbol(&base) {
            return base;
        }
        let mut candidate = format!("{base}__user");
        while self.is_taken_symbol(&candidate) {
            candidate.push('_');
        }
        candidate
    }

    /// Picks a unique C name for a local the compiler generates.
    ///
    /// A generated spelling (`__cl_save`, a generated owner `__cl_owned0`) is
    /// fixed by the emitter and never escaped; it only takes a `_<n>` suffix
    /// when the function already uses it.
    pub(super) fn unique_local(&mut self, name: &str) -> String {
        let base = sanitize_identifier(name);
        let candidate = first_free_spelling(base, |candidate| self.used_names.contains(candidate), false);
        self.used_names.insert(candidate.clone());
        candidate
    }

    /// Picks a unique C name for a local the program declared.
    ///
    /// The source name is escaped first, so a name C or the unit's headers
    /// would read differently gets its stable suffix; a shadowing or duplicate
    /// spelling then takes the counter, which steps over keywords and listed
    /// names as well as the function's used names.
    pub(super) fn unique_source_local(&mut self, name: &str) -> String {
        let base = source_c_name(name);
        let candidate = first_free_spelling(base, |candidate| self.used_names.contains(candidate), true);
        self.used_names.insert(candidate.clone());
        candidate
    }

    /// Reserves the C names the emitter generates for a function body.
    ///
    /// The generated spellings are fixed strings in the emitted C — the
    /// closure environment, the hoisted result, and the temporaries — so a
    /// source binding that shares one de-duplicates instead of colliding with
    /// it.
    pub(super) fn seed_generated_names(&mut self, temps: usize) {
        self.used_names.insert("__env".to_owned());
        self.used_names.insert("__cl_ret".to_owned());
        for index in 0..temps {
            self.used_names.insert(format!("__cl_tmp{index}"));
        }
    }

    /// The signature of a non-generic function.
    fn function_signature(&self, module: &str, decl: &FuncDecl) -> String {
        let symbol = self.function_symbol(module, &decl.name);
        let forms = self.declared_plan(module, &decl.name).map(BodyPlan::parameter_forms);
        self.signature_with_symbol(module, decl, &BTreeMap::new(), forms, &symbol)
    }

    /// The plan of a declared function's prepared body.
    pub(super) fn declared_plan(&self, module: &str, name: &str) -> Option<&'a BodyPlan> {
        let position = *self.declared_bodies.get(&(module.to_owned(), name.to_owned()))?;
        self.plans.get(position)
    }

    /// The plan of a generic instance's prepared body, by declared name and
    /// symbol key.
    pub(super) fn instance_plan(&self, name: &str, key: &str) -> Option<&'a BodyPlan> {
        let position = *self.instance_bodies.get(&(name.to_owned(), key.to_owned()))?;
        self.plans.get(position)
    }

    /// Builds a full C function signature.
    ///
    /// `forms` are the planned parameter forms of the function's prepared
    /// body; a declaration with none (it has no lowered body) takes the
    /// program's form for each written parameter.
    fn signature_with_symbol(
        &self,
        module: &str,
        decl: &FuncDecl,
        subst: &BTreeMap<String, Ty>,
        forms: Option<&[ParameterForm]>,
        symbol: &str,
    ) -> String {
        let storage = if decl.exported { "" } else { "static " };
        let ret = self.resolve_in_module(module, &decl.returns, &type_param_names(decl));
        let ret = substitute_in(&ret, subst);
        let mut params: Vec<String> = Vec::new();
        let c_names = self.param_c_names(module, decl);
        for (index, param) in decl.params.iter().enumerate() {
            let ty = self.resolve_in_module(module, &param.ty, &type_param_names(decl));
            let ty = substitute_in(&ty, subst);
            let c_name = &c_names[index];
            let form = forms
                .and_then(|forms| forms.get(index).copied())
                .unwrap_or_else(|| self.types.forms.form(&ty, param.mode));
            if form == ParameterForm::ByPointer {
                params.push(declarator(&Ty::raw(ty), c_name, self.types));
            } else {
                params.push(declarator(&ty, c_name, self.types));
            }
        }
        // The shared declarator adds the hidden destination for a by-value
        // fixed-array return and nests a func-typed return in place.
        let signature = function_declarator(&ret, params, symbol, None, self.types);
        format!("{storage}{signature}")
    }

    /// The C names of a declaration's parameters, in order.
    ///
    /// A parameter whose written name collides with a module callee carries a
    /// masked IR spelling, so the emitted signature must use the same spelling
    /// as the local-name table and the lowered callee names. The IR function
    /// is found by its declaration: its parameter list is the declaration's in
    /// order, and masking never changes the count. A declaration without an
    /// emitted body keeps its written names.
    fn param_c_names(&self, module: &str, decl: &FuncDecl) -> Vec<String> {
        let ir_function = self
            .bodies
            .get(module)
            .and_then(|bodies| bodies.get(&decl.name))
            .copied();
        match ir_function {
            Some(function) => {
                let names = function.params.iter().map(|param| param.name.as_str());
                self.unique_param_names(function.temps.len(), names)
            }
            None => {
                self.unique_param_names(0, decl.params.iter().map(|param| param.name.as_str()))
            }
        }
    }

    /// The unique C names of a parameter list, in declaration order.
    ///
    /// Each name takes its source spelling, escaped like a local's, and is
    /// then de-duplicated against the names assigned before it, so a masked
    /// spelling (`give#0` becoming `give_0`) can never collide with a
    /// literally-named sibling parameter. The emitted signature, the
    /// local-name table, and the pointer-param keys resolve through this one
    /// pass, so they agree by construction; prototypes, definitions, and lifted
    /// lambdas all spell their parameters here.
    pub(super) fn unique_param_names<'n>(
        &self,
        temps: usize,
        names: impl Iterator<Item = &'n str>,
    ) -> Vec<String> {
        let mut used: BTreeSet<String> = BTreeSet::new();
        // The generated spellings are fixed strings in the emitted C — the
        // closure environment, the hoisted result, and the temporaries — so
        // they are reserved first: a parameter that shares one de-duplicates
        // instead of colliding with it. The reservation is part of this one
        // pure pass, so the signature and the body agree by construction.
        used.insert("__env".to_owned());
        used.insert("__cl_ret".to_owned());
        for index in 0..temps {
            used.insert(format!("__cl_tmp{index}"));
        }
        let mut resolved: Vec<String> = Vec::new();
        for name in names {
            let candidate = first_free_spelling(source_c_name(name), |candidate| used.contains(candidate), true);
            used.insert(candidate.clone());
            resolved.push(candidate);
        }
        resolved
    }

    /// Resolves a called function name against the emitting module.
    ///
    /// A module-qualified name names its declaration exactly, with or without
    /// an import, and wins over a same-named function of the caller's module;
    /// a qualified name that reaches no function is a func value, an intrinsic,
    /// or a helper, so no simple-name fallback applies. Otherwise the caller's
    /// own module wins, so two modules with a same-named function each call
    /// their own. When the caller declares no such function, a name bound by
    /// one of the caller's imports resolves to that module's function, so an
    /// imported same-named function is not mistaken for ambiguous. Only then is
    /// a unique function of that name elsewhere used; an ambiguous name resolves
    /// to `None` rather than guessing.
    pub(super) fn resolve_function(&self, name: &str) -> Option<&FuncInfo<'a>> {
        if let Some((module, simple)) = name.rsplit_once('.') {
            return self
                .functions
                .get(&(module.to_owned(), simple.to_owned()));
        }
        if let Some(info) = self
            .functions
            .get(&(self.current_module.clone(), name.to_owned()))
        {
            return Some(info);
        }
        // The caller's import table disambiguates a name declared in more than
        // one module. The binding's local name may be an alias, so the lookup
        // uses the original imported name in the target module.
        if let Some(module) = self.modules.module(&self.current_module) {
            if let Some(binding) = module.import(name) {
                if let Some(info) = self
                    .functions
                    .get(&(binding.module.clone(), binding.original.clone()))
                {
                    return Some(info);
                }
            }
        }
        let mut found: Option<&FuncInfo<'a>> = None;
        for ((_, simple), info) in &self.functions {
            if simple != name {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(info);
        }
        found
    }

    /// Resolves an `ffi` declaration by its call name.
    ///
    /// A module-qualified name resolves in that module only. A simple name
    /// resolves the way a call does: the caller's module first, then an import
    /// binding, and only then a unique declaration elsewhere; an ambiguous
    /// name resolves to `None` rather than guessing another module's function.
    pub(super) fn ffi_callee_signature(&self, name: &str) -> Option<&'a clc_front::backend::ast::FuncSignature> {
        if let Some((module, simple)) = name.rsplit_once('.') {
            return self
                .ffi_functions
                .get(&(module.to_owned(), simple.to_owned()))
                .copied();
        }
        if let Some(signature) = self
            .ffi_functions
            .get(&(self.current_module.clone(), name.to_owned()))
        {
            return Some(*signature);
        }
        if let Some(module) = self.modules.module(&self.current_module) {
            if let Some(binding) = module.import(name) {
                if let Some(signature) = self
                    .ffi_functions
                    .get(&(binding.module.clone(), binding.original.clone()))
                {
                    return Some(*signature);
                }
            }
        }
        let mut found: Option<&'a clc_front::backend::ast::FuncSignature> = None;
        for ((_, simple), signature) in &self.ffi_functions {
            if simple != name {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(*signature);
        }
        found
    }

    /// True when the caller's module declares the function, or one of its
    /// imports binds the name to a function.
    ///
    /// The scope rule the call resolution follows: a function bound in the
    /// caller's module or by one of its imports is the callee, while a
    /// function of the same simple name elsewhere is not in scope. A guard
    /// that decides between a function and a module-level value of the same
    /// name must not treat `resolve_function`'s unique-function-elsewhere arm
    /// as a binding. An `ffi` signature is in scope the same way.
    pub(super) fn function_in_scope(&self, name: &str) -> bool {
        if self
            .functions
            .contains_key(&(self.current_module.clone(), name.to_owned()))
        {
            return true;
        }
        if self.ffi_callee_signature(name).is_some() {
            return true;
        }
        self.modules
            .module(&self.current_module)
            .and_then(|module| module.import(name))
            .is_some_and(|binding| {
                self.functions
                    .contains_key(&(binding.module.clone(), binding.original.clone()))
            })
    }

    /// The first declared function with a simple name.
    ///
    /// A generic instance records only the simple name, so this lookup keeps
    /// the instance emission working; generic instances dedupe by name alone.
    pub(super) fn first_function_by_name(&self, name: &str) -> Option<&FuncInfo<'a>> {
        self.functions
            .iter()
            .find(|((_, simple), _)| simple == name)
            .map(|(_, info)| info)
    }

    /// The substitution for a generic instantiation.
    ///
    /// The instance carries the checked type arguments, so the substitution
    /// binds each declared parameter to its concrete type directly and a
    /// function-typed argument keeps its exact signature.
    fn instance_subst(&self, decl: &FuncDecl, args: &[Ty]) -> BTreeMap<String, Ty> {
        let params: Vec<String> = decl.type_params.iter().map(|p| p.name.clone()).collect();
        clc_front::backend::types::instance_bindings(&params, args)
    }

    /// The symbol key of a function instance: its type arguments under the
    /// canonical key scheme, joined with `_`.
    ///
    /// This is the spelling of the prepared bodies' keys, so a closure type
    /// tagged here names the same specialization the prepared instance does.
    fn instance_typekey(&self, args: &[Ty]) -> String {
        let keys: Vec<String> = args.iter().map(type_key).collect();
        keys.join("_")
    }

    // -- local type helpers --------------------------------------------------

    /// Resolves a written type in the current generic scope.
    pub(super) fn resolve_written(&self, ty: &Type) -> Ty {
        let params: Vec<String> = self.subst.keys().cloned().collect();
        let resolved = self.resolve_in_module(&self.current_module, ty, &params);
        self.substitute(&resolved)
    }

    /// Resolves a written type in a named module, folding constant extents.
    ///
    /// The module supplies the constant environment a `const`-sized extent
    /// needs, so this matches the type stage's resolution; a name with no
    /// loaded module (a program that was already rejected) falls back to the
    /// literal-only resolver.
    pub(super) fn resolve_in_module(
        &self,
        module_name: &str,
        ty: &Type,
        type_params: &[String],
    ) -> Ty {
        match self.modules.module(module_name) {
            Some(module) => {
                resolve_ty_folded(ty, type_params, self.types.table, module, self.modules)
            }
            None => resolve_ty(ty, type_params, self.types.table),
        }
    }
}

/// Escapes text for the inside of a C string literal, without the quotes.
///
/// `#line` directives carry source paths, and a path may hold a backslash
/// (every Windows path), a double quote, or a control character. A backslash
/// and a double quote are escaped with a backslash; every byte below 0x20 and
/// 0x7F becomes a three-digit octal escape, so the next character can never
/// extend it. The C compilers read the emitted C with trigraphs enabled
/// (`-std=c99`), so every `?` that follows a `?` is written `\?` and a path
/// can never form a trigraph. All other bytes, including UTF-8 sequences, are
/// kept, so a plain path is written exactly as given.
///
/// ```ignore
/// assert_eq!(c_string_body("C:\\a\tb"), "C:\\\\a\\011b");
/// assert_eq!(c_string_body("a??=b"), "a?\\?=b");
/// ```
pub(crate) fn c_string_body(text: &str) -> String {
    let mut body = String::with_capacity(text.len());
    let mut after_question = false;
    for ch in text.chars() {
        match ch {
            '\\' => body.push_str("\\\\"),
            '"' => body.push_str("\\\""),
            '\u{0}'..='\u{1f}' | '\u{7f}' => body.push_str(&format!("\\{:03o}", ch as u32)),
            '?' if after_question => body.push_str("\\?"),
            other => body.push(other),
        }
        // Every `?` after a `?` is escaped, so no two `?` ever touch in the
        // output and a run like `???=` cannot leave a trigraph behind.
        after_question = ch == '?';
    }
    body
}

/// Indexes lowered bodies by module and declaration name.
///
/// A loop's speculative pass can lower one body twice, so the first record
/// wins: that is the body the emitter used before the index existed. One
/// lookup table replaces a scan per declaration, so emitting many functions
/// no longer compares every body against every declaration.
///
/// Lifted lambda bodies are excluded. Their IR names are `cl_lambda_<site>`,
/// which can equal a user declaration's name, but they are emitted through the
/// lifted path with their own signature. Occupying a declaration slot would
/// let a lambda lowered first hand its body to the same-named user function.
fn body_index(functions: &[ir::Function]) -> BTreeMap<String, BTreeMap<String, &ir::Function>> {
    let mut index: BTreeMap<String, BTreeMap<String, &ir::Function>> = BTreeMap::new();
    for function in functions.iter().filter(|f| f.lambda_site.is_none()) {
        index
            .entry(function.module.clone())
            .or_default()
            .entry(function.name.clone())
            .or_insert(function);
    }
    index
}

/// Applies a substitution to a type.
fn substitute_in(ty: &Ty, subst: &BTreeMap<String, Ty>) -> Ty {
    clc_front::backend::types::substitute(ty, subst)
}

/// The type-parameter names of a declaration.
fn type_param_names(decl: &FuncDecl) -> Vec<String> {
    decl.type_params.iter().map(|param| param.name.clone()).collect()
}

/// Turns a name into the bytes of a C identifier.
///
/// Every byte that cannot appear in an identifier, and a leading digit,
/// becomes `_`, so an IR spelling such as `give#0` becomes `give_0`. The
/// result is not checked against C's keywords or the unit's names; a source
/// name takes [`source_c_name`] for that. An empty name, which no source can
/// write, becomes `_0`, so the result is always an identifier.
pub(super) fn sanitize_identifier(name: &str) -> String {
    let mut result = String::new();
    for (index, ch) in name.chars().enumerate() {
        let valid = ch == '_' || ch.is_ascii_alphanumeric();
        if !valid || (index == 0 && ch.is_ascii_digit()) {
            result.push('_');
        } else {
            result.push(ch);
        }
    }
    if result.is_empty() {
        return "_0".to_owned();
    }
    result
}

/// The first of `base`, `base_1`, `base_2`, … that `taken` does not hold.
///
/// For a source name (`source` true) the counter also steps over a C keyword
/// or a listed unit name, so a de-duplicated source spelling never lands on a
/// header name. `base` itself is never such a name: an escaped spelling is
/// kept apart from the list by the list's own invariant.
fn first_free_spelling(base: String, taken: impl Fn(&str) -> bool, source: bool) -> String {
    let mut candidate = base.clone();
    let mut counter = 1;
    while taken(&candidate) || (source && counter_must_skip(&candidate)) {
        candidate = format!("{base}_{counter}");
        counter += 1;
    }
    candidate
}

/// The C spelling of a name the program wrote: a local, a parameter, a struct
/// field, or a captured binding.
///
/// The name is sanitized and then escaped with [`escape_c_name`], so a name C
/// or the unit's headers would read differently gets the stable `_0` suffix
/// and every other name keeps its source spelling.
pub(super) fn source_c_name(name: &str) -> String {
    escape_c_name(&sanitize_identifier(name))
}

/// The C spelling of a member: a struct field or a closure environment's
/// capture field.
///
/// Every place that writes a member name after `.` or `->`, or as the field
/// of `offsetof`, spells it here, so a struct definition and every access to
/// it agree without knowing the struct's type. The spelling is the escaped
/// source name and takes no counter: member names are unique within their
/// struct, and the escape is injective. The members of the runtime's own
/// structs (a view's `ptr` and `len`, a callable's `fn` and `env`) are in no
/// escape class, so they pass through unchanged.
pub(super) fn member_c_name(name: &str) -> String {
    source_c_name(name)
}

/// A dotted member path (`a.b.c`) with every segment spelled by
/// [`member_c_name`].
pub(super) fn member_path<'s>(segments: impl IntoIterator<Item = &'s str>) -> String {
    segments
        .into_iter()
        .map(member_c_name)
        .collect::<Vec<_>>()
        .join(".")
}

/// The escaped spelling of a C identifier.
///
/// A name is escaped when it, or the name left after removing one or more
/// trailing `_<digits>` groups, is a C keyword, an identifier C reserves for
/// the implementation, or a name the emitted unit's headers and runtime
/// define or declare (the committed list). An escaped name gains `_0`; every
/// other name is returned unchanged.
///
/// The rule is injective. Appending a fixed suffix is injective, and an
/// escaped result is itself escaped-shaped (its root is the escaped name), so
/// it can never equal a name that is kept. `_0` also stays apart from the
/// uniqueness counter, which starts at `_1`. The empty name, which no source
/// can write, is `_0`.
///
/// So `count` stays `count`, `int` becomes `int_0`, `int_0` becomes
/// `int_0_0`, `EOF_2` becomes `EOF_2_0`, `__LINE__` becomes `__LINE___0`, and
/// the empty name becomes `_0`.
pub fn escape_c_name(name: &str) -> String {
    if name.is_empty() {
        return "_0".to_owned();
    }
    if is_escaped_shape(name) {
        format!("{name}_0")
    } else {
        name.to_owned()
    }
}

/// True when `name`, or `name` with one or more trailing `_<digits>` groups
/// removed, is in one of the three escape classes.
///
/// The stripped roots matter because a counter or an escape suffix appends a
/// `_<digits>` group: `EOF_2` must be escaped as well, or a source `EOF_2`
/// could meet the counter's second spelling of a source `EOF`.
fn is_escaped_shape(name: &str) -> bool {
    let mut root = name;
    loop {
        if in_escape_class(root) {
            return true;
        }
        match strip_digit_group(root) {
            Some(shorter) => root = shorter,
            None => return false,
        }
    }
}

/// `name` without its last `_<digits>` group, when it ends in one and keeps a
/// non-empty root.
fn strip_digit_group(name: &str) -> Option<&str> {
    let digits = name.len() - name.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let root = name[..name.len() - digits].strip_suffix('_')?;
    (!root.is_empty()).then_some(root)
}

/// True for a name in one of the three escape classes: a C keyword, an
/// identifier C reserves for the implementation, or a listed unit name.
fn in_escape_class(name: &str) -> bool {
    is_c_keyword(name) || is_reserved_identifier(name) || is_listed_c_name(name)
}

/// True for a candidate the uniqueness counter must step over: a C keyword or
/// a listed unit name, so a counter spelling never lands on a header name.
///
/// A reserved-shaped candidate is not stepped over. Every spelling built on a
/// reserved name keeps that shape (`__LINE___0`, `__LINE___0_1`), so skipping
/// it would never end; the escape accepts the same shape for the same reason.
fn counter_must_skip(name: &str) -> bool {
    is_c_keyword(name) || is_listed_c_name(name)
}

/// True for a C99 keyword, or `bool`, which every leg's `<stdbool.h>` defines
/// as a macro.
fn is_c_keyword(name: &str) -> bool {
    matches!(
        name,
        "auto" | "break" | "case" | "char" | "const" | "continue" | "default" | "do" | "double"
            | "else" | "enum" | "extern" | "float" | "for" | "goto" | "if" | "inline" | "int"
            | "long" | "register" | "restrict" | "return" | "short" | "signed" | "sizeof"
            | "static" | "struct" | "switch" | "typedef" | "union" | "unsigned" | "void"
            | "volatile" | "while" | "_Bool" | "_Complex" | "_Imaginary" | "bool"
    )
}

/// True for an identifier C99 §7.1.3 reserves for the implementation: one
/// that begins with `__`, or with `_` and an upper-case letter.
///
/// The shape covers `_Pragma`, `__func__`, `__LINE__`, GCC's
/// `__attribute__`, and vbcc's `__chip`, none of which a header lists.
fn is_reserved_identifier(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with("__")
        || (bytes.first() == Some(&b'_') && bytes.get(1).is_some_and(u8::is_ascii_uppercase))
}

/// The helpers the emitter writes into every unit's prelude, whatever the
/// program uses.
const FIXED_PRELUDE_HELPERS: [&str; 5] = [
    "cl_str",
    "cl_string_view",
    "cl_zero_ClStr",
    "cl_string_ptr",
    "cl_string_len",
];

/// The prefixes of the generated helper families: Box allocation and drop
/// helpers per element key, struct and fixed-array drop helpers per type key,
/// zero helpers per struct and slice, lifted lambdas and their
/// specializations, and the hook support.
const GENERATED_HELPER_FAMILIES: [&str; 7] = [
    "cl_box_alloc__",
    "cl_box_drop__",
    "cl_drop__",
    "cl_drop_arr__",
    "cl_zero_Cl",
    "cl_lambda_",
    "cl_hook_",
];

/// The help of an `ffi` clash with the runtime or an embedded module.
const RUNTIME_CLASH_HELP: &str =
    "the runtime or an embedded module already declares this C symbol; import the standard-library module instead";

/// The help of an `ffi` clash with a symbol the compiler generates.
const GENERATED_CLASH_HELP: &str = "the compiler generates a C symbol of this name for this program (a generic instance or a generated helper), so a C function of this name cannot be bound";

/// The help of an `ffi` binding whose name the target's headers define as a
/// macro.
const HEADER_MACRO_HELP: &str = "the target's C headers define this name as a macro, so it cannot be bound with ffi; call it through a standard-library module or a runtime helper";

/// The help of an `ffi` binding whose name the target's headers declare as
/// a typedef, an object, or an enumerator.
const HEADER_DECLARATION_HELP: &str = "the target's C headers declare this name as a type, an object, or a constant, so no C function can have it and it cannot be bound with ffi; bind a differently named C wrapper";

/// The help of an `ffi` binding to a built-in function of the target's C
/// compiler with another type.
const BUILTIN_MISMATCH_HELP: &str = "the target's C compiler has a built-in function of this name with another type, so this prototype does not build; declare the binding with the built-in's own parameter and return types, or bind a differently named C wrapper";

/// The help of an `ffi` binding whose name the target's C compiler reserves.
const RESERVED_WORD_HELP: &str = "the target's C compiler reserves this name for a keyword or a built-in name, so no C function can have it and it cannot be bound with ffi";

/// The words the pinned C compilers reserve beyond the C99 keywords, in byte
/// order: the C11 and later keywords, GCC's extension keywords, built-in type
/// names, and the names its preprocessor defines without a `#define`
/// (`__LINE__`, `__has_include`). Each one makes `extern int NAME(void);`
/// fail to compile on some compile leg, or a strict build reject it: a type
/// keyword such as `_Alignas` declares nothing, and `__VA_ARGS__` may appear
/// only inside a variadic macro. A newer GCC may add words.
const RESERVED_WORDS: &[&str] = &[
    "_Alignas", "_Alignof", "_Atomic", "_BitInt", "_Countof", "_Decimal128", "_Decimal32",
    "_Decimal64", "_Decimal64x", "_Float128", "_Float128x", "_Float16", "_Float32", "_Float32x", "_Float64",
    "_Float64x", "_Generic", "_Maxof", "_Minof", "_Noreturn", "_Pragma", "_Static_assert",
    "_Thread_local", "__BASE_FILE__", "__COUNTER__", "__DATE__", "__FILE_NAME__", "__FILE__",
    "__FUNCTION__", "__GIMPLE", "__INCLUDE_LEVEL__", "__LINE__", "__PHI", "__PRETTY_FUNCTION__",
    "__RTL", "__TIMESTAMP__", "__TIME__", "__VA_ARGS__", "__VA_OPT__", "__alignof", "__alignof__", "__asm", "__asm__",
    "__attribute", "__attribute__", "__auto_type", "__bf16", "__builtin_assoc_barrier",
    "__builtin_call_with_static_chain", "__builtin_choose_expr", "__builtin_complex",
    "__builtin_convertvector", "__builtin_counted_by_ref", "__builtin_has_attribute",
    "__builtin_ms_va_list", "__builtin_offsetof", "__builtin_shuffle", "__builtin_shufflevector",
    "__builtin_stdc_bit_ceil", "__builtin_stdc_bit_floor", "__builtin_stdc_bit_width",
    "__builtin_stdc_count_ones", "__builtin_stdc_count_zeros", "__builtin_stdc_first_leading_one",
    "__builtin_stdc_first_leading_zero", "__builtin_stdc_first_trailing_one",
    "__builtin_stdc_first_trailing_zero", "__builtin_stdc_has_single_bit",
    "__builtin_stdc_leading_ones", "__builtin_stdc_leading_zeros", "__builtin_stdc_rotate_left",
    "__builtin_stdc_rotate_right", "__builtin_stdc_trailing_ones", "__builtin_stdc_trailing_zeros",
    "__builtin_sysv_va_list", "__builtin_tgmath", "__builtin_types_compatible_p",
    "__builtin_va_arg", "__builtin_va_list", "__complex", "__complex__", "__const", "__const__",
    "__extension__", "__float128", "__float80", "__func__", "__has_attribute", "__has_builtin",
    "__has_c_attribute", "__has_cpp_attribute", "__has_embed", "__has_extension", "__has_feature",
    "__has_include", "__has_include_next", "__imag", "__imag__", "__inline", "__inline__",
    "__int128", "__int128_t", "__label__", "__null", "__real", "__real__", "__restrict",
    "__restrict__", "__signed", "__signed__", "__thread", "__transaction_atomic",
    "__transaction_cancel", "__transaction_relaxed", "__typeof", "__typeof__", "__typeof_unqual",
    "__typeof_unqual__", "__uint128_t", "__volatile", "__volatile__",
];

/// The words the hosted-amiga profile's vbcc compiler reserves beyond
/// [`RESERVED_WORDS`], in byte order: its storage, register, and calling
/// keywords, and the few built-in names its compiler declares itself
/// (`__ctype_b_loc`). Each one makes `extern int NAME(void);` fail on vbcc;
/// GCC's legs accept them as ordinary names.
const VBCC_RESERVED_WORDS: &[&str] = &[
    "__alwaysreturn", "__amigainterrupt", "__attr", "__chip", "__ctype_b_loc", "__entry", "__far",
    "__fp0ret", "__interrupt", "__mask", "__modsint64_020", "__near", "__noinline", "__noreturn",
    "__nosidefx", "__oldvlasp", "__readsmem", "__reg", "__regargs", "__regsused", "__saveds",
    "__section", "__stack", "__stack2", "__stdargs", "__str", "__varsmodified", "__varsused",
    "__vattr", "__vbccargs", "__writesmem",
];

/// True when a compile leg of `profile` reserves `name`, so a C function of
/// that name cannot be declared: a C99 keyword, a word every GCC leg's
/// compiler may reserve, or on `hosted-amiga` a vbcc keyword.
fn is_reserved_word(name: &str, profile: Profile) -> bool {
    is_c_keyword(name)
        || RESERVED_WORDS.binary_search(&name).is_ok()
        || (profile == Profile::HostedAmiga && VBCC_RESERVED_WORDS.binary_search(&name).is_ok())
}

/// The macros of both kinds the emitted unit's headers define, one per line
/// in byte order, each followed by a tab and the space-separated profiles
/// whose compile legs define it. A profile written `profile:rc24` is one only
/// the rc24 product toolchain's legs of that profile define, which marks
/// where the list is re-derived, not what it means here. An object-like
/// macro that only renames a function the same leg declares is left out,
/// because a binding of its name still reaches that function.
const C_MACROS: &str = include_str!("codegen/c_macros.txt");

/// True when a compile leg of `profile` defines `name` as a macro, which
/// would expand an `ffi` prototype of that name.
///
/// A macro breaks only the units of the profiles whose headers define it, so
/// a name listed for the Amiga profiles alone stays bindable on `host`.
fn is_header_macro(name: &str, profile: Profile) -> bool {
    listed_macro_profiles(name).is_some_and(|profiles| {
        profiles
            .split(' ')
            .any(|listed| listed.split_once(':').map_or(listed, |(listed, _)| listed) == profile.name())
    })
}

/// The typedef, object, and enumerator names the emitted unit's headers
/// declare at file scope, one per line in byte order, each followed by a tab
/// and the space-separated profiles whose compile legs declare it (a
/// `profile:rc24` entry is one only the rc24 product toolchain declares). A
/// function of such a name redeclares it as a different kind of symbol.
const C_DECLS: &str = include_str!("codegen/c_decls.txt");

/// The GCC built-in functions each compile leg's unit does not declare, with
/// GCC's own type for each. The `@leg` lines come first: each names a leg,
/// its profile, and the leg's spelling of every C type an `ffi` prototype
/// uses. Every other line is a built-in's name followed by one
/// `leg=type` entry per leg that has it. A type is written as GCC prints it,
/// with no space after a comma or a parenthesis.
const C_BUILTINS: &str = include_str!("codegen/c_builtins.txt");

/// True when a compile leg of `profile` declares `name` as a typedef, an
/// object, or an enumerator, so a function prototype of that name does not
/// build.
fn is_header_declaration(name: &str, profile: Profile) -> bool {
    listed_entry(C_DECLS, name).is_some_and(|profiles| {
        profiles
            .split(' ')
            .any(|listed| listed.split_once(':').map_or(listed, |(listed, _)| listed) == profile.name())
    })
}

/// True when a GCC compile leg of `profile` has a built-in function `name`
/// whose type differs from the prototype `returns(params)`, spelled with the
/// `ffi` ABI typedefs. GCC rejects such a declaration under
/// `-Werror=builtin-declaration-mismatch`; a declaration with GCC's own type
/// builds, so it stays bindable. A part with no spelling on a leg (a struct,
/// a function pointer) counts as different.
fn mismatches_builtin(name: &str, returns: &str, params: &[String], profile: Profile) -> bool {
    let Some(entries) = listed_entry(C_BUILTINS, name) else {
        return false;
    };
    for entry in entries.split('\t') {
        let Some((legs, expected)) = entry.split_once('=') else {
            continue;
        };
        for leg in legs.split(',') {
            let Some(spellings) = builtin_leg(leg, profile) else {
                continue;
            };
            if spelled_type(spellings, returns, params).as_deref() != Some(expected) {
                return true;
            }
        }
    }
    false
}

/// The prototype `returns(params)` in a leg's GCC spelling, or `None` when
/// a part has no spelling on that leg.
fn spelled_type(spellings: &str, returns: &str, params: &[String]) -> Option<String> {
    let spell = |c_type: &str| {
        spellings
            .split('\t')
            .find_map(|pair| pair.split_once('=').filter(|(abi, _)| *abi == c_type).map(|(_, gcc)| gcc))
    };
    let returns = spell(returns)?;
    let spelled: Option<Vec<&str>> = params.iter().map(|param| spell(param)).collect();
    let spelled = spelled?;
    let params = if spelled.is_empty() { "void".to_owned() } else { spelled.join(",") };
    Some(format!("{returns}({params})"))
}

/// The type spellings of the GCC leg `leg` when it compiles `profile`'s
/// units, from its `@leg` line.
fn builtin_leg(leg: &str, profile: Profile) -> Option<&'static str> {
    C_BUILTINS.lines().take_while(|line| line.starts_with('@')).find_map(|line| {
        let mut fields = line.splitn(4, '\t');
        let (_, name, leg_profile, spellings) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
        (name == leg && leg_profile == profile.name()).then_some(spellings)
    })
}

/// The profiles the macro list names for `name`, when it lists the name.
fn listed_macro_profiles(name: &str) -> Option<&'static str> {
    listed_entry(C_MACROS, name)
}

/// The text after the first tab of the line of `list` whose first field is
/// `name`, when the list has one.
///
/// Each list is sorted by name, so the embedded text is binary-searched in
/// place by line, as [`is_listed_c_name`] searches the name list: a lookup
/// parses and allocates nothing.
fn listed_entry(list: &'static str, name: &str) -> Option<&'static str> {
    let text = list.as_bytes();
    let key = name.as_bytes();
    // Every line that starts before `low` sorts below `name`; every line that
    // starts at or after `high` sorts above it.
    let (mut low, mut high) = (0, text.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let start = text[low..middle]
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(low, |index| low + index + 1);
        let end = text[start..high]
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(high, |index| start + index);
        let line = text[start..end].strip_suffix(b"\r").unwrap_or(&text[start..end]);
        let listed = line.split(|&byte| byte == b'\t').next().unwrap_or(line);
        match listed.cmp(key) {
            std::cmp::Ordering::Equal if !listed.is_empty() => {
                let (_, profiles) = list[start..end].trim_end_matches('\r').split_once('\t')?;
                return Some(profiles);
            }
            std::cmp::Ordering::Equal | std::cmp::Ordering::Less => low = (end + 1).min(high),
            std::cmp::Ordering::Greater => high = start,
        }
    }
    None
}

/// The names the emitted unit's headers and runtime define or declare at file
/// scope on any supported toolchain: macros of both kinds, typedefs,
/// functions, objects, and enumerators, one per line in byte order.
const C_NAMES: &str = include_str!("codegen/c_names.txt");

/// True for a name in the committed list of unit names.
///
/// The list is sorted by bytes, so the embedded text is binary-searched in
/// place by line: nothing is parsed or allocated when the compiler starts,
/// which would otherwise cost every compile a split of the whole list.
fn is_listed_c_name(name: &str) -> bool {
    let text = C_NAMES.as_bytes();
    let name = name.as_bytes();
    // Every line that starts before `low` sorts below `name`; every line that
    // starts at or after `high` sorts above it.
    let (mut low, mut high) = (0, text.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let start = text[low..middle]
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(low, |index| low + index + 1);
        let end = text[start..high]
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(high, |index| start + index);
        let line = text[start..end].strip_suffix(b"\r").unwrap_or(&text[start..end]);
        match line.cmp(name) {
            std::cmp::Ordering::Equal => return !line.is_empty(),
            std::cmp::Ordering::Less => low = (end + 1).min(high),
            std::cmp::Ordering::Greater => high = start,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reserved_word_tables_are_sorted_unique_and_disjoint() {
        for table in [RESERVED_WORDS, VBCC_RESERVED_WORDS] {
            assert!(
                table.windows(2).all(|pair| pair[0].as_bytes() < pair[1].as_bytes()),
                "a reserved-word table is not in strict byte order"
            );
        }
        for word in VBCC_RESERVED_WORDS {
            assert!(RESERVED_WORDS.binary_search(word).is_err(), "{word} is in both tables");
        }
        for word in RESERVED_WORDS.iter().chain(VBCC_RESERVED_WORDS) {
            assert!(!is_c_keyword(word), "{word} is a C99 keyword, which is_c_keyword covers");
        }
    }

    #[test]
    fn a_vbcc_word_is_reserved_on_hosted_amiga_only() {
        assert!(is_reserved_word("__reg", Profile::HostedAmiga));
        for profile in [Profile::Host, Profile::HostedAmiga13, Profile::Freestanding] {
            assert!(!is_reserved_word("__reg", profile), "{profile:?}");
            assert!(is_reserved_word("_Alignof", profile), "{profile:?}");
            assert!(is_reserved_word("inline", profile), "{profile:?}");
        }
        assert!(!is_reserved_word("strlen", Profile::Host));
    }

    #[test]
    fn the_macro_lookup_finds_every_listed_name_and_no_other() {
        for line in C_MACROS.lines() {
            let (name, profiles) = line.split_once('\t').expect("a tab before the profiles");
            assert_eq!(listed_macro_profiles(name), Some(profiles), "{name}");
        }
        for name in ["", "A", "zzzz_not_a_macro", "EOFX", "EO"] {
            assert_eq!(listed_macro_profiles(name), None, "{name}");
        }
        assert!(is_header_macro("EOF", Profile::Host));
        assert!(!is_header_macro("EOF", Profile::Freestanding));
        assert!(is_header_macro("MEMF_ANY", Profile::HostedAmiga));
        assert!(!is_header_macro("MEMF_ANY", Profile::Host));
        // A macro only the rc24 toolchain's headers define is listed for the
        // profile all the same.
        assert!(is_header_macro("FOPEN_MAX", Profile::HostedAmiga13));
        assert!(!is_header_macro("FOPEN_MAX", Profile::Freestanding));
    }

    #[test]
    fn escaped_names_keep_or_suffix_as_documented() {
        assert_eq!(escape_c_name("count"), "count");
        assert_eq!(escape_c_name("int"), "int_0");
        assert_eq!(escape_c_name("int_0"), "int_0_0");
        assert_eq!(escape_c_name("EOF_2"), "EOF_2_0");
        assert_eq!(escape_c_name("__LINE__"), "__LINE___0");
        assert_eq!(escape_c_name(""), "_0");
    }

    #[test]
    fn identifiers_are_sanitized_for_c() {
        assert_eq!(sanitize_identifier("value"), "value");
        assert_eq!(sanitize_identifier("_tmp"), "_tmp");
        assert_eq!(sanitize_identifier("2fast"), "_fast");
        assert_eq!(sanitize_identifier("a-b"), "a_b");
    }

    #[test]
    fn c_keywords_receive_a_stable_suffix() {
        assert_eq!(source_c_name("int"), "int_0");
        assert_eq!(source_c_name("return"), "return_0");
        assert_eq!(source_c_name("while"), "while_0");
        // Sanitizing only replaces bytes; the keyword check belongs to the
        // source-name spelling.
        assert_eq!(sanitize_identifier("int"), "int");
    }

    #[test]
    fn an_empty_name_still_yields_a_valid_identifier() {
        assert_eq!(sanitize_identifier(""), "_0");
        assert_eq!(source_c_name(""), "_0");
    }

    #[test]
    fn the_in_place_search_finds_exactly_the_listed_names() {
        let listed: BTreeSet<&str> = C_NAMES.lines().collect();
        assert!(listed.len() > 1000, "the list is read whole");
        for name in &listed {
            assert!(is_listed_c_name(name), "{name} is listed");
            for neighbour in [format!("{name}_"), format!("_{name}"), name[..name.len() - 1].to_owned()] {
                assert_eq!(
                    is_listed_c_name(&neighbour),
                    listed.contains(neighbour.as_str()),
                    "{neighbour:?} beside {name}"
                );
            }
        }
        assert!(!is_listed_c_name(""));
        assert!(!is_listed_c_name("\u{1}"));
        assert!(!is_listed_c_name("\u{7f}"));
    }

    #[test]
    fn the_source_counter_steps_over_listed_names() {
        // `DAY` is kept, but `DAY_1` through `DAY_7` are header macros, so a
        // second source `DAY` in one function must not be spelled `DAY_1`.
        assert!(is_listed_c_name("DAY_1") && is_listed_c_name("DAY_7"));
        assert!(!is_listed_c_name("DAY") && !is_listed_c_name("DAY_8"));
        let taken = |candidate: &str| candidate == "DAY";
        assert_eq!(first_free_spelling("DAY".to_owned(), taken, true), "DAY_8");
        // A generated name keeps the plain counter.
        assert_eq!(first_free_spelling("DAY".to_owned(), taken, false), "DAY_1");
        // A reserved-shaped base is accepted as is, so the loop ends.
        let reserved = |candidate: &str| candidate == "__LINE___0";
        assert_eq!(
            first_free_spelling("__LINE___0".to_owned(), reserved, true),
            "__LINE___0_1"
        );
    }
}
