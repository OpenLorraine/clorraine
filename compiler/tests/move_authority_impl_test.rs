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
