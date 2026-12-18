//! Concrete-instance lowering of type-dependent IR descriptors.
//!
//! A generic declaration lowers once into a shared graph; its concrete
//! instances substitute the type facts that depend on the instance. This
//! module is the single pass that turns those descriptors into ordinary IR
//! facts and plan records for each prepared body before verification and
//! emission. The check decision pass already runs per site; later lowering
//! extends this pass with the remaining concrete forms.

use super::{BodyPlan, PlanningError};
use crate::ir::concrete::{for_each_operand, ConcreteBody, OperandSite, Position};
use crate::ir::{Function, LenForm, LiftedSpecialization, SliceForm, Statement, TextForm, ValueKind, TemplatePart};

/// Resolves the concrete-instance descriptors of one prepared body into its
/// plan.
///
/// The shared graph stays unchanged; all concrete decisions are recorded in
/// the body plan or expanded into ordinary plan records.
///
/// # Errors
///
/// Returns an unresolved-type planning error when a descriptor needs a
/// concrete fact the instance cannot supply.
pub(super) fn lower_body(
    graph: &Function,
    body: &ConcreteBody,
    plan: &mut BodyPlan,
    lifted: &[LiftedSpecialization],
) -> Result<(), PlanningError> {
    let mut len_forms: Vec<(OperandSite, LenForm)> = Vec::new();
    for_each_operand(graph, |site, value| {
        let ValueKind::Len {
            value: inner,
            form: LenForm::Unresolved,
        } = &value.kind
        else {
            return;
        };
        let mut inner_site = site.clone();
        inner_site.path.push(0);
        let ty = body
            .operand_type(&inner_site)
            .cloned()
            .unwrap_or_else(|| crate::types::substitute(&inner.ty, body.substitution()));
        len_forms.push((site.clone(), LenForm::for_type(&ty)));
    });
    for (site, form) in len_forms {
        plan.set_len_form(site, form);
    }
    let mut slice_forms: Vec<(OperandSite, SliceForm)> = Vec::new();
    for_each_operand(graph, |site, value| {
        let ValueKind::SliceView {
            source,
            form: SliceForm::Unresolved,
            ..
        } = &value.kind
        else {
            return;
        };
        let mut source_site = site.clone();
        source_site.path.push(0);
        let ty = body
            .operand_type(&source_site)
            .cloned()
            .unwrap_or_else(|| crate::types::substitute(&source.ty, body.substitution()));
        slice_forms.push((site.clone(), SliceForm::for_type(&ty)));
    });
    for (site, form) in slice_forms {
        plan.set_slice_form(site, form);
    }
    let mut text_forms: Vec<(OperandSite, TextForm)> = Vec::new();
    let mut template_forms: Vec<(OperandSite, TextForm)> = Vec::new();
    let mut box_allocs: Vec<(OperandSite, String)> = Vec::new();
    for_each_operand(graph, |site, value| {
        if let ValueKind::Call { callee, type_args, args, .. } = &value.kind {
            if callee == "cl_box_alloc__" {
                let element = type_args
                    .first()
                    .map(|ty| crate::types::substitute(ty, body.substitution()))
                    .unwrap_or_else(crate::types::Ty::unknown);
                box_allocs.push((
                    site.clone(),
                    format!("cl_box_alloc__{}", crate::types::type_key(&element)),
                ));
            }
            if callee == "cl_text" {
                let arg = args.first();
                let mut arg_site = site.clone();
                arg_site.path.push(0);
                let ty = body
                    .operand_type(&arg_site)
                    .cloned()
                    .or_else(|| arg.map(|arg| crate::types::substitute(&arg.ty, body.substitution())))
                    .unwrap_or_else(crate::types::Ty::unknown);
                text_forms.push((site.clone(), TextForm::for_type(&ty)));
            }
        }
        if let ValueKind::TemplateBuild(pieces) = &value.kind {
            let mut placeholder = 0u32;
            for piece in pieces {
                let TemplatePart::Placeholder { value: inner, .. } = piece else {
                    continue;
                };
                let mut inner_site = site.clone();
                inner_site.path.push(placeholder);
                placeholder += 1;
                let ty = body
                    .operand_type(&inner_site)
                    .cloned()
                    .unwrap_or_else(|| crate::types::substitute(&inner.ty, body.substitution()));
                template_forms.push((inner_site, TextForm::for_type(&ty)));
            }
        }
    });
    for (site, form) in text_forms {
        plan.set_text_form(site, form);
    }
    for (site, form) in template_forms {
        plan.set_template_form(site, form);
    }
    for (site, callee) in box_allocs {
        plan.set_box_alloc_callee(site, callee);
    }
    let closure_suffix = |site: usize| -> String {
        let Some(key) = body.key() else {
            return String::new();
        };
        let specialized = lifted.iter().any(|specialization| {
            specialization.site == site
                && specialization
                    .args
                    .iter()
                    .map(crate::types::type_key)
                    .collect::<Vec<_>>()
                    .join("_")
                    == key
        });
        if specialized {
            format!("__{key}")
        } else {
            String::new()
        }
    };
    let mut call_forms: Vec<(OperandSite, crate::ir::actions::CallForm)> = Vec::new();
    let mut closure_forms: Vec<(OperandSite, crate::ir::actions::ClosureForm)> = Vec::new();
    let param_is_closure = |name: &str| {
        graph
            .params
            .iter()
            .position(|param| param.name == name)
            .and_then(|index| body.param_types().get(index))
            .is_some_and(|ty| matches!(ty.kind, crate::types::TyKind::Closure(_)))
    };
    let binding_is_func = |name: &str| {
        graph
            .locals
            .iter()
            .position(|local| local.name == name)
            .and_then(|index| body.local_types().get(index))
            .is_some_and(|ty| matches!(ty.kind, crate::types::TyKind::Func(_)))
            || graph
                .params
                .iter()
                .position(|param| param.name == name)
                .and_then(|index| body.param_types().get(index))
                .is_some_and(|ty| matches!(ty.kind, crate::types::TyKind::Func(_)))
    };
    let call_form = |callee: &str, has_receiver: bool| {
        if has_receiver {
            crate::ir::actions::CallForm::FuncValue
        } else if param_is_closure(callee) {
            crate::ir::actions::CallForm::ClosureParam
        } else if binding_is_func(callee) {
            crate::ir::actions::CallForm::FuncValue
        } else {
            crate::ir::actions::CallForm::Named
        }
    };
    for (block_id, block) in graph.blocks.iter().enumerate() {
        for (index, instr) in block.statements.iter().enumerate() {
            if let Statement::Call { callee, receiver, .. } = &instr.statement {
                call_forms.push((
                    OperandSite {
                        block: block_id,
                        position: Position::Statement(index),
                        path: Vec::new(),
                    },
                    call_form(callee, receiver.is_some()),
                ));
            }
        }
    }
    for_each_operand(graph, |site, value| {
        match &value.kind {
            ValueKind::Call {
                callee, receiver, ..
            } => {
                call_forms.push((site.clone(), call_form(callee, receiver.is_some())));
            }
            ValueKind::ClosureCall { callable, .. } => {
                let form = if matches!(callable.kind, ValueKind::Closure { .. }) {
                    crate::ir::actions::CallForm::ClosureLiteral
                } else {
                    crate::ir::actions::CallForm::ClosureValue
                };
                call_forms.push((site.clone(), form));
            }
            ValueKind::Closure { site: lambda, captures } => {
                let suffix = closure_suffix(*lambda);
                let symbol = format!("cl_lambda_{lambda}{suffix}");
                let (closure_type, environment_type) = if captures.is_empty() {
                    (None, None)
                } else {
                    (
                        Some(format!("ClClosure_{lambda}{suffix}")),
                        Some(format!("ClEnv_{lambda}{suffix}")),
                    )
                };
                let resolved_ty = crate::types::substitute(&value.ty, body.substitution());
                let params = match &resolved_ty.kind {
                    crate::types::TyKind::Closure(closure) => closure.params.clone(),
                    crate::types::TyKind::Func(signature) => {
                        signature.params.iter().map(|param| param.ty.clone()).collect()
                    }
                    _ => Vec::new(),
                };
                closure_forms.push((
                    site.clone(),
                    crate::ir::actions::ClosureForm {
                        symbol,
                        closure_type,
                        environment_type,
                        params,
                    },
                ));
            }
            _ => {}
        }
    });
    for (site, form) in call_forms {
        plan.set_call_form(site, form);
    }
    for (site, form) in closure_forms {
        plan.set_closure_form(site, form);
    }
    Ok(())
}
