//! Implementation checks of the move-authority plan lookups, the facade
//! record and the absence of the retired backend classifiers.

use std::path::{Path, PathBuf};

use clc::analysis::{analyze, Mode, SourceFile};
use clc::ir::actions;
use clc::ir::concrete;
use clc::profile::Profile;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(relative: &str) -> String {
    std::fs::read_to_string(root().join(relative)).unwrap_or_else(|error| panic!("read {relative}: {error}"))
}

#[test]
fn should_expose_move_lookups_through_the_plan_view_and_record() {
    let source = r#"module impl.move.view;
import { String, stringOf } from std.text;
func main(): i32 {
    let s: String = stringOf("a");
    s = stringOf("b");
    return i32(len(s));
}
"#;
    clc::stack::run_on_compiler_stack(move || {
        let analysis = analyze(
            Profile::Host,
            vec![SourceFile { path: "move.clo".to_owned(), text: source.to_owned() }],
            Mode::Full,
            true,
        );
        let (sema, ownership) = analysis.typed.as_ref().expect("type-checks");
        let loaded = analysis.loaded.as_ref().expect("loaded");
        let program = concrete::prepare(loaded, sema, ownership).expect("prepares");
        let planned = actions::plan(loaded, sema, ownership, &program, false).expect("plans");
        let view = planned.for_backend();
        let first = planned.bodies()[0]
            .sites()
            .into_iter()
            .find(|site| planned.bodies()[0].move_plan(site).is_some())
            .cloned()
            .expect("a move fact");
        assert_eq!(view.move_plan(0, &first), planned.bodies()[0].move_plan(&first));
        assert!(view.discard_form(0, &first).is_none());
    });
    let record = read("compiler/front/src/backend/ALLOWLIST");
    for row in [
        "raw ir backend::ir::MovePlan",
        "raw ir backend::ir::DiscardForm",
        "member ir backend::ir::BodyPlan::move_plan",
        "member ir backend::ir::BodyPlan::discard_form",
        "member ir backend::ir::PlanView::move_plan",
        "member ir backend::ir::PlanView::discard_form",
        "member ir backend::ir::PlanView::initializer_move",
    ] {
        assert!(record.lines().any(|line| line == row), "the record lists {row}");
    }
}

#[test]
fn should_not_keep_the_retired_backend_move_classifiers() {
    let retired = [
        "fn value_moves_pointee",
        "fn arm_has_storage_root",
        "fn value_reads_base",
        "fn value_reads_raw_deref",
        "fn value_reads_named_binding",
        "fn value_reads_alias",
        "fn value_names_storage",
        "fn value_is_stable_alias_source",
        "fn arm_is_projected_place",
        "fn has_deferred_fill",
        "fn stable_storage_value",
        "fn place_may_overlap",
        "fn arm_consumes_target",
        "fn consumed_pointees",
        "fn planned_or",
        "fn init_carries_owner",
        "fn emit_conditional_move_store",
        "fn emit_conditional_move_return",
        "fn take_alias_address",
        "fn emit_take_alias",
        "fn storage_move_zero_expr",
        "fn place_move_zero_expr",
    ];
    let mut sources = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("list") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|end| end == "rs") {
                out.push(path);
            }
        }
    }
    walk(&root().join("compiler/cbackend/src"), &mut sources);
    for path in sources {
        let text = std::fs::read_to_string(&path).expect("read backend source");
        for name in retired {
            assert!(
                !text.contains(name),
                "{} still defines or calls the retired classifier {name}",
                path.display()
            );
        }
    }
}

