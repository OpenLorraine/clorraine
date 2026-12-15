//! The C backend's view of the front end.
//!
//! The emitter reaches the front end only through this module: view types
//! over the front-end outputs with named accessors, the plain data items it
//! reads, and wrappers around the front-end functions it calls. Every name
//! here is listed in `backend/ALLOWLIST`, which a test keeps exact, so the
//! backend's reach is visible and only shrinks as later work moves decisions
//! into the IR. Types that decide drops, order or lowering (the type table,
//! the constant folder) are reached only through views.

use std::collections::{BTreeMap, BTreeSet};

use crate::diag::Diagnostics;
use crate::load::Loaded;
use crate::own::OwnershipOutput;
use crate::sema::SemaOutput;
use crate::span::SourceMap;

/// Everything the backend reads about one checked and lowered program.
#[derive(Clone, Copy)]
pub struct Lowered<'a> {
    loaded: &'a Loaded,
    sema: &'a SemaOutput,
    ownership: &'a OwnershipOutput,
    sources: &'a SourceMap,
    shadow: Option<&'a crate::ir::shadow::Manifest>,
}

impl<'a> Lowered<'a> {
    /// Wraps the front-end outputs the driver hands to the backend.
    pub fn new(
        loaded: &'a Loaded,
        sema: &'a SemaOutput,
        ownership: &'a OwnershipOutput,
        sources: &'a SourceMap,
    ) -> Self {
        Self { loaded, sema, ownership, sources, shadow: None }
    }

    /// The same outputs with the expected release manifest the emitter's
    /// own events are compared with (debug comparison only).
    pub fn with_shadow(self, manifest: &'a crate::ir::shadow::Manifest) -> Self {
        Self { shadow: Some(manifest), ..self }
    }

    /// The expected release manifest, when the comparison is on.
    pub fn shadow(&self) -> Option<&'a crate::ir::shadow::Manifest> {
        self.shadow
    }

    /// The type facts.
    pub fn types(&self) -> Types<'a> {
        Types(&self.sema.table)
    }

    /// The loaded modules and their declarations.
    pub fn modules(&self) -> Modules<'a> {
        Modules(self.loaded)
    }

    /// The checker's records the backend reads.
    pub fn sema(&self) -> Sema<'a> {
        Sema(self.sema)
    }

    /// The lowered functions and the instantiation set.
    pub fn ownership(&self) -> Ownership<'a> {
        Ownership(self.ownership)
    }

    /// Source paths and locations, for `#line` and reports.
    pub fn sources(&self) -> Sources<'a> {
        Sources(self.sources)
    }

    /// A constant folder for declarations of `module`.
    pub fn consts(&self, module: &'a load::Module) -> Consts<'a> {
        let folder = crate::consts::ConstFolder::new(&self.sema.table, module, self.loaded);
        Consts(folder.sharing(std::rc::Rc::clone(&self.sema.const_results)))
    }
}

/// The type facts the backend asks about.
#[derive(Clone, Copy)]
pub struct Types<'a>(&'a crate::types::TypeTable);

/// The loaded modules.
#[derive(Clone, Copy)]
pub struct Modules<'a>(&'a Loaded);

/// The checker's records.
#[derive(Clone, Copy)]
pub struct Sema<'a>(&'a SemaOutput);

/// The ownership stage's output.
#[derive(Clone, Copy)]
pub struct Ownership<'a>(&'a OwnershipOutput);

/// Source paths and locations.
#[derive(Clone, Copy)]
pub struct Sources<'a>(&'a SourceMap);

/// A constant folder.
pub struct Consts<'a>(crate::consts::ConstFolder<'a>);

/// Where the backend reports its diagnostics.
pub struct Reports<'a>(&'a mut Diagnostics);

impl<'a> Reports<'a> {
    /// Wraps the diagnostics the driver collects.
    pub fn new(diagnostics: &'a mut Diagnostics) -> Self {
        Self(diagnostics)
    }

    /// Reports one diagnostic.
    pub fn push(&mut self, diagnostic: diag::Diagnostic) {
        self.0.push(diagnostic);
    }
}

