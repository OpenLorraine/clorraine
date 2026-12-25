"""Tests of the generator of programs with a known output.

The expected lines follow the language rules and were worked out by hand:
operands, fields and arguments run in source order, and `&&`, `||` and `? :`
run exactly one path. No expectation comes from a compiler.
"""

from __future__ import annotations

import contextlib
import io
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import fuzz  # noqa: E402
import model  # noqa: E402
import packs  # noqa: E402
import values  # noqa: E402


class OrderTests(unittest.TestCase):
    def test_fields_run_in_source_order(self) -> None:
        literal = model.p_literal(model.part_s(model.make_p(1)), model.make_int(2, 5))
        lines, value = model.evaluate(literal)
        self.assertEqual(literal.text, "P { s: mkP(1).s, n: ni(2, 5) }")
        self.assertEqual(lines, ["P1", "i2"])
        self.assertEqual((value.s, value.n), ("p1", 5))

    def test_a_skipped_operand_does_not_run(self) -> None:
        eaten = model.greater(model.eat(model.make_string(2)), 0)
        node = model.logical_and(model.make_bool(1, False), eaten)
        self.assertEqual(node.text, "(nb(1, false) && eat(ns(2)) > 0)")
        self.assertEqual(model.evaluate(node), (["b1"], False))

    def test_an_operand_that_is_not_skipped_runs_once(self) -> None:
        eaten = model.greater(model.eat(model.make_string(2)), 0)
        node = model.logical_and(model.make_bool(1, True), eaten)
        self.assertEqual(model.evaluate(node), (["b1", "s2", "eat t2"], True))

    def test_a_conditional_runs_one_arm(self) -> None:
        node = model.conditional(model.make_bool(1, False), model.make_string(2), model.make_string(3))
        self.assertEqual(model.evaluate(node), (["b1", "s3"], "t3"))


class DeterminismTests(unittest.TestCase):
    def test_a_seed_gives_one_program_and_one_output(self) -> None:
        script = (
            "import sys; sys.path.insert(0, sys.argv[1]); import packs; "
            "pack = packs.pack('values', 7, 20); sys.stdout.write(pack.source); "
            "sys.stdout.write(''.join(f.expected for f in pack.functions))"
        )
        outputs = set()
        for hash_seed in ("0", "1"):
            env = dict(os.environ, PYTHONHASHSEED=hash_seed)
            command = [sys.executable, "-c", script, str(Path(model.__file__).parent)]
            result = subprocess.run(command, env=env, capture_output=True, text=True, check=True)
            outputs.add(result.stdout)
        self.assertEqual(len(outputs), 1)
        self.assertIn("func main(): i32", outputs.pop())

    def test_the_only_source_of_choices_is_the_digest(self) -> None:
        for name in ("model.py", "values.py", "packs.py"):
            text = (Path(model.__file__).parent / name).read_text(encoding="utf-8")
            self.assertNotIn("import random", text, name)
            self.assertNotIn("import time", text, name)


