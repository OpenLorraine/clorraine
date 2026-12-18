//! Instantiation-time re-check of the substitution-blind guards.
//!
//! The type stage checks a struct field typed `T`, a fill whose element is
//! `T`, and a move of a lend whose type is a parameter against the type as it is
//! written: a parameter is not a view, has no known duplicability, and hides
//! whether a lend move is real. This module runs once, after the
//! monomorphization is complete, and re-applies the same rules to each recorded
//! concrete instantiation so the substituted kind is judged. It reports through
//! the same diagnostics the declaration-site rules use and changes no other
//! stage.
//!
//! The audit reads only the recorded instance set: it never discovers an
//! instance the collectors missed. A program whose instance is never recorded
//! (a discarded call's result type, a nested struct reached only from the IR, or
//! a fill inside a lifted lambda body) is left to the host C compiler, which
//! rejects the undeclared or unsubstituted type it emits.

use std::collections::{BTreeMap, BTreeSet};

use crate::borrow::{is_view, is_view_like, is_whole_slot_view};
use crate::diag::{Diagnostic, Diagnostics};
use crate::ir::{Function, Monomorphization, Statement, Terminator, Value, ValueKind};
use crate::load::Loaded;
use crate::sema::{ConversionLiteral, RawCastOperand, SemaOutput};
use crate::span::Span;
use crate::types::{resolve_ty, substitute_instance, Ty, TyKind};

use super::generics::{struct_declarations, type_param_names};
use super::lower::mentions_type_param;
use super::program::{Callee, ProgramInfo};

/// Audits the recorded concrete instantiations for the guards that cannot see
/// a substituted type.
///
/// It reports `E10205` for a substituted view-typed field and `E10215` for a
/// substituted non-duplicable fill, `E10020` when a maybe-owning store's later
/// use needs a duplicable instance, `E10026` when a borrowed element's moved
/// place owns at the instance, `E10034` when a lend moved into an owned
/// position instantiates with an owning type, and the whole-binding
/// self-assign judgments (`E10020` for a nullable substitution, `E10034` for
/// an owning one), and `E10043` when a recorded loop's substituted iterable
/// cannot be bound, and `E10212` when an opaque projection's substituted
/// base has no such member. Only declared types that mention a type parameter are
/// checked for the field and fill guards, so a program whose illegal field or
/// fill is already concrete keeps its single declaration-site diagnostic.
pub fn check(
    loaded: &Loaded,
    program: &ProgramInfo,
    functions: &[Function],
    sema: &SemaOutput,
    mono: &Monomorphization,
    intrinsic_message_narrowing: &BTreeMap<crate::sema::IntrinsicMessageSite, bool>,
    diagnostics: &mut Diagnostics,
) {
    check_view_fields(loaded, sema, mono, diagnostics);
    check_fill_instances(program, functions, sema, mono, diagnostics);
    check_opaque_sizes(program, sema, mono, diagnostics);
    check_duplicable_requirements(program, sema, mono, diagnostics);
    check_element_move_requirements(program, sema, mono, diagnostics);
    check_view_return_candidates(program, sema, mono, diagnostics);
    check_not_lend_requirements(program, sema, mono, diagnostics);
    check_iterable_requirements(program, sema, mono, diagnostics);
    check_opaque_projections(program, sema, mono, diagnostics);
    check_opaque_dot_calls(loaded, program, sema, mono, diagnostics);
    check_raw_cast_requirements(program, sema, mono, diagnostics);
    check_opaque_indexes(program, sema, mono, diagnostics);
    check_opaque_member_uses(program, sema, mono, diagnostics);
    check_opaque_conditionals(program, sema, mono, diagnostics);
    check_opaque_null_comparisons(program, sema, mono, diagnostics);
    // The arithmetic audit runs first: a comparison or unary operator whose
    // operand is an operation an instance rejected has no operand type there,
    // so it adds no dependent report.
    let operation_types = OperationTypeCache::default();
    let rejected_arithmetic = check_opaque_arithmetic(program, sema, mono, &operation_types, diagnostics);
    check_opaque_comparisons(program, sema, mono, &rejected_arithmetic, &operation_types, diagnostics);
    check_opaque_unaries(program, sema, mono, &rejected_arithmetic, &operation_types, diagnostics);
    check_opaque_conditions(program, sema, mono, &rejected_arithmetic, &operation_types, diagnostics);
    check_intrinsic_messages(
        program, sema, mono, &rejected_arithmetic, &operation_types, intrinsic_message_narrowing, diagnostics,
    );
    // A `switch` an instance rejects leaves its labels unjudged there, as the
    // concrete `switch` does, so the label conversions see those labels as
    // rejected values.
    let mut rejected_values = rejected_arithmetic;
    rejected_values.extend(check_opaque_switches(program, sema, mono, &rejected_values, diagnostics));
    check_len_operand_requirements(program, mono, diagnostics);
    check_template_placeholder_requirements(program, mono, diagnostics);
    check_deferred_conversions(program, sema, mono, &rejected_values, diagnostics);
    check_out_slot_requirements(program, mono, diagnostics);
    check_storable_slot_requirements(program, sema, mono, diagnostics);
    check_whole_out_slot_store_requirements(program, sema, mono, diagnostics);
    check_self_assign_requirements(program, sema, mono, diagnostics);
    check_opaque_store_requirements(program, sema, mono, diagnostics);
    check_capture_move_requirements(program, sema, mono, diagnostics);
}

/// Reports `E10401` when a recorded capture move instantiates with an owning
/// capture type.
///
/// A lambda body that returns, consumes, or stores a capture is accepted
/// while the capture's type is still a parameter, because the declaration
/// cannot tell whether the move aliases an owner. The audit substitutes each
/// recorded instance's type arguments into the capture type: a duplicable or
/// unknown substitution stays a copy and is legal, while an owning one
/// reports the same diagnostic the concrete spelling emits. One duty reports
/// once — the first owning instance — so the body site is not repeated.
fn check_capture_move_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported: BTreeSet<(String, String, u32)> = BTreeSet::new();
    for requirement in &sema.capture_moves {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        let mut bindings: Vec<BTreeMap<String, Ty>> = Vec::new();
        for instance in mono.instances() {
            if instance.function == requirement.function {
                bindings.push(crate::types::instance_bindings(&params, &instance.args));
            }
        }
        // A non-generic function such as the entry point has no
        // monomorphization instance; its concrete captures still owe the
        // rule, so judge one empty binding.
        if bindings.is_empty() {
            bindings.push(BTreeMap::new());
        }
        for bound in bindings {
            // A record from a store: only a nullable owning slot consumes the
            // value there. A duplicable destination copies the value in (a
            // view widening is the case) and a non-nullable one keeps the
            // pre-existing lend-store report, so neither is judged here.
            if let Some(dest) = &requirement.dest {
                let destination = crate::types::substitute(dest, &bound);
                if destination.is_unknown() || sema.table.duplicable(&destination) {
                    continue;
                }
                // A borrowed capture is only moved out of the caller's
                // storage at a nullable owning slot (the out-slot class); a
                // non-nullable destination keeps its frozen lend-store
                // report, exactly as the concrete spelling does.
                if requirement.borrow && !destination.nullable {
                    continue;
                }
            }
            let substituted = crate::types::substitute(&requirement.ty, &bound);
            // The move is judged at the place it consumes: a duplicable
            // projection copies out, so a field read stays accepted while a
            // whole capture or an owning projection is the unsound move.
            let moved =
                crate::types::project_place_path(&substituted, &requirement.path, &sema.table);
            if moved.is_unknown() || sema.table.duplicable(&moved) {
                continue;
            }
            let key = (
                requirement.function.clone(),
                requirement.capture.clone(),
                requirement.span.start,
            );
            if !reported.insert(key) {
                break;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10401",
                    format!("cannot move captured '{}' in a lambda", requirement.capture),
                    requirement.span,
                )
                .with_help("copy the value at capture time"),
            );
            break;
        }
    }
}

/// Reports `E10200` when an out-slot duty's instance makes the slot nullable
/// and the recorded argument is not an exact-typed place.
///
/// The generic body accepted the call because its slot type was still a
/// parameter; the audit substitutes each recorded instance's type arguments,
/// then applies the same exact-place rule the concrete call paths use. One duty
/// reports once, at its first invalid instance.
fn check_out_slot_requirements(
    program: &ProgramInfo,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported: BTreeSet<(String, u32, u32)> = BTreeSet::new();
    for requirement in mono.out_slot_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let slot = substitute_instance(&requirement.slot, &params, &instance.args);
            if !slot.nullable {
                continue;
            }
            let argument = substitute_instance(&requirement.argument, &params, &instance.args);
            if requirement.place && argument == slot {
                continue;
            }
            let key = (
                requirement.function.clone(),
                requirement.span.start,
                requirement.span.end,
            );
            if !reported.insert(key) {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10200",
                    format!(
                        "cannot convert '{}' to '{}' implicitly",
                        argument.display(),
                        slot.display()
                    ),
                    requirement.span,
                )
                .with_help("pass a place of the exact slot type; the callee writes through it"),
            );
        }
    }
}

/// Reports `E10034` when a recorded lend move instantiates with an owning type.
///
/// A generic body that moves a lend into an owned position is accepted while
/// the type is a parameter, because the checker cannot yet tell whether the
/// move is real. The audit substitutes each recorded instance's type arguments
/// into the moved type: a duplicable substitution stays a copy, while an
/// owning one reports the same diagnostic the concrete spelling emits. A
/// nullable substitution is exempt only where the move's destination is a
/// slot that may be the `borrow T?` out-slot carve-out; every other
/// destination keeps the strict judgment. One duty reports once — the first
/// owning instance — so the body site is not repeated.
fn check_not_lend_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported_stores = BTreeSet::new();
    // One report per body site: a conditional return may owe the duty from
    // several arms, but the concrete twin reports the site once.
    let mut reported_sites: BTreeSet<(String, u32, u32)> = BTreeSet::new();
    for requirement in mono.not_lend_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let substituted = substitute_instance(&requirement.ty, &params, &instance.args);
            // The duty names the root parameter; apply the projection after
            // the substitution so the selected member's duplicability is the
            // one judged. A raw-pointer element selects the pointee, which
            // `project_place_path` does not model; the other steps reuse its
            // field/element resolution.
            let path: Vec<crate::types::PlacePathStep> = requirement
                .projections
                .iter()
                .map(|projection| match projection {
                    crate::ir::Projection::Field(name) => {
                        crate::types::PlacePathStep::Field(name.clone())
                    }
                    crate::ir::Projection::Element(_)
                    | crate::ir::Projection::ElementTemp(_) => {
                        crate::types::PlacePathStep::Element
                    }
                })
                .collect();
            let judged = projected_type(sema, &substituted, &path);
            // A view's `.ptr`/`.len` ABI member is a value read, not a move of
            // the lend: the pointer and the length are copies. The element of
            // a view is not exempt — an owning element (a `String[]` element)
            // is the concrete lend move.
            if is_view_intrinsic_projection(sema, &substituted, &path) {
                continue;
            }
            // The instance decides whether the selected member owns. A
            // duplicable member copies; an owning member is the lend move the
            // concrete twin rejects.
            if sema.table.duplicable(&judged) {
                continue;
            }
            // A maybe-target store whose destination is a view copies the
            // lend, so the concrete twin's rejection does not apply there.
            if let Some(destination) = &requirement.destination {
                let substituted_destination =
                    substitute_instance(destination, &params, &instance.args);
                if sema.table.duplicable(&substituted_destination) {
                    continue;
                }
            }
            // A nullable substitution is the `borrow T?` out-slot carve-out,
            // so a move stays legal where the concrete spelling is — but only
            // for a writable lend moved into a slot that may be that out-slot.
            // Both conditions are needed: a read-only source may never be
            // emptied, and a move into an owned position would leave the
            // source and the destination aliasing one allocation.
            if judged.nullable && requirement.writable_source && requirement.stores_into_slot {
                continue;
            }
            if requirement.stores_into_slot
                && !reported_stores.insert((
                    requirement.function.clone(),
                    requirement.span.start,
                ))
            {
                continue;
            }
            if (requirement.return_site || requirement.raw_store_site)
                && !reported_sites.insert((
                    requirement.function.clone(),
                    requirement.span.start,
                    requirement.span.end,
                ))
            {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10034",
                    format!(
                        "cannot release or store borrowed parameter '{}'",
                        requirement.parameter
                    ),
                    requirement.span,
                )
                .with_help(
                    super::LEND_STORE_HELP,
                ),
            );
            break;
        }
    }
}

/// Reports `E10034` when a recorded lend-slot store instantiates with an
/// owning type.
///
/// A generic body that stores a whole value into a lend parameter is accepted
/// while the slot type is still a parameter, because the checker cannot yet
/// tell whether the store would release caller storage. The audit substitutes
/// each recorded instance's type arguments into the slot type: a nullable
/// substitution is an out-parameter slot and a duplicable or view-typed one
/// stores no owned storage, so those stay legal, while an owning substitution
/// reports the same diagnostic the concrete spelling emits. One duty reports
/// once — the first owning instance — so the store site is not repeated.
fn check_storable_slot_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for requirement in mono.storable_slot_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let substituted = substitute_instance(&requirement.ty, &params, &instance.args);
            if substituted.nullable
                || substituted.is_unknown()
                || is_view(&substituted)
                || sema.table.duplicable(&substituted)
            {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10034",
                    format!(
                        "cannot release or store borrowed parameter '{}'",
                        requirement.parameter
                    ),
                    requirement.span,
                )
                .with_help(
                    super::LEND_STORE_HELP,
                ),
            );
            break;
        }
    }
}

/// Reports `E10034` when a whole generic out-slot store instantiates with a
/// nullable destination and a foreign lend source.
///
/// The destination type is still a parameter at the declaration, so the body
/// cannot tell that the instance makes it a nullable `borrow T?` slot. The
/// audit substitutes the slot type: a nullable instance reports the same
/// `E10034` as the concrete spelling. A `take`, static, own-value, or
/// non-nullable substitution keeps the ordinary rule; an owned non-nullable
/// source at a nullable slot stays with the lend-move duty; a capturing
/// source whose instance owns stays with the capture-move rule `E10401`.
fn check_whole_out_slot_store_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for requirement in mono.whole_out_slot_store_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let slot = substitute_instance(&requirement.slot_ty, &params, &instance.args);
            let source = substitute_instance(&requirement.source_ty, &params, &instance.args);
            if !slot.nullable {
                // A non-nullable view slot keeps the stored view in the
                // caller's slot. A foreign lend, a frame-local view, or a
                // taken view therefore escapes exactly as the concrete
                // spelling reports.
                // A raw pointer is duplicable and not a view slot; only a
                // view-like destination keeps the source's lifetime.
                if !is_view_like(&slot) {
                    continue;
                }
                if requirement.source_is_local {
                    // A local view is frame-tied, and so is an owning local
                    // that widens into the view slot: both leave the caller's
                    // slot reading this frame's storage.
                    if is_whole_slot_view(&source) || !sema.table.duplicable(&source) {
                        let subject = if requirement.source.is_empty() {
                            "a statement temporary".to_string()
                        } else {
                            format!("'{}'", requirement.source)
                        };
                        diagnostics.push(
                            Diagnostic::error(
                                "E10030",
                                format!("borrow of {subject} does not live long enough"),
                                requirement.span,
                            )
                            .with_help("finish the use before the owner's scope ends"),
                        );
                    }
                    continue;
                }
                if requirement.source_is_take {
                    if is_view(&source) || !sema.table.duplicable(&source) {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10030",
                                format!(
                                    "borrow of '{}' does not live long enough",
                                    requirement.source
                                ),
                                requirement.span,
                            )
                            .with_help("finish the use before the owner's scope ends"),
                        );
                    }
                    continue;
                }
                if requirement.source_is_capture && !is_view(&source) {
                    continue;
                }
                if is_whole_slot_view(&source) || requirement.writable_source {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10033",
                            format!(
                                "borrow of '{}' escapes its scope",
                                requirement.destination
                            ),
                            requirement.span,
                        )
                        .with_help("derive the view from a parameter or take ownership"),
                    );
                    break;
                }
                continue;
            }
            if requirement.source_is_copy && !is_whole_slot_view(&source) {
                // The owned copy is already the lend-move report at its
                // declaration; only a view copy owns the store report.
                continue;
            }
            if requirement.source_is_local {
                if is_whole_slot_view(&source) {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10030",
                            format!(
                                "borrow of {} does not live long enough",
                                requirement.source
                            ),
                            requirement.span,
                        )
                        .with_help("finish the use before the owner's scope ends"),
                    );
                }
                continue;
            }
            if requirement.source_is_take {
                if is_view(&source) {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10030",
                            format!(
                                "borrow of '{}' does not live long enough",
                                requirement.source
                            ),
                            requirement.span,
                        )
                        .with_help("finish the use before the owner's scope ends"),
                    );
                }
                continue;
            }
            if requirement.source_is_capture && !is_view(&source) {
                continue;
            }
            if is_whole_slot_view(&source) {
                // A view source is duplicable, so the lend-move duty leaves it
                // alone; the whole-slot rule owns the report.
            } else if !(source.nullable && requirement.writable_source) {
                // An owned non-nullable source, or a read-only nullable one,
                // is already a reported lend move.
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10034",
                    format!(
                        "cannot release or store borrowed parameter '{}'",
                        requirement.source
                    ),
                    requirement.span,
                )
                .with_help(super::LEND_STORE_HELP),
            );
            break;
        }
    }
}

/// Reports the whole-binding self-assign judgment at each recorded instance.
///
/// A generic body that assigns a lend root to itself is accepted while the
/// root's type is still a parameter, because the concrete rule depends on the
/// substitution. The audit substitutes each recorded instance's type arguments
/// and reproduces the concrete spelling's judgment: a nullable substitution
/// reports `E10020` — checked before the kind skips, so a nullable view, raw,
/// or cstring substitution reports exactly as its concrete `borrow T?`
/// spelling does — an owning non-nullable substitution reports `E10034`, and a
/// duplicable, view, or unknown substitution stays accepted. One duty reports
/// once — the first offending instance in instantiation order — so the body
/// site is not repeated.
fn check_self_assign_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for requirement in mono.self_assign_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let substituted = substitute_instance(&requirement.ty, &params, &instance.args);
            if substituted.is_unknown() {
                continue;
            }
            if substituted.nullable {
                diagnostics.push(
                    Diagnostic::error(
                        "E10020",
                        format!("'{}' was moved and cannot be used", requirement.parameter),
                        requirement.span,
                    )
                    .with_help("re-initialize the binding or use a view"),
                );
                break;
            }
            if sema.table.duplicable(&substituted) || is_view(&substituted) {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10034",
                    format!(
                        "cannot release or store borrowed parameter '{}'",
                        requirement.parameter
                    ),
                    requirement.span,
                )
                .with_help(
                    super::LEND_STORE_HELP,
                ),
            );
            break;
        }
    }
}

