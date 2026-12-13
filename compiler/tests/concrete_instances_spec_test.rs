//! Specification tests for concrete function bodies.
//!
//! Before emission the front end prepares one concrete body per emitted
//! function: every non-generic declared function, one body per recorded
//! instance of a generic function, and one body per lifted lambda, or one per
//! enclosing instance when the lambda's types depend on the enclosing type
//! parameters. All instances of one declaration share the single lowered graph
//! and carry their own substituted slot types, so no slot of a prepared body
//! names a type parameter.
//!
//! The identity group prepares one generic body used at `String`, `i32` and
//! `str` and then at `String` again, and checks the instance identities, their
//! order and shared graph, the dependent and independent lambda bodies, and
//! the concrete slot types.
//!
//! The control group checks that an unused generic has no body, that repeated
//! nested calls produce one body per recorded key, that a contextual `null`
//! and an opaque member read in a generic body compile normally, and that the
//! instantiation limits still report `E10305` at the same site and write no
//! translation unit, while a program exactly at the instance bound compiles.
//!
//! The unresolved-type group prepares hand-built graphs: a parameter, return,
//! local or temporary whose type still names an unbound type parameter is a
//! preparation error naming the function and the slot, and the same graph with
//! the parameter bound prepares. The group holds in debug and release builds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ast::Mode as ParamMode;
use clc::diag::Severity;
use clc::ir::concrete::{self, Origin};
use clc::ir::{Builder, Function, Param, Terminator};
use clc::profile::Profile;
use clc::types::{substitute, FuncParam, FuncTy, Ty, TyKind, TypeTable};

/// How long one compiler run may take before the case fails as a hang.
const COMPILER_TIMEOUT: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------
// Scratch directories and bounded compiler runs.
// ---------------------------------------------------------------------------

/// Temporary directory under the repository's `build/tmp` that removes itself
/// when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("build")
            .join("tmp")
            .join(format!("clc-concrete-{}-{tag}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }

    /// Path of the scratch directory.
    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The result of one bounded compiler run.
struct Run {
    /// How the process ended.
    status: ExitStatus,
    /// Everything the process wrote to standard error.
    stderr: String,
}

impl Run {
    /// Every error line on standard error.
    fn errors(&self) -> Vec<&str> {
        self.stderr.lines().filter(|line| line.starts_with("error ")).collect()
    }
}

/// Compiles `source` for the host profile with the built `clc` and returns the
/// scratch directory, the run, the source path and the emitted-C path.
///
/// A run that outlives the time limit or ends by a signal fails the case: a
/// crash or a hang is never an acceptable answer from the compiler.
fn compile(tag: &str, source: &str) -> (ScratchDir, Run, PathBuf, PathBuf) {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source)
        .unwrap_or_else(|err| panic!("{tag}: cannot write the program: {err}"));
    let c_path = scratch.path().join("out.c");
    let stderr_path = scratch.path().join("stderr");
    let stderr_file = std::fs::File::create(&stderr_path)
        .unwrap_or_else(|err| panic!("{tag}: cannot create the stderr capture: {err}"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o"])
        .arg(&c_path)
        .arg(&source_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .expect("failed to spawn the compiler binary");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("cannot wait for the compiler") {
            break status;
        }
        if started.elapsed() > COMPILER_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{tag}: the compiler ran longer than {COMPILER_TIMEOUT:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stderr = std::fs::read_to_string(&stderr_path).unwrap_or_default();
    assert!(
        status.code().is_some(),
        "{tag}: the compiler ended by a signal; stderr:\n{stderr}"
    );
    (scratch, Run { status, stderr }, source_path, c_path)
}

/// Compiles `source` and asserts the compiler accepted it and wrote the
/// translation unit.
fn assert_compiles(tag: &str, source: &str) {
    let (_scratch, run, _source_path, c_path) = compile(tag, source);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{tag}: the compiler rejected the program; stderr:\n{}",
        run.stderr
    );
    assert!(c_path.exists(), "{tag}: an accepted program must produce a translation unit");
}

// ---------------------------------------------------------------------------
// Preparing a whole program in process.
// ---------------------------------------------------------------------------

/// Where a prepared body comes from, copied out of the prepared program.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// A non-generic declared function.
    Declared { module: String, name: String },
    /// One recorded instance of a generic function.
    Instance { module: String, name: String, ordinal: usize },
    /// A lifted lambda, specialized for an enclosing instance or shared.
    Lifted { site: usize, enclosing: Option<String> },
}

/// One prepared body, copied out of the prepared program.
#[derive(Clone, Debug)]
struct Body {
    kind: Kind,
    function: usize,
    key: Option<String>,
    bindings: BTreeMap<String, Ty>,
    params: Vec<Ty>,
    ret: Ty,
    locals: Vec<Ty>,
    temps: Vec<Ty>,
}

impl Body {
    /// Every slot type of the body: parameters, result, locals and temps.
    fn slot_types(&self) -> impl Iterator<Item = &Ty> {
        self.params.iter().chain(std::iter::once(&self.ret)).chain(&self.locals).chain(&self.temps)
    }

    /// The generic declaration's name, for an instance body.
    fn instance_of(&self) -> Option<&str> {
        match &self.kind {
            Kind::Instance { name, .. } => Some(name),
            _ => None,
        }
    }

    /// The lambda site, for a lifted body.
    fn lifted_site(&self) -> Option<usize> {
        match &self.kind {
            Kind::Lifted { site, .. } => Some(*site),
            _ => None,
        }
    }
}

/// One lowered graph of the ownership output, as recorded by the front end.
#[derive(Clone, Debug)]
struct Graph {
    name: String,
    lambda_site: Option<usize>,
    enclosing: Option<String>,
    params: Vec<Ty>,
    ret: Ty,
    locals: Vec<(String, Ty)>,
    temps: Vec<Ty>,
}

/// A program analyzed and prepared on the compiler thread.
struct Prepared {
    /// The prepared bodies, or the preparation error's message.
    outcome: Result<Vec<Body>, String>,
    /// The ownership output's graphs, by index.
    graphs: Vec<Graph>,
    /// The recorded generic function instances: name and arguments, in order.
    instances: Vec<(String, Vec<Ty>)>,
    /// The number of recorded generic struct instances.
    struct_instances: usize,
    /// The recorded lifted specializations: site and enclosing arguments.
    lifted: Vec<(usize, Vec<Ty>)>,
}

impl Prepared {
    /// The prepared bodies; fails the case when preparation failed.
    fn bodies(&self, tag: &str) -> &[Body] {
        match &self.outcome {
            Ok(bodies) => bodies,
            Err(message) => panic!("{tag}: preparation failed: {message}"),
        }
    }
}

/// Copies one prepared body out of the prepared program.
fn copy_body(body: &concrete::ConcreteBody) -> Body {
    #[allow(unreachable_patterns)]
    let kind = match body.origin() {
        Origin::Declared { module, name, .. } => Kind::Declared {
            module: module.to_string(),
            name: name.to_string(),
        },
        Origin::Instance { module, name, ordinal, .. } => Kind::Instance {
            module: module.to_string(),
            name: name.to_string(),
            ordinal: ordinal.clone(),
        },
        Origin::Lifted { site, enclosing, .. } => Kind::Lifted {
            site: site.clone(),
            enclosing: enclosing.clone(),
        },
        _ => panic!("a prepared body has an origin outside the three documented kinds"),
    };
    Body {
        kind,
        function: body.function(),
        key: body.key().as_ref().map(|key| key.to_string()),
        bindings: body.bindings().iter().map(|(name, ty)| (name.to_string(), ty.clone())).collect(),
        params: body.param_types().iter().cloned().collect(),
        ret: body.return_type().clone(),
        locals: body.local_types().iter().cloned().collect(),
        temps: body.temp_types().iter().cloned().collect(),
    }
}

/// Analyzes `text` as one host program and prepares its concrete bodies.
///
/// The program must analyze without errors, because preparation runs only on
/// a diagnostics-clean full analysis.
fn prepare_program(tag: &str, text: &str) -> Prepared {
    let tag = tag.to_owned();
    let text = text.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let path = format!("{tag}.clo");
        let analysis = analyze(Profile::Host, vec![SourceFile { path, text }], Mode::Full, true);
        let errors: Vec<String> = analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect();
        assert!(errors.is_empty(), "{tag}: the program must analyze cleanly; errors: {errors:?}");
        let (sema, ownership) = analysis.typed.as_ref().unwrap_or_else(|| panic!("{tag}: must type-check"));
        let loaded = analysis.loaded.as_ref().expect("a loaded program");
        let outcome = match concrete::prepare(loaded, sema, ownership) {
            Ok(program) => Ok(program.bodies().into_iter().map(copy_body).collect()),
            Err(error) => Err(error.to_string()),
        };
        let graphs = ownership
            .functions
            .iter()
            .map(|function| Graph {
                name: function.name.clone(),
                lambda_site: function.lambda_site,
                enclosing: function.enclosing.clone(),
                params: function.params.iter().map(|param| param.ty.clone()).collect(),
                ret: function.ret.clone(),
                locals: function.locals.iter().map(|local| (local.name.clone(), local.ty.clone())).collect(),
                temps: function.temps.clone(),
            })
            .collect();
        let mono = &ownership.monomorphization;
        Prepared {
            outcome,
            graphs,
            instances: mono.instances().iter().map(|instance| (instance.function.clone(), instance.args.clone())).collect(),
            struct_instances: mono.struct_instances().len(),
            lifted: mono.lifted_specializations().iter().map(|lifted| (lifted.site, lifted.args.clone())).collect(),
        }
    })
}

/// The error diagnostics of an in-process analysis of `text`, as
/// `code message` lines.
fn analysis_errors(tag: &str, text: &str) -> Vec<String> {
    let tag = tag.to_owned();
    let text = text.to_owned();
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(Profile::Host, vec![SourceFile { path: format!("{tag}.clo"), text }], Mode::Full, true);
        analysis
            .diagnostics
            .items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message))
            .collect()
    })
}