impl<'a> Modules<'a> {
    /// The module named `name`.
    pub fn module(&self, name: &str) -> Option<&'a load::Module> {
        self.0.module(name)
    }

    /// Whether a module named `name` is loaded.
    pub fn has_module(&self, name: &str) -> bool {
        self.0.has_module(name)
    }

    /// Every loaded module by name.
    pub fn modules(&self) -> &'a BTreeMap<String, load::Module> {
        &self.0.modules
    }
}

impl<'a> Ownership<'a> {
    /// The lowered functions.
    pub fn functions(&self) -> &'a [ir::Function] {
        &self.0.functions
    }

    /// The function instances to emit.
    pub fn instances(&self) -> &'a [ir::Instance] {
        self.0.monomorphization.instances()
    }

    /// The struct instances to emit.
    pub fn struct_instances(&self) -> &'a [ir::StructInstance] {
        self.0.monomorphization.struct_instances()
    }

    /// The boxed types to emit helpers for.
    pub fn boxes(&self) -> &'a [types::Ty] {
        self.0.monomorphization.boxes()
    }

    /// The lifted lambda specializations to emit.
    pub fn lifted_specializations(&self) -> &'a [ir::LiftedSpecialization] {
        self.0.monomorphization.lifted_specializations()
    }

    /// The hook wrappers to emit.
    pub fn hook_wrappers(&self) -> &'a [own::HookWrapper] {
        &self.0.hook_wrappers
    }

    /// The lifted lambda site of each module-initializer lambda, by
    /// expression address.
    pub fn init_lambdas(&self) -> &'a BTreeMap<usize, usize> {
        &self.0.init_lambdas
    }

    /// The resolved deleter of each handle type, by handle name.
    pub fn deleter_identities(&self) -> &'a BTreeMap<String, own::DeleterRef> {
        &self.0.deleter_identities
    }

    /// Whether the program makes a pointer to view storage anywhere.
    pub fn launders_view_pointers(&self) -> bool {
        self.0.launders_view_pointers
    }
}

impl<'a> Sema<'a> {
    /// The checked type of each expression, by expression address.
    pub fn expr_types(&self) -> &'a std::collections::HashMap<usize, types::Ty> {
        &self.0.expr_types
    }

    /// The capture list of each capturing lambda, by expression address.
    pub fn closures(&self) -> &'a BTreeMap<usize, sema::ClosureSite> {
        &self.0.closures
    }

    /// The expression addresses of type conversions written as calls.
    pub fn type_casts(&self) -> &'a BTreeSet<usize> {
        &self.0.type_casts
    }

    /// The span of each lambda, by expression address.
    pub fn lambda_spans(&self) -> &'a BTreeMap<usize, span::Span> {
        &self.0.lambda_spans
    }
}

impl<'a> Sources<'a> {
    /// The path of source file `id`.
    pub fn path(&self, id: span::FileId) -> &'a str {
        self.0.path(id)
    }

    /// The line and column of `offset` in file `id`.
    pub fn location(&self, id: span::FileId, offset: usize) -> span::Location {
        self.0.location(id, offset)
    }
}

impl<'a> Consts<'a> {
    /// The values of the members of enum `enum_name`.
    pub fn enum_member_values(&mut self, enum_name: &str) -> Option<Vec<(String, i128)>> {
        self.0.enum_member_values(enum_name)
    }
}

impl<'a> Types<'a> {
    /// Wraps a type table, for tests of the backend's type spelling; the
    /// driver builds `Lowered`, which makes its own.
    pub fn new(table: &'a crate::types::TypeTable) -> Self {
        Self(table)
    }

    /// Whether a value of `ty` is copied rather than moved.
    pub fn duplicable(&self, ty: &types::Ty) -> bool {
        self.0.duplicable(ty)
    }

    /// Whether a value of `ty` is released by a drop.
    pub fn emits_drop(&self, ty: &types::Ty) -> bool {
        self.0.emits_drop(ty)
    }