class ModelTests(unittest.TestCase):
    """The rules of the model, one node at a time."""

    def check(self, node: model.Node, text: str, lines: list[str], value: object) -> None:
        self.assertEqual(node.text, text)
        self.assertEqual(model.evaluate(node), (lines, value))

    def test_calls_run_their_argument_first(self) -> None:
        new = model.make_string(1)
        self.check(model.same(new), "same(ns(1))", ["s1", "same"], "t1")
        self.check(model.plus(model.STRINGS["s"]), "plus(s)", [], "S+")
        self.check(model.lend(new), "lend(ns(1))", ["s1", "lend t1"], 2)
        self.check(model.see(model.view(new)), "see(view(ns(1)))", ["s1", "see t1"], 2)
        self.check(model.string_of(model.text("ab")), 'stringOf("ab")', [], "ab")
        self.check(model.length(new), "i32(len(ns(1)))", ["s1"], 2)
        self.check(model.eat_p(model.make_p(4)), "eatP(mkP(4))", ["P4", "eatP p4 4"], 4)
        self.check(model.lend_p(model.STRUCTS["q.p"]), "lendP(q.p)", ["lendP qp 8"], 8)
        self.check(model.eat_a(model.make_a(3)), "eatA(mkA(3))", ["A3", "eatA a3 c3"], 2)
        self.check(model.lend_a(model.ARRAYS["a"]), "lendA(a)", ["lendA a0 a1"], 3)
        self.check(model.lend_q(model.make_q(2)), "lendQ(mkQ(2))", ["Q2", "P2", "A2", "lendQ p2 c2 2"], 2)

    def test_parts_of_a_value(self) -> None:
        self.check(model.part_s(model.make_p(5)), "mkP(5).s", ["P5"], "p5")
        self.check(model.part_n(model.make_p(5)), "mkP(5).n", ["P5"], 5)
        self.check(model.part_n(model.part_p(model.make_q(6))), "mkQ(6).p.n", ["Q6", "P6", "A6"], 6)
        self.check(model.element(model.part_a(model.make_q(6)), 1), "mkQ(6).a[1]", ["Q6", "P6", "A6"], "c6")
        self.check(model.first(model.ARRAYS["q.a"]), "first(q.a)", [], "q0")
        self.check(model.at(model.ARRAYS["a"], model.X_BIT), "at(a, x % 2)", [], "a1")

    def test_operands_run_from_left_to_right(self) -> None:
        one, two = model.make_int(1, 3), model.make_int(2, 4)
        self.check(model.add(one, two), "(ni(1, 3) + ni(2, 4))", ["i1", "i2"], 7)
        self.check(model.pair(one, two), "pair(ni(1, 3), ni(2, 4))", ["i1", "i2"], 13)
        self.check(model.compare(one, "<", two), "ni(1, 3) < ni(2, 4)", ["i1", "i2"], True)
        self.check(model.array_literal(one, two), "[ni(1, 3), ni(2, 4)]", ["i1", "i2"], [3, 4])

    def test_or_and_negation(self) -> None:
        yes, no = model.make_bool(1, True), model.make_bool(2, False)
        self.check(model.logical_or(yes, no), "(nb(1, true) || nb(2, false))", ["b1"], True)
        self.check(model.logical_or(no, yes), "(nb(2, false) || nb(1, true))", ["b2", "b1"], True)
        self.check(model.negation(yes), "!(nb(1, true))", ["b1"], False)

    def test_a_read_before_a_change_keeps_the_old_value(self) -> None:
        self.check(model.add(model.X, model.step_x(True)), "(x + (++x))", [], 3)
        self.check(model.add(model.step_x(False), model.X), "((x++) + x)", [], 3)
        self.check(model.add(model.P_N, model.UPDATE_P), "(p.n + upP(borrow p))", [], 15)

    def test_a_writable_lend_changes_the_variable(self) -> None:
        state = model.State(True)
        self.assertEqual(model.RENEW_P.run(state), model.P("new", 12))
        self.assertEqual(state.p, model.P("re", 7))
        self.assertEqual(model.UPDATE_P.run(state), 8)
        self.assertEqual(state.p, model.P("up", 8))

    def test_a_template_shows_its_value(self) -> None:
        self.check(model.template(model.make_int(1, 3)), '$"[{ni(1, 3)}]"', ["i1"], "[3]")


class Fixed(values.Values):
    """A chooser that takes the given numbers instead of a seed's."""

    def __init__(self, *numbers: int):
        super().__init__(0)
        self.numbers = list(numbers)

    def below(self, bound: int) -> int:
        return self.numbers.pop(0) % bound if self.numbers else 0


def fixed_statement(node: model.Node, name: str) -> values.Values:
    """A chooser whose statements are all `node` and whose conditions are `name`."""
    chooser = Fixed()
    chooser.statement = lambda depth: node  # type: ignore[method-assign]
    chooser.boolean = lambda depth: CONDITIONS[name]  # type: ignore[method-assign]
    return chooser


CONDITIONS = {
    "always": model.make_bool(1, True),
    "never": model.make_bool(1, False),
}
GROW = model.Node("x += ni(5, 1);", lambda state: (state.say("i5"), setattr(state, "x", state.x + 1))[0])