// ---------------------------------------------------------------------------
// Type helpers.
// ---------------------------------------------------------------------------

/// The `str` view type.
fn str_ty() -> Ty {
    Ty { kind: TyKind::Str, nullable: false }
}

/// The built-in owned `String`.
fn string_ty() -> Ty {
    Ty::handle("String")
}

/// A type-parameter atom named `name`.
fn type_param(name: &str) -> Ty {
    Ty { kind: TyKind::Param(name.to_owned()), nullable: false }
}

/// The existing symbol key of an instance with these type arguments: the
/// argument type keys joined with `_`, the spelling a closure specialized for
/// that enclosing instance carries.
fn instance_key(args: &[Ty]) -> String {
    let keys: Vec<String> = args.iter().map(clc::backend::types::type_key).collect();
    keys.join("_")
}

/// True when `ty` names a type parameter anywhere in its structure.
fn mentions_type_param(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Param(_) => true,
        TyKind::Raw(inner) | TyKind::Box(inner) => mentions_type_param(inner),
        TyKind::Struct(_, args) => args.iter().any(mentions_type_param),
        TyKind::Array { element, .. } => mentions_type_param(element),
        TyKind::Func(signature) => {
            signature.params.iter().any(|param| mentions_type_param(&param.ty)) || mentions_type_param(&signature.returns)
        }
        TyKind::Closure(closure) => {
            closure.params.iter().any(mentions_type_param) || mentions_type_param(&closure.returns)
        }
        _ => false,
    }
}

/// True when `ty` contains an `Unknown` or a closure anywhere: such a slot may
/// legitimately differ from the plain substitution of its recorded type.
fn resolved_or_tagged(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Unknown | TyKind::Closure(_) => true,
        TyKind::Raw(inner) | TyKind::Box(inner) => resolved_or_tagged(inner),
        TyKind::Struct(_, args) => args.iter().any(resolved_or_tagged),
        TyKind::Array { element, .. } => resolved_or_tagged(element),
        TyKind::Func(signature) => {
            signature.params.iter().any(|param| resolved_or_tagged(&param.ty)) || resolved_or_tagged(&signature.returns)
        }
        _ => false,
    }
}