    /// The fields of struct `name`.
    pub fn struct_fields(&self, name: &str) -> Option<&'a [(String, types::Ty)]> {
        self.0.struct_fields(name)
    }

    /// The type parameters of struct `name`.
    pub fn struct_type_params(&self, name: &str) -> Option<&'a [String]> {
        self.0.struct_type_params(name)
    }

    /// The size of `ty` in bytes, when known.
    pub fn size_of(&self, ty: &types::Ty) -> Option<usize> {
        self.0.size_of(ty)
    }

    /// Whether `ty` may be viewed.
    pub fn viewable(&self, ty: &types::Ty) -> bool {
        self.0.viewable(ty)
    }

    /// Whether a value of `ty` stores view storage.
    pub fn stores_view_storage(&self, ty: &types::Ty) -> bool {
        self.0.stores_view_storage(ty)
    }

    /// Whether a value of `ty` reaches storage (views included when `views`).
    pub fn reaches_storage(&self, ty: &types::Ty, views: bool) -> bool {
        self.0.reaches_storage(ty, views)
    }

    /// Whether struct `name` is a hardware overlay.
    pub fn is_overlay(&self, name: &str) -> bool {
        self.0.is_overlay(name)
    }

    /// Whether a value of `ty` can be lent.
    pub fn is_lend_capable(&self, ty: &types::Ty) -> bool {
        self.0.is_lend_capable(ty)
    }

    /// The type of field `field` of an instance of `base`.
    pub fn instance_field(&self, base: &types::Ty, field: &str) -> Option<types::Ty> {
        self.0.instance_field(base, field)
    }

    /// Whether a value of `ty` holds a handle.
    pub fn holds_handle(&self, ty: &types::Ty) -> bool {
        self.0.holds_handle(ty)
    }

    /// The backing scalar of enum `name`.
    pub fn enum_backing(&self, name: &str) -> Option<&'a types::Ty> {
        self.0.enum_backing(name)
    }
}

/// Syntax the backend reads from declarations and initializers.
pub mod ast {
    pub use crate::ast::Arg;
    pub use crate::ast::AssignOp;
    pub use crate::ast::BinaryOp;
    pub use crate::ast::Block;
    pub use crate::ast::CallableBound;
    pub use crate::ast::Capture;
    pub use crate::ast::ConstStmt;
    pub use crate::ast::DoWhileStmt;
    pub use crate::ast::ElseBranch;
    pub use crate::ast::EnumDecl;
    pub use crate::ast::EnumMember;
    pub use crate::ast::Expr;
    pub use crate::ast::ExprKind;
    pub use crate::ast::Extent;
    pub use crate::ast::FfiBlock;
    pub use crate::ast::FieldInit;
    pub use crate::ast::ForCStmt;
    pub use crate::ast::ForInStmt;
    pub use crate::ast::ForInit;
    pub use crate::ast::FuncDecl;
    pub use crate::ast::FuncSignature;
    pub use crate::ast::FunctionTypeParam;
    pub use crate::ast::GlobalConstDecl;
    pub use crate::ast::GlobalLetDecl;
    pub use crate::ast::HandleDecl;
    pub use crate::ast::IfStmt;
    pub use crate::ast::IntrinsicArg;
    pub use crate::ast::Item;
    pub use crate::ast::LambdaBody;
    pub use crate::ast::LambdaParam;
    pub use crate::ast::LetStmt;
    pub use crate::ast::Mode;
    pub use crate::ast::Param;
    pub use crate::ast::QualifiedName;
    pub use crate::ast::ScalarType;
    pub use crate::ast::Stmt;
    pub use crate::ast::StructDecl;
    pub use crate::ast::StructField;
    pub use crate::ast::SwitchClause;
    pub use crate::ast::SwitchLabel;
    pub use crate::ast::SwitchStmt;
    pub use crate::ast::TemplatePiece;
    pub use crate::ast::Type;
    pub use crate::ast::TypeKind;
    pub use crate::ast::TypeParam;
    pub use crate::ast::UnaryOp;
    pub use crate::ast::WhileStmt;
}

