//! Module-global initialization dependencies.
//!
//! The compiler needs one dependency relation in two places: the semantic stage
//! rejects an initializer cycle, and code generation orders the module
//! initializers and the globals inside one module. Both read the same facts, so
//! they are built here in one place:
//!
//! * the module-level bindings an initializer expression reads directly, and
//! * the modules an initializer expression names.
//!
//! A qualified reference resolves the same way the name resolver does. It may
//! name a same-module binding with field projections (`config.limit`), an
//! imported binding with field projections, or a binding through a full module
//! path (`test.Beta.ready`). Because the resolution lives here, the cycle check
//! and the emitter can never disagree about what an initializer depends on.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{
    AssignOp, Block, ConstStmt, ElseBranch, Expr, ExprKind, ForInit, IfStmt, IntrinsicArg, Item, LambdaBody, LetStmt, QualifiedName, Stmt, SwitchLabel, TemplatePiece, Type, TypeKind,
};
use crate::load::{DeclKind, Loaded, Module};
use crate::span::Span;

/// A module-level binding, keyed by its dotted module name and simple name.
pub type GlobalKey = (String, String);

/// A resolved reference to a module-level binding.
pub struct GlobalRef {
    /// Dotted module the binding is declared in.
    pub module: String,
    /// Simple name of the binding.
    pub name: String,
    /// Field path applied after the binding, when the head was a value binding.
    ///
    /// A same-module or imported head keeps its trailing segments as fields
    /// (`config.limit`); a full module path resolves its last segment as the
    /// binding and leaves this empty (`test.Beta.ready`).
    pub fields: Vec<String>,
}

/// Resolves a qualified name to the module-level binding it reads, if any.
///
/// The lookup follows the name resolver: a full module path wins first, then a
/// same-module binding or an imported binding whose trailing segments are
/// fields. `None` means the reference names no module-level binding, so it is
/// not an initialization dependency.
pub fn resolve_global(loaded: &Loaded, module: &Module, name: &QualifiedName) -> Option<GlobalRef> {
    resolve_segments(loaded, module, &name.segments)
}

/// Resolves a bare name to the module-level binding it reads, if any.
///
/// A bare name has no field path, so the returned reference is either a
/// same-module declaration or the target of an import binding.
pub fn resolve_name_global(loaded: &Loaded, module: &Module, name: &str) -> Option<GlobalRef> {
    let segments = [name.to_owned()];
    resolve_segments(loaded, module, &segments)
}

/// The number of leading segments of a dotted name that spell a module, as
/// `module` reads the name.
///
/// The longest prefix that reaches the next segment in its module wins, so a
/// nested module wins over its parent's prefix. A prefix that only happens to
/// spell a module must not hide a binding of `module` with the name of the
/// first segment: `b.g` is a field of the binding `b` when no path reaches a
/// `g` in a module `b`. Without such a binding the name is a module path that
/// does not resolve.
pub fn module_path_len(loaded: &Loaded, module: &Module, segments: &[String]) -> Option<usize> {
    let longest = |accepts: &dyn Fn(&str, &str) -> bool| {
        (1..segments.len()).rev().find(|split| {
            let path = segments[..*split].join(".");
            loaded.has_module(&path) && accepts(&path, &segments[*split])
        })
    };
    longest(&|path, name| loaded.path_reaches(&module.name, path, name)).or_else(|| {
        let head = segments.first()?;
        resolve_name_global(loaded, module, head).is_none().then(|| longest(&|_, _| true))?
    })
}

/// The direct module-level bindings an initializer expression reads.
///
/// Only the reads written in the expression count: a call to a function that
/// happens to read a global is not an edge, because the function body runs
/// later. The returned keys include bindings in other modules; a caller that
/// needs one module's internal order filters on the module name.
pub fn global_reads(loaded: &Loaded, module: &Module, expr: &Expr) -> Vec<GlobalKey> {
    let mut collector = Collector::new(loaded, module);
    collector.walk(expr);
    collector.reads
}