/// Reports the instance judgment for a store into a type-parameter member.
///
/// The declaration saw only `T`, so it could not tell whether the member holds
/// a view or an owner. Each instance substitutes the root and projects the
/// stored path: an incompatible pair reports the concrete implicit-conversion
/// error at the store, and a view member that receives a frame-dying backing
/// reports the escape at the return when the carrier is returned. A
/// caller-backed or static view stays accepted. One duty reports once — the
/// first offending instance — so the body site is not repeated.
fn check_opaque_store_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported_conversion = BTreeSet::new();
    let mut reported_escape = BTreeSet::new();
    let mut reported_use: BTreeSet<(String, u32, &'static str)> = BTreeSet::new();
    for requirement in mono.opaque_store_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let base = crate::types::substitute(&requirement.ty, &bindings);
            let value = crate::types::substitute(&requirement.value, &bindings);
            if base.is_unknown()
                || crate::types::contains_param(&base)
                || (value.is_unknown() && !crate::types::is_null_shaped(&value))
                || crate::types::contains_param(&value)
            {
                continue;
            }
            let path: Vec<crate::types::PlacePathStep> = requirement
                .path
                .iter()
                .map(|projection| match projection {
                    crate::ir::Projection::Field(name) => {
                        crate::types::PlacePathStep::Field(name.clone())
                    }
                    crate::ir::Projection::Element(_)
                    | crate::ir::Projection::ElementTemp(_) => {
                        crate::types::PlacePathStep::Element
                    }
                })
                .collect();
            let destination =
                crate::types::project_place_path(&base, &path, &sema.table);
            if destination.is_unknown() || crate::types::contains_param(&destination) {
                continue;
            }
            if crate::types::is_null_shaped(&requirement.value) {
                if !destination.nullable {
                    if reported_use.insert((
                        requirement.function.clone(),
                        requirement.store_span.start,
                        "E10012",
                    )) {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10012",
                                "'null' is not allowed here",
                                requirement.store_span,
                            )
                            .with_help("declare the type `T?` or avoid the empty state"),
                        );
                    }
                    break;
                }
                continue;
            }
            if !crate::types::implicit_conversion(&value, &destination) {
                let site = (
                    requirement.function.clone(),
                    requirement.store_span.start,
                    requirement.store_span.end,
                );
                if reported_conversion.insert(site) {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10200",
                            format!(
                                "cannot convert '{}' to '{}' implicitly",
                                value.display(),
                                destination.display()
                            ),
                            requirement.store_span,
                        )
                        .with_help("use an explicit cast `T(expr)`"),
                    );
                }
                break;
            }
            if is_view_like(&destination) && !requirement.superseded {
                // A caller-retained container field or element cannot keep a
                // view of a different lend parameter: the lend is call-scoped,
                // so the store is the field escape even though the caller's
                // frame outlives the callee. A duplicable root is copied at the
                // call, so the store only fills the callee's copy and stays
                // accepted. A whole `borrow T?` out-slot assignment is the
                // ownership-slot exemption, not a container field store.
                if requirement.caller_slot
                    && !requirement.whole_out_slot
                    && !sema.table.copies_whole_value(&base)
                {
                    let foreign_param = requirement
                        .parameter_backed_sources
                        .iter()
                        .any(|source| source != &requirement.root)
                        || (requirement.source_param
                            && requirement.source_ir.as_deref()
                                != Some(requirement.root.as_str()))
                        || requirement.source_arms.iter().any(|source| {
                            source.param && source.ir != requirement.root
                        });
                    if foreign_param {
                        if reported_use.insert((
                            requirement.function.clone(),
                            requirement.store_span.start,
                            "E10033",
                        )) {
                            diagnostics.push(
                                Diagnostic::error(
                                    "E10033",
                                    format!(
                                        "borrow of '{}' escapes its scope",
                                        requirement.root_name
                                    ),
                                    requirement.store_span,
                                )
                                .with_help(
                                    "derive the view from a parameter or take ownership",
                                ),
                            );
                        }
                        break;
                    }
                }
                let subject = requirement.frame_owner.as_deref();
                if requirement.caller_slot {
                    if let Some(subject) = subject {
                        if reported_use.insert((
                            requirement.function.clone(),
                            requirement.store_span.start,
                            "E10030",
                        )) {
                            diagnostics.push(opaque_escape(subject, requirement.store_span));
                        }
                        break;
                    }
                }
                if let (Some(subject), Some(span)) = (subject, requirement.return_span) {
                    let site = (
                        requirement.function.clone(),
                        span.start,
                        span.end,
                    );
                    if reported_escape.insert(site) {
                        diagnostics.push(opaque_escape(subject, span));
                    }
                    break;
                }
                if let Some((span, subject)) = requirement.late_uses.first() {
                    if reported_use.insert((
                        requirement.function.clone(),
                        span.start,
                        "E10030",
                    )) {
                        diagnostics.push(opaque_escape(subject, *span));
                    }
                    break;
                }
                // A fresh owned arm has no frame-scoped owner. At a view
                // instance the stored view would read a statement temporary,
                // so the store reports the escape even when the carrier is
                // never read again.
                if requirement.fresh_arm {
                    if reported_use.insert((
                        requirement.function.clone(),
                        requirement.store_span.start,
                        "E10030",
                    )) {
                        diagnostics.push(opaque_escape(
                            "a statement temporary",
                            requirement.store_span,
                        ));
                    }
                    break;
                }
                if let Some((span, subject)) = requirement.invalidations.first() {
                    if reported_use.insert((
                        requirement.function.clone(),
                        span.start,
                        "E10031",
                    )) {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10031",
                                format!(
                                    "cannot modify '{}' while it is shared-borrowed",
                                    subject.trim_matches('\'')
                                ),
                                *span,
                            )
                            .with_help("end the shared borrow first"),
                        );
                    }
                    break;
                }
                if let Some((span, subject)) = requirement.moved_owner.first() {
                    if reported_use.insert((
                        requirement.function.clone(),
                        span.start,
                        "E10022",
                    )) {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10022",
                                format!(
                                    "cannot move '{}' while it is borrowed",
                                    subject.trim_matches('\'')
                                ),
                                *span,
                            )
                            .with_help("end the borrow first"),
                        );
                    }
                    break;
                }
                continue;
            }
            if is_view_like(&destination) {
                // A replaced view keeps only its owned-source judgment.
                continue;
            }
            if requirement.maybe_view_only {
                // The declaration kept the ordinary maybe-owning path for a
                // type-parameter value; an owning instance already gets that
                // concrete move judgment there.
                continue;
            }
            // An owning destination keeps the concrete move judgment: a
            // non-take parameter cannot be moved, and a later read of a moved
            // local is the moved-value error.
            if requirement.source_param {
                diagnostics.push(
                    Diagnostic::error(
                        "E10034",
                        format!(
                            "cannot release or store borrowed parameter '{}'",
                            requirement
                                .source_name
                                .as_deref()
                                .unwrap_or("the source")
                        ),
                        requirement.store_span,
                    )
                    .with_help(
                        super::LEND_STORE_HELP,
                    ),
                );
                break;
            }
            // A conditional's arms are separate sources. An owning
            // destination keeps the concrete arm judgment: every non-take
            // lend arm reports E10034, and a deeper projected arm reports
            // E10026. A view destination returned before this point, so all
            // its arms stay widened copies.
            let mut arm_reported = false;
            for source in &requirement.source_arms {
                if source.param {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10034",
                            format!(
                                "cannot release or store borrowed parameter '{}'",
                                source.name
                            ),
                            requirement.store_span,
                        )
                        .with_help(
                            super::LEND_STORE_HELP,
                        ),
                    );
                    arm_reported = true;
                }
            }
            for source in &requirement.source_arms {
                if source.param {
                    continue;
                }
                let top_level = source.path.len() == 1
                    && matches!(
                        source.path.first(),
                        Some(crate::ir::Projection::Field(_))
                    );
                if !source.path.is_empty() && !top_level {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10026",
                            "partial moves are limited to top-level fields in v1",
                            requirement.store_span,
                        )
                        .with_help("move the whole value instead"),
                    );
                    arm_reported = true;
                }
            }
            // A later read of an arm is the concrete moved-value or
            // partial-move report. The read path tells a use of the moved
            // field (E10020) from a whole-value use of a partially moved
            // struct (E10025).
            for source in &requirement.source_arms {
                let Some((span, read_path)) = source.later_uses.first() else {
                    continue;
                };
                let top_level = source.path.len() == 1
                    && matches!(
                        source.path.first(),
                        Some(crate::ir::Projection::Field(_))
                    );
                // A whole-value read (an empty projection) of a struct
                // whose top-level field moved is E10025. A read of the moved
                // field itself is E10020; a read of another field does not
                // reach this duty.
                let partial_whole = top_level && read_path.is_empty();
                let field = match source.path.first() {
                    Some(crate::ir::Projection::Field(field)) if top_level => Some(field),
                    _ => None,
                };
                let display = match field {
                    Some(field) => format!("{}.{}", source.name, field),
                    None => source.name.clone(),
                };
                let (code, message) = if partial_whole {
                    (
                        "E10025",
                        format!(
                            "'{display}' is partially moved and cannot be used as a whole"
                        ),
                    )
                } else {
                    (
                        "E10020",
                        format!("'{display}' was moved and cannot be used"),
                    )
                };
                if reported_use.insert((
                    requirement.function.clone(),
                    span.start,
                    code,
                )) {
                    let help = if partial_whole {
                        "use the remaining fields or re-initialize the struct"
                    } else if field.is_some() {
                        "re-initialize the field or use a view"
                    } else {
                        "re-initialize the binding or use a view"
                    };
                    diagnostics.push(
                        Diagnostic::error(code, message, *span).with_help(help),
                    );
                }
                arm_reported = true;
                break;
            }
            if arm_reported {
                break;
            }
            let top_level_field = requirement.source_path.len() == 1
                && matches!(
                    requirement.source_path.first(),
                    Some(crate::ir::Projection::Field(_))
                );
            if !requirement.source_path.is_empty() && !top_level_field {
                diagnostics.push(
                    Diagnostic::error(
                        "E10026",
                        "partial moves are limited to top-level fields in v1",
                        requirement.store_span,
                    )
                    .with_help("move the whole value instead"),
                );
                break;
            }
            if let Some(span) = requirement.later_uses.first() {
                if !reported_use.insert((
                    requirement.function.clone(),
                    span.start,
                    "E10020",
                )) {
                    break;
                }
                let name = requirement
                    .source_name
                    .as_deref()
                    .unwrap_or("the source");
                diagnostics.push(
                    Diagnostic::error(
                        "E10020",
                        format!("'{name}' was moved and cannot be used"),
                        *span,
                    )
                    .with_help("re-initialize the binding or use a view"),
                );
                break;
            }
        }
    }
}

/// The escape report for one stored view whose backing dies with the frame.
fn opaque_escape(subject: &str, span: Span) -> Diagnostic {
    Diagnostic::error(
        "E10030",
        format!("borrow of {subject} does not live long enough"),
        span,
    )
    .with_help("finish the use before the owner's scope ends")
}

/// Reports the duplicability duty when an instance substitutes an owning type.
///
/// A generic body that stores a maybe-owning value and then uses the source
/// again is accepted only when the instance's type argument is duplicable. The
/// audit substitutes each recorded argument into the binding's declared type
/// and reports at the conflicting use for the first owning instantiation: the
/// moved-value code (`E10020`) for a whole-binding move, and the partial-move
/// code (`E10025`) when only a member path moved and the use names the whole
/// binding, matching the concrete spelling's two judgments.
/// True when a projection selects a view's intrinsic `.ptr`/`.len` member.
///
/// A view's ABI pointer and length are plain values: reading them copies the
/// value and moves no storage. The check peels a raw base first and resolves
/// each field through the concrete table; an unresolved intermediate step is
/// not a proof, so the caller keeps the ordinary ownership judgment. An
/// element of a view is not an intrinsic member.
fn is_view_intrinsic_projection(
    sema: &SemaOutput,
    root: &Ty,
    path: &[crate::types::PlacePathStep],
) -> bool {
    let mut selected = root.clone();
    for step in path {
        while let TyKind::Raw(inner) = &selected.kind {
            selected = (**inner).clone();
        }
        if let crate::types::PlacePathStep::Field(field) = step {
            if field == "ptr" || field == "len" {
                if is_view(&selected) {
                    return true;
                }
                if field == "len" && matches!(selected.kind, TyKind::Array { .. }) {
                    return true;
                }
            }
        }
        let next = crate::types::project_place_path(
            &selected,
            std::slice::from_ref(step),
            &sema.table,
        );
        if next.is_unknown() {
            return false;
        }
        selected = next;
    }
    false
}

/// True when a projection selects a view member that the opaque lowering
/// cannot emit through a type parameter.
///
/// A `.ptr`/`.len` member or an element of a view is not lowered through an
/// opaque type; the conservative duty rejects the store instead of emitting
/// invalid C.
fn is_view_member_projection(
    sema: &SemaOutput,
    root: &Ty,
    path: &[crate::types::PlacePathStep],
) -> bool {
    let mut selected = root.clone();
    for step in path {
        while let TyKind::Raw(inner) = &selected.kind {
            selected = (**inner).clone();
        }
        match step {
            crate::types::PlacePathStep::Field(field)
                if field == "ptr" || field == "len" =>
            {
                // Only a view's intrinsic member is unlowerable; a user field
                // named `len` or `ptr` on an ordinary value is copied. A
                // structural `.len` on an array is a duplicable count.
                if is_view(&selected) {
                    return true;
                }
                // A structural `.len` through an opaque type parameter is not
                // folded by the emitter (the projected base type is unknown),
                // so the conservative duty rejects it. A user field named
                // `len` on an ordinary value is a copy.
                if field == "len" && matches!(selected.kind, TyKind::Array { .. }) {
                    return true;
                }
            }
            crate::types::PlacePathStep::Element => {
                if is_view(&selected) {
                    return true;
                }
                // An unresolved or still-generic base stays conservative.
                if selected.is_unknown() || crate::types::contains_param(&selected) {
                    return true;
                }
            }
            _ => {}
        }
        let next = crate::types::project_place_path(
            &selected,
            std::slice::from_ref(step),
            &sema.table,
        );
        if next.is_unknown() {
            return true;
        }
        selected = next;
    }
    false
}

/// The type a moved or selected projection reaches.
///
/// A view's intrinsic `.ptr`/`.len` member is a value read and its element is
/// the concrete element type: an owning element (`String[]` selects a String)
/// is the concrete lend move, while a byte or scalar copies. An unresolved
/// projection falls back to the owning root, as the concrete spelling would.
fn projected_type(
    sema: &SemaOutput,
    root: &Ty,
    path: &[crate::types::PlacePathStep],
) -> Ty {
    let mut selected = root.clone();
    for step in path {
        // A raw pointer's element is its pointee, and a string view's element
        // is one byte: both are element selections, not field projections.
        if matches!(step, crate::types::PlacePathStep::Element) {
            if let TyKind::Raw(inner) = &selected.kind {
                selected = (**inner).clone();
                continue;
            }
            if matches!(
                selected.kind,
                TyKind::Str | TyKind::CString | TyKind::StaticStr
            ) {
                selected = Ty::scalar(crate::ast::ScalarType::U8);
                continue;
            }
        }
        while let TyKind::Raw(inner) = &selected.kind {
            selected = (**inner).clone();
        }
        // A structural `.len` on an array is a duplicable count.
        if matches!(
            step,
            crate::types::PlacePathStep::Field(field) if field == "len"
        ) && matches!(selected.kind, TyKind::Array { .. })
        {
            selected = Ty::usize_ty();
            continue;
        }
        let next = crate::types::project_place_path(
            &selected,
            std::slice::from_ref(step),
            &sema.table,
        );
        if next.is_unknown() {
            return root.clone();
        }
        selected = next;
    }
    selected
}

fn check_duplicable_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported: BTreeSet<(String, String, u32, u32)> = BTreeSet::new();
    for requirement in mono.duplicable_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        // The record carries the declared type, so a base-overridden binding
        // without a local entry is still judged.
        let declared = &requirement.ty;
        // A concrete source moved into a maybe-owning destination has no
        // parameter in its own type, but the destination carries one; the
        // duty still needs the per-instance judgment.
        if !mentions_type_param(declared)
            && requirement
                .destinations
                .iter()
                .all(|destination| !mentions_type_param(destination))
        {
            continue;
        }
        let params = type_param_names(&decl.type_params);
        let binding_name = requirement
            .binding
            .split('#')
            .next()
            .unwrap_or(&requirement.binding);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let bound = crate::types::instance_bindings(&params, &instance.args);
            let substituted = crate::types::substitute(declared, &bound);
            // The store moves the source only when the destination can own at
            // this instance. A view destination copies, so a later use of the
            // source stays accepted even when the source type itself owns.
            let destination_owns = requirement.destinations.iter().any(|destination| {
                let substituted_destination = crate::types::substitute(destination, &bound);
                !sema.table.duplicable(&substituted_destination)
            });
            if !requirement.strict_destination
                && !requirement.destinations.is_empty()
                && !destination_owns
            {
                continue;
            }
            // The judgment follows every conflicting moved path. An empty
            // path is a whole-binding move and judges the whole substituted
            // type; a projected path judges the moved member.
            let owns = requirement.paths.iter().any(|path| {
                is_view_member_projection(sema, &substituted, path)
                    || !sema.table.duplicable(&projected_type(sema, &substituted, path))
            });
            if !owns {
                continue;
            }
            if !reported.insert((
                requirement.function.clone(),
                requirement.binding.clone(),
                requirement.span.start,
                requirement.span.end,
            )) {
                continue;
            }
            if requirement.partial {
                diagnostics.push(
                    Diagnostic::error(
                        "E10025",
                        format!("'{binding_name}' is partially moved and cannot be used as a whole"),
                        requirement.span,
                    )
                    .with_help("use the remaining fields or re-initialize the struct"),
                );
            } else {
                diagnostics.push(
                    Diagnostic::error(
                        "E10020",
                        format!("'{binding_name}' was moved and cannot be used"),
                        requirement.span,
                    )
                    .with_help("re-initialize the binding or use a view"),
                );
            }
            // One duty per function and binding: the first owning instance
            // reports it.
            break;
        }
    }
}

/// Reports `E10026` when a recorded borrowed-element move owns at its instance.
///
/// A `for (borrow e in xs)` element alias never owns its element, so a
/// value-consuming move through it is the v1 element-move limit in the
/// concrete spelling. The body records the duty while the moved place's type
/// is still a parameter or unresolved; the audit substitutes each recorded
/// instance's type arguments and projects the recorded path: a duplicable or
/// view-typed substitution copies and stays accepted, while an owning one
/// reports the same limit the concrete spelling reports. One duty reports
/// once — the first owning instance.
fn check_element_move_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for requirement in mono.element_move_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let bound = crate::types::instance_bindings(&params, &instance.args);
            let base = crate::types::substitute(&requirement.ty, &bound);
            // A view's `.ptr`/`.len` ABI member is a value copy: the selected
            // pointer or length is duplicable even though the owning root is
            // not. The take partial-move limit does not apply to that read.
            if is_view_intrinsic_projection(sema, &base, &requirement.path) {
                continue;
            }
            let moved = projected_type(sema, &base, &requirement.path);
            if moved.is_unknown()
                || crate::types::contains_param(&moved)
                || sema.table.duplicable(&moved)
            {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10026",
                    "partial moves are limited to top-level fields in v1",
                    requirement.span,
                )
                .with_help("move the whole value instead"),
            );
            break;
        }
    }
}

/// Reports the frozen view-return rule when a type-parameter candidate set
/// resolves to something other than exactly the returned parameter.
///
/// The declaration cannot count a `borrow T` as a view-like lend until the
/// instance supplies T. This audit substitutes every candidate's declared
/// type, counts the view-like lends, and requires the returned view to derive
/// from the sole one. An owning aggregate argument therefore reports the same
/// `E10036` its concrete twin reports, while a fixed array or slice argument
/// keeps the accepted return. A mixed derivation names no single candidate.
/// One duty reports once — its first offending instance.
fn check_view_return_candidates(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for requirement in mono.view_return_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            // A type-parameter return is a view only at the instances whose
            // argument substitutes to an elided view. Every other instance
            // needs no lend candidate.
            let return_ty = crate::types::substitute(&requirement.return_ty, &bindings);
            if !crate::borrow::is_elided_view(&return_ty) {
                continue;
            }
            if let Some(owner) = &requirement.local_owner {
                diagnostics.push(
                    Diagnostic::error(
                        "E10035",
                        format!("cannot return a view of local '{owner}'"),
                        requirement.span,
                    )
                    .with_help("return an owned value or a view of a parameter"),
                );
                break;
            }
            if requirement.fresh_return {
                diagnostics.push(
                    Diagnostic::error(
                        "E10036",
                        "view return does not derive from exactly one parameter",
                        requirement.span,
                    )
                    .with_help("make exactly one parameter a view or handle lend"),
                );
                break;
            }
            // A return that reads static storage needs no lend candidate: the
            // substituted root and member path prove the `static str` (or an
            // array of static views) exactly as the concrete return does.
            let all_static = !requirement.returns.is_empty()
                && requirement.returns.iter().all(|(parameter, path)| {
                    let Some((_, declared)) = requirement
                        .candidates
                        .iter()
                        .find(|(name, _)| name == parameter)
                    else {
                        return false;
                    };
                    let substituted = crate::types::substitute(declared, &bindings);
                    let selected = crate::types::project_place_path(
                        &substituted,
                        path,
                        &sema.table,
                    );
                    static_view_ty(&selected)
                });
            if all_static {
                continue;
            }
            let lend: Vec<&str> = requirement
                .candidates
                .iter()
                .filter(|(_, ty)| {
                    crate::borrow::is_lend_candidate(&crate::types::substitute(ty, &bindings))
                })
                .map(|(name, _)| name.as_str())
                .collect();
            let accepted = requirement.returned.as_deref().is_some_and(|returned| {
                lend.len() == 1 && lend[0] == returned
            });
            if accepted {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10036",
                    "view return does not derive from exactly one parameter",
                    requirement.span,
                )
                .with_help("make exactly one parameter a view or handle lend"),
            );
            break;
        }
    }
}

/// True when a projected return selects static storage.
///
/// A `static str` names module-lifetime bytes; a fixed array of static views
/// repeats that storage, exactly as the direct-return static scan treats it.
/// Every other shape needs an elision candidate.
fn static_view_ty(ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::StaticStr => true,
        TyKind::Array { element, .. } => static_view_ty(element),
        _ => false,
    }
}

/// Reports a substituted view field for every recorded struct instance.
///
/// For each instance, every field whose declared type mentions a type parameter
/// is substituted with the instance arguments and tested with the same
/// predicate as the declaration-site guard: a `str` or a slice is rejected.
/// Nullability does not change the predicate, so a substituted `str?` is
/// rejected too.
///
/// The field type is the one the type table resolved with its constant
/// extents folded, which is the type the emitter declares, so a `const`
/// extent (`T[K]`) is a fixed array and not a view. A declaration the table
/// does not keep (a duplicate name) is resolved on its own.
fn check_view_fields(
    loaded: &Loaded,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let declarations = struct_declarations(loaded);
    for instance in mono.struct_instances() {
        let Some(decl) = declarations.get(instance.name.as_str()) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        let kept = sema.table.keeps_struct_declared_at(&decl.name, decl.name_span);
        for field in &decl.fields {
            let declared = kept
                .then(|| sema.table.struct_field(&decl.name, &field.name))
                .flatten()
                .unwrap_or_else(|| resolve_ty(&field.ty, &params, &sema.table));
            if !mentions_type_param(&declared) {
                continue;
            }
            let substituted = substitute_instance(&declared, &params, &instance.args);
            if matches!(substituted.kind, TyKind::Str) || substituted.is_slice() {
                diagnostics.push(
                    Diagnostic::error(
                        "E10205",
                        format!("view-typed field '{}' is not allowed", field.name),
                        field.name_span,
                    )
                    .with_help("store an owner, or `static str` for literals"),
                );
            }
        }
    }
}

/// Reports `E11202` once per site when a literal or a written type in a
/// generic function is too large at an instance.
///
/// Each instance substitutes the recorded type and measures it by the rule
/// the concrete literal and the written type follow: it reports only a type
/// too large on its own. A written type is judged part by part, innermost
/// first, as `check_written_size` judges a concrete one, and reports the
/// first part built in the body (`W2<T>` inside `G<W2<T>>`) that is too
/// large on its own; a part that is a bare type parameter is the caller's
/// argument, reported where the caller wrote or built it. A literal judges
/// only the value it builds. One site reports once, at its first offending
/// instance, naming the instance type, as the other per-instance reports do;
/// the report sits on the whole written type, also when it names a part of
/// it (`W2<...>` inside `G<W2<T>>`).
fn check_opaque_sizes(program: &ProgramInfo, sema: &SemaOutput, mono: &Monomorphization, diagnostics: &mut Diagnostics) {
    let mut reported = BTreeSet::new();
    for site in &sema.opaque_sizes {
        let Some(Callee::User(decl)) = program.callee(&site.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != site.function {
                continue;
            }
            let found = if site.written {
                first_too_large_part(&sema.table, &site.ty, &params, &instance.args)
            } else if site.ty.is_param() {
                None
            } else {
                let ty = substitute_instance(&site.ty, &params, &instance.args);
                crate::sema::too_large_on_its_own(&sema.table, &ty).map(|size| (ty, size))
            };
            let Some((ty, size)) = found else {
                continue;
            };
            if reported.insert(site_key(&site.function, site.span)) {
                diagnostics.push(
                    Diagnostic::error(
                        "E11202",
                        format!(
                            "type '{}' is too large for profile '{}' ({size} bytes)",
                            ty.display(),
                            site.profile
                        ),
                        site.span,
                    )
                    .with_help("split the data or allocate it at run time"),
                );
            }
            break;
        }
    }
}

/// The innermost part of a written type, substituted at one instance, that
/// is too large on its own, with its size.
///
/// The parts are the element of an array, the arguments of a generic
/// instance, a pointee, a box element, and a function's parameter and return
/// types; a pointer, a box, and a function are never too large themselves. A
/// bare type parameter is the caller's argument and is not judged here.
fn first_too_large_part(table: &crate::types::TypeTable, declared: &Ty, params: &[String], args: &[Ty]) -> Option<(Ty, usize)> {
    let parts: Vec<&Ty> = match &declared.kind {
        TyKind::Param(_) => return None,
        TyKind::Array { element, .. } | TyKind::Raw(element) | TyKind::Box(element) => vec![element],
        TyKind::Struct(_, arguments) => arguments.iter().collect(),
        TyKind::Func(signature) => signature
            .params
            .iter()
            .map(|param| &param.ty)
            .chain(std::iter::once(&*signature.returns))
            .collect(),
        _ => Vec::new(),
    };
    if let Some(found) = parts.into_iter().find_map(|part| first_too_large_part(table, part, params, args)) {
        return Some(found);
    }
    let ty = substitute_instance(declared, params, args);
    crate::sema::too_large_on_its_own(table, &ty).map(|size| (ty, size))
}

