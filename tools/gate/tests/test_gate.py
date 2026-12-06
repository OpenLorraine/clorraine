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


if __name__ == "__main__":
    unittest.main()