/// The modules an initializer expression names.
///
/// An imported name names its module, and a dotted name whose head is a module
/// path names that module. A same-module declaration names no module.
pub fn named_modules(loaded: &Loaded, module: &Module, expr: &Expr) -> BTreeSet<String> {
    let mut collector = Collector::new(loaded, module);
    collector.walk(expr);
    collector.modules
}

/// The initialization dependency relation over the loaded modules.
///
/// A module depends on every module it imports and every module its `let` or
/// `const` initializer expressions name, which is the order the specification
/// assigns to module initialization. Only loaded modules appear; a dependency
/// on a declaration-only surface cannot be initialized and is filtered out.
pub fn module_dependencies(loaded: &Loaded) -> BTreeMap<String, BTreeSet<String>> {
    let mut deps = BTreeMap::new();
    for (name, module) in &loaded.modules {
        let mut prereqs: BTreeSet<String> = BTreeSet::new();
        for import in &module.imports {
            if &import.module != name && loaded.modules.contains_key(&import.module) {
                prereqs.insert(import.module.clone());
            }
        }
        for item in &module.items {
            let init = match item {
                Item::GlobalLet(decl) => Some(&decl.value),
                Item::GlobalConst(decl) => Some(&decl.value),
                _ => None,
            };
            if let Some(init) = init {
                for target in named_modules(loaded, module, init) {
                    if &target != name && loaded.modules.contains_key(&target) {
                        prereqs.insert(target);
                    }
                }
            }
        }
        deps.insert(name.clone(), prereqs);
    }
    deps
}

/// The modules in the order the generated entry point initializes them.
///
/// A module follows every module it imports or names in a global initializer,
/// transitively; independent modules follow their dotted names compared
/// byte-wise, so the order is deterministic. A dependency cycle was rejected
/// before; the walk stays total and appends the rest in name order.
pub fn module_order(loaded: &Loaded) -> Vec<String> {
    let dependencies = module_dependencies(loaded);
    let names: Vec<&str> = loaded.modules.keys().map(String::as_str).collect();
    let mut order: Vec<String> = Vec::new();
    let mut done: BTreeSet<&str> = BTreeSet::new();
    while order.len() < names.len() {
        // The names are sorted, so the first ready one is the smallest.
        let ready = names.iter().copied().find(|name| {
            !done.contains(name) && dependencies.get(*name).is_none_or(|needs| needs.iter().all(|need| done.contains(need.as_str())))
        });
        let next: Vec<&str> = match ready {
            Some(name) => vec![name],
            None => names.iter().copied().filter(|name| !done.contains(name)).collect(),
        };
        for name in next {
            done.insert(name);
            order.push(name.to_owned());
        }
    }
    order
}

/// True when a module has at least one runtime-initialized global (`let`).
///
/// A module dependency cycle is only an error when it involves runtime work; a
/// cycle of `const`-only modules is allowed.
pub fn has_runtime_global(loaded: &Loaded, module: &str) -> bool {
    loaded
        .module(module)
        .is_some_and(|node| node.items.iter().any(|item| matches!(item, Item::GlobalLet(_))))
}

/// The span of a module's first runtime global initializer, when it has one.
///
/// Used as the location of a module-level cycle diagnostic; a cycle is only
/// reported when at least one of its modules has a runtime global.
pub fn runtime_span(loaded: &Loaded, module: &str) -> Option<Span> {
    let node = loaded.module(module)?;
    node.items.iter().find_map(|item| match item {
        Item::GlobalLet(decl) => Some(decl.value.span),
        _ => None,
    })
}