/// The lowered IR.
pub mod ir {
    pub use crate::ir::BasicBlock;
    pub use crate::ir::BlockId;
    pub use crate::ir::BranchShape;
    pub use crate::ir::Function;
    pub use crate::ir::GlobalId;
    pub use crate::ir::Instance;
    pub use crate::ir::Instr;
    pub use crate::ir::LiftedSpecialization;
    pub use crate::ir::LoanKind;
    pub use crate::ir::Local;
    pub use crate::ir::LoopKind;
    pub use crate::ir::Param;
    pub use crate::ir::Place;
    pub use crate::ir::PlaceBase;
    pub use crate::ir::Projection;
    pub use crate::ir::Release;
    pub use crate::ir::ReleaseTarget;
    pub use crate::ir::ScopeId;
    pub use crate::ir::ScopeInfo;
    pub use crate::ir::Statement;
    pub use crate::ir::StructInstance;
    pub use crate::ir::TempId;
    pub use crate::ir::Terminator;
    pub use crate::ir::Value;
    pub use crate::ir::ValueKind;
    pub use crate::ir::ValuePiece;
    pub use crate::ir::arm_may_modify;
    pub use crate::ir::ModifyFacts;
    pub use crate::ir::stored_place;
    pub use crate::ir::value_has_materialize;
    pub use crate::ir::value_needs_guards;
    pub use crate::ir::actions::ActionPlan;
    pub use crate::ir::actions::ArmEntry;
    pub use crate::ir::actions::ArmPlan;
    pub use crate::ir::actions::BodyPlan;
    pub use crate::ir::actions::CallKind;
    pub use crate::ir::actions::CleanupStep;
    pub use crate::ir::actions::ConditionalPlan;
    pub use crate::ir::actions::Deleter;
    pub use crate::ir::actions::ExitCleanup;
    pub use crate::ir::actions::FieldRange;
    pub use crate::ir::actions::HelperFamily;
    pub use crate::ir::actions::HelperKey;
    pub use crate::ir::actions::InitCall;
    pub use crate::ir::actions::InitClear;
    pub use crate::ir::actions::InitSave;
    pub use crate::ir::actions::InitSlot;
    pub use crate::ir::actions::InitializerPlan;
    pub use crate::ir::actions::Occurrence;
    pub use crate::ir::actions::Operation;
    pub use crate::ir::actions::ParameterForm;
    pub use crate::ir::actions::ParameterForms;
    pub use crate::ir::actions::Recipe;
    pub use crate::ir::actions::RecipeId;
    pub use crate::ir::actions::RecipeKind;
    pub use crate::ir::actions::ResultContinuation;
    pub use crate::ir::actions::SlotId;
    pub use crate::ir::actions::SlotKind;
    pub use crate::ir::actions::SlotOrigin;
    pub use crate::ir::actions::SupersedeGate;
    pub use crate::ir::actions::Target;
    pub use crate::ir::origins::ProgramPoint;
    pub use crate::ir::concrete::ConcreteBody;
    pub use crate::ir::concrete::ConcreteProgram;
    pub use crate::ir::concrete::OperandSite;
    pub use crate::ir::concrete::Origin;
    pub use crate::ir::concrete::address_taken_roots;
    pub use crate::ir::concrete::Position;
    pub use crate::ir::concrete::SiteIndex;
    pub use crate::ir::shadow::BodyEvents;
    pub use crate::ir::shadow::BodyKey;
    pub use crate::ir::shadow::Event;
    pub use crate::ir::shadow::EventKind;
    pub use crate::ir::shadow::EventSite;
    pub use crate::ir::shadow::EventTarget;
    pub use crate::ir::shadow::Manifest;
    pub use crate::ir::shadow::place_spelling;
}

/// Types and type operations.
pub mod types {
    use super::Types;

    pub use crate::types::CaptureInfo;
    pub use crate::types::CaptureMode;
    pub use crate::types::ClosureTy;
    pub use crate::types::FuncParam;
    pub use crate::types::FuncTy;
    pub use crate::types::facts::graph::Graph;
    pub use crate::types::Ty;
    pub use crate::types::TyKind;
    pub use crate::types::index_element;
    pub use crate::types::instance_bindings;
    pub use crate::types::int_literal_value;
    pub use crate::types::is_float_scalar;
    pub use crate::types::is_integer_scalar;
    pub use crate::types::is_null_shaped;
    pub use crate::types::is_signed_scalar;
    pub use crate::types::scalar_bits;
    pub use crate::types::substitute;
    pub use crate::types::substitute_instance;
    pub use crate::types::view_member_ty;

    /// Whether `ty` names a type parameter anywhere.
    pub fn contains_param(ty: &Ty) -> bool {
        crate::types::contains_param(ty)
    }