/// ST-15: the retired IR forms, guard fallback formulas, order-tagged facade
/// rows, and old backend closure/initializer symbols are absent from the
/// sources, and the surviving IR records are listed.
#[test]
fn should_not_keep_retired_forms_order_rows_or_guard_fallbacks() {
    let record = read("compiler/front/src/backend/ALLOWLIST");
    for line in record.lines() {
        assert!(
            !line.contains(" order "),
            "the facade record keeps an order-tagged row: {line}"
        );
        for retired in [
            "ClosureSite",
            "CaptureInfo",
            "OperandClass",
            "HookCallback",
            "HookWrapper",
            "hook_wrappers",
            "pin_positions",
            "ValueKind::Materialize",
            "ValueKind::Closure",
            "ValueKind::ClosureCall",
            "ValueKind::TemplateBuild",
            "ValueKind::Text",
            "ValueKind::Intrinsic",
            "ValueKind::DiscardThen",
            "Statement::Guards",
        ] {
            assert!(
                !line.contains(retired),
                "the facade record keeps the retired item {retired}: {line}"
            );
        }
    }
    for count in [
        "# count view printer 4",
        "# count view ir 4",
        "# count constructor printer 1",
        "# count constructor ir 2",
        "# count method printer 12",
        "# count method ir 11",
        "# count function printer 17",
        "# count function ir 4",
        "# count raw printer 49",
        "# count raw ir 102",
        "# count variant printer 93",
        "# count variant ir 228",
        "# count member printer 200",
        "# count member ir 464",
    ] {
        assert!(record.lines().any(|line| line == count), "missing facade count `{count}`");
    }
    for row in [
        "raw ir backend::ir::CheckCode",
        "raw ir backend::ir::CheckOperands",
        "raw ir backend::ir::Statement",
        "raw ir backend::ir::PlannedCheck",
        "raw ir backend::ir::MovePlan",
        "raw ir backend::ir::DiscardForm",
        "raw ir backend::ir::InitMove",
        "raw ir backend::ir::HookPlan",
        "raw ir backend::ir::CallbackPlan",
        "raw ir backend::ir::ClosurePlan",
        "raw ir backend::ir::CapturePlan",
        "raw ir backend::ir::CallForm",
        "raw ir backend::ir::ClosureForm",
        "raw ir backend::ir::PanicForm",
        "member ir backend::ir::BodyPlan::panic_form",
    ] {
        assert!(record.lines().any(|line| line == row), "the record lists {row}");
    }
    let ir = read("compiler/front/src/ir.rs");
    for retired in [
        "Statement::Guards",
        "ValueKind::Materialize",
        "ValueKind::Closure",
        "ValueKind::ClosureCall",
        "ValueKind::TemplateBuild",
        "ValueKind::Text",
        "ValueKind::Intrinsic",
        "ValueKind::DiscardThen",
    ] {
        assert!(!ir.contains(retired), "the IR still names the retired form {retired}");
    }
    let facade = read("compiler/front/src/backend.rs");
    for retired in [
        "hook_wrappers",
        "pub mod own",
        "ClosureSite",
        "CaptureInfo",
        "OperandClass",
        "HookCallback",
        "HookWrapper",
        "pin_positions",
        "bounds_check_condition",
        "division_check_condition",
        "float_range_check_condition",
        "slice_check_condition",
    ] {
        assert!(!facade.contains(retired), "the facade still exposes {retired}");
    }
    let retired_backend = [
        "fn emit_slice_guard",
        "fn slice_guard_condition(",
        "fn emit_slice_guard_condition",
        "fn emit_division_guard",
        "fn emit_bounds_guard",
        "fn emit_float_guard",
        "fn division_guard_condition",
        "fn bounds_guard_condition",
        "fn float_guard_condition",
        "fn trap_expression",
        "fn init_carries_owner",
        "fn emit_conditional_move_store",
        "fn emit_conditional_move_return",
        "fn take_alias_address",
        "fn emit_take_alias",
        "fn emit_guards",
        "fn emit_deferred_guards",
        "fn guarded_value",
        "fn value_plan",
        "fn conditional_plan",
        "fn template(",
        "fn text_call",
        "fn scalar_text",
        "fn closure_call(",
        "fn emit_panic",
        "fn intrinsic(",
        "TextForm::for_type",
    ];
    let mut sources = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("list") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|end| end == "rs") {
                out.push(path);
            }
        }
    }
    walk(&root().join("compiler/cbackend/src"), &mut sources);
    for path in &sources {
        let text = std::fs::read_to_string(path).expect("read backend source");
        for name in retired_backend {
            assert!(
                !text.contains(name),
                "{} still defines or calls the retired backend surface {name}",
                path.display()
            );
        }
    }
    assert!(!root().join("compiler/cbackend/src/codegen/guards.rs").exists());
    assert!(!root().join("compiler/cbackend/src/codegen/guards/checks.rs").exists());
    assert!(!root().join("compiler/front/src/ir/guards.rs").exists());
    assert!(!root().join("compiler/front/src/ir/actions/temps.rs").exists());
    assert!(!root().join("compiler/cbackend/src/codegen/program/global_lower.rs").exists());
    assert!(!root().join("compiler/cbackend/src/codegen/program/init_materialize.rs").exists());
}