/// Reports a substituted non-duplicable fill for every recorded function
/// instance.
///
/// The fill lives in the generic body, so each instance's lowered body is
/// walked. A declaration that is not a user function, or an instance with no
/// lowered body, is skipped to keep the walk total.
fn check_fill_instances(
    program: &ProgramInfo,
    functions: &[Function],
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for instance in mono.instances() {
        let Some(Callee::User(decl)) = program.callee(&instance.function) else {
            continue;
        };
        // A lifted lambda can share the declaration's IR name; only the
        // declared body carries the fill under audit.
        let Some(function) = functions
            .iter()
            .find(|function| function.lambda_site.is_none() && function.name == decl.name)
        else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        check_function_fills(function, &params, &instance.args, sema, diagnostics);
    }
}

/// Walks one lowered function body looking for fill literals to judge.
///
/// The statement and terminator shapes mirror the instance collector's walk, so
/// every value position that can hold an array literal is reached: assignments,
/// stores, call arguments, discards, return values, branch conditions, and
/// switch scrutinees and labels. Each value carries the enclosing instruction
/// span so the diagnostic points at the fill's statement.
fn check_function_fills(
    function: &Function,
    params: &[String],
    args: &[Ty],
    sema: &SemaOutput,
    diagnostics: &mut Diagnostics,
) {
    for block in &function.blocks {
        for instr in &block.statements {
            match &instr.statement {
                Statement::Assign { value, .. } | Statement::Adopt { value, .. } => {
                    check_value_fills(value, params, args, sema, instr.span, diagnostics);
                }
                Statement::StorePointer { pointer, value } => {
                    check_value_fills(pointer, params, args, sema, instr.span, diagnostics);
                    check_value_fills(value, params, args, sema, instr.span, diagnostics);
                }
                Statement::Call { args: call_args, .. } => {
                    for arg in call_args {
                        check_value_fills(arg, params, args, sema, instr.span, diagnostics);
                    }
                }
                Statement::Discard { value } => {
                    check_value_fills(value, params, args, sema, instr.span, diagnostics);
                }
                _ => {}
            }
        }
        match &block.terminator {
            Terminator::Branch { condition, .. } => {
                check_value_fills(
                    condition,
                    params,
                    args,
                    sema,
                    block.terminator_span,
                    diagnostics,
                );
            }
            Terminator::Switch { value, arms, .. } => {
                check_value_fills(value, params, args, sema, block.terminator_span, diagnostics);
                for (label, _) in arms {
                    check_value_fills(
                        label,
                        params,
                        args,
                        sema,
                        block.terminator_span,
                        diagnostics,
                    );
                }
            }
            Terminator::Return {
                value: Some(value), ..
            } => {
                check_value_fills(value, params, args, sema, block.terminator_span, diagnostics);
            }
            _ => {}
        }
    }
}

/// Walks one value, judging every array literal with a fill and recursing into
/// the values nested inside it.
///
/// The recursion follows the same shapes the instance collector walks, so a
/// fill nested in a call argument, a struct field, or a conditional is reached.
fn check_value_fills(
    value: &Value,
    params: &[String],
    args: &[Ty],
    sema: &SemaOutput,
    span: Span,
    diagnostics: &mut Diagnostics,
) {
    if let ValueKind::ArrayLit {
        fill: Some(_), ..
    } = &value.kind
    {
        check_fill_type(&value.ty, params, args, sema, span, diagnostics);
    }
    match &value.kind {
        ValueKind::DiscardThen { effects, value } => {
            check_value_fills(effects, params, args, sema, span, diagnostics);
            check_value_fills(value, params, args, sema, span, diagnostics);
        }
        ValueKind::Call {
            receiver, args: call_args, ..
        } => {
            if let Some(receiver) = receiver {
                check_value_fills(receiver, params, args, sema, span, diagnostics);
            }
            for arg in call_args {
                check_value_fills(arg, params, args, sema, span, diagnostics);
            }
        }
        ValueKind::Member { base, .. } => {
            check_value_fills(base, params, args, sema, span, diagnostics);
        }
        ValueKind::Index { base, index } => {
            check_value_fills(base, params, args, sema, span, diagnostics);
            check_value_fills(index, params, args, sema, span, diagnostics);
        }
        ValueKind::Unary { operand, .. } => {
            check_value_fills(operand, params, args, sema, span, diagnostics);
        }
        ValueKind::Binary { left, right, .. } => {
            check_value_fills(left, params, args, sema, span, diagnostics);
            check_value_fills(right, params, args, sema, span, diagnostics);
        }
        ValueKind::Cast { value, .. } => {
            check_value_fills(value, params, args, sema, span, diagnostics);
        }
        ValueKind::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            check_value_fills(condition, params, args, sema, span, diagnostics);
            check_value_fills(then_value, params, args, sema, span, diagnostics);
            check_value_fills(else_value, params, args, sema, span, diagnostics);
        }
        ValueKind::StructLit { fields, .. } => {
            for (_, field) in fields {
                check_value_fills(field, params, args, sema, span, diagnostics);
            }
        }
        ValueKind::ArrayLit { elements, fill } => {
            for element in elements {
                check_value_fills(element, params, args, sema, span, diagnostics);
            }
            if let Some(fill) = fill {
                check_value_fills(fill, params, args, sema, span, diagnostics);
            }
        }
        ValueKind::TemplateBuild(pieces) => {
            for piece in pieces {
                if let crate::ir::TemplatePart::Placeholder { value: inner, .. } = piece {
                    check_value_fills(inner, params, args, sema, span, diagnostics);
                }
            }
        }
        ValueKind::Intrinsic { args: call_args, .. } => {
            for arg in call_args {
                check_value_fills(arg, params, args, sema, span, diagnostics);
            }
        }
        ValueKind::Len { value: inner, .. } | ValueKind::Text { value: inner, .. } => {
            check_value_fills(inner, params, args, sema, span, diagnostics);
        }
        ValueKind::RawView { pointer, length, .. } => {
            check_value_fills(pointer, params, args, sema, span, diagnostics);
            check_value_fills(length, params, args, sema, span, diagnostics);
        }
        ValueKind::SliceView { source, lo, hi, .. } => {
            check_value_fills(source, params, args, sema, span, diagnostics);
            check_value_fills(lo, params, args, sema, span, diagnostics);
            check_value_fills(hi, params, args, sema, span, diagnostics);
        }
        ValueKind::IsNaN(inner) => {
            check_value_fills(inner, params, args, sema, span, diagnostics);
        }
        ValueKind::Materialize { value, .. } => {
            check_value_fills(value, params, args, sema, span, diagnostics);
        }
        ValueKind::Closure { captures, .. } => {
            for capture in captures {
                check_value_fills(capture, params, args, sema, span, diagnostics);
            }
        }
        ValueKind::ClosureCall { callable, args: call_args } => {
            check_value_fills(callable, params, args, sema, span, diagnostics);
            for arg in call_args {
                check_value_fills(arg, params, args, sema, span, diagnostics);
            }
        }
        ValueKind::SizeOf(_)
        | ValueKind::OffsetOf { .. }
        | ValueKind::Place(_)
        | ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Char(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::Str(_)
        | ValueKind::Path(_)
        | ValueKind::Aggregate
        | ValueKind::Temp(_) => {}
    }
}