/// Resolves a dotted segment list the way the name resolver does.
fn resolve_segments(loaded: &Loaded, module: &Module, segments: &[String]) -> Option<GlobalRef> {
    // A module path can reach a binding with fields after it: the leading
    // segments spell a loaded module (or the reading module itself) and the
    // next segment names a binding the module declares and exports, so the
    // segments after the binding are field projections. The longest module
    // prefix wins, matching the renderer's binding-path policy.
    for split in (1..segments.len()).rev() {
        let path = segments[..split].join(".");
        if path.is_empty() {
            continue;
        }
        let binding = &segments[split];
        if !loaded.path_reaches(&module.name, &path, binding) {
            continue;
        }
        // A function reached by its full name is not a field of a binding that
        // shares the module's name.
        let kind = loaded.module(&path).and_then(|target| target.decl(binding)).map(|decl| decl.kind);
        if matches!(kind, Some(DeclKind::Func | DeclKind::Ffi | DeclKind::Intrinsic)) {
            return None;
        }
        if let Some((found, name)) = binding_in_module(loaded, &path, binding) {
            return Some(GlobalRef {
                module: found,
                name,
                fields: segments[split + 1..].to_vec(),
            });
        }
    }
    // A member read of a same-module binding or an imported binding. The head
    // is the binding and every later segment is a field projection.
    let first = segments.first()?;
    let fields: Vec<String> = segments[1..].to_vec();
    if let Some((module, name)) = binding_in_module(loaded, &module.name, first) {
        return Some(GlobalRef {
            module,
            name,
            fields,
        });
    }
    let binding = module.import(first)?;
    let (module, name) = binding_in_module(loaded, &binding.module, &binding.original)?;
    Some(GlobalRef {
        module,
        name,
        fields,
    })
}

/// The key of `name` when the module declares it as a `let` or `const`.
fn binding_in_module(loaded: &Loaded, module: &str, name: &str) -> Option<GlobalKey> {
    let node = loaded.module(module)?;
    match node.decl(name) {
        Some(decl) if matches!(decl.kind, DeclKind::Global | DeclKind::Const) => {
            Some((module.to_owned(), name.to_owned()))
        }
        _ => None,
    }
}

/// Walks an expression, collecting the bindings it reads and the modules it
/// names.
struct Collector<'a> {
    /// The loaded program, for module-aware resolution.
    loaded: &'a Loaded,
    /// The module the expression belongs to.
    module: &'a Module,
    /// The bindings read directly by the expression.
    reads: Vec<GlobalKey>,
    /// The other modules the expression names.
    modules: BTreeSet<String>,
    /// The names the open scopes of a lambda declare, the innermost last;
    /// empty outside a lambda.
    scopes: Vec<BTreeSet<String>>,
    /// How many of the open lambdas are only written, and not called where they
    /// are.
    stored: usize,
}

impl<'a> Collector<'a> {
    /// Creates a collector for one module's expression.
    fn new(loaded: &'a Loaded, module: &'a Module) -> Self {
        Self {
            loaded,
            module,
            reads: Vec::new(),
            modules: BTreeSet::new(),
            scopes: Vec::new(),
            stored: 0,
        }
    }

    /// Records the read of a binding, and its module.
    ///
    /// A read inside a stored lambda names its module only. The lambda may run
    /// after every binding of its own module is set, as a function that calls
    /// itself through its binding does, so it orders nothing within the module.
    /// One that is called where it is written runs with the initializer.
    fn note_read(&mut self, global: GlobalRef) {
        self.note_module(&global.module);
        if self.stored == 0 {
            self.reads.push((global.module, global.name));
        }
    }

