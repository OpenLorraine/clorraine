"""Unit tests for the path-to-leg selection of the verification gate."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from gate import LEG_ORDER, RULES, SUBSUMED_BY, describe, select  # noqa: E402


class SelectTest(unittest.TestCase):
    """The selection is the smallest ordered set of legs that covers a change."""

    def test_front_end_change_runs_check_and_ubsan(self):
        self.assertEqual(select(["compiler/front/src/sema/ops.rs"]).legs, ["check", "ubsan"])

    def test_per_instance_audit_is_a_front_end_change(self):
        self.assertEqual(select(["compiler/front/src/own/instance_check.rs"]).legs, ["check", "ubsan"])

    def test_ownership_change_adds_asan(self):
        self.assertEqual(select(["compiler/front/src/own/lower.rs"]).legs, ["check", "ubsan", "asan"])

    def test_codegen_change_adds_the_target_legs(self):
        self.assertEqual(
            select(["compiler/cbackend/src/codegen/expr.rs"]).legs,
            ["check", "ubsan", "asan", "bench-shape", "corpus-amiga", "differential"],
        )

    def test_amiga_platform_change_runs_verify_and_keeps_asan(self):
        self.assertEqual(select(["stdlib/std.amiga.video.clo"]).legs, ["verify"])
        self.assertEqual(
            select(["compiler/runtime/shim_hosted_amiga.c"]).legs,
            ["asan", "verify"],
        )

    def test_planning_and_guidance_changes_need_no_leg(self):
        selection = select(["plans/x/99-execution-plan.md", "AGENTS.md", ".opencode/agents/a.md"])
        self.assertEqual(selection.legs, [])
        self.assertIn("no leg needed", describe(selection, "HEAD"))

    def test_guides_run_the_link_test_and_site_code_runs_the_site_build(self):
        self.assertEqual(select(["docs/known-limitations.md"]).legs, ["docs-guide"])
        self.assertEqual(select(["site/guide/known-limitations.md"]).legs, [])
        self.assertEqual(select(["site/.vitepress/config.ts"]).legs, ["site-check"])

    def test_tool_changes_run_their_own_suites(self):
        self.assertEqual(select(["tools/perf/bench.py"]).legs, ["bench-test"])
        self.assertEqual(select(["tools/fuzz/fuzz.py"]).legs, ["fuzz-test", "fuzz-smoke", "fuzz-model-smoke"])
        self.assertEqual(select(["tools/setup/install.sh"]).legs, ["setup-check", "dist-check"])
        self.assertEqual(select(["tools/gate/gate.py"]).legs, ["gate-test"])
        self.assertEqual(select(["tools/emission/emission_diff.py"]).legs, ["emission-diff-test"])
        self.assertEqual(select(["tools/emission/emission_diff.py", "compiler/src/lib.rs"]).legs, ["check", "ubsan"])

    def test_check_subsumes_the_suites_it_runs(self):
        selection = select(["compiler/src/lib.rs", "tools/perf/bench.py", "docs/x.md"])
        self.assertEqual(selection.legs, ["check", "ubsan"])

    def test_unknown_path_falls_back_to_check(self):
        self.assertEqual(select(["Makefile"]).legs, ["check"])
        self.assertEqual(select(["something/new.txt"]).legs, ["check"])

    def test_reasons_name_every_selecting_path(self):
        selection = select(["compiler/src/a.rs", "compiler/src/b.rs"])
        self.assertEqual(selection.reasons["check"], ["compiler/src/a.rs", "compiler/src/b.rs"])

    def test_empty_change_needs_no_leg(self):
        self.assertEqual(select([]).legs, [])

    def test_front_end_ownership_adds_asan(self):
        self.assertEqual(select(["compiler/front/src/own.rs"]).legs, ["check", "ubsan", "asan"])

    def test_ir_adds_asan_and_the_generated_c_shape(self):
        for path in [
            "compiler/front/src/ir/mono.rs",
            "compiler/front/src/ir.rs",
            "compiler/ir/src/build/plan.rs",
            "compiler/ir/src/diag/registry.rs",
            "compiler/ir/src/graph.rs",
            "compiler/ir/src/plan/recipes.rs",
            "compiler/ir/src/types/ty.rs",
        ]:
            self.assertEqual(select([path]).legs, ["check", "ubsan", "asan", "bench-shape"], path)

    def test_backend_member_and_its_input_add_the_target_legs(self):
        for path in [
            "compiler/cbackend/src/codegen.rs",
            "compiler/cbackend/src/shim.rs",
            "compiler/cbackend/src/abi.rs",
            "compiler/cbackend/src/lib.rs",
            "compiler/cbackend/src/codegen/c_names.txt",
            "compiler/ir/src/decls.rs",
            "compiler/ir/src/profile.rs",
        ]:
            self.assertEqual(
                select([path]).legs,
                ["check", "ubsan", "asan", "bench-shape", "corpus-amiga", "differential"],
                path,
            )

    def test_other_member_files_run_check_and_ubsan(self):
        for path in [
            "compiler/front/src/ast/expr.rs",
            "compiler/front/src/consts/mod.rs",
            "compiler/front/src/lex/literals.rs",
            "compiler/front/src/load/mod.rs",
            "compiler/front/src/parse/mod.rs",
            "compiler/front/src/resolve/mod.rs",
            "compiler/front/src/types/table.rs",
            "compiler/front/src/stdlib.rs",
            "compiler/front/Cargo.toml",
            "compiler/cbackend/Cargo.toml",
            "compiler/ir/Cargo.toml",
            "compiler/src/driver.rs",
        ]:
            self.assertEqual(select([path]).legs, ["check", "ubsan"], path)

    def test_every_rule_leg_is_ordered(self):
        legs = {leg for rule in RULES for leg in rule.legs}
        legs |= {leg for narrower in SUBSUMED_BY.values() for leg in narrower}
        self.assertTrue(legs <= set(LEG_ORDER), legs - set(LEG_ORDER))



class GateScriptTest(unittest.TestCase):
    """A gate script, fixture, or helper selects the gates that run it."""

    SCRIPTS = Path(__file__).resolve().parents[3] / "docker" / "scripts"

    # Scripts no rule places: the benchmark base builder and the image smoke
    # test, which no gate leg runs. Each one is placed by hand here, so a new
    # script must be given a rule or added to this list.
    HOST_TOOLS = {
        "bench-base.sh",
        "smoke-test.sh",
    }

    def legs(self, name: str) -> set[str]:
        return set(select([f"docker/scripts/{name}"]).legs)

    def test_a_gate_script_selects_its_own_gate(self):
        self.assertEqual(select(["docker/scripts/a1200-workbench-smoke.sh"]).legs, ["sdk-a1200-workbench"])

    def test_fixtures_and_helpers_select_the_gates_that_use_them(self):
        self.assertEqual(
            self.legs("fault-cleanup-walker.c"),
            {"sdk-a500-fault-cleanup", "sdk-a600-services", "sdk-a1200-workbench", "sdk-a1200-addons"},
        )
        self.assertEqual(self.legs("colorwheel-probe.c"), {"sdk-a1200-ks30-addons"})
        self.assertEqual(self.legs("rtg-smoke.sh"), {"sdk-a1200-rtg", "sdk-a4000-rtg-piv"})
        self.assertEqual(self.legs("emulator.sh"), {"verify"})
        self.assertEqual(self.legs("run.sh"), {"verify"})
        self.assertEqual(set(select(["Makefile"]).legs), {"check"})

    def test_a_shim_and_a_gate_script_select_verify_once(self):
        selection = select(["compiler/runtime/shim_hosted_amiga.c", "docker/scripts/a500-gui-smoke.sh"])
        self.assertEqual(selection.legs, ["asan", "verify"])
        self.assertEqual(
            selection.reasons["verify"],
            ["compiler/runtime/shim_hosted_amiga.c"],
        )

    def test_two_gate_scripts_run_both_gates_in_order(self):
        selection = select(["docker/scripts/a1200-addons-smoke.sh", "docker/scripts/a500-gui-smoke.sh"])
        self.assertEqual(selection.legs, ["sdk-a500-gui", "sdk-a1200-addons"])

    def test_a_shared_fixture_and_its_gate_script_select_each_gate_once(self):
        selection = select(["docker/scripts/irq-chain.c", "docker/scripts/a1200-addons-smoke.sh"])
        self.assertEqual(
            selection.legs,
            ["sdk-a500-fault-cleanup", "sdk-a600-services", "sdk-a1200-workbench", "sdk-a1200-addons"],
        )
        self.assertEqual(
            selection.reasons["sdk-a1200-addons"],
            ["docker/scripts/irq-chain.c", "docker/scripts/a1200-addons-smoke.sh"],
        )

    def test_every_gate_leg_is_a_make_target(self):
        makefile = (Path(__file__).resolve().parents[3] / "Makefile").read_text()
        for leg in LEG_ORDER:
            if leg.startswith("sdk-"):
                self.assertIn(f"\n{leg}:", makefile, f"{leg} is not a Makefile target")

    def test_a_runner_script_selects_the_leg_that_runs_it(self):
        self.assertEqual(self.legs("asan-suite.sh"), {"asan"})
        self.assertEqual(self.legs("ubsan-suite.sh"), {"ubsan"})
        self.assertEqual(self.legs("drop-helpers.sh"), {"drop-helpers"})
        self.assertEqual(self.legs("sanitizer-common.sh"), {"asan", "ubsan", "drop-helpers"})
        both = [f"docker/scripts/{name}" for name in ("drop-helpers.sh", "bench-shape.sh")]
        self.assertEqual(select(both).legs, ["drop-helpers", "bench-shape"])
        self.assertEqual(self.legs("bench-shape.sh"), {"bench-shape"})
        self.assertEqual(select(["tools/perf/fixtures/shapes.clo"]).legs, ["bench-test", "bench-shape"])
        self.assertEqual(self.legs("run-fault-amiga.sh"), {"corpus-amiga", "differential", "run-fault-amiga"})

    def test_the_other_host_tools_keep_their_selection(self):
        self.assertEqual(self.legs("bench-base.sh"), {"check"})
        self.assertEqual(self.legs("smoke-test.sh"), {"check"})

    def test_every_script_is_placed_by_a_rule_or_as_a_host_tool(self):
        unplaced = [
            path.name
            for path in sorted(self.SCRIPTS.iterdir())
            if path.is_file()
            and path.name not in self.HOST_TOOLS
            and not any(rule.matches(f"docker/scripts/{path.name}") for rule in RULES)
        ]
        self.assertEqual(unplaced, [], "every docker/scripts file needs a gate rule or a host-tool entry")


if __name__ == "__main__":
    unittest.main()