/// Judges one array literal's type against the fill rule.
///
/// The literal is skipped unless its type mentions a type parameter: a concrete
/// fill is the declaration-site guard's case, which already stopped the program
/// before this audit runs. The type is substituted with the instance arguments,
/// and the base element of the resulting array is checked for duplicability.
/// An unresolved element is skipped rather than judged.
fn check_fill_type(
    ty: &Ty,
    params: &[String],
    args: &[Ty],
    sema: &SemaOutput,
    span: Span,
    diagnostics: &mut Diagnostics,
) {
    if !mentions_type_param(ty) {
        return;
    }
    let substituted = substitute_instance(ty, params, args);
    let TyKind::Array { element, .. } = &substituted.kind else {
        return;
    };
    let base = element.as_ref();
    if base.is_unknown() || base.is_param() {
        return;
    }
    if !sema.table.duplicable(base) {
        diagnostics.push(
            Diagnostic::error("E10215", "array fill requires a fixed extent", span).with_help(
                "a fill cannot repeat a move-only element; construct each element",
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Parser;
    use crate::profile::Profile;
    use crate::span::SourceMap;

    /// Runs the front end on one source and returns its error diagnostics as
    /// `(code, message)` pairs.
    fn errors(source: &str) -> Vec<(String, String)> {
        let mut sources = SourceMap::new();
        let mut sink = Diagnostics::new(false, None);
        let id = sources.add_file("test.clo".to_owned(), source.to_owned());
        let program = Parser::new(&sources, id, &mut sink).parse_program();
        let loaded = crate::load::load(vec![(id, program)], &mut sink);
        let sema = crate::sema::check(&loaded, Profile::Host, &mut sink);
        if !sink.failed() {
            let _ = crate::own::check(&loaded, &sema, &mut sink);
        }
        sink.items()
            .iter()
            .filter(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
            .map(|diagnostic| (diagnostic.code.to_owned(), diagnostic.message.clone()))
            .collect()
    }

    /// The messages of the errors with one code, in report order.
    fn errors_of(source: &str, code: &str) -> Vec<String> {
        errors(source)
            .into_iter()
            .filter(|(candidate, _)| candidate == code)
            .map(|(_, message)| message)
            .collect()
    }

    /// A concrete fill in a generic body is the declaration-site guard's case and
    /// is skipped by the audit, while the parameterized fill in the same body is
    /// judged once.
    #[test]
    fn the_parameter_mention_gate_skips_concrete_fills() {
        let source = r#"module test;
import { String, stringOf } from std.text;
func f<T>(a: T): T[2] {
    let concrete: i32[2] = [; 0];
    return [; a];
}
func demo(): void {
    let s: String = stringOf("x");
    let xs: String[2] = f<String>(s);
}
func main(): i32 { return 0; }
"#;
        assert_eq!(errors_of(source, "E10215").len(), 1);
    }

    /// A nested generic struct named by a literal is recorded, so the inner
    /// field is judged once with the outer instance's argument.
    #[test]
    fn a_declaration_named_nested_instance_reports_the_inner_field() {
        let source = r#"module test;
struct Wrap<T> {
    v: T;
}
struct Outer<T> {
    w: Wrap<T>;
}
func demo(): void {
    let o: Outer<str> = Outer<str> { w: Wrap<str> { v: "hi" } };
}
func main(): i32 { return 0; }
"#;
        let messages = errors_of(source, "E10205");
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("'v'"), "unexpected message: {}", messages[0]);
    }

    /// A multi-extent fill judges the base element, so a move-only substitution
    /// is rejected once.
    #[test]
    fn a_multi_extent_fill_uses_the_base_element() {
        let source = r#"module test;
import { String, stringOf } from std.text;
func g<T>(a: T): T[2][2] {
    return [; a];
}
func demo(): void {
    let s: String = stringOf("x");
    let m: String[2][2] = g<String>(s);
}
func main(): i32 { return 0; }
"#;
        assert_eq!(errors_of(source, "E10215").len(), 1);
    }

    /// The duplicable substitution is accepted: it is the ordinary fill form.
    #[test]
    fn a_duplicable_fill_is_accepted() {
        let source = r#"module test;
func fillIt<T>(a: T): T[2] {
    return [; a];
}
func demo(): void {
    let ns: i32[2] = fillIt<i32>(7);
}
func main(): i32 { return 0; }
"#;
        assert!(errors(source).is_empty(), "unexpected diagnostics: {:?}", errors(source));
    }

    /// A fill that is a local binding's value is reached through the statement
    /// walk, not only through a return.
    #[test]
    fn a_fill_in_a_local_statement_is_audited() {
        let source = r#"module test;
import { String, stringOf } from std.text;
func f<T>(a: T): i32 {
    let xs: T[2] = [; a];
    return 0;
}
func demo(): void {
    let s: String = stringOf("x");
    let n: i32 = f<String>(s);
}
func main(): i32 { return 0; }
"#;
        assert_eq!(errors_of(source, "E10215").len(), 1);
    }

    /// A later use after a maybe-owning move reports once for the owning
    /// instance.
    #[test]
    fn a_later_use_reports_the_duplicability_duty_once() {
        let source = r#"module test;
import { String, stringOf } from std.text;
func sink(borrow v: String): i32 { return i32(len(v)); }
func reuse<T>(take a: T): i32 {
    let b: T = a;
    sink(borrow a);
    return 0;
}
func demo(): void {
    let s: String = stringOf("x");
    let n: i32 = reuse<String>(s);
}
func main(): i32 { return 0; }
"#;
        let messages = errors_of(source, "E10020");
        assert_eq!(messages.len(), 1, "unexpected messages: {messages:?}");
        assert!(messages[0].contains("'a'"), "unexpected message: {}", messages[0]);
    }

    /// The same body instantiated with a duplicable type stays accepted.
    #[test]
    fn a_duplicable_instance_keeps_the_later_use_accepted() {
        let source = r#"module test;
func sink(borrow v: i32): i32 { return v; }
func reuse<T>(take a: T): i32 {
    let b: T = a;
    sink(borrow a);
    return sink(borrow b);
}
func demo(): void {
    let n: i32 = reuse<i32>(3);
}
func main(): i32 { return 0; }
"#;
        assert!(
            errors_of(source, "E10020").is_empty(),
            "a duplicable instance must stay accepted"
        );
    }

    /// A `borrow` parameter never becomes maybe-owning, so its ownsership is
    /// left to the caller.
    #[test]
    fn a_borrow_parameter_is_never_maybe_owning() {
        let source = r#"module test;
import { String, stringOf } from std.text;
func peek<T>(borrow a: T): i32 { return 1; }
func demo(): i32 {
    let s: String = stringOf("x");
    return peek<String>(s) + i32(len(s));
}
func main(): i32 { return 0; }
"#;
        assert!(
            errors_of(source, "E10020").is_empty(),
            "a borrow parameter must keep the caller's value usable"
        );
    }

    /// A fill that is a return value is reached through the terminator walk.
    #[test]
    fn a_fill_in_a_return_terminator_is_audited() {
        let source = r#"module test;
import { String, stringOf } from std.text;
func f<T>(a: T): T[2] {
    return [; a];
}
func demo(): void {
    let s: String = stringOf("x");
    let xs: String[2] = f<String>(s);
}
func main(): i32 { return 0; }
"#;
        assert_eq!(errors_of(source, "E10215").len(), 1);
    }

    /// Runs the semantic stage on one source and returns its output.
    fn sema_of(source: &str) -> SemaOutput {
        let mut sources = SourceMap::new();
        let mut sink = Diagnostics::new(false, None);
        let id = sources.add_file("test.clo".to_owned(), source.to_owned());
        let program = Parser::new(&sources, id, &mut sink).parse_program();
        let loaded = crate::load::load(vec![(id, program)], &mut sink);
        crate::sema::check(&loaded, Profile::Host, &mut sink)
    }

    /// The recorded member paths of every opaque read in `body`, a generic
    /// function over `c: U` next to `struct W<T> { v: T; }`.
    fn projection_paths(body: &str) -> Vec<Vec<String>> {
        let source = format!(
            "module test;\nstruct W<T> {{ v: T; }}\n{body}\nfunc main(): i32 {{ return 0; }}\n"
        );
        sema_of(&source)
            .opaque_projections
            .iter()
            .map(|projection| projection.path.clone())
            .collect()
    }

    /// A dotted chain, its parenthesized spelling, and a single member each
    /// record one opaque read that carries the whole member path.
    #[test]
    fn an_opaque_read_records_its_whole_member_path() {
        let path = |members: &[&str]| members.iter().map(|member| (*member).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            projection_paths("func g<U>(c: U): i32 { return c.v.v; }"),
            [path(&["v", "v"])]
        );
        assert_eq!(
            projection_paths("func g<U>(c: U): i32 { return (c.v).v; }"),
            [path(&["v", "v"])]
        );
        assert_eq!(
            projection_paths("func g<U>(c: U): i32 { return c.v; }"),
            [path(&["v"])]
        );
    }

    /// The path resolves step by step on the substituted base: a present path
    /// types the read, a missing member names the step's type, a raw step
    /// needs `unsafe`, and a base that still names a parameter is left alone.
    #[test]
    fn a_member_path_resolves_one_step_at_a_time() {
        let sema = sema_of(
            "module test;\nstruct W<T> { v: T; }\nstruct R { v: raw W<i32>; }\nfunc main(): i32 { return 0; }\n",
        );
        let step = |in_unsafe: bool| crate::sema::ProjectionStep::Member {
            name: "v".to_owned(),
            in_unsafe,
        };
        let path = vec![step(false), step(false)];
        let wrapped = vec![step(true), step(true)];
        let w = |inner: Ty| Ty::struct_with("W", vec![inner]);

        match resolve_projection_path(&sema, &w(w(Ty::i32_ty())), &path, true) {
            ProjectionPath::Resolved { owner, member } => {
                assert_eq!(owner, w(Ty::i32_ty()));
                assert_eq!(member, Ty::i32_ty());
            }
            _ => panic!("a two-level W resolves `v.v`"),
        }
        match resolve_projection_path(&sema, &w(Ty::i32_ty()), &path, true) {
            ProjectionPath::Missing { member, owner } => {
                assert_eq!(member, "v");
                assert_eq!(owner, Ty::i32_ty());
            }
            _ => panic!("`v.v` on W<i32> stops at the i32"),
        }
        let r = Ty::struct_("R");
        assert!(matches!(
            resolve_projection_path(&sema, &r, &path, true),
            ProjectionPath::NeedsUnsafe(crate::ffi::UnsafeOp::Deref)
        ));
        assert!(matches!(
            resolve_projection_path(&sema, &r, &wrapped, true),
            ProjectionPath::Resolved { .. }
        ));
        assert!(matches!(
            resolve_projection_path(&sema, &r, &path, false),
            ProjectionPath::Resolved { .. }
        ));
        let param = Ty {
            kind: TyKind::Param("U".to_owned()),
            nullable: false,
        };
        assert!(matches!(
            resolve_projection_path(&sema, &param, &path, true),
            ProjectionPath::Unresolved
        ));
    }

    /// Every comparison operator over an opaque operand is recorded with its
    /// operator, and an integer literal operand is marked as one, on either
    /// side.
    #[test]
    fn comparisons_record_every_operator_and_their_literal_operands() {
        use crate::ast::BinaryOp;
        let sema = sema_of(
            "module test;\nfunc f<T>(x: T, y: T): bool { return x == 1 && x < y && 1 >= x; }\nfunc main(): i32 { return 0; }\n",
        );
        let recorded: Vec<(BinaryOp, bool, bool)> = sema
            .opaque_comparisons
            .iter()
            .map(|comparison| (comparison.op, comparison.left.literal, comparison.right.literal))
            .collect();
        assert_eq!(
            recorded,
            [(BinaryOp::Eq, false, true), (BinaryOp::Lt, false, false), (BinaryOp::Ge, true, false)]
        );
    }

    /// `-` and `~` record a type-parameter operand and a member read on an
    /// opaque base; a concrete operand and `!` record nothing.
    #[test]
    fn unary_records_cover_parameter_and_member_operands_only() {
        use crate::ast::UnaryOp;
        let sema = sema_of(
            "module test;\nstruct W<T> { v: T; }\nfunc f<T, U>(x: T, c: U, b: bool, n: i32): i32 {\n    let a = -x;\n    let d = ~c.v;\n    let e = -n;\n    let g = !b;\n    return 0;\n}\nfunc main(): i32 { return 0; }\n",
        );
        let recorded: Vec<(UnaryOp, bool)> = sema
            .opaque_unaries
            .iter()
            .map(|unary| (unary.op, unary.operand.member.is_some()))
            .collect();
        assert_eq!(recorded, [(UnaryOp::Neg, false), (UnaryOp::BitNot, true)]);
    }

    /// The shared rules mirror the concrete operator table: equality needs a
    /// comparable operand, ordering a number, `-` a number and `~` an
    /// integer, the left operand reports first, and an unresolved operand is
    /// taken.
    #[test]
    fn the_shared_comparison_and_unary_rules_mirror_the_concrete_table() {
        use crate::ast::{BinaryOp, ScalarType, UnaryOp};
        let s = Ty::struct_("S");
        let boolean = Ty::boolean();
        let float = Ty::scalar(ScalarType::F64);
        let unsigned = Ty::scalar(ScalarType::U32);
        let int = Ty::i32_ty();
        let rejected = crate::sema::rejected_comparison_operand;
        assert_eq!(rejected(BinaryOp::Eq, &s, &int), Some(true));
        assert_eq!(rejected(BinaryOp::Ne, &int, &s), Some(false));
        assert_eq!(rejected(BinaryOp::Eq, &boolean, &int), None);
        assert_eq!(rejected(BinaryOp::Lt, &boolean, &int), Some(true));
        assert_eq!(rejected(BinaryOp::Ge, &float, &int), None);
        assert_eq!(rejected(BinaryOp::Le, &Ty::unknown(), &s), Some(false));
        assert!(crate::sema::ordering_pair_rejected(&unsigned, &int));
        assert!(!crate::sema::ordering_pair_rejected(&int, &int));
        assert!(!crate::sema::ordering_pair_rejected(&boolean, &int));
        assert!(crate::sema::rejected_unary_operand(UnaryOp::Neg, &s));
        assert!(!crate::sema::rejected_unary_operand(UnaryOp::Neg, &float));
        assert!(crate::sema::rejected_unary_operand(UnaryOp::BitNot, &float));
        assert!(!crate::sema::rejected_unary_operand(UnaryOp::BitNot, &unsigned));
        assert!(!crate::sema::rejected_unary_operand(UnaryOp::BitNot, &Ty::unknown()));
    }

    /// An ordering whose instance pairs numbers that do not unify reports the
    /// concrete conversion at the left operand, once.
    #[test]
    fn an_ordering_pair_that_does_not_unify_reports_the_conversion() {
        // A literal beside a parameter gives the operation that parameter's
        // type, so an operation value is judged too.
        for operand in ["x", "(x + 1)"] {
            let source = format!(
                "module test;\nfunc lt<T, U>(x: T, y: U): bool {{ return {operand} < y; }}\nfunc main(): i32 {{\n    let a: u32 = 1;\n    let b: i32 = 2;\n    let r = lt(a, b);\n    return 0;\n}}\n"
            );
            assert_eq!(
                errors(&source),
                [("E10200".to_owned(), "cannot convert 'u32' to 'i32' implicitly".to_owned())],
                "{operand}"
            );
        }
    }

    /// An operator rejected for its operands has no type, so a comparison or a
    /// negation over it adds no report of its own, while the comparison's
    /// other operand is still judged, as in the concrete checker; a rejected
    /// shift is no exception.
    #[test]
    fn a_rejected_operation_suppresses_only_the_reports_that_depend_on_its_type() {
        let at_s = |body: &str| {
            errors(&format!(
                "module test;\nstruct S {{ v: i32; }}\nfunc f<T>(x: T): bool {{ {body} }}\nfunc main(): i32 {{\n    let r = f(S {{ v: 1 }});\n    return 0;\n}}\n"
            ))
        };
        let plus = ("E10222".to_owned(), "operator '+' is not defined for 'S'".to_owned());
        let shift = ("E10222".to_owned(), "operator '<<' is not defined for 'S'".to_owned());
        assert_eq!(at_s("return (x + 1) < 1;"), [plus.clone()]);
        assert_eq!(
            at_s("return -(x + 1) == x;"),
            [plus, ("E10222".to_owned(), "operator '==' is not defined for 'S'".to_owned())]
        );
        assert_eq!(at_s("let n = -(x << 1); return true;"), [shift]);
    }

    /// The shared unification rule mirrors the concrete one: `+ - * /` unify
    /// numbers, `% & | ^` integers, only a same-kind widening unifies, and a
    /// shift or a pointer offset never unifies anything.
    #[test]
    fn the_shared_numeric_pair_rule_mirrors_the_concrete_unification() {
        use crate::ast::{BinaryOp, ScalarType};
        let unsigned = Ty::scalar(ScalarType::U32);
        let float = Ty::scalar(ScalarType::F64);
        let narrow = Ty::scalar(ScalarType::U8);
        let wide = Ty::scalar(ScalarType::U16);
        let int = Ty::i32_ty();
        let rejected = crate::sema::numeric_pair_rejected;
        assert!(rejected(BinaryOp::Add, &unsigned, &int));
        assert!(rejected(BinaryOp::Mul, &float, &int));
        assert!(rejected(BinaryOp::Rem, &unsigned, &int));
        assert!(rejected(BinaryOp::Add, &narrow, &int));
        assert!(!rejected(BinaryOp::Add, &narrow, &wide));
        assert!(!rejected(BinaryOp::Rem, &float, &int));
        assert!(!rejected(BinaryOp::Shl, &unsigned, &int));
        let pointer = Ty {
            kind: TyKind::Raw(Box::new(int.clone())),
            nullable: false,
        };
        assert!(!rejected(BinaryOp::Add, &pointer, &int));
    }

    /// An operation whose operands do not unify reports once at its left
    /// operand and keeps a type, so its value's conversion adds nothing and a
    /// literal compared with it is still judged; a `+` or a shift rejected for
    /// a `bool` operand has no type, so the literal keeps its own `i32`: its
    /// `bool` pairing is dropped and only its fit there is judged.
    #[test]
    fn a_rejected_operation_marks_its_value_typed_or_untyped() {
        let program = |decl: &str, call: &str| {
            format!("module test;\n{decl}\nfunc main(): i32 {{\n    let r = {call};\n    return 0;\n}}\n")
        };
        let mixed = program("func add<T, U>(x: T, y: U): T { return x + y; }", "add(1.5, 2)");
        assert_eq!(
            errors(&mixed),
            [("E10200".to_owned(), "cannot convert 'f64' to 'i32' implicitly".to_owned())]
        );
        let untyped = program("func f<T>(x: T): bool { return (x + 1) == 2; }", "f(true)");
        assert_eq!(errors_of(&untyped, "E10200"), Vec::<String>::new());
        let wide = program("func f<T>(x: T): bool { return (x + 1) == 3000000000; }", "f(true)");
        assert_eq!(errors_of(&wide, "E10200"), Vec::<String>::new());
        assert_eq!(errors_of(&wide, "E10202"), ["literal does not fit 'i32'".to_owned()]);
        let shift = program("func f<T>(x: T, n: i32): bool { return (x << n) == 1; }", "f(true, 1)");
        assert_eq!(errors_of(&shift, "E10200"), Vec::<String>::new());
    }

    /// An operation records whether it sits inside `unsafe` (a lambda body
    /// inherits its enclosing block's) and whether it is a compound
    /// assignment.
    #[test]
    fn an_opaque_operation_records_its_unsafe_context_and_compound_form() {
        let sema = sema_of(
            "module test;\nfunc f<T>(x: T, n: i32): T {\n    let a = x + 1;\n    unsafe { let b = x + 2; }\n    unsafe { let g = [] (y: T) => y + 3; }\n    let z = x;\n    z += n;\n    return z;\n}\nfunc main(): i32 { return 0; }\n",
        );
        let fields: Vec<(bool, bool)> = sema.opaque_arithmetic.iter().map(|operation| (operation.in_unsafe, operation.compound)).collect();
        assert_eq!(fields, [(false, false), (true, false), (true, false), (false, true)]);
    }

    /// A compound store is judged only where the operation itself is
    /// accepted: a rejected operator reports alone, and the store of a
    /// result that converts adds nothing.
    #[test]
    fn a_compound_store_is_judged_only_after_an_accepted_operation() {
        let program = |call: &str| {
            format!("module test;\nfunc g<T>(x: T, n: i32): T {{ let z = x; z += n; return z; }}\nfunc main(): i32 {{\n    let r = {call};\n    return 0;\n}}\n")
        };
        assert_eq!(errors(&program("g(true, 1)")), [("E10222".to_owned(), "operator '+' is not defined for 'bool'".to_owned())]);
        assert_eq!(errors(&program("g(5, 1)")), Vec::<(String, String)>::new());
        assert_eq!(
            errors(&program("g(i8(5), 1)")),
            [("E10200".to_owned(), "cannot convert 'i32' to 'i8' implicitly".to_owned())]
        );
    }

    /// A compound store is not judged at an instance whose operation is
    /// built from an operation that instance already rejected: the inner
    /// report stands alone.
    #[test]
    fn a_compound_store_beside_a_rejected_operand_adds_no_report() {
        let source = "module test;\nfunc g<A, B, C>(z0: A, y: B, w: C): A {\n    let z = z0;\n    z += (y + w);\n    return z;\n}\nfunc main(): i32 {\n    let a: u8 = 1;\n    let b: i16 = 2;\n    let c: u16 = 3;\n    let r = g(a, b, c);\n    return 0;\n}\n";
        assert_eq!(errors(source), [("E10200".to_owned(), "cannot convert 'i16' to 'u16' implicitly".to_owned())]);
    }

    /// A generic function records each array or struct literal and each
    /// written type (a parameter, a literal's type argument, a local's type)
    /// that names a type parameter, and nothing whose type is already
    /// concrete.
    #[test]
    fn a_generic_size_site_is_recorded_for_parameter_literals_and_written_types() {
        let sema = sema_of(
            "module test;\nstruct W2<T> { x: T; y: T; }\nfunc f<T>(x: T): i32 {\n    let a = W2<T> {};\n    let b: W2<T>;\n    let c = [x, x];\n    let d = [1, 2];\n    let e: i32 = 3;\n    return e;\n}\nfunc main(): i32 { return 0; }\n",
        );
        let sites: Vec<(String, bool)> = sema.opaque_sizes.iter().map(|site| (site.ty.display(), site.written)).collect();
        let expected = [("T", true), ("T", true), ("W2<T>", false), ("W2<T>", true), ("T[2]", false)];
        assert_eq!(sites, expected.map(|(ty, written)| (ty.to_owned(), written)));
        assert!(sema.opaque_sizes.iter().all(|site| site.function == "f" && site.profile == "host"));
    }

    /// A site made too large only by a too-large type argument is left to
    /// that argument's own report; one made too large on its own reports
    /// once however many instances reach it.
    #[test]
    fn a_too_large_generic_site_reports_once_and_not_for_a_too_large_argument() {
        let program = |calls: &str| {
            format!(
                "module test;\nstruct W2<T> {{ x: T; y: T; }}\nfunc make<T>(): i32 {{ let w = W2<T> {{}}; return 0; }}\nfunc main(): i32 {{\n{calls}    return 0;\n}}\n"
            )
        };
        let pair = "type 'W2<u8[1073741824]>' is too large for profile 'host' (2147483648 bytes)".to_owned();
        assert_eq!(
            errors_of(&program("    let r = make<u8[1073741824]>();\n    let s = make<u8[1073741824]>();\n"), "E11202"),
            [pair]
        );
        let argument = errors_of(&program("    let r = make<u8[2][1073741824]>();\n"), "E11202");
        assert_eq!(argument, ["type 'u8[2][1073741824]' is too large for profile 'host' (2147483648 bytes)".to_owned()]);
    }

    /// A literal beside another operand records that operand as its sibling;
    /// a compound assignment's literal stands beside a place and records none.
    #[test]
    fn a_literal_records_its_sibling_operand_only_beside_an_operation() {
        let sema = sema_of(
            "module test;\nfunc f<T>(x: T): T {\n    let y = x;\n    y += 1;\n    return (x + 2) * 3;\n}\nfunc main(): i32 { return 0; }\n",
        );
        let siblings: Vec<bool> = sema
            .opaque_conversions
            .iter()
            .filter(|conversion| conversion.operand.is_some())
            .map(|conversion| conversion.sibling.is_some())
            .collect();
        assert_eq!(siblings, [false, true, true]);
    }

    /// A read through an inferred local initialized from an opaque member
    /// read records the initializer's read as its origin, in the dotted and
    /// the postfix spelling; a local declared with a type, or shadowed by
    /// one, records nothing.
    #[test]
    fn a_read_through_a_local_records_the_initializer_read_as_its_origin() {
        let sema = sema_of(
            "module test;\nstruct W<T> { v: T; }\nfunc g<U>(c: U): i32 {\n    let d = c.v;\n    let a = d.v;\n    let b = (d).v.v;\n    let e = W<i32> { v: 1 };\n    let f = e.v;\n    return 0;\n}\nfunc main(): i32 { return 0; }\n",
        );
        let shapes: Vec<(bool, Vec<String>)> = sema
            .opaque_projections
            .iter()
            .map(|projection| (projection.origin.is_some(), projection.path.clone()))
            .collect();
        let path = |members: &[&str]| members.iter().map(|member| (*member).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            shapes,
            [(false, path(&["v"])), (true, path(&["v"])), (true, path(&["v", "v"]))]
        );
        let origin = sema.opaque_projections[1].origin.as_ref().map(|(member, read)| (member.as_str(), *read));
        assert_eq!(origin, Some(("v", sema.opaque_projections[0].span)));
    }

    /// The base of a read through a local is the initializer read's type at
    /// the instance, a chain of locals resolves step by step, and a chain past
    /// the depth bound stays unresolved.
    #[test]
    fn a_read_through_a_local_resolves_from_its_initializer() {
        let source = |body: &str, call: &str| {
            format!("module test;\nstruct W<T> {{ v: T; }}\nfunc g<U>(c: U): i32 {{ {body} }}\nfunc main(): i32 {{\n    let r = g({call});\n    return 0;\n}}\n")
        };
        let missing = source("let d = c.v; let e = d.v; return e.v;", "W<W<i32>> { v: W<i32> { v: 7 } }");
        assert_eq!(errors_of(&missing, "E10212"), ["'v' is not a member of 'i32'".to_owned()]);
        let valid = source("let d = c.v; let e = d.v; return e.v;", "W<W<W<i32>>> { v: W<W<i32>> { v: W<i32> { v: 7 } } }");
        assert_eq!(errors_of(&valid, "E10212"), Vec::<String>::new());

        let sema = sema_of("module test;\nfunc main(): i32 { return 0; }\n");
        let span = Span::new(SourceMap::new().add_file("x.clo".to_owned(), String::new()), 0, 1);
        let unbounded = crate::sema::OpaqueProjection::new("g".to_owned(), Ty::unknown(), Some(("v".to_owned(), span)), "v", false, span);
        assert!(projection_base_at(&sema, &unbounded, &BTreeMap::new(), RAW_CAST_OPERAND_DEPTH_LIMIT).is_unknown());
    }

    /// A float member beside an integer literal that fits its default type
    /// reports the pair at the left operand, on either side; a literal that
    /// does not fit keeps its sole fit report, and an integer member takes the
    /// literal.
    #[test]
    fn a_float_member_beside_an_integer_literal_reports_the_pair() {
        let program = |body: &str, holder: &str| {
            format!("module test;\nstruct F {{ v: f64; }}\nstruct I {{ v: i32; }}\nfunc g<U>(c: U): bool {{ {body} }}\nfunc main(): i32 {{\n    let r = g({holder});\n    return 0;\n}}\n")
        };
        let mismatch = |from: &str, to: &str| ("E10200".to_owned(), format!("cannot convert '{from}' to '{to}' implicitly"));
        assert_eq!(errors(&program("return c.v + 4 > c.v;", "F { v: 2.5 }")), [mismatch("f64", "i32")]);
        assert_eq!(errors(&program("return 4 * c.v > c.v;", "F { v: 2.5 }")), [mismatch("i32", "f64")]);
        assert_eq!(
            errors(&program("return c.v + 4000000000 > c.v;", "F { v: 2.5 }")),
            [("E10202".to_owned(), "literal does not fit 'i32'".to_owned())]
        );
        assert_eq!(errors(&program("return c.v + 4 > c.v;", "I { v: 2 }")), []);
    }

    /// A path records each member access with its own `unsafe` scope and
    /// each index step: `(unsafe c.v).v` has the first access inside the
    /// wrapper and the second outside, and `c.v[1].w` an index between its
    /// members.
    #[test]
    fn a_path_records_its_steps_and_their_unsafe_scope() {
        use crate::sema::ProjectionStep;
        let sema = sema_of(
            "module test;\nfunc g<U>(c: U): i32 {\n    let a = (unsafe c.v).v;\n    let b = c.v[1].w;\n    return 0;\n}\nfunc main(): i32 { return 0; }\n",
        );
        let member = |name: &str, in_unsafe: bool| ProjectionStep::Member {
            name: name.to_owned(),
            in_unsafe,
        };
        let steps: Vec<Vec<ProjectionStep>> = sema.opaque_projections.iter().map(|projection| projection.steps.clone()).collect();
        let index_step = sema.opaque_projections[1].steps[1].clone();
        assert!(matches!(index_step, ProjectionStep::Index { in_unsafe: false, constant: Some(1), .. }));
        assert_eq!(
            steps,
            [
                vec![member("v", true), member("v", false)],
                vec![member("v", false), index_step, member("w", false)],
            ]
        );
    }

    /// The resolver reports a missing member before a raw step's gate, gates
    /// a raw step outside `unsafe` only when asked to, and an index step
    /// yields the element.
    #[test]
    fn a_path_resolves_index_steps_and_judges_members_before_the_gate() {
        use crate::sema::ProjectionStep;
        let sema = sema_of(
            "module test;\nstruct W<T> { v: T; }\nstruct R { v: raw W<i32>; }\nfunc main(): i32 { return 0; }\n",
        );
        let member = |name: &str, in_unsafe: bool| ProjectionStep::Member {
            name: name.to_owned(),
            in_unsafe,
        };
        let r = Ty::struct_("R");
        let missing = [member("v", true), member("w", false)];
        assert!(matches!(
            resolve_projection_path(&sema, &r, &missing, true),
            ProjectionPath::Missing { member, .. } if member == "w"
        ));
        let outside = [member("v", true), member("v", false)];
        assert!(matches!(resolve_projection_path(&sema, &r, &outside, true), ProjectionPath::NeedsUnsafe(_)));
        assert!(matches!(resolve_projection_path(&sema, &r, &outside, false), ProjectionPath::Resolved { .. }));
        let w = Ty::struct_with("W", vec![Ty::i32_ty()]);
        let row = Ty::array(w.clone(), vec![Some(2)]);
        let span = Span::new(SourceMap::new().add_file("x.clo".to_owned(), String::new()), 0, 1);
        let index = |constant: Option<i128>| ProjectionStep::Index {
            in_unsafe: false,
            constant,
            base: span,
            index: span,
        };
        let indexed = [index(Some(1)), member("v", false)];
        match resolve_projection_path(&sema, &row, &indexed, true) {
            ProjectionPath::Resolved { owner, member } => {
                assert_eq!(owner, w);
                assert_eq!(member, Ty::i32_ty());
            }
            _ => panic!("an index step yields the element"),
        }
        let past = [index(Some(5)), member("v", false)];
        assert!(matches!(
            resolve_projection_path(&sema, &row, &past, true),
            ProjectionPath::OutOfRange { value: 5, .. }
        ));
        assert!(matches!(resolve_projection_path(&sema, &row, &past, false), ProjectionPath::Resolved { .. }));
        assert!(matches!(
            resolve_projection_path(&sema, &w, &indexed, true),
            ProjectionPath::NotIndexable { .. }
        ));
        // A missing member after a gated step is reported instead of the gate.
        let later = [member("v", false), member("v", false), member("w", false)];
        assert!(matches!(
            resolve_projection_path(&sema, &r, &later, true),
            ProjectionPath::Missing { member, .. } if member == "w"
        ));
    }

    /// The dot-call lookup on a resolved receiver: a non-callable field wins
    /// over a free function of the same name, a callable field or any
    /// candidate abstains, and a name nothing offers reports `E10212`.
    #[test]
    fn a_dot_call_on_a_member_read_repeats_the_concrete_lookup() {
        let program = |decls: &str, body: &str| {
            format!("module test;\nstruct W<T> {{ v: T; }}\nstruct H {{ v: W<i32>; }}\n{decls}\nfunc g<U>(c: U): i32 {{ {body} }}\nfunc main(): i32 {{\n    let r = g(H {{ v: W<i32> {{ v: 1 }} }});\n    return 0;\n}}\n")
        };
        let field = program("func v(w: W<i32>): i32 { return w.v; }", "return c.v.v();");
        assert_eq!(errors(&field), [("E10309".to_owned(), "value of type 'i32' is not callable".to_owned())]);
        let missing = program("", "return (c.v).missing();");
        assert_eq!(errors(&missing), [("E10212".to_owned(), "'missing' is not a member of 'W<i32>'".to_owned())]);
        let candidate = program("func get(w: W<i32>): i32 { return w.v; }", "return c.v.get();");
        assert_eq!(errors_of(&candidate, "E10212"), Vec::<String>::new());
        let length = program("", "return i32(c.v.len());");
        assert_eq!(errors_of(&length, "E10212"), Vec::<String>::new());
    }

    /// Every condition position records an opaque operand once: `if`, the
    /// loops, `?:`, `assert`, both `&&` operands, and `!`; a `?:` written as
    /// the condition keeps its own duty and records nothing.
    #[test]
    fn every_condition_position_records_its_opaque_operand_once() {
        let sema = sema_of(
            "module test;\nstruct W<T> { v: T; }\nfunc f<T, U>(c: T, w: U, b: bool): i32 {\n    if (c) { return 1; }\n    while (w.v) { return 2; }\n    do { } while (c);\n    for (; c;) { return 3; }\n    assert(c, \"m\");\n    let x = c && !c;\n    let y = c ? 1 : 2;\n    if (b ? c : c) { return 4; }\n    return 0;\n}\nfunc main(): i32 { return 0; }\n",
        );
        let members: Vec<bool> = sema
            .opaque_conditions
            .iter()
            .map(|condition| condition.operand.member.is_some())
            .collect();
        assert_eq!(members, [false, true, false, false, false, false, false, false]);
    }

    /// A condition reports once per site at its first non-`bool` instance; a
    /// `bool` instance, a rejected sum, and a `?:` condition add nothing more.
    #[test]
    fn a_condition_reports_once_and_only_for_a_non_bool_instance() {
        let program = |decl: &str, calls: &str| {
            format!("module test;\nstruct S {{ v: i32; }}\n{decl}\nfunc main(): i32 {{\n{calls}\n    return 0;\n}}\n")
        };
        let twice = program(
            "func g<T>(c: T): bool { if (c) { return true; } return false; }",
            "    let a = g(1);\n    let b = g(2);\n    let t = g(true);",
        );
        assert_eq!(errors_of(&twice, "E10218"), ["condition must be 'bool'".to_owned()]);
        let rejected = program("func g<T>(x: T): bool { return !(x + 1); }", "    let a = g(S { v: 1 });");
        assert_eq!(
            errors(&rejected),
            [("E10222".to_owned(), "operator '+' is not defined for 'S'".to_owned())]
        );
        let ternary = program("func g<T>(c: T): bool { if (true ? c : c) { return true; } return false; }", "    let a = g(1);");
        assert_eq!(errors_of(&ternary, "E10218").len(), 1);
    }

    /// A `-`, `~`, or shift of a member read on an opaque base has the read's
    /// type, so the comparison around it is recorded with that read and
    /// judged per instance. A sum with a literal takes a declaration fallback
    /// type and records no comparison.
    #[test]
    fn a_negated_or_shifted_member_read_is_recorded_through_its_read() {
        let sema = sema_of(
            "module test;\nstruct W<T> { v: T; }\nfunc f<U>(c: U, n: i32): bool { return -c.v < n && ~(c.v) < n && (c.v << 1) < n && (c.v + 1) < n; }\nfunc main(): i32 { return 0; }\n",
        );
        let members: Vec<bool> = sema
            .opaque_comparisons
            .iter()
            .map(|comparison| comparison.left.member.is_some())
            .collect();
        assert_eq!(members, [true, true, true]);
    }

    /// The declaration already judged an operand whose type it knew, so the
    /// instance does not report the other operand a second time, and a
    /// literal's `bool` pairing is reported by the literal's record alone.
    #[test]
    fn a_verdict_owned_elsewhere_is_not_repeated_at_the_instance() {
        let typed = "module test;\nstruct S { v: i32; }\nstruct W<T> { v: T; }\nfunc g<T>(x: T, w: W<i32>): bool { return w == x; }\nfunc main(): i32 {\n    let r = g(S { v: 1 }, W<i32> { v: 1 });\n    return 0;\n}\n";
        assert_eq!(
            errors(typed),
            [("E10222".to_owned(), "operator '==' is not defined for 'W<i32>'".to_owned())]
        );
        let literal = "module test;\nfunc eq<T>(x: T): bool { return x == 1; }\nfunc main(): i32 {\n    let r = eq(true);\n    return 0;\n}\n";
        assert_eq!(
            errors(literal),
            [("E10200".to_owned(), "cannot convert 'i32' to 'bool' implicitly".to_owned())]
        );
    }
}

/// Reports the loop's judgment when a recorded opaque iterable's substitution
/// cannot be bound.
///
/// The declaration accepts an opaque iterable because its instance may be a
/// fixed array or a slice; the audit substitutes each recorded instance's type
/// arguments. A substitution that is not an array has no element sequence and
/// reports `E10043`; a non-borrow copy of a non-duplicable element reports
/// `E10040`, matching the concrete spelling. Both report once — the first
/// offending instance — at the loop's span. A substitution that still mentions
/// a parameter is judged at its own instance, and an unresolved one keeps the
/// declaration's accepted path.
fn check_iterable_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for requirement in mono.iterable_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let substituted = substitute_instance(&requirement.ty, &params, &instance.args);
            if crate::types::contains_param(&substituted) || substituted.is_unknown() {
                continue;
            }
            if !matches!(substituted.kind, TyKind::Array { .. }) {
                diagnostics.push(
                    Diagnostic::error(
                        "E10043",
                        format!("type '{}' cannot be iterated", substituted.display()),
                        requirement.span,
                    )
                    .with_help("iterate a fixed array or a slice"),
                );
                break;
            }
            let element = substituted.iterated_element();
            if !requirement.borrow && !sema.table.duplicable(&element) {
                diagnostics.push(
                    Diagnostic::error(
                        "E10040",
                        format!(
                            "element loop requires 'borrow' for non-duplicable '{}'",
                            element.display()
                        ),
                        requirement.span,
                    )
                    .with_help("write `for (borrow e in xs)`"),
                );
                break;
            }
        }
    }
}