    /// True when a scope of the walked lambda declares `name`.
    fn is_local(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains(name))
    }

    /// Declares a local in the innermost scope of the walked lambda.
    fn declare(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned());
        }
    }

    /// Walks `inside` in a scope of its own.
    fn scoped(&mut self, inside: impl FnOnce(&mut Self)) {
        self.scopes.push(BTreeSet::new());
        inside(self);
        self.scopes.pop();
    }

    /// Walks a block in a scope of its own.
    fn walk_block(&mut self, block: &Block) {
        self.scoped(|walk| block.statements.iter().for_each(|statement| walk.walk_statement(statement)));
    }

    /// Walks a `let`, whose name is in scope only after its value.
    fn walk_let(&mut self, decl: &LetStmt) {
        decl.ty.iter().for_each(|ty| self.walk_type(ty));
        decl.value.iter().for_each(|value| self.walk(value));
        self.declare(&decl.name);
    }

    /// Walks a `const`, whose name is in scope only after its value.
    fn walk_const(&mut self, decl: &ConstStmt) {
        decl.ty.iter().for_each(|ty| self.walk_type(ty));
        self.walk(&decl.value);
        self.declare(&decl.name);
    }

    /// Walks an `if` with its `else` branches.
    fn walk_if(&mut self, decl: &IfStmt) {
        self.walk(&decl.condition);
        self.walk_block(&decl.then_block);
        match &decl.else_branch {
            Some(ElseBranch::If(nested)) => self.walk_if(nested),
            Some(ElseBranch::Block(block)) => self.walk_block(block),
            None => {}
        }
    }

    /// Walks one statement of a lambda's block body.
    fn walk_statement(&mut self, statement: &Stmt) {
        match statement {
            Stmt::Let(decl) => self.walk_let(decl),
            Stmt::Const(decl) => self.walk_const(decl),
            Stmt::Expr(expr) => self.walk(expr),
            Stmt::If(decl) => self.walk_if(decl),
            Stmt::While(decl) => {
                self.walk(&decl.condition);
                self.walk_block(&decl.body);
            }
            Stmt::DoWhile(decl) => {
                self.walk_block(&decl.body);
                self.walk(&decl.condition);
            }
            Stmt::ForC(decl) => self.scoped(|walk| {
                match &decl.init {
                    Some(ForInit::Let(binding)) => walk.walk_let(binding),
                    Some(ForInit::Const(binding)) => walk.walk_const(binding),
                    Some(ForInit::Expr(expressions)) => expressions.iter().for_each(|expr| walk.walk(expr)),
                    None => {}
                }
                decl.condition.iter().chain(&decl.step).for_each(|expr| walk.walk(expr));
                walk.walk_block(&decl.body);
            }),
            Stmt::ForIn(decl) => {
                self.walk(&decl.iterable);
                self.scoped(|walk| {
                    walk.declare(&decl.name);
                    walk.walk_block(&decl.body);
                });
            }
            Stmt::Return { value, .. } => value.iter().for_each(|value| self.walk(value)),
            Stmt::Switch(decl) => {
                self.walk(&decl.scrutinee);
                for clause in &decl.clauses {
                    if let SwitchLabel::Case(label) = &clause.label {
                        self.walk(label);
                    }
                    self.scoped(|walk| clause.statements.iter().for_each(|statement| walk.walk_statement(statement)));
                }
            }
            Stmt::Defer(block) | Stmt::Unsafe(block) | Stmt::Block(block) => self.walk_block(block),
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }

    /// Records the module a reference names, when it is not the current one.
    fn note_module(&mut self, module: &str) {
        if module != self.module.name {
            self.modules.insert(module.to_owned());
        }
    }

    /// Walks one expression and its subexpressions.
    fn walk(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Name(name) if self.is_local(name) => {}
            ExprKind::Name(name) => {
                if let Some(global) = resolve_name_global(self.loaded, self.module, name) {
                    self.note_read(global);
                } else if let Some(binding) = self.module.import(name) {
                    self.note_module(&binding.module);
                }
            }
            ExprKind::Qualified(name) => {
                if !name.segments.first().is_some_and(|head| self.is_local(head)) {
                    self.walk_qualified(name);
                }
            }
            ExprKind::Lambda { .. } => {
                self.stored += 1;
                self.walk_called(expr);
                self.stored -= 1;
            }
            ExprKind::Call { callee, type_args, args } => {
                self.walk_called(callee);
                for ty in type_args {
                    self.walk_type(ty);
                }
                for arg in args {
                    self.walk(&arg.value);
                }
            }
            ExprKind::Index { base, index } => {
                self.walk(base);
                self.walk(index);
            }
            ExprKind::Member { base, .. } => self.walk(base),
            ExprKind::Unary { operand, .. } => self.walk(operand),
            ExprKind::Binary { left, right, .. } => {
                self.walk(left);
                self.walk(right);
            }
            ExprKind::Assign { op, target, value } => {
                if *op == AssignOp::Assign { self.walk_stored(target) } else { self.walk(target) }
                self.walk(value);
            }
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.walk(condition);
                self.walk(then_value);
                self.walk(else_value);
            }
            ExprKind::Cast { ty, value } | ExprKind::RawCast { ty, value } => {
                self.walk_type(ty);
                self.walk(value);
            }
            ExprKind::StructLiteral { name, type_args, fields } => {
                self.note_qualifier(name);
                for ty in type_args {
                    self.walk_type(ty);
                }
                for field in fields {
                    self.walk(&field.value);
                }
            }
            ExprKind::ArrayLiteral { elements, fill } => {
                for element in elements {
                    self.walk(element);
                }
                if let Some(fill) = fill {
                    self.walk(fill);
                }
            }
            ExprKind::Unsafe(inner) => self.walk(inner),
            ExprKind::IntrinsicCall { args, .. } => {
                // A measured type runs no code of its module.
                for arg in args {
                    if let IntrinsicArg::Expr(inner) = arg {
                        self.walk(inner);
                    }
                }
            }
            ExprKind::Template(pieces) => {
                for piece in pieces {
                    if let TemplatePiece::Placeholder(inner) = piece {
                        self.walk(inner);
                    }
                }
            }
            _ => {}
        }
    }

    /// Walks the target of a plain assignment, which reads no value: a stored
    /// binding orders nothing, but its module counts.
    fn walk_stored(&mut self, target: &Expr) {
        match &target.kind {
            ExprKind::Name(_) | ExprKind::Qualified(_) => {
                self.stored += 1;
                self.walk(target);
                self.stored -= 1;
            }
            ExprKind::Member { base, .. } => self.walk_stored(base),
            ExprKind::Index { base, index } => {
                self.walk_stored(base);
                self.walk(index);
            }
            _ => self.walk(target),
        }
    }

    /// Walks what a call calls: the body of a lambda written there runs.
    ///
    /// The body of a lambda is written in the initializer expression, so the
    /// modules it names count in any case.
    fn walk_called(&mut self, callee: &Expr) {
        match &callee.kind {
            ExprKind::Lambda { params, body, .. } => self.scoped(|walk| {
                for param in params {
                    walk.walk_type(&param.ty);
                    walk.declare(&param.name);
                }
                match body {
                    LambdaBody::Expr(value) => walk.walk(value),
                    LambdaBody::Block(block) => walk.walk_block(block),
                }
            }),
            ExprKind::Unsafe(inner) => self.walk_called(inner),
            ExprKind::Conditional { condition, then_value, else_value } => {
                self.walk(condition);
                self.walk_called(then_value);
                self.walk_called(else_value);
            }
            _ => self.walk(callee),
        }
    }

    /// Records the modules the names of a written type name.
    fn walk_type(&mut self, ty: &Type) {
        match &ty.kind {
            TypeKind::Named { name, args } => {
                self.note_qualifier(name);
                for arg in args {
                    self.walk_type(arg);
                }
            }
            TypeKind::Raw(inner) => self.walk_type(inner),
            TypeKind::Array { element, .. } => self.walk_type(element),
            TypeKind::Function { params, returns } => {
                for param in params {
                    self.walk_type(&param.ty);
                }
                self.walk_type(returns);
            }
            _ => {}
        }
    }

    /// Records the module a dotted type name is written with: a method called
    /// on a value of the type can read that module's bindings.
    fn note_qualifier(&mut self, name: &QualifiedName) {
        if let Some((_, module)) = name.segments.split_last().filter(|(_, module)| !module.is_empty()) {
            self.note_module(&module.join("."));
        }
    }

    /// Walks a dotted name, resolving its module path or value binding head.
    ///
    /// The resolution is the front end's: a leading module path — at any
    /// depth — reaches the binding it declares, and otherwise the head is a
    /// same-module or imported binding. The read and its declaring module
    /// enter the dependency relation either way, so a deep reference orders
    /// its initializer after the binding it reads. A path to another
    /// declaration reads no binding but still names its module: a function it
    /// calls can read that module's bindings.
    fn walk_qualified(&mut self, name: &QualifiedName) {
        let Some(global) = resolve_segments(self.loaded, self.module, &name.segments) else {
            if let Some(split) = module_path_len(self.loaded, self.module, &name.segments) {
                self.note_module(&name.segments[..split].join("."));
            } else if let Some(binding) = name.segments.first().and_then(|head| self.module.import(head)) {
                self.note_module(&binding.module);
            }
            return;
        };
        self.note_read(global);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Diagnostics;
    use crate::parse::Parser;
    use crate::span::SourceMap;

    /// Parses and loads the given files into one program.
    fn load(files: &[&str]) -> Loaded {
        let mut sources = SourceMap::new();
        let mut diagnostics = Diagnostics::new(false, None);
        let mut programs = Vec::new();
        for (index, text) in files.iter().enumerate() {
            let id = sources.add_file(format!("file{index}.clo"), (*text).to_owned());
            let program = Parser::new(&sources, id, &mut diagnostics).parse_program();
            programs.push((id, program));
        }
        crate::load::load(programs, &mut diagnostics)
    }

    /// The initializer expression of a module-level `let`.
    fn let_init<'a>(module: &'a Module, name: &str) -> &'a Expr {
        module
            .items
            .iter()
            .find_map(|item| match item {
                Item::GlobalLet(decl) if decl.name == name => Some(&decl.value),
                _ => None,
            })
            .expect("the global initializer exists")
    }

    #[test]
    fn a_full_module_path_read_resolves_to_its_global() {
        let loaded = load(&[
            "module test.PA;\nexport let a: i32 = test.PB.y + 1;\n",
            "module test.PB;\nexport let y: i32 = 41;\n",
        ]);
        let pa = loaded.module("test.PA").expect("module exists");
        let value = let_init(pa, "a");
        assert_eq!(
            global_reads(&loaded, pa, value),
            vec![("test.PB".to_owned(), "y".to_owned())]
        );
        assert!(named_modules(&loaded, pa, value).contains("test.PB"));
    }

    #[test]
    fn a_field_read_of_a_same_module_global_names_no_module() {
        let loaded = load(&[
            "module test;\nstruct Box { v: i32; }\nlet b: Box = Box { v: 1 };\nlet a: i32 = b.v + 1;\n",
        ]);
        let module = loaded.module("test").expect("module exists");
        let value = let_init(module, "a");
        assert_eq!(
            global_reads(&loaded, module, value),
            vec![("test".to_owned(), "b".to_owned())]
        );
        assert!(named_modules(&loaded, module, value).is_empty());
    }

    #[test]
    fn module_dependencies_include_imports_and_named_modules() {
        let loaded = load(&[
            "module test.Alpha;\nimport { helper } from test.Beta;\nexport let a: i32 = test.Gamma.z;\n",
            "module test.Beta;\nexport func helper(): i32 { return 1; }\n",
            "module test.Gamma;\nexport let z: i32 = 2;\n",
        ]);
        let deps = module_dependencies(&loaded);
        let alpha = deps.get("test.Alpha").expect("module exists");
        assert!(alpha.contains("test.Beta"), "imports are dependencies");
        assert!(alpha.contains("test.Gamma"), "named modules are dependencies");
        assert!(deps.get("test.Beta").expect("module").is_empty());
    }

    #[test]
    fn a_path_to_a_function_or_an_enum_names_its_module() {
        let loaded = load(&[
            "module test.Alpha;\nimport { Tint as T } from test.Gamma;\nlet a: i32 = test.Beta.start();\nlet b: i32 = i32(T.Low);\n",
            "module test.Beta;\nlet k: i32 = i32(test.Delta.Kind.One);\nexport func start(): i32 { return k; }\n",
            "module test.Delta;\nexport enum Kind: u8 { One = 1 }\n",
            "module test.Gamma;\nexport enum Tint: u8 { Low = 1 }\n",
        ]);
        let alpha = loaded.module("test.Alpha").expect("module exists");
        let named = |name| named_modules(&loaded, alpha, let_init(alpha, name)).into_iter().collect::<Vec<_>>();
        assert_eq!(named("a"), ["test.Beta"]);
        assert_eq!(named("b"), ["test.Gamma"]);
        assert_eq!(module_order(&loaded), ["test.Delta", "test.Beta", "test.Gamma", "test.Alpha"]);
    }

    #[test]
    fn a_lambda_names_the_modules_of_its_body_and_reads_nothing_of_its_own() {
        let loaded = load(&[
            "module app;\nlet own: i32 = 1;\n\
             let short: func(i32): i32 = (n: i32) => n == 0 ? own : short(n - 1);\n",
        ]);
        let app = loaded.module("app").expect("module exists");
        assert!(global_reads(&loaded, app, let_init(app, "short")).is_empty(), "no order within the module");
        let resolved = load(&[
            "module app;\nlet long: i32 = ((b: b.T) => { let c: i32 = c.f(1); { let e = c; } e.f(c); return b.x + f.f(1); })(b.T { x: 1 });\n",
            "module b;\nexport struct T { x: i32; }\n",
            "module c;\nexport func f(n: i32): i32 { return n; }\n",
            "module e;\nexport func f(n: i32): i32 { return n; }\n",
            "module f;\nexport func f(n: i32): i32 { return n; }\n",
        ]);
        let app = resolved.module("app").expect("module exists");
        let named: Vec<String> = named_modules(&resolved, app, let_init(app, "long")).into_iter().collect();
        assert_eq!(named, ["b", "c", "e", "f"], "a local hides a module only in its scope");
        let hidden = load(&[
            "module app;\nstruct V { f: i32; }\nlet x: i32 = ((c: V) => { let e = c; return c.f + e.f; })(V { f: 1 });\n",
            "module c;\nexport let f: i32 = 1;\n",
            "module e;\nexport let f: i32 = 1;\n",
        ]);
        let app = hidden.module("app").expect("module exists");
        assert!(named_modules(&hidden, app, let_init(app, "x")).is_empty(), "parameters and locals are no modules");
    }

    #[test]
    fn a_module_name_hides_a_binding_only_for_what_the_module_declares() {
        let loaded = load(&[
            "module app;\nstruct V { g: i32; h: i32; }\nlet m: V = V { g: 1, h: 2 };\n",
            "module m;\nexport func g(): i32 { return 1; }\nfunc h(): i32 { return 2; }\n",
            "module n.m;\nexport func f(): i32 { return 1; }\n",
            "module n;\nstruct V { g: i32; }\nexport let m: V = V { g: 1 };\n",
        ]);
        let app = loaded.module("app").expect("module exists");
        let length = |path: &str| {
            let segments: Vec<String> = path.split('.').map(str::to_owned).collect();
            module_path_len(&loaded, app, &segments)
        };
        assert_eq!(length("m.g"), Some(1), "the module declares it");
        assert_eq!(length("m.h"), None, "a private function is not reached, so the binding is read");
        assert_eq!(length("n.m.f"), Some(2), "the longest module path that declares the name");
        assert_eq!(length("n.m.g"), Some(1), "a field of the parent's binding");
        assert_eq!(length("n.m.none"), Some(1));
        assert_eq!(length("m.none"), None);
        assert_eq!(length("x.y"), None);
    }

    #[test]
    fn a_runtime_global_is_distinguished_from_a_const() {
        let loaded = load(&[
            "module test.Alpha;\nlet x: i32 = 1;\n",
            "module test.Beta;\nconst y: i32 = 2;\n",
        ]);
        assert!(has_runtime_global(&loaded, "test.Alpha"));
        assert!(!has_runtime_global(&loaded, "test.Beta"));
        assert!(runtime_span(&loaded, "test.Alpha").is_some());
        assert!(runtime_span(&loaded, "test.Beta").is_none());
    }
}