class StatementTests(unittest.TestCase):
    """The rules of statements, with the parts chosen by hand."""

    def lines(self, node: model.Node, own: dict[str, int] | None = None) -> tuple[list[str], int]:
        state = model.State(True, own=dict(own or {}))
        node.run(state)
        return state.lines, state.x

    def test_an_if_runs_one_block(self) -> None:
        chooser = fixed_statement(GROW, "never")
        parts = iter([values.SHOW, GROW])
        chooser.statement = lambda depth: next(parts)  # type: ignore[method-assign]
        node = chooser.branch(1, 1)
        self.assertEqual(self.lines(node), (["b1", "i5"], 2))

    def test_a_loop_tests_before_each_round(self) -> None:
        chooser = fixed_statement(GROW, "always")
        chooser.numbers = [0, 1, 0, 0]
        node = chooser.loop(1, 1)
        self.assertEqual(node.text, "for (let l1: i32 = 0; l1 < 2 && nb(1, true); l1++) { x += ni(5, 1); }")
        self.assertEqual(self.lines(node), (["b1", "i5", "b1", "i5"], 3))

    def test_the_call_runs_before_the_bound_when_it_stands_first(self) -> None:
        chooser = fixed_statement(GROW, "always")
        chooser.numbers = [0, 1, 1, 2]
        node = chooser.loop(1, 1)
        self.assertEqual(node.text, "{ let l1: i32 = 0; while (nb(1, true) && l1 < 2) { l1++; x += ni(5, 1); } }")
        self.assertEqual(self.lines(node), (["b1", "i5", "b1", "i5", "b1"], 3))

    def test_a_do_loop_runs_before_it_tests(self) -> None:
        chooser = fixed_statement(GROW, "never")
        chooser.numbers = [0, 1, 1, 3]
        node = chooser.loop(1, 1)
        self.assertEqual(node.text, "{ let l1: i32 = 0; do { l1++; x += ni(5, 1); } while (nb(1, false) && l1 < 2); }")
        self.assertEqual(self.lines(node), (["i5", "b1"], 2))

    def test_continue_runs_the_step_and_break_does_not_run_the_condition(self) -> None:
        for kind, expected in (("continue", ["i5", "b1", "i5", "b1"]), ("break", ["i5", "b1"])):
            chooser = fixed_statement(GROW, "always")
            chooser.numbers = [0, 0, ["break", "continue"].index(kind), 3, 0]
            node = chooser.loop(1, 1)
            self.assertEqual(
                node.text,
                f"for (let l1: i32 = 0; l1 < 2; l1++) {{ x += ni(5, 1); if (nb(1, true)) {{ {kind}; }} }}",
            )
            self.assertEqual(self.lines(node)[0], expected, kind)

    def test_a_case_without_break_falls_through(self) -> None:
        chooser = fixed_statement(GROW, "always")
        chooser.integer = lambda depth: model.constant(3)  # type: ignore[method-assign]
        chooser.numbers = [0, 1]
        node = chooser.switch(1)
        self.assertIn("case 0: x += ni(5, 1); case 1: x += ni(5, 1); break; default:", node.text)
        self.assertEqual(self.lines(node), (["i5", "i5"], 3))

    def test_deferred_work_runs_last_also_on_a_return(self) -> None:
        def leave(state: model.State) -> None:
            state.say("body")
            raise values.Return("4")

        state = model.State(True)
        with self.assertRaises(values.Return):
            fixed_statement(model.Node("return 4;", leave), "always").deferred(1).run(state)
        self.assertEqual(state.lines, ["body", "d1"])

    def test_an_index_runs_before_the_stored_value(self) -> None:
        chooser = Fixed(2)
        chooser.string = lambda depth: model.string_of(model.at(model.ARRAYS["a"], model.step_x(False)))  # type: ignore
        state = model.State(True)
        node = chooser.store_element(1)
        self.assertEqual(node.text, "a[x % 2] = stringOf(at(a, (x++)));")
        node.run(state)
        self.assertEqual(state.a, ["a0", "a1"])

    def test_every_kept_view_reads_what_it_was_given(self) -> None:
        for form in range(5):
            node = Fixed(form).kept_view()
            state = model.State(True)
            node.run(state)
            self.assertTrue(state.lines[-1].startswith("see "), node.text)
            self.assertNotIn("see w", state.lines[-1], node.text)


def run_model(*arguments: str) -> tuple[int, str]:
    """Runs the `model` subcommand and returns its exit status and output."""
    output = io.StringIO()
    with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
        status = fuzz.main(["model", *arguments])
    return status, output.getvalue()


class ReportTests(unittest.TestCase):
    def test_a_wrong_output_is_reported_for_its_function(self) -> None:
        right = packs.Function("f1", "func f1(f: bool): i32 { return ni(1, 4); }", "i1\n> 4\ni1\n> 4")
        changed = packs.Function("f2", "func f2(f: bool): i32 { return ni(2, 6); }", "i2\n> 7\ni2\n> 7")
        with tempfile.TemporaryDirectory() as work:
            findings = packs.check(packs.of_functions([right, changed]), packs.Tools(fuzz.DEFAULT_CLC), Path(work))
        self.assertEqual([finding.function.name for finding in findings], ["f2"])
        report = packs.report(findings)
        self.assertIn("f2", report)
        self.assertIn("return ni(2, 6);", report)
        self.assertIn("expected: > 7", report)
        self.assertIn("observed: > 6", report)

    def fake_compiler(self, directory: str, message: str) -> str:
        path = Path(directory) / "clc"
        path.write_text(f"#!/bin/sh\necho 'internal compiler error: {message}' >&2\nexit 101\n", encoding="utf-8")
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return str(path)

    def test_only_the_named_stop_is_allowed(self) -> None:
        arguments = ("--family", "values", "--packs", "1", "--size", "2", "--stops", "nested-effect")
        with tempfile.TemporaryDirectory() as directory:
            known = self.fake_compiler(directory, "IR verifier: nested effect in g::f1 at block 0 statement 2")
            status, _ = run_model(*arguments, "--clc", known)
            self.assertEqual(status, 0)
        with tempfile.TemporaryDirectory() as directory:
            other = self.fake_compiler(directory, "IR verifier: missing drop in g::f1 at block 4 statement 0")
            status, output = run_model(*arguments, "--clc", other)
            self.assertEqual(status, 1)
            self.assertIn("missing drop", output)

    def test_no_stop_is_allowed_without_the_option(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            known = self.fake_compiler(directory, "IR verifier: nested effect in g::f1 at block 0 statement 2")
            status, output = run_model("--family", "values", "--packs", "1", "--size", "2", "--clc", known)
        self.assertEqual(status, 1)
        self.assertIn("nested effect", output)


if __name__ == "__main__":
    unittest.main()