/// Reports `E10212` when an opaque projection's substituted base has no such
/// member.
///
/// The declaration accepts a value-form member read on a bare type parameter
/// because the instance decides: the substituted type resolves the member. An
/// instance whose type has no such member would emit an unresolved member, so
/// the audit reports the unknown member once — the first offending instance —
/// at the read's span.
fn check_opaque_projections(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for projection in &sema.opaque_projections {
        let Some(Callee::User(decl)) = program.callee(&projection.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != projection.function {
                continue;
            }
            let bound = crate::types::instance_bindings(&params, &instance.args);
            let substituted = projection_base(sema, projection, &bound);
            match resolve_projection_path(sema, &substituted, &projection.steps, true) {
                ProjectionPath::Resolved { .. } | ProjectionPath::Unresolved => continue,
                // A member reached through a substituted raw pointer is an
                // implied dereference. The declaration cannot see the raw
                // kind, so the unsafe gate is judged here unless the read
                // sits inside an `unsafe` block.
                ProjectionPath::NeedsUnsafe(op) => {
                    diagnostics.push(
                        Diagnostic::error(op.code(), op.message(), projection.span)
                            .with_help(op.help()),
                    );
                }
                ProjectionPath::Missing { member, owner } => {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10212",
                            format!("'{member}' is not a member of '{}'", owner.display()),
                            projection.span,
                        )
                        .with_help("check the declaration or the spelling"),
                    );
                }
                ProjectionPath::NotIndexable { ty, span } => {
                    diagnostics.push(
                        Diagnostic::error("E10209", format!("type '{}' cannot be indexed", ty.display()), span)
                            .with_help("arrays, slices, and `str` are indexable"),
                    );
                }
                ProjectionPath::OutOfRange { value, row, span } => {
                    diagnostics.push(
                        Diagnostic::error("E10216", format!("index {value} is out of range for '{row}'"), span)
                            .with_help("fix the index or the extent"),
                    );
                    // The element's type is still known past the range check,
                    // so a missing member after it is an independent report,
                    // as in the concrete checker.
                    if let ProjectionPath::Missing { member, owner } =
                        resolve_projection_path(sema, &substituted, &projection.steps, false)
                    {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10212",
                                format!("'{member}' is not a member of '{}'", owner.display()),
                                projection.span,
                            )
                            .with_help("check the declaration or the spelling"),
                        );
                    }
                }
            }
            break;
        }
    }
}

/// Repeats the concrete dot-call lookup on each instance's receiver.
///
/// The declaration cannot look up a call on a receiver that is a member read
/// of a type-parameter value; each instance resolves the receiver and applies
/// the lookup's order: a field wins, and a non-callable one reports `E10309`
/// even when a free function shares its name; then the growable array's
/// operations, a caller-visible receiver-taking free function, a function the
/// receiver struct's module declares for the caller (its own module, or an
/// export), and the intrinsic `len`. A name none of them offers reports
/// `E10212`. A receiver that stays unresolved, a field whose type still names
/// a parameter, or any candidate leaves the call to the ordinary rules. One
/// site reports once, at its first offending instance.
fn check_opaque_dot_calls(
    loaded: &Loaded,
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported = BTreeSet::new();
    for call in &sema.opaque_dot_calls {
        let Some(Callee::User(decl)) = program.callee(&call.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != call.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let (member, read) = &call.receiver;
            let receiver = opaque_member_type(sema, &call.function, *read, member, &bindings);
            if receiver.is_unknown() || crate::types::contains_param(&receiver) {
                continue;
            }
            let Some(report) = dot_call_report(loaded, sema, call, &receiver) else {
                continue;
            };
            if reported.insert(site_key(&call.function, call.span)) {
                diagnostics.push(report);
            }
            break;
        }
    }
}

/// The concrete lookup's report for one dot call on a resolved receiver, if
/// it reports.
fn dot_call_report(
    loaded: &Loaded,
    sema: &SemaOutput,
    call: &crate::sema::OpaqueDotCall,
    receiver: &Ty,
) -> Option<Diagnostic> {
    let name = call.name.as_str();
    let structure = match &receiver.kind {
        TyKind::Struct(..) => Some(receiver),
        TyKind::Raw(inner) if matches!(inner.kind, TyKind::Struct(..)) => Some(&**inner),
        _ => None,
    };
    if let Some(field) = structure.and_then(|structure| sema.table.instance_field(structure, name)) {
        // A call recorded as the intrinsic is judged by the condition audit:
        // a receiver with fields is no `bool`, so a callable field of that
        // name reports the condition rule rather than being called.
        if call.intrinsic {
            return None;
        }
        if matches!(field.kind, TyKind::Func(_)) || field.is_unknown() || crate::types::contains_param(&field) {
            return None;
        }
        return Some(
            Diagnostic::error("E10309", format!("value of type '{}' is not callable", field.display()), call.span)
                .with_help("call a function or a func-typed value"),
        );
    }
    let receiving = |module: &str| {
        sema.table
            .function(module, name)
            .is_some_and(|signature| !signature.params.is_empty())
    };
    let struct_name = match &receiver.kind {
        TyKind::Struct(struct_name, _) => Some(struct_name.as_str()),
        _ => None,
    };
    if struct_name == Some("Array") && sema.table.function("std.mem", name).is_some() {
        return None;
    }
    if call.free_candidate || name == "len" || call.intrinsic {
        return None;
    }
    if let Some(module) = struct_name.and_then(|struct_name| struct_module(loaded, struct_name)) {
        if (module == call.module || loaded.module_exports(module, name)) && receiving(module) {
            return None;
        }
    }
    Some(
        Diagnostic::error("E10212", format!("'{name}' is not a member of '{}'", receiver.display()), call.span)
            .with_help("check the declaration or the spelling"),
    )
}

/// The module that declares the struct `name`, as the dot-call lookup finds
/// it.
fn struct_module<'a>(loaded: &'a Loaded, name: &str) -> Option<&'a str> {
    loaded.modules.values().find_map(|module| {
        module.items.iter().find_map(|item| match item {
            crate::ast::Item::Struct(decl) if decl.name == name => Some(module.name.as_str()),
            _ => None,
        })
    })
}

/// How an opaque read's member path resolves on one instance's base type.
enum ProjectionPath {
    /// Every member resolves; `owner` is the type the final member is read
    /// from and `member` is the type of the whole read.
    Resolved { owner: Ty, member: Ty },
    /// A step's type still names a parameter or is unknown, so this instance
    /// cannot judge the read.
    Unresolved,
    /// A step reads through a `raw` pointer outside `unsafe`; the operation
    /// names the gate the step needs.
    NeedsUnsafe(crate::ffi::UnsafeOp),
    /// An index step on a value of type `ty`, which has no index; `span` is
    /// the indexed value's.
    NotIndexable { ty: Ty, span: Span },
    /// A constant index `value` past the first extent of `row` (spelled as
    /// the concrete rule spells it); `span` is the index's.
    OutOfRange { value: i128, row: String, span: Span },
    /// `owner` has no member named `member`.
    Missing { member: String, owner: Ty },
}

/// Resolves an opaque read's whole path on a substituted base, one step at a
/// time, exactly as the same read on a concrete value is typed.
///
/// Every step is judged on the type the previous step produced. A member the
/// step's type does not have, or an index of a value that has no index,
/// stops the walk there. With `judge` set, as for the read's own audit, a
/// constant index past a fixed first extent stops it too, and a step through
/// a `raw` pointer outside an `unsafe` wrapper needs the gate: a member access
/// needs it for the dereference, an index for the pointer arithmetic. The
/// gate is reported only when no later step fails, as the concrete checker
/// reports a failed lookup alone. The audits that only need the read's type
/// leave those judgments to the read's own audit. An index step yields the
/// element (`index_element`).
fn resolve_projection_path(
    sema: &SemaOutput,
    base: &Ty,
    steps: &[crate::sema::ProjectionStep],
    judge: bool,
) -> ProjectionPath {
    let mut owner = base.clone();
    let mut member = base.clone();
    let mut gate = None;
    for step in steps {
        if crate::types::contains_param(&member) || member.is_unknown() {
            return ProjectionPath::Unresolved;
        }
        let raw = matches!(member.kind, TyKind::Raw(_));
        match step {
            crate::sema::ProjectionStep::Member { name, in_unsafe } => {
                owner = member;
                if !projection_resolves(sema, &owner, name) {
                    return ProjectionPath::Missing {
                        member: name.clone(),
                        owner,
                    };
                }
                if raw && judge && !in_unsafe && gate.is_none() {
                    gate = Some(crate::ffi::UnsafeOp::Deref);
                }
                let Some(next) = resolved_member_ty(sema, &owner, name) else {
                    return ProjectionPath::Unresolved;
                };
                member = next;
            }
            crate::sema::ProjectionStep::Index {
                in_unsafe,
                constant,
                base,
                index,
            } => {
                let element = crate::types::index_element(&member);
                if element.is_unknown() {
                    return ProjectionPath::NotIndexable { ty: member, span: *base };
                }
                if judge {
                    if let (TyKind::Array { element: row, extents }, Some(value)) = (&member.kind, constant) {
                        if let Some(Some(extent)) = extents.first() {
                            if *value < 0 || *value >= *extent as i128 {
                                return ProjectionPath::OutOfRange {
                                    value: *value,
                                    row: format!("{}[{extent}]", row.display()),
                                    span: *index,
                                };
                            }
                        }
                    }
                }
                if raw && judge && !in_unsafe && gate.is_none() {
                    gate = Some(crate::ffi::UnsafeOp::PointerArithmetic);
                }
                member = element;
            }
        }
    }
    match gate {
        Some(op) => ProjectionPath::NeedsUnsafe(op),
        None => ProjectionPath::Resolved { owner, member },
    }
}

/// Reports `E10201` when a recorded raw cast's substituted operand is a Box.
///
/// The declaration rejects a cast whose operand is already typed `Box`, but a
/// cast inside a generic body sees a type parameter, and a cast of an
/// unresolved member, index, dereference, conditional, or alias sees no type at
/// all. Each recorded instance resolves the recorded operand shape: an instance
/// that makes it a `Box` reports the reserved pointee-pointer rule at the cast,
/// exactly as the concrete spelling does, while a non-Box instance keeps the
/// cast accepted. An operand shape that cannot be followed stays unresolved and
/// leaves its report to the rule that owns the unknown type. One cast site
/// reports once — its first Box instance.
fn check_raw_cast_requirements(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for requirement in &sema.raw_casts {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let source = resolve_raw_cast_operand(sema, &requirement.operand, &bindings);
            if !source.is_box() {
                continue;
            }
            let target = crate::types::substitute(&requirement.target, &bindings);
            diagnostics.push(
                Diagnostic::error(
                    "E10201",
                    format!(
                        "cannot cast '{}' to 'raw {}'",
                        source.display(),
                        target.display()
                    ),
                    requirement.span,
                )
                .with_help("use `boxWith` to access the pointee"),
            );
            break;
        }
    }
}

/// The deepest recorded operand shape the audit follows.
///
/// A pathological alias or member chain can build a shape deeper than the
/// native stack can resolve recursively. The limit keeps the compiler from
/// aborting; an operand beyond it stays unresolved and keeps the declaration's
/// acceptance. The value is far above any source-written expression a person
/// writes and still leaves room for the audit's own frames.
const RAW_CAST_OPERAND_DEPTH_LIMIT: usize = 256;

/// Resolves a raw cast operand after substituting the instance arguments.
///
/// The recorded shape follows the expression the declaration could not type:
/// a member read resolves through the concrete struct or raw pointee, an index
/// yields the row's element, a dereference yields the raw pointee, a raw
/// pointer shape carries its pointee, a conditional resolves its arms, and an
/// alias follows the binding's recorded initializer or store. A member or index
/// whose base stays unresolved or still mentions a parameter, and a
/// dereference of a non-raw value, leave the operand unresolved: another rule
/// owns that report, and the cast keeps the declaration's acceptance. A
/// conditional arm that resolves to a Box reports that arm as the operand: the
/// conditional either yields the box or is already invalid, so the reserved
/// pointee-pointer rule still applies. A shape deeper than
/// [`RAW_CAST_OPERAND_DEPTH_LIMIT`] is left unresolved instead of exhausting
/// the stack.
fn resolve_raw_cast_operand(
    sema: &SemaOutput,
    operand: &RawCastOperand,
    bindings: &BTreeMap<String, Ty>,
) -> Ty {
    resolve_raw_cast_operand_at(sema, operand, bindings, 0)
}

/// The depth-bounded worker for [`resolve_raw_cast_operand`].
fn resolve_raw_cast_operand_at(
    sema: &SemaOutput,
    operand: &RawCastOperand,
    bindings: &BTreeMap<String, Ty>,
    depth: usize,
) -> Ty {
    if depth > RAW_CAST_OPERAND_DEPTH_LIMIT {
        return Ty::unknown();
    }
    let next = depth + 1;
    match operand {
        RawCastOperand::Type(ty) => crate::types::substitute(ty, bindings),
        RawCastOperand::Unknown => Ty::unknown(),
        RawCastOperand::Alias(inner) => resolve_raw_cast_operand_at(sema, inner, bindings, next),
        RawCastOperand::Member(base, name) => {
            let base = resolve_raw_cast_operand_at(sema, base, bindings, next);
            if base.is_unknown() || crate::types::contains_param(&base) {
                return Ty::unknown();
            }
            resolved_member_ty(sema, &base, name).unwrap_or_else(Ty::unknown)
        }
        RawCastOperand::Index(base) => {
            let base = resolve_raw_cast_operand_at(sema, base, bindings, next);
            if base.is_unknown() || crate::types::contains_param(&base) {
                return Ty::unknown();
            }
            crate::types::index_element(&base)
        }
        RawCastOperand::Deref(base) => {
            let base = resolve_raw_cast_operand_at(sema, base, bindings, next);
            match &base.kind {
                TyKind::Raw(inner) => (**inner).clone(),
                _ => Ty::unknown(),
            }
        }
        RawCastOperand::Raw(inner) => {
            let pointee = resolve_raw_cast_operand_at(sema, inner, bindings, next);
            if pointee.is_unknown() {
                Ty::unknown()
            } else {
                Ty::raw(pointee)
            }
        }
        RawCastOperand::Conditional(then_operand, else_operand) => {
            let then_ty = resolve_raw_cast_operand_at(sema, then_operand, bindings, next);
            let else_ty = resolve_raw_cast_operand_at(sema, else_operand, bindings, next);
            if then_ty.is_box() {
                return then_ty;
            }
            if else_ty.is_box() {
                return else_ty;
            }
            if then_ty.is_unknown()
                || else_ty.is_unknown()
                || crate::types::contains_param(&then_ty)
                || crate::types::contains_param(&else_ty)
            {
                return Ty::unknown();
            }
            crate::types::conditional_result(&then_ty, &else_ty).unwrap_or_else(Ty::unknown)
        }
    }
}

/// Reports `E10216` when an opaque index exceeds the substituted row extent.
///
/// The declaration accepts an index on a bare type parameter because the
/// instance supplies the row type: a constant index past the substituted
/// extent reports the frozen range error once — the first offending instance —
/// at the read's span, exactly as the concrete spelling does. A run-time
/// index carries no constant, so its bounds judgment is the emitter's guard on
/// the substituted row.
fn check_opaque_indexes(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for index in &sema.opaque_indexes {
        let Some(Callee::User(decl)) = program.callee(&index.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != index.function {
                continue;
            }
            let bound = crate::types::instance_bindings(&params, &instance.args);
            let substituted = crate::types::substitute(&index.ty, &bound);
            if crate::types::contains_param(&substituted) || substituted.is_unknown() {
                continue;
            }
            // A possibly-null substituted base is not a valid index base: the
            // concrete spelling reports the null rule at the base's own span.
            if substituted.nullable {
                if let Some(name) = &index.base {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10010",
                            format!("value '{name}' may be null here"),
                            index.span,
                        )
                        .with_help("check `!= null` before the use"),
                    );
                    break;
                }
            }
            match &substituted.kind {
                // A fixed first extent folds a constant index exactly as the
                // concrete spelling does; a run-time index is the emitter's
                // guard on the substituted row.
                TyKind::Array { element, extents } => {
                    let Some(Some(extent)) = extents.first() else {
                        continue;
                    };
                    let Some(value) = index.constant else {
                        continue;
                    };
                    if value < 0 || value >= *extent as i128 {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10216",
                                format!(
                                    "index {value} is out of range for '{}[{extent}]'",
                                    element.display()
                                ),
                                index.index_span,
                            )
                            .with_help("fix the index or the extent"),
                        );
                        break;
                    }
                }
                // A string view, a `cstring`, and a `raw` pointer are all
                // indexable, exactly as the concrete spelling judges; none
                // carries a fixed constant extent, so no range rule applies.
                TyKind::Str | TyKind::CString | TyKind::StaticStr | TyKind::Raw(_) => {}
                // Every other substituted kind has no index surface: the
                // concrete spelling reports the frozen non-indexable rule at
                // the base.
                _ => {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10209",
                            format!("type '{}' cannot be indexed", substituted.display()),
                            index.span,
                        )
                        .with_help("arrays, slices, and `str` are indexable"),
                    );
                    break;
                }
            }
        }
    }
}

/// Reports `E10200` when an opaque member read cannot convert at its use.
///
/// The declaration records the read's destination because the member's type
/// is unresolved there; at the instance the member resolves through the
/// matching projection and the concrete conversion rule applies. The view
/// pointer member's sanctioned `cstring` conversion stays accepted exactly as
/// the concrete spelling accepts it. One use reports once — the first
/// offending instance.
fn check_opaque_member_uses(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for usage in &sema.opaque_member_uses {
        let Some(Callee::User(decl)) = program.callee(&usage.function) else {
            continue;
        };
        // The projection and the use both record the whole read's span; both
        // begin at the same place, so the start and the final member
        // identify the site.
        let Some(projection) = sema.opaque_projections.iter().find(|projection| {
            projection.function == usage.function
                && projection.member() == usage.name
                && projection.span.start == usage.read.start
        }) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != usage.function {
                continue;
            }
            let bound = crate::types::instance_bindings(&params, &instance.args);
            let base = projection_base(sema, projection, &bound);
            // A path the instance cannot read is reported by the projection
            // audit; the use has nothing to convert.
            let ProjectionPath::Resolved { owner, member } =
                resolve_projection_path(sema, &base, &projection.steps, false)
            else {
                continue;
            };
            let expected = crate::types::substitute(&usage.expected, &bound);
            if crate::types::contains_param(&expected) || expected.is_unknown() {
                continue;
            }
            if crate::types::implicit_conversion(&member, &expected) {
                // The conversion is legal, but a nullable member at a
                // non-nullable destination keeps the concrete twin's
                // possible-null rule. The report names the root binding and
                // lands where the read is written; a read rooted at a call or
                // a literal has no binding the concrete spelling could name,
                // so it keeps the conversion path only.
                if crate::types::nullable_value_needs_narrowing(&member, &expected) {
                    if let Some(name) = &usage.base {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10010",
                                format!("value '{name}' may be null here"),
                                usage.span,
                            )
                            .with_help("check `!= null` before the use"),
                        );
                        break;
                    }
                }
                continue;
            }
            if usage.sanctioned
                && crate::types::converts_view_pointer_member(&owner, &usage.name, &expected)
            {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(
                    "E10200",
                    format!(
                        "cannot convert '{}' to '{}' implicitly",
                        member.display(),
                        expected.display()
                    ),
                    usage.span,
                )
                .with_help("use an explicit cast `T(expr)`"),
            );
            break;
        }
    }
}

/// The type of a member resolved on a substituted base.
///
/// A struct field, a field reached through a `raw` pointer, and a view's ABI
/// member all resolve through the shared rules; every other kind has no
/// member surface.
fn resolved_member_ty(sema: &SemaOutput, base: &Ty, name: &str) -> Option<Ty> {
    match &base.kind {
        TyKind::Struct(..) => sema.table.instance_field(base, name),
        TyKind::Raw(inner) => resolved_member_ty(sema, inner, name),
        _ => crate::types::view_member_ty(base, name),
    }
}

/// The concrete type of a conditional arm that names an opaque member read.
///
/// The declaration types the arm `Unknown` because its base is an opaque
/// value; the projection recorded at the same read carries the base type, so
/// the instance substitutes it and resolves the member exactly as the
/// member-use audit does. Every other unresolved arm keeps its unknown type,
/// which the arm rule accepts as the sibling's type.
fn resolved_conditional_arm(
    sema: &SemaOutput,
    function: &str,
    arm_ty: &Ty,
    span: Span,
    member: Option<&str>,
    bindings: &BTreeMap<String, Ty>,
) -> Ty {
    if !arm_ty.is_unknown() {
        return arm_ty.clone();
    }
    // Only a projection that names the arm's final member resolves it, and
    // it resolves the read's whole path (`h.inner.n`), so the arm is typed as
    // the member the read names, never as an inner prefix of it.
    let Some(projection) = sema.opaque_projections.iter().find(|projection| {
        projection.function == function
            && projection.span.start == span.start
            && member == Some(projection.member())
    }) else {
        return arm_ty.clone();
    };
    let base = projection_base(sema, projection, bindings);
    match resolve_projection_path(sema, &base, &projection.steps, false) {
        ProjectionPath::Resolved { member, .. } => member,
        _ => arm_ty.clone(),
    }
}

/// Reports a generic `len` operand's substituted length surface.
///
/// The declaration accepts `len(x)` while `x` is still a type parameter. Each
/// instance substitutes the operand type: a scalar or arbitrary struct reports
/// `E10200`, while a nullable view or handle (and any `cstring`, whose empty
/// pointer has no `?` spelling) keeps the possible-null rule unless the
/// declaration already narrowed the operand.
fn check_len_operand_requirements(
    program: &ProgramInfo,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported = std::collections::BTreeSet::new();
    for requirement in mono.len_operand_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let key = (
                requirement.function.clone(),
                requirement.span.file,
                requirement.span.start,
                requirement.span.end,
            );
            if reported.contains(&key) {
                break;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let ty = crate::types::substitute(&requirement.ty, &bindings);
            if ty.is_unknown() || crate::types::contains_param(&ty) {
                continue;
            }
            if !crate::types::len_operand_capable(&ty) {
                diagnostics.push(
                    Diagnostic::error(
                        "E10200",
                        format!("len is not defined for '{}'", ty.display()),
                        requirement.span,
                    )
                    .with_help("pass an array, slice, `str`, or `cstring`"),
                );
                reported.insert(key);
                break;
            }
            let may_be_null = ty.nullable || matches!(ty.kind, TyKind::CString);
            if may_be_null && !requirement.narrowed {
                let name = requirement.base.as_deref().unwrap_or("value");
                diagnostics.push(
                    Diagnostic::error(
                        "E10010",
                        format!("value '{name}' may be null here"),
                        requirement.span,
                    )
                    .with_help("check `!= null` before the use"),
                );
                reported.insert(key);
                break;
            }
        }
    }
}

