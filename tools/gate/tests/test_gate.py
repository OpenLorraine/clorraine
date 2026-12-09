"""Unit tests for the path-to-leg selection of the verification gate."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from gate import LEG_ORDER, RULES, SUBSUMED_BY, describe, select  # noqa: E402


class SelectTest(unittest.TestCase):
    """The selection is the smallest ordered set of legs that covers a change."""

    def test_front_end_change_runs_check_and_ubsan(self):
        self.assertEqual(select(["compiler/src/sema/ops.rs"]).legs, ["check", "ubsan"])

    def test_per_instance_audit_is_a_front_end_change(self):
        self.assertEqual(select(["compiler/src/own/instance_check.rs"]).legs, ["check", "ubsan"])

    def test_ownership_change_adds_asan(self):
        self.assertEqual(select(["compiler/src/own/lower.rs"]).legs, ["check", "ubsan", "asan"])

    def test_codegen_change_adds_the_target_legs(self):
        self.assertEqual(
            select(["compiler/src/codegen/expr.rs"]).legs,
            ["check", "ubsan", "asan", "corpus-amiga", "differential"],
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
        self.assertEqual(select(["tools/fuzz/fuzz.py"]).legs, ["fuzz-test", "fuzz-smoke"])
        self.assertEqual(select(["tools/setup/install.sh"]).legs, ["setup-check", "dist-check"])
        self.assertEqual(select(["tools/gate/gate.py"]).legs, ["gate-test"])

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

    def test_every_rule_leg_is_ordered(self):
        legs = {leg for rule in RULES for leg in rule.legs}
        legs |= {leg for narrower in SUBSUMED_BY.values() for leg in narrower}
        self.assertTrue(legs <= set(LEG_ORDER), legs - set(LEG_ORDER))



class GateScriptTest(unittest.TestCase):
    """A gate script, fixture, or helper selects the gates that run it."""

    SCRIPTS = Path(__file__).resolve().parents[3] / "docker" / "scripts"

    # Scripts that run only host tools or host-side suites, so no Amiga leg
    # observes them; each one is placed by hand here.
    HOST_TOOLS = {
        "asan-suite.sh",
        "ubsan-suite.sh",
        "drop-helpers.sh",
        "bench-base.sh",
        "bench-shape.sh",
        "smoke-test.sh",
        "run.sh",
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
        self.assertEqual(set(select(["Makefile"]).legs), {"check"})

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