/// Every closure type inside `ty`, outermost first.
fn closures_in(ty: &Ty, out: &mut Vec<(usize, Option<String>)>) {
    match &ty.kind {
        TyKind::Closure(closure) => {
            out.push((closure.id, closure.instance.clone()));
            closure.params.iter().for_each(|param| closures_in(param, out));
            closures_in(&closure.returns, out);
        }
        TyKind::Raw(inner) | TyKind::Box(inner) => closures_in(inner, out),
        TyKind::Struct(_, args) => args.iter().for_each(|arg| closures_in(arg, out)),
        TyKind::Array { element, .. } => closures_in(element, out),
        TyKind::Func(signature) => {
            signature.params.iter().for_each(|param| closures_in(&param.ty, out));
            closures_in(&signature.returns, out);
        }
        _ => {}
    }
}

/// Asserts that no slot of any prepared body names a type parameter.
fn assert_no_type_param_in_any_slot(tag: &str, bodies: &[Body]) {
    for body in bodies {
        for ty in body.slot_types() {
            assert!(
                !mentions_type_param(ty),
                "{tag}: the prepared body {:?} keeps a type parameter in a slot: {}",
                body.kind,
                ty.display()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// One generic body used at String, i32 and str, then String again.
// ---------------------------------------------------------------------------

/// A generic body with an assignment, a projection through a conditional, a
/// separately owned `String` returned out of a generic aggregate, a lambda
/// whose type depends on `T` and a lambda that does not mention `T`. `main`
/// instantiates it at `String`, `i32` and `str`, then at `String` again.
const IDENTITY: &str = r#"module spec.concrete.identity;

import { String, stringOf } from std.text;

struct Labeled<U> { label: String; extra: U; }

func g<T>(take x: T, take y: T, take z: T, take w: T, take v: T, flag: bool): String {
    let cur: T = x;
    cur = y;
    let pair: T[2] = [cur, z];
    let other: T[2] = [w, v];
    let chosen: T = (flag ? pair : other)[1];
    let dependent: func(T): i32 = (item: T) => 1;
    let independent: func(i32): i32 = (n: i32) => n + 1;
    let held: Labeled<i32> = Labeled<i32> { label: stringOf("label"), extra: dependent(chosen) + independent(1) };
    return held.label;
}

func main(): i32 {
    let a: String = g<String>(stringOf("a"), stringOf("b"), stringOf("c"), stringOf("d"), stringOf("e"), true);
    let b: String = g<i32>(1, 2, 3, 4, 5, false);
    let c: String = g<str>("a", "b", "c", "d", "e", true);
    let d: String = g<String>(stringOf("f"), stringOf("g"), stringOf("h"), stringOf("i"), stringOf("j"), false);
    return i32(len(a)) + i32(len(b)) + i32(len(c)) + i32(len(d)) - 20;
}
"#;

/// The module the identity program declares.
const IDENTITY_MODULE: &str = "spec.concrete.identity";

/// The distinct instantiations of `g`, in discovery order.
fn identity_args() -> [Ty; 3] {
    [string_ty(), Ty::i32_ty(), str_ty()]
}

/// The index of the single declared (non-lifted) graph named `name`.
fn declared_graph(tag: &str, prepared: &Prepared, name: &str) -> usize {
    let found: Vec<usize> = prepared
        .graphs
        .iter()
        .enumerate()
        .filter(|(_, graph)| graph.name == name && graph.lambda_site.is_none())
        .map(|(index, _)| index)
        .collect();
    assert_eq!(found.len(), 1, "{tag}: expected one lowered graph of {name}, found {found:?}");
    found[0]
}

/// The lifted graphs created inside `g`: the one whose types mention `T` and
/// the one whose types do not, as `(site, graph index)` pairs.
fn identity_lambda_graphs(prepared: &Prepared) -> ((usize, usize), (usize, usize)) {
    let lifted: Vec<(usize, &Graph)> = prepared
        .graphs
        .iter()
        .enumerate()
        .filter(|(_, graph)| graph.lambda_site.is_some() && graph.enclosing.as_deref() == Some("g"))
        .collect();
    let dependent: Vec<(usize, usize)> = lifted
        .iter()
        .filter(|(_, graph)| graph.params.iter().chain(std::iter::once(&graph.ret)).any(mentions_type_param))
        .map(|(index, graph)| (graph.lambda_site.unwrap(), *index))
        .collect();
    let independent: Vec<(usize, usize)> = lifted
        .iter()
        .filter(|(_, graph)| !graph.params.iter().chain(std::iter::once(&graph.ret)).any(mentions_type_param))
        .map(|(index, graph)| (graph.lambda_site.unwrap(), *index))
        .collect();
    assert_eq!(dependent.len(), 1, "identity: expected one lowered lambda whose types mention T: {dependent:?}");
    assert_eq!(independent.len(), 1, "identity: expected one lowered lambda that does not mention T: {independent:?}");
    (dependent[0], independent[0])
}

/// A generic function used at three distinct types, one of them twice, has
/// exactly three instance bodies, in discovery order, each keyed by its own
/// instance and all sharing the declaration's one lowered graph.
#[test]
fn should_prepare_one_instance_body_per_distinct_instantiation_in_discovery_order() {
    let tag = "identity-instances";
    let prepared = prepare_program(tag, IDENTITY);
    let bodies = prepared.bodies(tag);
    let graph = declared_graph(tag, &prepared, "g");

    let instances: Vec<&Body> = bodies.iter().filter(|body| body.instance_of() == Some("g")).collect();
    assert_eq!(instances.len(), 3, "{tag}: expected three instance bodies of g: {instances:#?}");

    let args = identity_args();
    let keys: Vec<Option<String>> = instances.iter().map(|body| body.key.clone()).collect();
    let expected: Vec<Option<String>> = args.iter().map(|arg| Some(instance_key(std::slice::from_ref(arg)))).collect();
    assert_eq!(keys, expected, "{tag}: the instance keys must be String, i32 and str in discovery order");

    let mut ordinals = Vec::new();
    for (body, arg) in instances.iter().zip(&args) {
        match &body.kind {
            Kind::Instance { module, ordinal, .. } => {
                assert_eq!(module, IDENTITY_MODULE, "{tag}: the instance's module");
                ordinals.push(*ordinal);
            }
            other => panic!("{tag}: expected an instance origin, found {other:?}"),
        }
        assert_eq!(body.function, graph, "{tag}: every instance of g shares the declaration's graph");
        let bindings: BTreeMap<String, Ty> = [("T".to_owned(), arg.clone())].into_iter().collect();
        assert_eq!(body.bindings, bindings, "{tag}: the instance's bindings");
    }
    assert!(
        ordinals.windows(2).all(|pair| pair[0] < pair[1]),
        "{tag}: the collector ordinals must be distinct and follow discovery order: {ordinals:?}"
    );

    assert!(
        !bodies.iter().any(|body| matches!(&body.kind, Kind::Declared { name, .. } if name == "g")),
        "{tag}: a generic declaration has no declared body"
    );
    let declared: Vec<&str> = bodies
        .iter()
        .filter_map(|body| match &body.kind {
            Kind::Declared { module, name } if module == IDENTITY_MODULE => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(declared, ["main"], "{tag}: the program's declared bodies");
    for body in bodies {
        if matches!(body.kind, Kind::Declared { .. }) {
            assert_eq!(body.key, None, "{tag}: a declared body has no instance key: {:?}", body.kind);
            assert!(body.bindings.is_empty(), "{tag}: a declared body has no bindings: {:?}", body.kind);
        }
    }
}

/// Each instance body carries the concrete parameter, result, local and
/// temporary types of its instantiation.
#[test]
fn should_substitute_every_slot_of_each_instance() {
    let tag = "identity-slots";
    let prepared = prepare_program(tag, IDENTITY);
    let bodies = prepared.bodies(tag);
    let graph = &prepared.graphs[declared_graph(tag, &prepared, "g")];
    let instances: Vec<&Body> = bodies.iter().filter(|body| body.instance_of() == Some("g")).collect();
    assert_eq!(instances.len(), 3, "{tag}: expected three instance bodies of g");

    for (body, arg) in instances.iter().zip(identity_args()) {
        let shown = arg.display();
        let mut params = vec![arg.clone(); 5];
        params.push(Ty::boolean());
        assert_eq!(body.params, params, "{tag}: the parameters of g<{shown}>");
        assert_eq!(body.ret, string_ty(), "{tag}: the result of g<{shown}>");

        let bindings: BTreeMap<String, Ty> = [("T".to_owned(), arg.clone())].into_iter().collect();
        assert_eq!(body.locals.len(), graph.locals.len(), "{tag}: g<{shown}> has one type per local");
        for ((name, recorded), concrete) in graph.locals.iter().zip(&body.locals) {
            if !resolved_or_tagged(recorded) {
                assert_eq!(
                    concrete,
                    &substitute(recorded, &bindings),
                    "{tag}: local {name} of g<{shown}> is the substituted recorded type"
                );
            }
        }
        let find = |name: &str| {
            graph
                .locals
                .iter()
                .position(|(local, _)| local == name)
                .unwrap_or_else(|| panic!("{tag}: the graph of g records a local {name}"))
        };
        assert_eq!(body.locals[find("cur")], arg, "{tag}: the assigned local of g<{shown}>");
        assert_eq!(body.locals[find("chosen")], arg, "{tag}: the projected local of g<{shown}>");
        assert_eq!(
            body.locals[find("pair")],
            Ty::array(arg.clone(), vec![Some(2)]),
            "{tag}: the array local of g<{shown}>"
        );
        let dependent = Ty::func(FuncTy {
            params: vec![FuncParam { ty: arg.clone(), mode: ParamMode::None }],
            returns: Box::new(Ty::i32_ty()),
        });
        assert_eq!(body.locals[find("dependent")], dependent, "{tag}: the dependent callable local of g<{shown}>");

        assert_eq!(body.temps.len(), graph.temps.len(), "{tag}: g<{shown}> has one type per temporary");
        for (index, (recorded, concrete)) in graph.temps.iter().zip(&body.temps).enumerate() {
            if !resolved_or_tagged(recorded) {
                assert_eq!(
                    concrete,
                    &substitute(recorded, &bindings),
                    "{tag}: temporary {index} of g<{shown}> is the substituted recorded type"
                );
            }
        }
    }
}

/// The lambda whose types depend on `T` has one lifted body per enclosing
/// instance, keyed by that instance, and the lambda that does not mention `T`
/// has exactly one shared lifted body.
#[test]
fn should_prepare_one_dependent_lambda_per_instance_and_one_shared_independent_lambda() {
    let tag = "identity-lambdas";
    let prepared = prepare_program(tag, IDENTITY);
    let bodies = prepared.bodies(tag);
    let ((dependent_site, dependent_graph), (independent_site, independent_graph)) = identity_lambda_graphs(&prepared);

    let dependent: Vec<&Body> = bodies.iter().filter(|body| body.lifted_site() == Some(dependent_site)).collect();
    let enclosing: Vec<Option<String>> = dependent
        .iter()
        .map(|body| match &body.kind {
            Kind::Lifted { enclosing, .. } => enclosing.clone(),
            _ => unreachable!(),
        })
        .collect();
    let recorded: Vec<Option<String>> = prepared
        .lifted
        .iter()
        .filter(|(site, _)| *site == dependent_site)
        .map(|(_, args)| Some(instance_key(args)))
        .collect();
    let instance_keys: Vec<Option<String>> = identity_args()
        .iter()
        .map(|arg| Some(instance_key(std::slice::from_ref(arg))))
        .collect();
    assert_eq!(dependent.len(), 3, "{tag}: expected three lifted bodies of the dependent lambda: {dependent:#?}");
    assert_eq!(enclosing, recorded, "{tag}: the dependent lambda follows the recorded specialization order");
    let mut sorted_enclosing = enclosing.clone();
    sorted_enclosing.sort();
    let mut sorted_keys = instance_keys.clone();
    sorted_keys.sort();
    assert_eq!(sorted_enclosing, sorted_keys, "{tag}: one dependent lambda body per instance of g");

    let instance_body_keys: Vec<Option<String>> = bodies
        .iter()
        .filter(|body| body.instance_of() == Some("g"))
        .map(|body| body.key.clone())
        .collect();
    for body in &dependent {
        let Kind::Lifted { enclosing: Some(key), .. } = &body.kind else {
            panic!("{tag}: a dependent lambda body must name its enclosing instance: {:?}", body.kind)
        };
        assert!(
            instance_body_keys.contains(&Some(key.clone())),
            "{tag}: the enclosing key {key} names a prepared instance of g"
        );
        assert!(body.key.is_some(), "{tag}: a specialized lambda body has a symbol key");
        assert_eq!(body.function, dependent_graph, "{tag}: the dependent lambda bodies share one graph");
        let arg = identity_args()
            .into_iter()
            .find(|arg| &instance_key(std::slice::from_ref(arg)) == key)
            .expect("an instantiated type");
        assert_eq!(body.params, vec![arg], "{tag}: the dependent lambda's parameter for {key}");
        assert_eq!(body.ret, Ty::i32_ty(), "{tag}: the dependent lambda's result for {key}");
        let mut closures = Vec::new();
        body.slot_types().for_each(|ty| closures_in(ty, &mut closures));
        for (site, stamp) in closures {
            if site == dependent_site {
                assert_eq!(stamp.as_deref(), Some(key.as_str()), "{tag}: a closure of the site carries its instance");
            }
        }
    }

    let independent: Vec<&Body> = bodies.iter().filter(|body| body.lifted_site() == Some(independent_site)).collect();
    assert_eq!(independent.len(), 1, "{tag}: expected one shared body of the independent lambda: {independent:#?}");
    assert_eq!(
        independent[0].kind,
        Kind::Lifted { site: independent_site, enclosing: None },
        "{tag}: the independent lambda is not specialized"
    );
    assert_eq!(independent[0].key, None, "{tag}: a shared lambda body has no instance key");
    assert_eq!(independent[0].function, independent_graph, "{tag}: the shared lambda body's graph");
    assert_eq!(independent[0].params, vec![Ty::i32_ty()], "{tag}: the shared lambda's parameter");
    assert_eq!(independent[0].ret, Ty::i32_ty(), "{tag}: the shared lambda's result");

    // Each instance body's own closure slots name the dependent site with
    // that instance's key, never the shared spelling.
    for body in bodies.iter().filter(|body| body.instance_of() == Some("g")) {
        let key = body.key.clone().expect("an instance key");
        let mut closures = Vec::new();
        body.slot_types().for_each(|ty| closures_in(ty, &mut closures));
        for (site, stamp) in closures {
            if site == dependent_site {
                assert_eq!(stamp.as_deref(), Some(key.as_str()), "{tag}: g<{key}> tags its dependent closure");
            }
        }
    }
}

/// Every emitted body appears once, the bodies follow emission order —
/// declared functions, then instances, then lifted lambdas — and no slot of
/// any body names a type parameter.
#[test]
fn should_list_every_body_once_in_emission_order_without_type_parameters() {
    let tag = "identity-order";
    let prepared = prepare_program(tag, IDENTITY);
    let bodies = prepared.bodies(tag);
    assert!(
        bodies.iter().any(|body| matches!(&body.kind, Kind::Declared { name, .. } if name == "main")),
        "{tag}: the declared main has a body"
    );
    assert!(bodies.iter().any(|body| body.instance_of() == Some("g")), "{tag}: g has instance bodies");
    assert!(bodies.iter().any(|body| body.lifted_site().is_some()), "{tag}: the lambdas have lifted bodies");

    let rank = |kind: &Kind| match kind {
        Kind::Declared { .. } => 0,
        Kind::Instance { .. } => 1,
        Kind::Lifted { .. } => 2,
    };
    let ranks: Vec<u8> = bodies.iter().map(|body| rank(&body.kind)).collect();
    assert!(
        ranks.windows(2).all(|pair| pair[0] <= pair[1]),
        "{tag}: declared bodies come first, then instances, then lifted lambdas: {:#?}",
        bodies.iter().map(|body| &body.kind).collect::<Vec<_>>()
    );

    for (index, body) in bodies.iter().enumerate() {
        let twin = bodies[index + 1..]
            .iter()
            .find(|other| other.kind == body.kind && other.key == body.key);
        assert!(twin.is_none(), "{tag}: the body {:?} is listed twice", body.kind);
        assert!(body.function < prepared.graphs.len(), "{tag}: {:?} names a recorded graph", body.kind);
        let graph = &prepared.graphs[body.function];
        match &body.kind {
            Kind::Declared { name, .. } | Kind::Instance { name, .. } => {
                assert_eq!(&graph.name, name, "{tag}: the body's graph is its declaration's");
                assert_eq!(graph.lambda_site, None, "{tag}: a declared or instance body is never a lifted graph");
            }
            Kind::Lifted { site, .. } => {
                assert_eq!(graph.lambda_site, Some(*site), "{tag}: a lifted body's graph is its site's");
            }
        }
    }

    assert_no_type_param_in_any_slot(tag, bodies);
}

// ---------------------------------------------------------------------------
// Discovery controls.
// ---------------------------------------------------------------------------

/// An unused generic, a nested repeated call, a contextual `null` arm beside
/// an opaque member projection, an opaque member read in arithmetic, and a
/// two-parameter generic function and struct.
const CONTROLS: &str = r#"module spec.concrete.controls;

import { String, stringOf } from std.text;

struct Cell { v: i32; }
struct W<A, B> { n: i32; }
struct Named { name: String; }

func unused<T>(take x: T): T {
    return x;
}

func inner<T>(take x: T): T {
    return x;
}

func outer<T>(take x: T): T {
    return inner<T>(inner<T>(x));
}

func sink(take s: String?): i32 {
    return s == null ? 0 : 1;
}

func maybe<T>(take h: T, flag: bool): i32 {
    return sink(take (flag ? h.name : null));
}

func peek<U>(c: U): i32 {
    return c.v + 1;
}

func tag<A, B>(n: i32): i32 {
    return n;
}

func main(): i32 {
    let a: i32 = outer<i32>(1);
    let b: i32 = outer<i32>(2);
    let s: String = outer<String>(stringOf("x"));
    let c: i32 = inner<i32>(3);
    let m: i32 = maybe<Named>(Named { name: stringOf("y") }, true);
    let p: i32 = peek<Cell>(Cell { v: 4 });
    let t: i32 = tag<Cell, i32>(5);
    let w: W<Cell, i32> = W<Cell, i32> { n: 1 };
    return a + b + c + m + p + t + w.n - 18 + i32(len(s)) - 1;
}
"#;

/// A generic function that no call instantiates has no body at all.
#[test]
fn should_prepare_no_body_for_an_unused_generic() {
    let tag = "unused-generic";
    let prepared = prepare_program(tag, CONTROLS);
    let bodies = prepared.bodies(tag);
    let named_unused = |body: &&Body| match &body.kind {
        Kind::Declared { name, .. } | Kind::Instance { name, .. } => name == "unused",
        Kind::Lifted { .. } => false,
    };
    let found: Vec<&Body> = bodies.iter().filter(named_unused).collect();
    assert!(found.is_empty(), "{tag}: an unused generic must not produce a body: {found:#?}");
    assert!(
        bodies.iter().any(|body| body.instance_of() == Some("inner")),
        "{tag}: a used generic in the same program does produce bodies"
    );
    assert!(
        !bodies.iter().any(|body| body.function < prepared.graphs.len() && prepared.graphs[body.function].name == "unused"),
        "{tag}: no prepared body refers to the unused generic's graph"
    );
}

/// Repeated and nested calls of one generic produce exactly one body per
/// recorded instance key, in the recorded order, sharing one graph.
#[test]
fn should_prepare_one_body_per_recorded_key_for_repeated_nested_calls() {
    let tag = "nested-calls";
    let prepared = prepare_program(tag, CONTROLS);
    let bodies = prepared.bodies(tag);
    for (name, expected) in [
        ("inner", vec![Ty::i32_ty(), string_ty()]),
        ("outer", vec![Ty::i32_ty(), string_ty()]),
    ] {
        let recorded: Vec<Option<String>> = prepared
            .instances
            .iter()
            .filter(|(function, _)| function == name)
            .map(|(_, args)| Some(instance_key(args)))
            .collect();
        let prepared_keys: Vec<Option<String>> = bodies
            .iter()
            .filter(|body| body.instance_of() == Some(name))
            .map(|body| body.key.clone())
            .collect();
        assert_eq!(prepared_keys, recorded, "{tag}: one {name} body per recorded key, in recorded order");
        let mut distinct: Vec<Option<String>> = expected.iter().map(|ty| Some(instance_key(std::slice::from_ref(ty)))).collect();
        distinct.sort();
        let mut sorted = prepared_keys.clone();
        sorted.sort();
        assert_eq!(sorted, distinct, "{tag}: {name} is instantiated at i32 and String only");
        let graph = declared_graph(tag, &prepared, name);
        assert!(
            bodies.iter().filter(|body| body.instance_of() == Some(name)).all(|body| body.function == graph),
            "{tag}: every {name} instance shares one graph"
        );
    }

    let tag_bodies: Vec<&Body> = bodies.iter().filter(|body| body.instance_of() == Some("tag")).collect();
    assert_eq!(tag_bodies.len(), 1, "{tag}: one two-parameter instance");
    assert_eq!(
        tag_bodies[0].key,
        Some(instance_key(&[Ty::struct_("Cell"), Ty::i32_ty()])),
        "{tag}: a two-parameter instance keys by both arguments"
    );
    assert_no_type_param_in_any_slot(tag, bodies);
}

/// A contextual `null` arm beside an opaque member projection and an opaque
/// member read in arithmetic compile normally and prepare.
#[test]
fn should_compile_and_prepare_a_contextual_null_and_an_opaque_member_read() {
    let tag = "null-and-opaque";
    assert_compiles(tag, CONTROLS);
    let prepared = prepare_program(tag, CONTROLS);
    let bodies = prepared.bodies(tag);
    for (name, arg) in [("maybe", Ty::struct_("Named")), ("peek", Ty::struct_("Cell"))] {
        let found: Vec<&Body> = bodies.iter().filter(|body| body.instance_of() == Some(name)).collect();
        assert_eq!(found.len(), 1, "{tag}: one {name} instance");
        assert_eq!(found[0].key, Some(instance_key(std::slice::from_ref(&arg))), "{tag}: the {name} key");
        assert_eq!(found[0].params[0], arg, "{tag}: the {name} parameter is the instantiated type");
        assert_eq!(found[0].ret, Ty::i32_ty(), "{tag}: the {name} result");
    }
    assert_no_type_param_in_any_slot(tag, bodies);
}

/// The recursion that grows its type argument still reports one `E10305` at
/// the recursive call, and no translation unit is written.
#[test]
fn should_still_report_growing_recursion_at_the_same_site() {
    let tag = "recursion-trip";
    let source = r#"module spec.concrete.recursion;

struct Wrapper<T> {
    inner: T;
}

func nest<T>(x: T): void {
    nest(Wrapper<T> { inner: x });
}

func main(): i32 {
    nest(0);
    return 0;
}
"#;
    let (_scratch, run, source_path, c_path) = compile(tag, source);
    assert_eq!(
        run.errors(),
        vec!["error E10305: instantiation of 'nest' is recursive beyond the limit"],
        "{tag}: exactly one recursive-instantiation report; stderr:\n{}",
        run.stderr
    );
    let site = format!("--> {}:8:5", source_path.display());
    assert!(run.stderr.contains(&site), "{tag}: the report stays at {site}; stderr:\n{}", run.stderr);
    assert_ne!(run.status.code(), Some(0), "{tag}: the report fails the run");
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
    let errors = analysis_errors(tag, source);
    assert!(
        errors.iter().any(|error| error.starts_with("E10305 ")),
        "{tag}: the in-process analysis reports the trip, so nothing is prepared: {errors:?}"
    );
}

/// The most function and struct instances one program may have.
const INSTANCE_BOUND: usize = 4096;

/// A program with `units` generic instances, alternating between a function
/// instance `tag<Ai, Aj>` and a struct instance `W<Ai, Aj>` over 64 plain
/// structs, and the 1-based line of `func main`.
fn bound_program(units: usize) -> (String, usize) {
    let mut lines = vec![
        "module spec.concrete.bound;".to_owned(),
        String::new(),
        "struct W<X, Y> { n: i32; }".to_owned(),
        String::new(),
        "func tag<X, Y>(n: i32): i32 {".to_owned(),
        "    return n;".to_owned(),
        "}".to_owned(),
        String::new(),
    ];
    for index in 0..64 {
        lines.push(format!("struct A{index} {{ v: i32; }}"));
    }
    lines.push(String::new());
    lines.push("func main(): i32 {".to_owned());
    let main_line = lines.len();
    lines.push("    let s: i32 = 0;".to_owned());
    for unit in 0..units {
        let (i, j) = ((unit / 2) / 64, (unit / 2) % 64);
        if unit % 2 == 0 {
            lines.push(format!("    s = s + tag<A{i}, A{j}>(1);"));
        } else {
            lines.push(format!("    let w{unit}: W<A{i}, A{j}> = W<A{i}, A{j}> {{ n: 1 }};"));
        }
    }
    lines.push("    return s - s;".to_owned());
    lines.push("}".to_owned());
    (lines.join("\n") + "\n", main_line)
}

/// A program with exactly as many function and struct instances as the bound
/// allows compiles and prepares one body per function instance.
#[test]
fn should_compile_and_prepare_a_program_at_the_instance_bound() {
    let tag = "at-bound";
    let (source, _) = bound_program(INSTANCE_BOUND);
    let prepared = prepare_program(tag, &source);
    assert_eq!(
        prepared.instances.len() + prepared.struct_instances,
        INSTANCE_BOUND,
        "{tag}: the program records exactly the bound's number of instances"
    );
    let bodies = prepared.bodies(tag);
    let recorded: Vec<Option<String>> = prepared
        .instances
        .iter()
        .filter(|(function, _)| function == "tag")
        .map(|(_, args)| Some(instance_key(args)))
        .collect();
    assert_eq!(recorded.len(), INSTANCE_BOUND / 2, "{tag}: half the units are function instances");
    let keys: Vec<Option<String>> = bodies
        .iter()
        .filter(|body| body.instance_of() == Some("tag"))
        .map(|body| body.key.clone())
        .collect();
    assert_eq!(keys.len(), recorded.len(), "{tag}: one body per recorded function instance");
    if let Some(at) = keys.iter().zip(&recorded).position(|(key, expected)| key != expected) {
        panic!(
            "{tag}: instance body {at} is keyed {:?}, the recorded order has {:?}",
            keys[at], recorded[at]
        );
    }
    assert_compiles(tag, &source);
}

/// One instance past the bound reports one `E10305` at the same site as
/// today and writes no translation unit.
#[test]
fn should_still_report_the_first_instance_past_the_bound_at_the_same_site() {
    let tag = "past-bound";
    let (source, main_line) = bound_program(INSTANCE_BOUND + 1);
    let (_scratch, run, source_path, c_path) = compile(tag, &source);
    assert_eq!(
        run.errors(),
        vec!["error E10305: instantiation of 'W' is recursive beyond the limit"],
        "{tag}: exactly one instantiation report; stderr tail:\n{}",
        run.stderr.lines().rev().take(20).collect::<Vec<_>>().join("\n")
    );
    let site = format!("--> {}:{main_line}:6", source_path.display());
    assert!(run.stderr.contains(&site), "{tag}: the report stays at {site}");
    assert_ne!(run.status.code(), Some(0), "{tag}: the report fails the run");
    assert!(!c_path.exists(), "{tag}: a rejected program must not produce a translation unit");
    let errors = analysis_errors(tag, &source);
    assert!(
        errors.iter().any(|error| error.starts_with("E10305 ")),
        "{tag}: the in-process analysis reports the trip, so nothing is prepared: {errors:?}"
    );
}

// ---------------------------------------------------------------------------
// Unresolved type parameters in hand-built graphs.
// ---------------------------------------------------------------------------

/// A by-value parameter.
fn param(name: &str, ty: Ty) -> Param {
    Param { name: name.to_owned(), ty, mode: ParamMode::None }
}

/// A finished graph with the given parameters, result, locals and temps, and
/// one returning block.
fn graph(name: &str, params: Vec<Param>, ret: Ty, locals: &[(&str, Ty)], temps: &[Ty]) -> Function {
    let mut builder = Builder::new(name, params, ret);
    for (local, ty) in locals {
        builder.add_local(*local, ty.clone());
    }
    for ty in temps {
        builder.add_temp(ty.clone());
    }
    builder.terminate(Terminator::Return { value: None, releases: Vec::new() });
    let mut function = builder.finish();
    function.module = "probe".to_owned();
    function
}

/// One binding `name -> ty`.
fn bind(name: &str, ty: Ty) -> BTreeMap<String, Ty> {
    [(name.to_owned(), ty)].into_iter().collect()
}

/// Prepares `function` and returns the preparation error's message; fails the
/// case when preparation succeeds.
fn expect_preparation_error(tag: &str, function: &Function, bindings: &BTreeMap<String, Ty>) -> String {
    let types = TypeTable::default();
    match concrete::prepare_body(&types, function, bindings, None) {
        Ok(_) => panic!("{tag}: a slot that still names a type parameter must stop preparation"),
        Err(error) => error.to_string(),
    }
}

/// Prepares `function` and copies the body; fails the case on an error.
fn expect_prepared(tag: &str, function: &Function, bindings: &BTreeMap<String, Ty>, key: Option<&str>) -> Body {
    let types = TypeTable::default();
    match concrete::prepare_body(&types, function, bindings, key) {
        Ok(body) => copy_body(&body),
        Err(error) => panic!("{tag}: a fully bound graph must prepare: {error}"),
    }
}

/// A parameter whose type is an unbound type parameter stops preparation
/// with an error naming the function and the parameter; binding the
/// parameter lets the same graph prepare.
#[test]
fn should_reject_an_unbound_parameter_type_naming_the_function_and_the_slot() {
    let tag = "unbound-parameter";
    let function = graph("probe_unbound_param", vec![param("probe_value", type_param("U"))], Ty::void(), &[], &[]);
    let message = expect_preparation_error(tag, &function, &BTreeMap::new());
    assert!(message.contains("probe_unbound_param"), "{tag}: the error names the function: {message}");
    assert!(message.contains("probe_value"), "{tag}: the error names the slot: {message}");

    let body = expect_prepared(tag, &function, &bind("U", Ty::i32_ty()), None);
    assert_eq!(body.params, vec![Ty::i32_ty()], "{tag}: the bound parameter is concrete");
    assert_eq!(body.ret, Ty::void(), "{tag}: the result is unchanged");
}

/// A local whose type nests an unbound type parameter stops preparation with
/// an error naming the function and the local; binding the parameter lets the
/// same graph prepare.
#[test]
fn should_reject_an_unbound_local_type_naming_the_function_and_the_slot() {
    let tag = "unbound-local";
    let locals = [("probe_local", Ty::array(type_param("U"), vec![Some(2)]))];
    let function = graph("probe_unbound_local", Vec::new(), Ty::void(), &locals, &[]);
    let message = expect_preparation_error(tag, &function, &BTreeMap::new());
    assert!(message.contains("probe_unbound_local"), "{tag}: the error names the function: {message}");
    assert!(message.contains("probe_local"), "{tag}: the error names the slot: {message}");

    let body = expect_prepared(tag, &function, &bind("U", string_ty()), None);
    assert_eq!(body.locals, vec![Ty::array(string_ty(), vec![Some(2)])], "{tag}: the bound local is concrete");
}

/// A result type that names an unbound type parameter stops preparation with
/// an error naming the function and the result; binding the parameter lets
/// the same graph prepare.
#[test]
fn should_reject_an_unbound_return_type_naming_the_function_and_the_slot() {
    let tag = "unbound-return";
    let function = graph("probe_unbound_return", Vec::new(), Ty::raw(type_param("U")), &[], &[]);
    let message = expect_preparation_error(tag, &function, &BTreeMap::new());
    assert!(message.contains("probe_unbound_return"), "{tag}: the error names the function: {message}");
    assert!(message.to_lowercase().contains("return"), "{tag}: the error names the result slot: {message}");

    let body = expect_prepared(tag, &function, &bind("U", Ty::i32_ty()), None);
    assert_eq!(body.ret, Ty::raw(Ty::i32_ty()), "{tag}: the bound result is concrete");
}

/// A temporary whose type nests an unbound type parameter stops preparation
/// with an error naming the function; binding the parameter lets the same
/// graph prepare.
#[test]
fn should_reject_an_unbound_temporary_type_naming_the_function() {
    let tag = "unbound-temp";
    let temps = [Ty::i32_ty(), Ty::boxed(type_param("U"))];
    let function = graph("probe_unbound_temp", Vec::new(), Ty::void(), &[], &temps);
    let message = expect_preparation_error(tag, &function, &BTreeMap::new());
    assert!(message.contains("probe_unbound_temp"), "{tag}: the error names the function: {message}");

    let body = expect_prepared(tag, &function, &bind("U", Ty::i32_ty()), None);
    assert_eq!(body.temps, vec![Ty::i32_ty(), Ty::boxed(Ty::i32_ty())], "{tag}: the bound temporary is concrete");
}

/// A binding for a different type parameter does not resolve the slot: the
/// parameter that stays unbound still stops preparation.
#[test]
fn should_reject_a_slot_whose_parameter_is_not_the_bound_one() {
    let tag = "other-binding";
    let function = graph(
        "probe_other_binding",
        vec![param("probe_first", type_param("T")), param("probe_second", Ty::struct_with("Pair", vec![type_param("U")]))],
        Ty::void(),
        &[],
        &[],
    );
    let message = expect_preparation_error(tag, &function, &bind("T", Ty::i32_ty()));
    assert!(message.contains("probe_other_binding"), "{tag}: the error names the function: {message}");
    assert!(message.contains("probe_second"), "{tag}: the error names the unbound slot: {message}");

    let both: BTreeMap<String, Ty> =
        [("T".to_owned(), Ty::i32_ty()), ("U".to_owned(), str_ty())].into_iter().collect();
    let body = expect_prepared(tag, &function, &both, Some("i32_str"));
    assert_eq!(
        body.params,
        vec![Ty::i32_ty(), Ty::struct_with("Pair", vec![str_ty()])],
        "{tag}: both bound parameters are concrete"
    );
    assert_eq!(body.key.as_deref(), Some("i32_str"), "{tag}: the prepared body keeps the given key");
}

/// An `Unknown` temporary with no producer is not an unresolved type
/// parameter: it stays `Unknown` and the graph prepares.
#[test]
fn should_keep_an_unknown_temporary_without_a_producer() {
    let tag = "unknown-temp";
    let function = graph("probe_unknown_temp", Vec::new(), Ty::void(), &[], &[Ty::unknown()]);
    let body = expect_prepared(tag, &function, &BTreeMap::new(), None);
    assert_eq!(body.temps, vec![Ty::unknown()], "{tag}: the unknown temporary stays unknown");
}