/// Reports a generic template placeholder's substituted surface.
///
/// The declaration cannot judge a placeholder whose type is still a parameter.
/// Each instance substitutes the bindings: a non-formattable type reports
/// `E10500`, a nullable type reports `E10010` unless the declaration narrowed
/// it, and a conditional's arms are judged separately so two narrowed nullable
/// arms stay accepted. One site reports once — its first offending instance;
/// an arm is its own site.
fn check_template_placeholder_requirements(
    program: &ProgramInfo,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported = std::collections::BTreeSet::new();
    for requirement in mono.template_placeholder_requirements() {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let mut instance_reported = false;
            if requirement.arms.is_empty() {
                let key = (
                    requirement.function.clone(),
                    requirement.span.file,
                    requirement.span.start,
                    requirement.span.end,
                );
                if reported.contains(&key) {
                    break;
                }
                let ty = crate::types::substitute(&requirement.ty, &bindings);
                if ty.is_unknown() || crate::types::contains_param(&ty) {
                    continue;
                }
                if !crate::sema::formattable(&ty) {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10500",
                            format!("type '{}' is not formattable", ty.display()),
                            requirement.span,
                        )
                        .with_help("convert with `text`, `toHex`, or `toDecimal`"),
                    );
                    reported.insert(key);
                    break;
                }
                if ty.nullable && !requirement.narrowed {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10010",
                            format!("value '{}' may be null here", requirement.name),
                            requirement.span,
                        )
                        .with_help("check `!= null` before the use"),
                    );
                    reported.insert(key);
                    break;
                }
            } else {
                let mut arm_e10500_reported = false;
                for (index, arm) in requirement.arms.iter().enumerate() {
                    let arm_key = (
                        requirement.function.clone(),
                        arm.span.file,
                        arm.span.start,
                        arm.span.end,
                    );
                    if reported.contains(&arm_key) {
                        continue;
                    }
                    let arm_ty = crate::types::substitute(&arm.ty, &bindings);
                    let sibling_ty = if requirement.arms.len() == 2 {
                        Some(crate::types::substitute(
                            &requirement.arms[1 - index].ty,
                            &bindings,
                        ))
                    } else {
                        None
                    };
                    // A null-shaped arm settles against its substituted
                    // sibling. The placeholder needs a non-null value, so a
                    // nullable result reports E10010 at the arm. A concrete
                    // non-nullable result is E10012, owned by the instance
                    // conversion duty so the site reports once.
                    if crate::types::is_null_shaped(&arm_ty) {
                        if let Some(sibling_ty) = sibling_ty {
                            if matches!(
                                crate::types::settle_null_arm(&arm_ty, &sibling_ty),
                                Some(crate::types::NullArmSettlement::Nullable)
                            ) && !arm.narrowed
                            {
                                diagnostics.push(
                                    Diagnostic::error(
                                        "E10010",
                                        format!("value '{}' may be null here", arm.name),
                                        arm.span,
                                    )
                                    .with_help("check `!= null` before the use"),
                                );
                                reported.insert(arm_key);
                                instance_reported = true;
                            }
                        }
                        continue;
                    }
                    if arm_ty.is_unknown() || crate::types::contains_param(&arm_ty) {
                        continue;
                    }
                    if !crate::sema::formattable(&arm_ty) {
                        // The concrete conditional reports one E10500 for the
                        // whole placeholder, not one per arm.
                        if !arm_e10500_reported {
                            diagnostics.push(
                                Diagnostic::error(
                                    "E10500",
                                    format!("type '{}' is not formattable", arm_ty.display()),
                                    arm.span,
                                )
                                .with_help("convert with `text`, `toHex`, or `toDecimal`"),
                            );
                            arm_e10500_reported = true;
                            instance_reported = true;
                        }
                    } else if arm_ty.nullable && !arm.narrowed {
                        diagnostics.push(
                            Diagnostic::error(
                                "E10010",
                                format!("value '{}' may be null here", arm.name),
                                arm.span,
                            )
                            .with_help("check `!= null` before the use"),
                        );
                        reported.insert(arm_key);
                        instance_reported = true;
                    }
                }
            }
            if instance_reported {
                break;
            }
        }
    }
}

/// Reports the conditional rule on an opaque site's substituted arms.
///
/// The declaration accepts a conditional whose arms still name a type
/// parameter because the substitution decides whether they agree. Each
/// concrete instantiation applies the rule the declaration applies to concrete
/// arms: a null arm at a non-nullable sibling or destination reports the null
/// rule at the null, a pair the ordinary widenings cannot join reports the
/// conversion at the else arm, and the settled result faces the destination the
/// concrete twin's store faces. One site reports once — its first offending
/// instance.
fn check_opaque_conditionals(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    for conditional in &sema.opaque_conditionals {
        let Some(Callee::User(decl)) = program.callee(&conditional.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != conditional.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let then_ty = crate::types::substitute(&conditional.then_ty, &bindings);
            let else_ty = crate::types::substitute(&conditional.else_ty, &bindings);
            // An arm that names an opaque member read has no type at the
            // declaration; the matching projection resolves it through the
            // instance before the arm rule and the null rule judge it.
            let then_ty = resolved_conditional_arm(
                sema,
                &conditional.function,
                &then_ty,
                conditional.then_read,
                conditional.then_member.as_deref(),
                &bindings,
            );
            let else_ty = resolved_conditional_arm(
                sema,
                &conditional.function,
                &else_ty,
                conditional.else_read,
                conditional.else_member.as_deref(),
                &bindings,
            );
            let expected = conditional
                .expected
                .as_ref()
                .map(|expected| crate::types::substitute(expected, &bindings));
            // A destination that is still open defers the judgment to a later
            // instance, exactly as an open arm does.
            let open_expected = expected
                .as_ref()
                .is_some_and(|ty| crate::types::contains_param(ty) || ty.is_void());
            if open_expected {
                continue;
            }
            let expected = expected.as_ref();
            // The declaration's own flow may already have proved one arm
            // non-null. That proof holds for every substitution, so the
            // instance reports only the arms that can still be null.
            let narrowing = mono
                .conditional_narrowing_requirements()
                .iter()
                .find(|requirement| {
                    requirement.function == conditional.function
                        && requirement.then_span == conditional.then_span
                        && requirement.else_span == conditional.else_span
                });
            // A conditional used directly as a condition follows the
            // concrete E10218 rule: a non-bool settled type reports at the
            // conditional, and the null arm is not also reported there. A
            // logical operand also carries the operand judge's null-arm
            // report, so its E10218 follows that report. A still-open pair
            // defers; a bool settlement keeps the ordinary null-arm rule.
            let condition_non_bool = if conditional.condition {
                let settled = crate::types::conditional_result(&then_ty, &else_ty);
                settled.as_ref().is_some_and(|result| {
                    !result.is_bool()
                        && !result.is_param()
                        && !crate::types::contains_param(result)
                        && !(result.is_unknown() && !crate::types::is_null_shaped(result))
                })
            } else {
                false
            };
            if condition_non_bool && !conditional.judged_operand {
                diagnostics.push(
                    Diagnostic::error(
                        "E10218",
                        "condition must be 'bool'",
                        conditional.span,
                    )
                    .with_help("compare explicitly, for example `x != 0`"),
                );
                break;
            }
            // A null arm faces the destination, or the sibling when the
            // conditional has no destination of its own. The instance keeps
            // the concrete twin's order: the null report first, then the
            // settled result's conversion. Both arms are judged, and either
            // report ends the site so a second instance cannot repeat it.
            let mut arm_reported = false;
            if !conditional.null_reported {
                if let Some(destination) = expected {
                    arm_reported |= null_conditional_report(
                        &then_ty,
                        destination,
                        conditional.then_span,
                        diagnostics,
                    );
                    arm_reported |= null_conditional_report(
                        &else_ty,
                        destination,
                        conditional.else_span,
                        diagnostics,
                    );
                } else {
                    arm_reported |= settled_null_conditional_report(
                        &then_ty,
                        &else_ty,
                        conditional.then_span,
                        diagnostics,
                    );
                    arm_reported |= settled_null_conditional_report(
                        &else_ty,
                        &then_ty,
                        conditional.else_span,
                        diagnostics,
                    );
                }
            }
            if condition_non_bool {
                diagnostics.push(
                    Diagnostic::error(
                        "E10218",
                        "condition must be 'bool'",
                        conditional.span,
                    )
                    .with_help("compare explicitly, for example `x != 0`"),
                );
                break;
            }
            // The settled result follows the declaration's arm rule, then the
            // destination conversion the concrete twin's store applies.
            if crate::types::contains_param(&then_ty)
                || crate::types::contains_param(&else_ty)
            {
                continue;
            }
            let Some(result) = crate::types::conditional_result(&then_ty, &else_ty) else {
                diagnostics.push(
                    Diagnostic::error(
                        "E10200",
                        format!(
                            "cannot convert '{}' to '{}' implicitly",
                            else_ty.display(),
                            then_ty.display()
                        ),
                        conditional.else_span,
                    )
                    .with_help("use an explicit cast `T(expr)`"),
                );
                break;
            };
            if let Some(expected) = expected {
                if !crate::types::implicit_conversion(&result, expected) {
                    diagnostics.push(
                        Diagnostic::error(
                            "E10200",
                            format!(
                                "cannot convert '{}' to '{}' implicitly",
                                result.display(),
                                expected.display()
                            ),
                            conditional.span,
                        )
                        .with_help("use an explicit cast `T(expr)`"),
                    );
                    break;
                }
            }
            // A nullable-typed arm at a concrete destination is the same
            // possible-null rule the concrete twin reports: one E10010 per
            // nullable arm, named by its written root when it has one. A
            // null-shaped arm already reported the site's single E10012.
            if !arm_reported {
            if let Some(expected) = expected {
                for (arm, span, base, narrowed) in [
                    (
                        &then_ty,
                        conditional.then_span,
                        conditional.then_base.as_deref(),
                        narrowing.is_some_and(|requirement| requirement.then_narrowed),
                    ),
                    (
                        &else_ty,
                        conditional.else_span,
                        conditional.else_base.as_deref(),
                        narrowing.is_some_and(|requirement| requirement.else_narrowed),
                    ),
                ] {
                    if narrowed {
                        continue;
                    }
                    if crate::types::is_null_shaped(arm) {
                        continue;
                    }
                    if crate::types::nullable_value_needs_narrowing(arm, expected) {
                        let name = base.unwrap_or("value");
                        diagnostics.push(
                            Diagnostic::error(
                                "E10010",
                                format!("value '{name}' may be null here"),
                                span,
                            )
                            .with_help("check `!= null` before the use"),
                        );
                        arm_reported = true;
                    }
                }
            }
            }
            if arm_reported {
                break;
            }
        }
    }
}

/// Reports the null rule for one substituted arm, returning whether it did.
///
/// The arm reports only when it is the null shape and the context — the
/// destination or the sibling — is concrete and non-nullable; a nullable or
/// still-open context accepts it, exactly as the concrete spelling does.
fn null_conditional_report(
    arm: &Ty,
    context: &Ty,
    span: Span,
    diagnostics: &mut Diagnostics,
) -> bool {
    if !crate::types::null_arm_needs_report(arm, context) {
        return false;
    }
    diagnostics.push(
        Diagnostic::error("E10012", "'null' is not allowed here", span)
            .with_help("declare the type `T?` or avoid the empty state"),
    );
    true
}

/// Reports `E10222` when an instance gives an arithmetic, bitwise, or shift
/// operand a type the operator does not take, and `E10200` at the left
/// operand when the operator takes both but their types do not unify (a
/// `u32` with an `i32`, an `f64` with an `i32`), as the concrete checker does.
///
/// The declaration cannot judge an operand whose type is a type parameter or
/// a member read on one. Each instance resolves both operands (a member read
/// through its recorded projection path) and applies the concrete operator
/// rule, reporting at the operand the concrete expression reports. One
/// operation reports once, at its first offending instance.
///
/// An operand that is an operation already rejected at the same instance is
/// treated as an error, so its dependent errors are suppressed and only
/// independent causes report: `+ - * /` then judge nothing more (`x + 1 + 2`
/// and `x + (x + 1)` at a `bool` instance report once), while
/// `% & | ^ << >>` still judge the other operand (`y & (x + 1)`), as the
/// concrete checker does. Operations are recorded inner first, so the inner one is always judged
/// before. An operand that only holds such an operation (`xs[i + 1]`) is
/// judged as usual.
///
/// Returns every rejected operation, so later audits can leave alone a value
/// built from an operation that already reported.
fn check_opaque_arithmetic(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    cache: &OperationTypeCache,
    diagnostics: &mut Diagnostics,
) -> Vec<RejectedOperation> {
    let mut rejected: Vec<RejectedOperation> = Vec::new();
    for operation in &sema.opaque_arithmetic {
        let Some(Callee::User(decl)) = program.callee(&operation.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        let mut reported = false;
        for (index, instance) in mono.instances().iter().enumerate() {
            if instance.function != operation.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            // An operand that is an operation typed with a declaration
            // fallback takes the type the instance computes for it, when it
            // computes one, as the concrete operator types `(a + b)`.
            let rejection = |span| rejected.iter().find(|entry| entry.is(index, span));
            let left_rejection = rejection(operation.left.span);
            let right_rejection = rejection(operation.right.span);
            let computed = |operand: &crate::sema::OpaqueOperand, rejection: Option<&RejectedOperation>| {
                if let Some(entry) = rejection {
                    return entry.result.clone();
                }
                if operand.literal || !fallback_operation_value(sema, &operation.function, operand.span) {
                    return None;
                }
                operation_instance_type(sema, &operation.function, operand.span, &bindings, index, cache)
            };
            let left_computed = computed(&operation.left, left_rejection);
            let right_computed = computed(&operation.right, right_rejection);
            let left = left_computed
                .clone()
                .unwrap_or_else(|| resolve_opaque_operand(sema, &operation.function, &operation.left, &bindings));
            let right = right_computed
                .clone()
                .unwrap_or_else(|| resolve_opaque_operand(sema, &operation.function, &operation.right, &bindings));
            // An untyped rejection leaves only the independent integer
            // operand check. A typed rejection can still settle the
            // operator's operand families.
            let left_dependent = left_rejection.is_some_and(|entry| entry.result.is_none());
            let right_dependent = right_rejection.is_some_and(|entry| entry.result.is_none());
            let open = |ty: &Ty| ty.is_unknown() || ty.is_param();
            let numeric = matches!(
                operation.op,
                crate::ast::BinaryOp::Add | crate::ast::BinaryOp::Sub | crate::ast::BinaryOp::Mul | crate::ast::BinaryOp::Div
            );
            let operator_report = |ty: &Ty, span: Span| {
                Diagnostic::error(
                    "E10222",
                    format!(
                        "operator '{}' is not defined for '{}'",
                        crate::sema::operator_spelling(operation.op),
                        ty.display()
                    ),
                    span,
                )
                .with_help("convert explicitly or use a supported operator")
            };
            // Only a pair whose types are the instance's own is unified: a
            // literal takes its sibling's type, and an operation value typed
            // with a declaration fallback is not evidence of its type unless
            // the instance computed it.
            let unified_here = |operand: &crate::sema::OpaqueOperand, ty: &Ty, computed: &Option<Ty>| {
                !operand.literal
                    && !open(ty)
                    && (computed.is_some() || !fallback_operation_value(sema, &operation.function, operand.span))
            };
            // The report, if any, and whether the concrete checker still
            // types the rejected value: an operator rejected for its own
            // operands has no type, while a pair that does not unify keeps
            // the left operand's type.
            let (report, typed) = if left_dependent || right_dependent {
                let (other, other_span) = if left_dependent {
                    (&right, operation.right.span)
                } else {
                    (&left, operation.left.span)
                };
                let other_fails = !(left_dependent && right_dependent) && !other.is_integer() && !open(other);
                ((!numeric && other_fails).then(|| operator_report(other, other_span)), false)
            } else if let Some(left_rejected) = crate::sema::rejected_arithmetic_operand(operation.op, &left, &right) {
                let report = if left_rejected {
                    operator_report(&left, operation.left.span)
                } else {
                    operator_report(&right, operation.right.span)
                };
                (Some(report), false)
            } else if operation.compound && (left_rejection.is_some() || right_rejection.is_some()) {
                // The operands belong to the operator's families, but
                // their recovery types do not justify another pair or
                // store-back diagnostic.
                (None, false)
            } else if unified_here(&operation.left, &left, &left_computed)
                && unified_here(&operation.right, &right, &right_computed)
                && crate::sema::numeric_pair_rejected(operation.op, &left, &right)
            {
                (Some(conversion_rejected(&left, &right, operation.left.span)), true)
            } else if float_member_beside_literal(sema, operation, &left, &right) {
                // The literal keeps its own `i32` beside a float member, and
                // the pair does not unify, exactly as in the concrete twin.
                (Some(conversion_rejected(&left, &right, operation.left.span)), true)
            } else {
                // The instance accepts the operator; what the concrete twin
                // still judges is the `unsafe` gate of pointer arithmetic
                // and, for a compound assignment, the store back. A pointer
                // sum used as a condition is a non-`bool` condition first:
                // the concrete twin stops at that semantic error, so the
                // condition audit's `E10218` is its only report.
                if !reported && !operation.compound && is_condition_value(sema, &operation.function, operation.span) {
                    continue;
                }
                if !reported {
                    if let Some(report) = accepted_operation_report(operation, &left, &right) {
                        reported = true;
                        diagnostics.push(report);
                    }
                }
                continue;
            };
            let result = typed.then_some(left);
            // Later operations and the other audits must see the rejected
            // value's actual result (or lack of one), through wrappers too.
            let mut value = Some(operation.span);
            while let Some(span) = value {
                rejected.push(RejectedOperation { instance: index, span, result: result.clone() });
                cache.borrow_mut().insert((index, site_key(&operation.function, span)), result.clone());
                value = sema.opaque_operation_wrappers.iter()
                    .find_map(|&(whole, inner)| (inner == span).then_some(whole));
            }
            let Some(report) = report else {
                continue;
            };
            if reported {
                continue;
            }
            reported = true;
            diagnostics.push(report);
        }
    }
    rejected
}

/// True when the operation at `span` in `function`, or a wrapper around it,
/// is the value of a recorded condition.
fn is_condition_value(sema: &SemaOutput, function: &str, span: Span) -> bool {
    let mut value = Some(span);
    while let Some(current) = value {
        if sema
            .opaque_conditions
            .iter()
            .any(|condition| condition.function == function && condition.value == current)
        {
            return true;
        }
        value = sema
            .opaque_operation_wrappers
            .iter()
            .find_map(|&(whole, inner)| (inner == current).then_some(whole));
    }
    false
}

/// The report an operation the instance accepts still owes, if any.
///
/// `raw ± integer` and `integer + raw` outside `unsafe` report `E10602` at
/// the operation, as the concrete pointer arithmetic does; a compound form
/// reports it only for a pointer target, at the target, and an operand
/// declared `raw` was already reported at the declaration. A compound
/// assignment (`z += n`) stores the result back into its target, so the
/// result the plain form `z = z + n` computes must convert to the target's
/// instance type: `E10200` at the value otherwise. A literal operand takes
/// the target's instance type, as the concrete operator gives it; a shift
/// keeps the target's type; other operands unify. Operands still unresolved
/// at the instance are not judged.
fn accepted_operation_report(operation: &crate::sema::OpaqueArithmetic, left: &Ty, right: &Ty) -> Option<Diagnostic> {
    use crate::ast::BinaryOp;
    let open = |ty: &Ty| ty.is_unknown() || ty.is_param();
    let pointer = crate::sema::pointer_arithmetic(operation.op, left, right);
    let declared_raw = matches!(operation.left.ty.kind, TyKind::Raw(_)) || matches!(operation.right.ty.kind, TyKind::Raw(_));
    let gated = if operation.compound {
        matches!(left.kind, TyKind::Raw(_))
    } else {
        pointer.is_some()
    };
    if gated && !operation.in_unsafe && !declared_raw {
        let span = if operation.compound { operation.left.span } else { operation.span };
        return Some(
            Diagnostic::error("E10602", "pointer arithmetic requires 'unsafe'", span)
                .with_help("wrap the computation in `unsafe`"),
        );
    }
    if !operation.compound || open(left) || open(right) {
        return None;
    }
    let result = match pointer {
        Some(result) => result,
        None if operation.right.literal || matches!(operation.op, BinaryOp::Shl | BinaryOp::Shr) => left.clone(),
        None => crate::types::unify_numeric(left, right)?,
    };
    if crate::types::implicit_conversion(&result, left) {
        return None;
    }
    Some(
        Diagnostic::error(
            "E10200",
            format!("cannot convert '{}' to '{}' implicitly", result.display(), left.display()),
            operation.right.span,
        )
        .with_help("use an explicit cast `T(expr)`"),
    )
}

/// True when `+ - * /` pairs a member read on an opaque base, resolved to a
/// float, with an integer literal that fits its own default type.
///
/// Beside a float a plain integer literal is not given the float's type, so
/// the pair is a float with an `i32`, which does not unify. A literal that
/// does not fit its default type keeps its own fit report instead, and an
/// integer member gives the literal its type as before.
fn float_member_beside_literal(
    sema: &SemaOutput,
    operation: &crate::sema::OpaqueArithmetic,
    left: &Ty,
    right: &Ty,
) -> bool {
    use crate::ast::BinaryOp;
    matches!(operation.op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div)
        && float_member_pairs_fitting_literal(sema, &operation.function, (&operation.left, left), (&operation.right, right))
}

/// True when one operand is a member read on an opaque base whose instance
/// type is a float and the other an integer literal that fits its own
/// default type.
///
/// The literal takes nothing from such a member, so the pair is a float with
/// an `i32` and does not unify, exactly as in the concrete `w.v + 1` or
/// `w.v < 1`. A literal that does not fit its default type keeps its own fit
/// report instead; a bare type-parameter value, or a member the declaration
/// already typed by a parameter, gives the literal its type as before.
fn float_member_pairs_fitting_literal(
    sema: &SemaOutput,
    function: &str,
    (left, left_ty): (&crate::sema::OpaqueOperand, &Ty),
    (right, right_ty): (&crate::sema::OpaqueOperand, &Ty),
) -> bool {
    let (member, member_ty, literal) = match (left.literal, right.literal) {
        (false, true) => (left, left_ty, right),
        (true, false) => (right, right_ty, left),
        _ => return false,
    };
    let float = matches!(member_ty.kind, TyKind::Scalar(scalar) if crate::types::is_float_scalar(scalar));
    if member.member.is_none() || !float {
        return false;
    }
    sema.opaque_conversions
        .iter()
        .find(|conversion| conversion.function == function && conversion.span == literal.span)
        .map_or(true, |conversion| conversion.fits_default)
}

/// One arithmetic, bitwise, or shift operation an instance rejected.
struct RejectedOperation {
    /// The instance's index in the monomorphization's instance list.
    instance: usize,
    /// The operation's span or the span of a wrapper around it.
    span: Span,
    /// A pair that does not unify keeps the computed left operand's type.
    /// An unsupported operand or a dependency without a type gives no result.
    result: Option<Ty>,
}

impl RejectedOperation {
    /// True when this entry is the value at `span` of instance `index`.
    fn is(&self, index: usize, span: Span) -> bool {
        self.instance == index && self.span == span
    }
}

/// The type a member read on an opaque base has at one instance, resolved
/// through the read's recorded projection, or unknown when the read has no
/// projection or its path does not resolve. `span` is the span of the read's
/// own projection.
fn opaque_member_type(
    sema: &SemaOutput,
    function: &str,
    span: Span,
    member: &str,
    bindings: &BTreeMap<String, Ty>,
) -> Ty {
    opaque_member_type_at(sema, function, span, member, bindings, 0)
}

/// [`opaque_member_type`] at a given depth of reads through locals.
fn opaque_member_type_at(
    sema: &SemaOutput,
    function: &str,
    span: Span,
    member: &str,
    bindings: &BTreeMap<String, Ty>,
    depth: usize,
) -> Ty {
    let Some(projection) = sema.opaque_projections.iter().find(|projection| {
        projection.function == function && projection.member() == member && projection.span == span
    }) else {
        return Ty::unknown();
    };
    let base = projection_base_at(sema, projection, bindings, depth);
    match resolve_projection_path(sema, &base, &projection.steps, false) {
        ProjectionPath::Resolved { member, .. } => member,
        _ => Ty::unknown(),
    }
}

/// The type an opaque read's base has at one instance.
///
/// A base written as a value substitutes its declared type. A base that is a
/// local initialized from another opaque read has that read's resolved type,
/// as an inferred binding takes its initializer's type; a chain of such
/// locals is followed up to [`RAW_CAST_OPERAND_DEPTH_LIMIT`] reads and is
/// unknown past it, so a pathological chain leaves the read unjudged.
fn projection_base(sema: &SemaOutput, projection: &crate::sema::OpaqueProjection, bindings: &BTreeMap<String, Ty>) -> Ty {
    projection_base_at(sema, projection, bindings, 0)
}

/// [`projection_base`] at a given depth of reads through locals.
fn projection_base_at(
    sema: &SemaOutput,
    projection: &crate::sema::OpaqueProjection,
    bindings: &BTreeMap<String, Ty>,
    depth: usize,
) -> Ty {
    match &projection.origin {
        None => crate::types::substitute(&projection.ty, bindings),
        Some(_) if depth >= RAW_CAST_OPERAND_DEPTH_LIMIT => Ty::unknown(),
        Some((member, read)) => opaque_member_type_at(sema, &projection.function, *read, member, bindings, depth + 1),
    }
}

/// The type one recorded operand has at one instance.
///
/// A member read on an opaque base resolves through its recorded projection
/// (unknown when the path does not resolve); any other operand substitutes
/// its declared type.
fn resolve_opaque_operand(
    sema: &SemaOutput,
    function: &str,
    operand: &crate::sema::OpaqueOperand,
    bindings: &BTreeMap<String, Ty>,
) -> Ty {
    match &operand.member {
        Some((member, read)) => opaque_member_type(sema, function, *read, member, bindings),
        None => crate::types::substitute(&operand.ty, bindings),
    }
}

/// The recorded opaque operation whose value `span` is, looking through any
/// `-` or `~` stacked around it, which keep the operation's type.
fn operation_value<'a>(sema: &'a SemaOutput, function: &str, span: Span) -> Option<&'a crate::sema::OpaqueArithmetic> {
    let mut inner = span;
    loop {
        if let Some(operation) = sema
            .opaque_arithmetic
            .iter()
            .find(|operation| operation.function == function && operation.span == inner)
        {
            return Some(operation);
        }
        let (_, operand) = sema.opaque_operation_wrappers.iter().find(|(whole, _)| *whole == inner)?;
        inner = *operand;
    }
}

