//! The C backend's view of the front end.
//!
//! The emitter reaches the front end only through this module: view types
//! over the front-end outputs with named accessors, and the plain data items it
//! reads. Every name here is listed in `backend/ALLOWLIST`, which a test keeps
//! exact, so the backend's reach is visible. Declarations, types and names are
//! read from records; the type table, the modules and the syntax tree are not
//! offered at all.

use crate::diag::Diagnostics;
use crate::own::OwnershipOutput;
use crate::span::SourceMap;

/// Everything the backend reads about one checked and lowered program.
#[derive(Clone, Copy)]
pub struct Lowered<'a> {
    ownership: &'a OwnershipOutput,
    declarations: &'a crate::ir::decls::Declarations,
    sources: &'a SourceMap,
}

impl<'a> Lowered<'a> {
    /// Wraps the front-end outputs the driver hands to the backend.
    pub fn new(
        ownership: &'a OwnershipOutput,
        declarations: &'a crate::ir::decls::Declarations,
        sources: &'a SourceMap,
    ) -> Self {
        Self { ownership, declarations, sources }
    }

    /// The program's declarations and what its names stand for.
    pub fn declarations(&self) -> &'a ir::Declarations {
        self.declarations
    }

    /// The lowered functions and the instantiation set.
    pub fn ownership(&self) -> Ownership<'a> {
        Ownership(self.ownership)
    }

    /// Source paths and locations, for `#line` and reports.
    pub fn sources(&self) -> Sources<'a> {
        Sources(self.sources)
    }
}

/// The ownership stage's output.
#[derive(Clone, Copy)]
pub struct Ownership<'a>(&'a OwnershipOutput);

/// Source paths and locations.
#[derive(Clone, Copy)]
pub struct Sources<'a>(&'a SourceMap);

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

impl<'a> Ownership<'a> {
    /// The lowered functions.
    pub fn functions(&self) -> &'a [ir::Function] {
        &self.0.functions
    }

    /// The lowered IR initializer body for `module`, when the module has
    /// global bindings to initialize.
    pub fn initializer_function(&self, module: &str) -> Option<&'a ir::Function> {
        self.0.initializer_functions.get(module)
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

/// The operators and scalar words the IR is written with.
pub mod ast {
    pub use crate::ops::BinaryOp;
    pub use crate::ops::Mode;
    pub use crate::ops::ScalarType;
    pub use crate::ops::UnaryOp;
}

/// The lowered IR.
pub mod ir {
/// The concrete length form for a value of `ty`, resolved without backend
/// type classification.
pub fn len_form(ty: &crate::types::Ty) -> crate::ir::LenForm {
    crate::ir::LenForm::for_type(ty)
}

/// The concrete source form for a `slice` source of `ty`.
pub fn slice_form(ty: &crate::types::Ty) -> crate::ir::SliceForm {
    crate::ir::SliceForm::for_type(ty)
}

/// The concrete text conversion form for a value of `ty`.
pub fn text_form(ty: &crate::types::Ty) -> crate::ir::TextForm {
    crate::ir::TextForm::for_type(ty)
}

    pub use crate::ir::BasicBlock;
    pub use crate::ir::BlockId;
    pub use crate::ir::BranchShape;
    pub use crate::ir::CheckCode;
    pub use crate::ir::CheckOperands;
    pub use crate::ir::Function;
    pub use crate::ir::GlobalId;
    pub use crate::ir::Instance;
    pub use crate::ir::Instr;
    pub use crate::ir::LenForm;
    pub use crate::ir::LiftedSpecialization;
    pub use crate::ir::LoanKind;
    pub use crate::ir::Local;
    pub use crate::ir::LoopKind;
    pub use crate::ir::Param;
    pub use crate::ir::Place;
    pub use crate::ir::PlaceBase;
    pub use crate::ir::Projection;
    pub use crate::ir::RawViewKind;
    pub use crate::ir::SliceForm;
    pub use crate::ir::TextForm;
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
    pub use crate::ir::actions::HelperRef;
    pub use crate::ir::actions::InitCall;
    pub use crate::ir::actions::InitClear;
    pub use crate::ir::actions::InitEmptying;
    pub use crate::ir::actions::InitPin;
    pub use crate::ir::actions::InitSave;
    pub use crate::ir::actions::InitSlot;
    pub use crate::ir::actions::InitializerPlan;
    pub use crate::ir::actions::CallForm;
    pub use crate::ir::actions::PanicForm;
    pub use crate::ir::actions::CallbackPlan;
    pub use crate::ir::actions::ClosureForm;
    pub use crate::ir::actions::CaptureKind;
    pub use crate::ir::actions::CapturePlan;
    pub use crate::ir::actions::ClosurePlan;
    pub use crate::ir::actions::HookPlan;
    pub use crate::ir::actions::LambdaId;
    pub use crate::ir::actions::MoveStrategy;
    pub use crate::ir::actions::MoveSource;
    pub use crate::ir::actions::MovePlan;
    pub use crate::ir::actions::DiscardForm;
    pub use crate::ir::actions::InitMove;
    pub use crate::ir::actions::ConditionalForm;
    pub use crate::ir::actions::AliasCapture;
    pub use crate::ir::actions::Occurrence;
    pub use crate::ir::actions::Operation;
    pub use crate::ir::actions::ParameterForm;
    pub use crate::ir::actions::ParameterForms;
    pub use crate::ir::actions::PlannedCheck;
    pub use crate::ir::actions::PlanView;
    pub use crate::ir::actions::RecipeView;
    pub use crate::ir::actions::RecipeId;
    pub use crate::ir::actions::RecipeKind;
    pub use crate::ir::actions::ResultContinuation;
    pub use crate::ir::actions::SlotId;
    pub use crate::ir::actions::SlotKind;
    pub use crate::ir::actions::SlotOrigin;
    pub use crate::ir::actions::SupersedeGate;
    pub use crate::ir::actions::Target;
    pub use crate::ir::decls::Callee;
    pub use crate::ir::decls::Declarations;
    pub use crate::ir::decls::EntryDecl;
    pub use crate::ir::decls::EnumDecl;
    pub use crate::ir::decls::FfiDecl;
    pub use crate::ir::decls::FfiId;
    pub use crate::ir::decls::FfiParameter;
    pub use crate::ir::decls::FieldDecl;
    pub use crate::ir::decls::FunctionDecl;
    pub use crate::ir::decls::FunctionId;
    pub use crate::ir::decls::GlobalDecl;
    pub use crate::ir::decls::ModuleDecl;
    pub use crate::ir::decls::ParameterDecl;
    pub use crate::ir::decls::Resolutions;
    pub use crate::ir::decls::StructDecl;
    pub use crate::ir::decls::ValueName;
    pub use crate::ir::origins::ProgramPoint;
    pub use crate::ir::concrete::ConcreteBody;
    pub use crate::ir::concrete::ConcreteProgram;
    pub use crate::ir::concrete::OperandSite;
    pub use crate::ir::concrete::Origin;
    pub use crate::ir::concrete::Position;
    pub use crate::ir::concrete::SiteIndex;
}

/// Types and type operations.
pub mod types {
    pub use crate::types::ClosureTy;
    pub use crate::types::FuncParam;
    pub use crate::types::FuncTy;
    pub use crate::types::graph::Graph;
    pub use crate::types::Ty;
    pub use crate::types::TyKind;
    pub use crate::types::index_element;
    pub use crate::types::is_float_scalar;
    pub use crate::types::is_integer_scalar;
    pub use crate::types::is_null_shaped;
    pub use crate::types::is_signed_scalar;
    pub use crate::types::is_view_like;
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