    /// The mangling component of a type name.
    pub fn type_component(name: &str) -> String {
        crate::types::type_component(name)
    }

    /// The mangling key of a type.
    pub fn type_key(ty: &Ty) -> String {
        crate::types::type_key(ty)
    }

    /// The element of a view type.
    pub fn view_element(ty: &Ty) -> Ty {
        crate::types::view_element(ty)
    }

    /// The view type over `element`.
    pub fn view_type(element: Ty) -> Ty {
        crate::types::view_type(element)
    }

    /// Resolves a written type.
    pub fn resolve_ty(ty: &super::ast::Type, type_params: &[String], table: Types<'_>) -> Ty {
        crate::types::resolve_ty(ty, type_params, table.0)
    }

    /// Resolves a written type, folding constant extents in `module`.
    pub fn resolve_ty_folded(
        ty: &super::ast::Type,
        type_params: &[String],
        table: Types<'_>,
        module: &super::load::Module,
        modules: super::Modules<'_>,
    ) -> Ty {
        crate::types::resolve_ty_folded(ty, type_params, table.0, module, modules.0)
    }
}

/// Loaded modules and declarations.
pub mod load {
    pub use crate::load::Decl;
    pub use crate::load::DeclKind;
    pub use crate::load::ImportBinding;
    pub use crate::load::Module;
}

/// Records of the ownership stage.
pub mod own {
    pub use crate::own::HookCallback;
    pub use crate::own::HookWrapper;
    pub use crate::own::program::DeleterRef;
    pub use crate::own::OperandClass;

    /// Which operands must be pinned to keep their order.
    pub fn pin_positions(classes: &[OperandClass]) -> Vec<bool> {
        crate::own::pin_positions(classes)
    }

    /// Whether a lifted lambda needs a specialization per instance.
    pub fn lifted_needs_specialization(
        function: &super::ir::Function,
        decl: &super::ast::FuncDecl,
        closures: &std::collections::BTreeMap<usize, super::sema::ClosureSite>,
    ) -> bool {
        crate::own::lifted_needs_specialization(function, decl, closures)
    }
}

/// Records of the checker.
pub mod sema {
    pub use crate::types::ClosureSite;

    /// Infers the type arguments of a generic call.
    pub fn infer_type_args(
        declared: &[String],
        param_types: &[super::types::Ty],
        arg_types: &[super::types::Ty],
    ) -> Option<Vec<super::types::Ty>> {
        crate::sema::call::infer_type_args(declared, param_types, arg_types)
    }
}

/// Source positions.
pub mod span {
    pub use crate::span::FileId;
    pub use crate::span::Location;
    pub use crate::span::Span;
}

/// Diagnostics the backend reports.
pub mod diag {
    pub use crate::diag::Diagnostic;
    pub use crate::diag::Severity;
}

/// The target profile.
pub mod profile {
    pub use crate::profile::Profile;
}

/// Lexical facts the syntax tree carries.
pub mod token {
    pub use crate::token::Radix;
}

/// View and lend classification.
pub mod borrow {
    pub use crate::borrow::is_view;
    pub use crate::borrow::is_view_like;
}

/// Module initialization order.
pub mod init_graph {
    pub use crate::init_graph::GlobalKey;
    pub use crate::init_graph::GlobalRef;

    use super::ast::{Expr, QualifiedName};
    use super::load::Module;
    use super::Modules;

    /// The globals an initializer expression reads.
    pub fn global_reads(modules: Modules<'_>, module: &Module, expr: &Expr) -> Vec<GlobalKey> {
        crate::init_graph::global_reads(modules.0, module, expr)
    }

    /// The modules each module's initializers depend on.
    pub fn module_dependencies(
        modules: Modules<'_>,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
        crate::init_graph::module_dependencies(modules.0)
    }

    /// The global a written path names, seen from `module`.
    pub fn resolve_global(modules: Modules<'_>, module: &Module, name: &QualifiedName) -> Option<GlobalRef> {
        crate::init_graph::resolve_global(modules.0, module, name)
    }

    /// The global a single name names, seen from `module`.
    pub fn resolve_name_global(modules: Modules<'_>, module: &Module, name: &str) -> Option<GlobalRef> {
        crate::init_graph::resolve_name_global(modules.0, module, name)
    }
}