/// True when `span` is the value of a recorded opaque operation whose
/// declared type is only a fallback, or a `-` or `~` stacked around one.
///
/// The declaration types an operation with an opaque operand by one of its
/// operands, which is not evidence of the type the instance computes when
/// both operands bring their own type (`x + y`, `x + n`, `c.v + 4`), so an
/// audit judges such a value only by the type [`operation_instance_type`]
/// computes for it at the instance, and leaves it alone when none is
/// computed. Two shapes are exact and stay judged by their declared type: a shift, whose value has its left operand's type, and an integer
/// literal beside a type-parameter value (`x + 1`), which takes that value's
/// type as the concrete operator gives it.
fn fallback_operation_value(sema: &SemaOutput, function: &str, span: Span) -> bool {
    let mut inner = span;
    loop {
        if let Some(operation) = sema
            .opaque_arithmetic
            .iter()
            .find(|operation| operation.function == function && operation.span == inner)
        {
            let shift = matches!(operation.op, crate::ast::BinaryOp::Shl | crate::ast::BinaryOp::Shr);
            let parameter = |operand: &crate::sema::OpaqueOperand| operand.member.is_none() && operand.ty.is_param();
            let literal_beside_parameter = (operation.left.literal && parameter(&operation.right))
                || (operation.right.literal && parameter(&operation.left));
            return !(shift || literal_beside_parameter);
        }
        match sema.opaque_operation_wrappers.iter().find(|(whole, _)| *whole == inner) {
            Some((_, operand)) => inner = *operand,
            None => return false,
        }
    }
}

/// The type the value of a recorded opaque operation has at one instance,
/// when the instance computes it exactly as the concrete operator would.
///
/// `span` is the operation's value, or a `-` or `~` stacked around it. Both
/// operands resolve at the instance (an operand that is itself such an
/// operation through this same rule), and the result is what the concrete
/// operator gives them: `raw ± integer` the pointer, a shift its left
/// operand, and other numeric pairs the type both unify to. A literal can
/// advance a pointer or adapt to its integer sibling. Beside a bare type
/// parameter it can also take a floating-point instance's type. When no
/// result can be computed, the operation's own audit owns the judgment.
///
/// `instance` is the instance's index in the monomorphization; each answer
/// is kept in `cache` under that index and the operation's site, so a long
/// chain of nested operations is resolved once per instance, not once per
/// enclosing operation.
fn operation_instance_type(
    sema: &SemaOutput,
    function: &str,
    span: Span,
    bindings: &BTreeMap<String, Ty>,
    instance: usize,
    cache: &OperationTypeCache,
) -> Option<Ty> {
    let key = (instance, site_key(function, span));
    if let Some(known) = cache.borrow().get(&key) {
        return known.clone();
    }
    let computed = compute_operation_instance_type(sema, function, span, bindings, instance, cache);
    cache.borrow_mut().insert(key, computed.clone());
    computed
}

/// The memo [`operation_instance_type`] keeps for one audit: the computed
/// type of each operation site, per instance index.
type OperationTypeCache =
    std::cell::RefCell<BTreeMap<(usize, (String, crate::span::FileId, u32, u32)), Option<Ty>>>;

/// Computes what [`operation_instance_type`] answers, without the memo.
fn compute_operation_instance_type(
    sema: &SemaOutput,
    function: &str,
    span: Span,
    bindings: &BTreeMap<String, Ty>,
    instance: usize,
    cache: &OperationTypeCache,
) -> Option<Ty> {
    use crate::ast::BinaryOp;
    let operation = operation_value(sema, function, span)?;
    let resolve = |operand: &crate::sema::OpaqueOperand| -> Option<Ty> {
        if operand.literal {
            return None;
        }
        let cached = cache.borrow().get(&(instance, site_key(function, operand.span))).cloned();
        let ty = if let Some(known) = cached {
            known?
        } else if fallback_operation_value(sema, function, operand.span) {
            operation_instance_type(sema, function, operand.span, bindings, instance, cache)?
        } else {
            resolve_opaque_operand(sema, function, operand, bindings)
        };
        (!ty.is_unknown() && !ty.is_param()).then_some(ty)
    };
    let literal = Ty::i32_ty();
    let adapted_literal_result = |declared: &crate::sema::OpaqueOperand, ty: Ty| {
        let generic_float = declared.ty.is_param()
            && matches!(ty.kind, TyKind::Scalar(crate::ast::ScalarType::F32 | crate::ast::ScalarType::F64))
            && matches!(operation.op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div);
        (ty.is_integer() || generic_float).then_some(ty)
    };
    let (left, right) = match (operation.left.literal, operation.right.literal) {
        (true, true) => return None,
        (false, true) => {
            let left = resolve(&operation.left)?;
            if let Some(pointer) = crate::sema::pointer_arithmetic(operation.op, &left, &literal) {
                return Some(pointer);
            }
            return adapted_literal_result(&operation.left, left);
        }
        (true, false) => {
            let right = resolve(&operation.right)?;
            if matches!(operation.op, BinaryOp::Shl | BinaryOp::Shr) {
                // The concrete shift retains the left type. Its literal
                // takes the type of the resolved integer count.
                return right.is_integer().then_some(right);
            }
            if let Some(pointer) = crate::sema::pointer_arithmetic(operation.op, &literal, &right) {
                return Some(pointer);
            }
            return adapted_literal_result(&operation.right, right);
        }
        (false, false) => (resolve(&operation.left)?, resolve(&operation.right)?),
    };
    if crate::sema::rejected_arithmetic_operand(operation.op, &left, &right).is_some() {
        return None;
    }
    if let Some(pointer) = crate::sema::pointer_arithmetic(operation.op, &left, &right) {
        return Some(pointer);
    }
    if matches!(operation.op, BinaryOp::Shl | BinaryOp::Shr) {
        return Some(left);
    }
    crate::types::unify_numeric(&left, &right)
}

/// The per-site key the once-per-site audits deduplicate by.
fn site_key(function: &str, span: Span) -> (String, crate::span::FileId, u32, u32) {
    (function.to_owned(), span.file, span.start, span.end)
}

/// Re-applies the concrete comparison rules at each instance.
///
/// The declaration cannot judge a comparison while an operand still names a
/// type parameter or is a member read on one, so each instance resolves both
/// operands (a member read through its projection path) and applies the
/// rules the concrete comparison applies, in the same order:
///
/// - `E10222` when an operand does not support the operator (`==`/`!=` need
///   equality, the ordering operators a number), at that operand;
/// - for `==`/`!=`, `E10200` when the pair is a `bool` with an integer, which
///   TY-1 forbids, at the integer operand;
/// - for an ordering, `E10200` when two numeric operands do not unify, at the
///   left operand.
///
/// An operand whose type the declaration already knew was judged there, so a
/// verdict that lands on it adds nothing here. An integer literal takes the
/// type the concrete operator would give it, and its own record owns its fit
/// and its `bool` pairing. An operand that is an operation the instance
/// already rejected without a type (an operator its operands do not support)
/// is unknown there, which every comparison takes, so only the other operand
/// can still report; an operation rejected because its operands do not unify
/// keeps its left operand's type and is judged by it, as in the concrete
/// checker. An operand that is an operation the declaration typed with a
/// fallback (`(x + y) < z`) is judged in an ordering by the type the
/// instance computes for it, when it computes one. One comparison reports
/// once, at its first offending instance.
fn check_opaque_comparisons(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    rejected_arithmetic: &[RejectedOperation],
    cache: &OperationTypeCache,
    diagnostics: &mut Diagnostics,
) {
    let mut reported = BTreeSet::new();
    for comparison in &sema.opaque_comparisons {
        let Some(Callee::User(decl)) = program.callee(&comparison.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for (index, instance) in mono.instances().iter().enumerate() {
            if instance.function != comparison.function {
                continue;
            }
            let rejection = |operand: &crate::sema::OpaqueOperand| {
                rejected_arithmetic.iter().find(|entry| entry.is(index, operand.span))
            };
            let rejections = (rejection(&comparison.left), rejection(&comparison.right));
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let Some(report) = comparison_report(sema, comparison, &bindings, rejections, (index, cache)) else {
                continue;
            };
            if reported.insert(site_key(&comparison.function, comparison.left.span)) {
                diagnostics.push(report);
            }
            break;
        }
    }
}

/// The report one comparison owes at one instance, if any.
///
/// A rejected operand keeps the type the arithmetic audit gave it, or is
/// unknown when the rejection was untyped.
fn comparison_report(
    sema: &SemaOutput,
    comparison: &crate::sema::OpaqueComparison,
    bindings: &BTreeMap<String, Ty>,
    rejected: (Option<&RejectedOperation>, Option<&RejectedOperation>),
    (instance, cache): (usize, &OperationTypeCache),
) -> Option<Diagnostic> {
    let function = comparison.function.as_str();
    let resolve = |operand: &crate::sema::OpaqueOperand, rejection: Option<&RejectedOperation>| -> Ty {
        if let Some(entry) = rejection {
            return entry.result.clone().unwrap_or_else(Ty::unknown);
        }
        let ty = resolve_opaque_operand(sema, function, operand, bindings);
        // A literal takes an integer sibling's type and keeps its own `i32`
        // beside anything else, exactly as the concrete operator types it.
        if operand.literal && !ty.is_integer() {
            return Ty::i32_ty();
        }
        ty
    };
    // An operand that is an operation typed with a declaration fallback
    // (`(x + y) < z`) takes the type the instance computes for it, as the
    // concrete operator types `(a + b)`, whenever the instance computes one;
    // every rule below then judges that type.
    let computed = |operand: &crate::sema::OpaqueOperand, rejection: Option<&RejectedOperation>| {
        if let Some(entry) = rejection {
            return entry.result.clone();
        }
        if operand.literal || !fallback_operation_value(sema, function, operand.span) {
            return None;
        }
        operation_instance_type(sema, function, operand.span, bindings, instance, cache)
    };
    let left_computed = computed(&comparison.left, rejected.0);
    let right_computed = computed(&comparison.right, rejected.1);
    // An operand the declaration could not type: a type-parameter value, a
    // member read on an opaque base, or an operation whose type only the
    // instance computes, but not a literal and not an operation value left
    // with its fallback type.
    let open = |operand: &crate::sema::OpaqueOperand, computed: &Option<Ty>| {
        computed.is_some()
            || !operand.literal
                && (operand.ty.is_param() || operand.member.is_some())
                && !fallback_operation_value(sema, function, operand.span)
    };
    let left = left_computed.clone().unwrap_or_else(|| resolve(&comparison.left, rejected.0));
    let right = right_computed.clone().unwrap_or_else(|| resolve(&comparison.right, rejected.1));
    if let Some(left_rejected) = crate::sema::rejected_comparison_operand(comparison.op, &left, &right) {
        let (operand, ty, computed) = if left_rejected {
            (&comparison.left, &left, &left_computed)
        } else {
            (&comparison.right, &right, &right_computed)
        };
        // A verdict on an operand the declaration typed was reported there.
        if !open(operand, computed) {
            return None;
        }
        return Some(
            Diagnostic::error(
                "E10222",
                format!(
                    "operator '{}' is not defined for '{}'",
                    crate::sema::operator_spelling(comparison.op),
                    ty.display()
                ),
                operand.span,
            )
            .with_help("convert explicitly or use a supported operator"),
        );
    }
    match comparison.op {
        crate::ast::BinaryOp::Eq | crate::ast::BinaryOp::Ne => {
            let integer = if left.is_bool() && right.is_integer() {
                Some((&comparison.right, right))
            } else if right.is_bool() && left.is_integer() {
                Some((&comparison.left, left))
            } else {
                None
            };
            let (operand, integer_ty) = integer?;
            // The literal's own record reports this pairing.
            if operand.literal {
                return None;
            }
            Some(
                Diagnostic::error(
                    "E10200",
                    format!("cannot convert '{}' to 'bool' implicitly", integer_ty.display()),
                    operand.span,
                )
                .with_help("use an explicit cast `T(expr)`"),
            )
        }
        _ => {
            // A recovery type can settle an operand's family, but does not
            // justify a second numeric-pair report on a rejected value.
            if rejected.0.is_some() || rejected.1.is_some() {
                return None;
            }
            // Only a pair the declaration could not judge is judged here.
            let judged_here = open(&comparison.left, &left_computed) || open(&comparison.right, &right_computed);
            let typed = |operand: &crate::sema::OpaqueOperand, computed: &Option<Ty>| {
                computed.is_some() || !operand.literal && !fallback_operation_value(sema, function, operand.span)
            };
            // A literal beside a member read at a float member keeps its own
            // `i32`, as in the concrete `w.v < 1` and `1 > w.v`.
            let literal_pair = float_member_pairs_fitting_literal(
                sema,
                function,
                (&comparison.left, &left),
                (&comparison.right, &right),
            );
            if !(literal_pair
                || judged_here && typed(&comparison.left, &left_computed) && typed(&comparison.right, &right_computed))
            {
                return None;
            }
            if !crate::sema::ordering_pair_rejected(&left, &right) {
                return None;
            }
            Some(conversion_rejected(&left, &right, comparison.left.span))
        }
    }
}

/// Re-applies the concrete `-` and `~` rules at each instance.
///
/// The declaration accepts a negation or a complement whose operand is a
/// type-parameter value or a member read on one; each instance resolves the
/// operand and reports `E10222` at it when the substituted type has no such
/// operator (`-` needs a number, `~` an integer), exactly as the concrete
/// expression does. An operand that is an operation the instance already
/// rejected without a type (any operator its operands do not support) adds no
/// report; an operation rejected because its operands do not unify keeps its
/// left operand's type and is judged by it. An operation value typed with a
/// declaration fallback (`~(x + y)`) is judged by the type the instance
/// computes for it, and is not judged when the instance computes none. One
/// site reports once, at its first offending instance.
fn check_opaque_unaries(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    rejected_arithmetic: &[RejectedOperation],
    cache: &OperationTypeCache,
    diagnostics: &mut Diagnostics,
) {
    let mut reported = BTreeSet::new();
    for unary in &sema.opaque_unaries {
        let Some(Callee::User(decl)) = program.callee(&unary.function) else {
            continue;
        };
        let operation = operation_value(sema, &unary.function, unary.operand.span);
        let params = type_param_names(&decl.type_params);
        for (index, instance) in mono.instances().iter().enumerate() {
            if instance.function != unary.function {
                continue;
            }
            let rejection = rejected_arithmetic.iter().find(|entry| entry.is(index, unary.operand.span));
            if rejection.is_some_and(|entry| entry.result.is_none()) {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            // An operation value typed with a declaration fallback is judged
            // by the type the instance computes for it, when it computes one.
            let operand = if let Some(result) = rejection.and_then(|entry| entry.result.as_ref()) {
                result.clone()
            } else if operation.is_some() {
                match operation_instance_type(sema, &unary.function, unary.operand.span, &bindings, index, cache) {
                    Some(computed) => computed,
                    None => continue,
                }
            } else {
                resolve_opaque_operand(sema, &unary.function, &unary.operand, &bindings)
            };
            if !crate::sema::rejected_unary_operand(unary.op, &operand) {
                continue;
            }
            if reported.insert(site_key(&unary.function, unary.operand.span)) {
                diagnostics.push(
                    Diagnostic::error(
                        "E10222",
                        format!(
                            "operator '{}' is not defined for '{}'",
                            crate::sema::unary_operator_spelling(unary.op),
                            operand.display()
                        ),
                        unary.operand.span,
                    )
                    .with_help("convert explicitly or use a supported operator"),
                );
            }
            break;
        }
    }
}

/// Re-applies the concrete condition rule at each instance.
///
/// The declaration accepts a condition whose operand is a type-parameter
/// value or a member read on one; each instance resolves the operand and
/// reports `E10218` at it when the substituted type is not `bool`, exactly as
/// the concrete condition does. An operand that is an arithmetic, bitwise, or
/// shift value is judged by what the concrete operator gives it, whatever
/// type the declaration fell back to: an operation the instance rejected
/// without a type adds no report, an operation rejected because its operands
/// do not unify keeps its left operand's type, and an accepted operation yields a number or a
/// pointer, which is never a `bool`. One site reports once, at its first
/// offending instance.
fn check_opaque_conditions(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    rejected_arithmetic: &[RejectedOperation],
    cache: &OperationTypeCache,
    diagnostics: &mut Diagnostics,
) {
    let mut reported = BTreeSet::new();
    for condition in &sema.opaque_conditions {
        let Some(Callee::User(decl)) = program.callee(&condition.function) else {
            continue;
        };
        let operation = operation_value(sema, &condition.function, condition.value);
        let params = type_param_names(&decl.type_params);
        for (index, instance) in mono.instances().iter().enumerate() {
            if instance.function != condition.function {
                continue;
            }
            let rejection = rejected_arithmetic
                .iter()
                .find(|entry| entry.is(index, condition.value));
            if rejection.is_some_and(|entry| entry.result.is_none()) {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let operand = match (operation, rejection) {
                // An operation rejected because its operands do not unify
                // keeps its left operand's type; an accepted one is a number
                // or a pointer.
                (_, Some(entry)) => entry.result.clone().unwrap_or_else(Ty::unknown),
                (Some(_), None) => operation_instance_type(
                    sema, &condition.function, condition.value, &bindings, index, cache,
                )
                .unwrap_or_else(Ty::unknown),
                (None, _) => resolve_opaque_operand(sema, &condition.function, &condition.operand, &bindings),
            };
            if operand.is_bool() || operand.is_unknown() || operand.is_param() {
                continue;
            }
            if reported.insert(site_key(&condition.function, condition.operand.span)) {
                diagnostics.push(
                    Diagnostic::error("E10218", "condition must be 'bool'", condition.operand.span)
                        .with_help("compare explicitly, for example `x != 0`"),
                );
            }
            break;
        }
    }
}

/// Judges deferred messages at the first instance that rejects each site.
/// A bare generic dot receiver must pass the condition rule first. Flow
/// narrowing comes from the declaration's ordinary ownership walk.
fn check_intrinsic_messages(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    rejected_arithmetic: &[RejectedOperation],
    cache: &OperationTypeCache,
    narrowing: &BTreeMap<crate::sema::IntrinsicMessageSite, bool>,
    diagnostics: &mut Diagnostics,
) {
    for (site, message) in &sema.opaque_intrinsic_messages {
        let Some(Callee::User(decl)) = program.callee(&message.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        let operation = operation_value(sema, &message.function, message.value);
        for (index, instance) in mono.instances().iter().enumerate() {
            if instance.function != message.function {
                continue;
            }
            let rejection = rejected_arithmetic.iter().find(|entry| entry.is(index, message.value));
            if rejection.is_some_and(|entry| entry.result.is_none()) {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            if message.condition.as_ref().is_some_and(|ty| !crate::types::substitute(ty, &bindings).is_bool()) {
                continue;
            }
            let ty = match (operation, rejection) {
                (_, Some(entry)) => entry.result.clone().unwrap_or_else(Ty::unknown),
                (Some(_), None) => operation_instance_type(
                    sema, &message.function, message.value, &bindings, index, cache,
                )
                .unwrap_or_else(Ty::unknown),
                (None, _) => resolve_opaque_operand(sema, &message.function, &message.operand, &bindings),
            };
            if let Some(diagnostic) = crate::sema::intrinsic_message_type_error(&ty, message.allows_raw, message.operand.span) {
                diagnostics.push(diagnostic);
                break;
            }
            if ty.nullable && !ty.is_unknown() && !ty.is_param() && narrowing.get(site) == Some(&false) {
                diagnostics.push(
                    Diagnostic::error(
                        "E10010",
                        format!("value '{}' may be null here", message.name),
                        message.operand.span,
                    )
                    .with_help("check `!= null` before the use"),
                );
                break;
            }
        }
    }
}

/// Re-applies the concrete `switch` scrutinee rule at each instance.
///
/// The declaration accepts a scrutinee whose type is a type parameter or a
/// member read on one; each instance resolves it and reports `E10222` at it
/// when the substituted type is not an integer, an enum, or `bool`, exactly
/// as the concrete `switch` does. An arithmetic, bitwise, or shift value is
/// judged by what the concrete operator gives it: an operation the instance
/// rejected without a type adds no report and leaves the labels unjudged,
/// one rejected because its operands
/// do not unify keeps its left operand's type, and an accepted one has a
/// non-integer type when any of its written operands has one (only the left
/// operand for a shift). An operand that is itself a recorded operation
/// (`(c.v + c.w) + c.v`) takes that operation's type the same way. One site
/// reports once, at its first offending instance.
///
/// Returns the `case` labels of every instance whose scrutinee is rejected,
/// so their deferred conversions are not judged there.
fn check_opaque_switches(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    rejected_arithmetic: &[RejectedOperation],
    diagnostics: &mut Diagnostics,
) -> Vec<RejectedOperation> {
    let open = |ty: &Ty| ty.is_unknown() || ty.is_param();
    let mut unjudged_labels = Vec::new();
    let mut reported = BTreeSet::new();
    for switch in &sema.opaque_switches {
        let Some(Callee::User(decl)) = program.callee(&switch.function) else {
            continue;
        };
        let operation = operation_value(sema, &switch.function, switch.value);
        let params = type_param_names(&decl.type_params);
        for (index, instance) in mono.instances().iter().enumerate() {
            if instance.function != switch.function {
                continue;
            }
            let rejection = |span| rejected_arithmetic.iter().find(|entry| entry.is(index, span));
            let scrutinee_rejection = rejection(switch.value);
            // An operation the instance rejected without a type has already
            // reported; as in the concrete `switch`, its labels are not
            // judged against it.
            let unjudged = |unjudged_labels: &mut Vec<RejectedOperation>| {
                unjudged_labels.extend(switch.labels.iter().map(|&span| RejectedOperation {
                    instance: index,
                    span,
                    result: None,
                }));
            };
            if scrutinee_rejection.is_some_and(|entry| entry.result.is_none()) {
                unjudged(&mut unjudged_labels);
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let recovered = |span| {
                rejection(span).map(|entry| entry.result.clone().unwrap_or_else(Ty::unknown))
            };
            let scrutinee = match (operation, scrutinee_rejection) {
                (_, Some(entry)) => entry.result.clone().unwrap_or_else(Ty::unknown),
                (Some(operation), None) => {
                    let shaped = switch
                        .shape
                        .as_ref()
                        .map(|shape| scrutinee_shape_type(sema, &switch.function, shape, &bindings, &recovered, 0))
                        .filter(|ty| !open(ty));
                    shaped.unwrap_or_else(|| {
                        switch_operation_type(sema, &switch.function, operation, &bindings, &recovered, 0)
                    })
                }
                (None, None) if switch.shape.is_some() => {
                    let shape = switch.shape.as_ref().expect("a recorded shape");
                    scrutinee_shape_type(sema, &switch.function, shape, &bindings, &recovered, 0)
                }
                (None, _) => resolve_opaque_operand(sema, &switch.function, &switch.operand, &bindings),
            };
            if open(&scrutinee) || is_switchable(&scrutinee) {
                continue;
            }
            unjudged(&mut unjudged_labels);
            if reported.insert(site_key(&switch.function, switch.operand.span)) {
                let shown = if crate::types::is_null_shaped(&scrutinee) {
                    "null".to_owned()
                } else {
                    scrutinee.display()
                };
                diagnostics.push(
                    Diagnostic::error(
                        "E10222",
                        format!("operator 'switch' is not defined for '{shown}'"),
                        switch.operand.span,
                    )
                    .with_help("switch on an integer, an enum, or `bool`; compare other values with `if`"),
                );
            }
        }
    }
    unjudged_labels
}

/// The type a recorded scrutinee shape has at one instance, as the concrete
/// scrutinee is typed: a call takes its callee's return type with the type
/// arguments its argument types bind, a conditional the type both arms
/// agree on, a negation and an index their operand's (element) type, and an
/// operation the type [`switch_operation_type`] gives it. Anything still
/// open, or deeper than the recorded shape's limit, stays unknown.
fn scrutinee_shape_type(
    sema: &SemaOutput,
    function: &str,
    shape: &crate::sema::ScrutineeShape,
    bindings: &BTreeMap<String, Ty>,
    recovered: &impl Fn(Span) -> Option<Ty>,
    depth: usize,
) -> Ty {
    use crate::sema::ScrutineeShape as Shape;
    if depth >= crate::sema::SCRUTINEE_SHAPE_DEPTH_LIMIT {
        return Ty::unknown();
    }
    let open = |ty: &Ty| ty.is_unknown() || crate::types::contains_param(ty);
    let inner = |shape: &Shape| scrutinee_shape_type(sema, function, shape, bindings, recovered, depth + 1);
    match shape {
        Shape::Typed(ty) => crate::types::substitute(ty, bindings),
        Shape::Operand(operand) => switch_operand_type(sema, function, operand, bindings, recovered, depth),
        Shape::Literal | Shape::Unknown => Ty::unknown(),
        Shape::Negate(operand) => inner(operand),
        Shape::Index(base) => match inner(base) {
            ty if matches!(ty.kind, TyKind::Array { .. }) => ty.iterated_element(),
            ty if matches!(ty.kind, TyKind::Str | TyKind::StaticStr | TyKind::CString) => Ty::scalar(crate::ast::ScalarType::U8),
            _ => Ty::unknown(),
        },
        Shape::Conditional(then_value, else_value) => {
            let (then_ty, else_ty) = (inner(then_value), inner(else_value));
            if open(&then_ty) || open(&else_ty) {
                return Ty::unknown();
            }
            if then_ty == else_ty {
                return then_ty;
            }
            crate::types::unify_numeric(&then_ty, &else_ty).unwrap_or(then_ty)
        }
        Shape::Arithmetic { span, shift, left, right } => {
            // An operation the arithmetic audit rejected at this instance
            // keeps the type the concrete checker recovers for it.
            if let Some(ty) = recovered(*span) {
                return ty;
            }
            let written: Vec<Ty> = [left, right]
                .into_iter()
                .take(if *shift { 1 } else { 2 })
                .filter(|operand| !matches!(***operand, Shape::Literal))
                .map(|operand| inner(operand))
                .collect();
            if written.is_empty() || written.iter().any(open) {
                return Ty::unknown();
            }
            written.into_iter().find(|ty| !is_switchable(ty)).unwrap_or_else(Ty::i32_ty)
        }
        Shape::Call { type_params, params, returns, args } => {
            if type_params.is_empty() {
                return returns.clone();
            }
            // Only the arguments at parameters that mention a type parameter
            // bind it; the others keep their declared parameter type.
            // A literal takes the type the other arguments bind, as in the
            // call's own inference, so it binds nothing here.
            let mut bound_params = Vec::with_capacity(args.len());
            let mut arg_types = Vec::with_capacity(args.len());
            for (param, arg) in params.iter().zip(args) {
                if !crate::types::contains_param(param) || matches!(arg, Shape::Literal) {
                    continue;
                }
                let ty = inner(arg);
                if open(&ty) {
                    return Ty::unknown();
                }
                bound_params.push(param.clone());
                arg_types.push(ty);
            }
            let params = &bound_params;
            match crate::sema::call::infer_type_args(type_params, params, &arg_types) {
                Some(inferred) => {
                    let callee_bindings = crate::types::instance_bindings(type_params, &inferred);
                    let ty = crate::types::substitute(returns, &callee_bindings);
                    if open(&ty) { Ty::unknown() } else { ty }
                }
                None => Ty::unknown(),
            }
        }
    }
}

/// True when a value of `ty` may be a concrete `switch` scrutinee: an
/// integer, an enum, or `bool`.
fn is_switchable(ty: &Ty) -> bool {
    ty.is_integer() || ty.is_bool() || matches!(ty.kind, TyKind::Enum(_))
}

/// The type an accepted arithmetic, bitwise, or shift operation gives its
/// value at one instance, as far as the `switch` rule needs it: the first
/// written operand (only the left one for a shift) that is not an integer,
/// an enum, or `bool`, else `i32`; unknown while an operand is still open.
/// A literal operand takes its sibling's type, so it decides nothing. A
/// rejected inner operand keeps the type recorded by the arithmetic audit.
fn switch_operation_type(
    sema: &SemaOutput,
    function: &str,
    operation: &crate::sema::OpaqueArithmetic,
    bindings: &BTreeMap<String, Ty>,
    recovered: &impl Fn(Span) -> Option<Ty>,
    depth: usize,
) -> Ty {
    let shift = matches!(operation.op, crate::ast::BinaryOp::Shl | crate::ast::BinaryOp::Shr);
    let written: Vec<Ty> = [&operation.left, &operation.right]
        .into_iter()
        .take(if shift { 1 } else { 2 })
        .filter(|operand| !operand.literal)
        .map(|operand| switch_operand_type(sema, function, operand, bindings, recovered, depth))
        .collect();
    if written.iter().any(|ty| ty.is_unknown() || ty.is_param()) {
        return Ty::unknown();
    }
    written
        .into_iter()
        .find(|ty| !is_switchable(ty))
        .unwrap_or_else(Ty::i32_ty)
}

/// The type one operand of a recorded operation has at one instance, for the
/// `switch` rule: use the audit's recovery type first, then the operand's
/// own resolution or the type of its inner operation. A chain deeper than
/// [`RAW_CAST_OPERAND_DEPTH_LIMIT`] stays unknown.
fn switch_operand_type(
    sema: &SemaOutput,
    function: &str,
    operand: &crate::sema::OpaqueOperand,
    bindings: &BTreeMap<String, Ty>,
    recovered: &impl Fn(Span) -> Option<Ty>,
    depth: usize,
) -> Ty {
    if let Some(ty) = recovered(operand.span) {
        return ty;
    }
    let ty = resolve_opaque_operand(sema, function, operand, bindings);
    if !ty.is_unknown() || operand.member.is_some() || depth >= RAW_CAST_OPERAND_DEPTH_LIMIT {
        return ty;
    }
    match operation_value(sema, function, operand.span) {
        Some(inner) => switch_operation_type(sema, function, inner, bindings, recovered, depth + 1),
        None => ty,
    }
}

/// Re-applies the null rule to a literal-null comparison at each instance.
///
/// The declaration cannot tell whether a still-open sibling substitutes to a
/// null-capable type, so a left-literal `null == x` / `null != x` against a
/// parameter stays legal there. Each instance substitutes the sibling: a
/// null-capable type accepts the comparison, and any other concrete type
/// reports E10012 at the null, exactly as the concrete spelling does. The
/// right-literal `x == null` / `x != null` narrowing form is not recorded. The
/// site reports once.
fn check_opaque_null_comparisons(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    diagnostics: &mut Diagnostics,
) {
    let mut reported = BTreeSet::new();
    for requirement in &sema.opaque_null_comparisons {
        let Some(Callee::User(decl)) = program.callee(&requirement.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for instance in mono.instances() {
            if instance.function != requirement.function {
                continue;
            }
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let other = crate::types::substitute(&requirement.other_ty, &bindings);
            if other.is_unknown()
                || other.is_param()
                || crate::types::contains_param(&other)
            {
                continue;
            }
            if crate::borrow::is_nullable_capable(&other) {
                continue;
            }
            let key = (
                requirement.function.clone(),
                requirement.null_span.file,
                requirement.null_span.start,
                requirement.null_span.end,
            );
            if reported.insert(key) {
                diagnostics.push(
                    Diagnostic::error(
                        "E10012",
                        "'null' is not allowed here",
                        requirement.null_span,
                    )
                    .with_help("declare the type `T?` or avoid the empty state"),
                );
            }
            break;
        }
    }
}

/// Reports the null rule for an inferred conditional arm.
///
/// With no written destination the sibling supplies the context. The shared
/// settlement classifies the pair: a bare-null view/`raw`/`cstring`/slice is
/// the empty state, a handle/`Box` is nullable and is judged at the use, and a
/// concrete scalar or struct cannot hold the null, so the arm reports E10012.
/// A still-open pair defers.
fn settled_null_conditional_report(
    arm: &Ty,
    sibling: &Ty,
    span: Span,
    diagnostics: &mut Diagnostics,
) -> bool {
    if !matches!(
        crate::types::settle_null_arm(arm, sibling),
        Some(crate::types::NullArmSettlement::NotAllowed)
    ) {
        return false;
    }
    diagnostics.push(
        Diagnostic::error("E10012", "'null' is not allowed here", span)
            .with_help("declare the type `T?` or avoid the empty state"),
    );
    true
}

/// Reports the frozen judgment for a value whose conversion was deferred.
///
/// The declaration records a value whose type mentions a type parameter or is
/// the null shape; at each instance the resolved source and destination face
/// the ordinary judgment — the null shape at a concrete destination reports
/// the null rule, and any other pair that the frozen table does not convert
/// implicitly reports the conversion. One site reports once, at its first
/// offending instance; a legal instance reports nothing.
fn check_deferred_conversions(
    program: &ProgramInfo,
    sema: &SemaOutput,
    mono: &Monomorphization,
    rejected_arithmetic: &[RejectedOperation],
    diagnostics: &mut Diagnostics,
) {
    for conversion in &sema.opaque_conversions {
        let Some(Callee::User(decl)) = program.callee(&conversion.function) else {
            continue;
        };
        let params = type_param_names(&decl.type_params);
        for (index, instance) in mono.instances().iter().enumerate() {
            if instance.function != conversion.function {
                continue;
            }
            // A value that is an operation this instance already rejected
            // has no type the concrete expression would convert, so it adds
            // no second report.
            if rejected_arithmetic.iter().any(|entry| entry.is(index, conversion.span)) {
                continue;
            }
            // A literal beside an operation the instance rejected without a
            // type has no operand type to take, so, as in the concrete
            // checker, it keeps its own `i32`: only its fit there is judged.
            let sibling_untyped = conversion.sibling.is_some_and(|sibling| {
                rejected_arithmetic
                    .iter()
                    .any(|entry| entry.is(index, sibling) && entry.result.is_none())
            });
            // The instance's bindings include the element placeholder
            // (`#element of T`), so a source written as an element of the
            // opaque parameter resolves to the substituted argument's element
            // before the conversion is judged, exactly as the concrete read
            // would report it.
            let bindings = crate::types::instance_bindings(&params, &instance.args);
            let expected = match &conversion.expected_member {
                Some((member, read)) => opaque_member_type(sema, &conversion.function, *read, member, &bindings),
                None => crate::types::substitute(&conversion.expected, &bindings),
            };
            if crate::types::contains_param(&expected) || expected.is_void() {
                continue;
            }
            // The inner negation of `- -literal` is judged at a float instance
            // only; anywhere else the whole operand is an `i32` value.
            let float_instance =
                matches!(expected.kind, TyKind::Scalar(scalar) if crate::types::is_float_scalar(scalar));
            if conversion.float_only && !float_instance {
                continue;
            }
            // A nullable borrow slot's report belongs to the out-slot place
            // duty; every other instance keeps the ordinary conversion report.
            if conversion.borrow_slot && expected.nullable {
                continue;
            }
            let source = crate::types::substitute(&conversion.source, &bindings);
            let report = match conversion.operand {
                // A literal beside a member read keeps its own `i32` type, so
                // an arithmetic or ordering operand that does not fit it is
                // reported at a float member as at any other: the emitted
                // operation still computes through the literal's type.
                // At a float instance the literal is still emitted through
                // its own `i32` when it is negated, and beside a member read
                // in arithmetic or ordering, so there it must fit `i32` as in
                // the concrete twin; a positive literal beside a bare
                // parameter, or compared by `==`, is taken by its value.
                Some(operand) if matches!(expected.kind, TyKind::Scalar(scalar) if crate::types::is_float_scalar(scalar)) => {
                    let beside_member_arithmetic =
                        conversion.expected_member.is_some() && operand == crate::sema::LiteralOperand::Other;
                    match conversion.literal.as_ref() {
                        // Beside a member read the literal keeps its own
                        // default type, so its default fit (a hex or binary
                        // literal may use the full unsigned width) decides.
                        Some(ConversionLiteral::Int(_)) if beside_member_arithmetic => {
                            (!conversion.fits_default).then(|| {
                                Diagnostic::error("E10202", "literal does not fit 'i32'", conversion.span)
                                    .with_help("use a wider type or a hex/binary form")
                            })
                        }
                        Some(literal @ ConversionLiteral::Int(value)) if *value < i128::from(i32::MIN) => {
                            literal_destination_report(&source, &Ty::i32_ty(), conversion.span, literal)
                        }
                        _ => None,
                    }
                }
                Some(operand) => literal_operand_report(
                    &source,
                    &expected,
                    conversion.span,
                    conversion.literal.as_ref(),
                    operand,
                ),
                None => deferred_conversion_report(
                    &source,
                    &expected,
                    conversion.span,
                    conversion.literal.as_ref(),
                ),
            };
            let report = match (sibling_untyped, conversion.literal.as_ref()) {
                (false, _) => report,
                (true, Some(ConversionLiteral::Int(_))) => (!conversion.fits_default).then(|| {
                    Diagnostic::error("E10202", "literal does not fit 'i32'", conversion.span)
                        .with_help("use a wider type or a hex/binary form")
                }),
                (true, _) => None,
            };
            let Some(report) = report else {
                continue;
            };
            diagnostics.push(report);
            break;
        }
    }
}

/// The report for an integer literal written next to a type-parameter
/// operand, at one instance's resolved type.
///
/// The literal took the parameter's type, so it is judged exactly where its
/// concrete twin would be: an integer instance checks the literal's fit, a
/// `bool` instance rejects the pairing of `==` and `!=` with an integer
/// (TY-1), and every other instance (a float compares the literal by value,
/// an enum, a pointer) adds no report of its own.
fn literal_operand_report(
    source: &Ty,
    expected: &Ty,
    span: Span,
    literal: Option<&ConversionLiteral>,
    operand: crate::sema::LiteralOperand,
) -> Option<Diagnostic> {
    let literal = literal?;
    if expected.is_integer() {
        return literal_destination_report(source, expected, span, literal);
    }
    if expected.is_bool() && operand == crate::sema::LiteralOperand::Equality {
        return Some(conversion_rejected(source, expected, span));
    }
    None
}

/// The frozen report for one deferred value at its resolved destination.
///
/// `None` means the pair is legal: the null shape fits a nullable destination,
/// an unresolved source keeps the accepted path, a numeric literal takes a
/// scalar destination's type through the frozen widenings, and every other
/// pair converts implicitly. The null shape reports the null rule because it
/// has no concrete value surface to convert; every other rejected pair reports
/// the frozen conversion.
fn deferred_conversion_report(
    source: &Ty,
    expected: &Ty,
    span: Span,
    literal: Option<&ConversionLiteral>,
) -> Option<Diagnostic> {
    if crate::types::is_null_shaped(source) {
        if expected.nullable || expected.is_unknown() {
            return None;
        }
        return Some(
            Diagnostic::error("E10012", "'null' is not allowed here", span)
                .with_help("declare the type `T?` or avoid the empty state"),
        );
    }
    if source.is_unknown() || crate::types::contains_param(source) {
        return None;
    }
    // A literal takes the destination's type exactly where its concrete twin
    // converts, so the written value judges the resolved scalar.
    if let Some(literal) = literal {
        return literal_destination_report(source, expected, span, literal);
    }
    if crate::types::implicit_conversion(source, expected) {
        return None;
    }
    Some(conversion_rejected(source, expected, span))
}

/// The frozen report for one literal at its resolved destination.
///
/// An integer literal at an integer scalar must fit — a value outside the
/// destination's range reports the literal-fit rule, exactly as the concrete
/// spelling does — a float literal widens to `f32`/`f64`, and a cross-kind
/// pair reports the frozen conversion.
fn literal_destination_report(
    source: &Ty,
    expected: &Ty,
    span: Span,
    literal: &ConversionLiteral,
) -> Option<Diagnostic> {
    let TyKind::Scalar(scalar) = &expected.kind else {
        return Some(conversion_rejected(source, expected, span));
    };
    match literal {
        ConversionLiteral::Int(value) => {
            if !crate::types::is_integer_scalar(*scalar) {
                return Some(conversion_rejected(source, expected, span));
            }
            if crate::types::int_fits(*value, *scalar) {
                return None;
            }
            Some(
                Diagnostic::error(
                    "E10202",
                    format!("literal does not fit '{}'", expected.display()),
                    span,
                )
                .with_help("use a wider type or a hex/binary form"),
            )
        }
        ConversionLiteral::Float(_) => {
            if crate::types::is_float_scalar(*scalar) {
                None
            } else {
                Some(conversion_rejected(source, expected, span))
            }
        }
    }
}

/// The frozen conversion report for one rejected pair.
fn conversion_rejected(source: &Ty, expected: &Ty, span: Span) -> Diagnostic {
    Diagnostic::error(
        "E10200",
        format!(
            "cannot convert '{}' to '{}' implicitly",
            source.display(),
            expected.display()
        ),
        span,
    )
    .with_help("use an explicit cast `T(expr)`")
}

/// True when a value-form member resolves on the substituted type.
///
/// The dispatch mirrors the value-form checker's own rules: a struct field
/// (which wins over everything else, including a field named `len`), an enum
/// member, a member reached through a `raw` pointer to a struct, and the
/// structural `.len` a fixed array, a slice, a `str`, or a `static str` value
/// carries. Every other kind has no member surface.
fn projection_resolves(sema: &SemaOutput, ty: &Ty, name: &str) -> bool {
    match &ty.kind {
        TyKind::Struct(..) => sema.table.instance_field(ty, name).is_some(),
        // A value-form enum member has no member surface at any substitution:
        // the frozen table spells the member `Type.MEMBER`, so the instance
        // reports the unknown member exactly as the concrete read would.
        TyKind::Enum(_) => false,
        TyKind::Raw(inner) => match &inner.kind {
            TyKind::Struct(..) => sema.table.instance_field(inner, name).is_some(),
            TyKind::Raw(_) => projection_resolves(sema, inner, name),
            // A raw pointer to a view still implies one dereference, so the
            // view's ABI members remain reachable exactly as the concrete
            // `raw str` / `raw u8[]` spelling accepts them.
            TyKind::Str | TyKind::StaticStr | TyKind::Array { .. } => {
                projection_resolves(sema, inner, name)
            }
            _ => false,
        },
        // A view's ABI members are its pointer and its element count; only a
        // dynamic extent is a view, so a fixed array keeps its base
        // unknown-member report.
        TyKind::Array { extents, .. } => {
            name == "len" || (name == "ptr" && extents.iter().any(|extent| extent.is_none()))
        }
        TyKind::Str | TyKind::StaticStr => name == "len" || name == "ptr",
        _ => false,
    }
}
