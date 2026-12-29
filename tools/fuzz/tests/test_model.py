"""Tests of the generator of programs with a known output.

The expected lines follow the language rules and were worked out by hand:
operands, fields and arguments run in source order, and `&&`, `||` and `? :`
run exactly one path. No expectation comes from a compiler.
"""

from __future__ import annotations

import contextlib
import io
import json
import os
import re
import stat
import subprocess
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import arrays  # noqa: E402
import divisions  # noqa: E402
import fuzz  # noqa: E402
import model  # noqa: E402
import packs  # noqa: E402
import pointers  # noqa: E402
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
            "pack = packs.pack(sys.argv[2], 7, 20); sys.stdout.write(pack.source); "
            "sys.stdout.write(''.join(f.expected for f in pack.functions))"
        )
        for family in packs.FAMILIES:
            with self.subTest(family):
                self.assert_one_output(script, family)

    def assert_one_output(self, script: str, family: str) -> None:
        outputs = set()
        for hash_seed in ("0", "1"):
            env = dict(os.environ, PYTHONHASHSEED=hash_seed)
            command = [sys.executable, "-c", script, str(Path(model.__file__).parent), family]
            result = subprocess.run(command, env=env, capture_output=True, text=True, check=True)
            outputs.add(result.stdout)
        self.assertEqual(len(outputs), 1)
        self.assertIn("func main(): i32", outputs.pop())

    def test_the_only_source_of_choices_is_the_digest(self) -> None:
        for name in ("model.py", "values.py", "pointers.py", "arrays.py", "divisions.py", "packs.py"):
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

    def test_a_slice_runs_its_array_before_its_bound(self) -> None:
        low = model.make_int(2, 1)
        self.check(
            model.join(model.slice_from(model.make_a(3), low)),
            "join(slice(mkA(3), usize(ni(2, 1)), 2))",
            ["A3", "i2", "- c3"],
            1,
        )
        self.check(model.sum_of(model.slice_from(model.Z, model.constant(0))), "sum(slice(z, usize(0), 2))", ["sum 9"], 9)

    def test_a_literal_keeps_the_numbers_it_read(self) -> None:
        rows = model.array_literal(model.copied(model.Z), model.array_literal(model.UPDATE_Z, model.constant(1)))
        self.check(model.element(model.element(rows, 0), 0), "[z, [upZ(borrow slice(z, 0, 2)), 1]][0][0]", [], 4)
        self.check(
            model.lend_n(model.n_literal(model.Z, model.UPDATE_Z)),
            "lendN(N { v: z, n: upZ(borrow slice(z, 0, 2)) })",
            ["lendN 4 5 5"],
            5,
        )
        later = model.n_literal(model.Z, model.UPDATE_Z, n_first=True)
        self.check(model.element(model.part_v(later), 0), "N { n: upZ(borrow slice(z, 0, 2)), v: z }.v[0]", [], 5)

    def test_a_new_struct_may_read_the_one_it_replaces(self) -> None:
        node = model.q_literal(model.make_p(1), model.make_a(2), model.length(model.STRINGS["q.a[1]"]))
        self.check(
            node,
            "Q { p: mkP(1), a: mkA(2), m: i32(len(q.a[1])) }",
            ["P1", "A2"],
            model.Q(model.P("p1", 1), ["a2", "c2"], 2),
        )

    def test_a_struct_of_views_shows_them_in_order(self) -> None:
        literal = model.w_literal(model.make_v(1), model.make_int(2, 5))
        self.check(model.lend_w(literal), "lendW(W { v: mkV(1), n: ni(2, 5) })", ["V1", "i2", "lendW v vv 5"], 5)
        literal = model.w_literal(model.make_v(1), model.make_int(2, 5), n_first=True)
        self.check(model.lend_w(literal), "lendW(W { n: ni(2, 5), v: mkV(1) })", ["i2", "V1", "lendW v vv 5"], 5)

    def test_parts_of_a_value(self) -> None:
        self.check(model.part_s(model.make_p(5)), "mkP(5).s", ["P5"], "p5")
        self.check(model.part_n(model.make_p(5)), "mkP(5).n", ["P5"], 5)
        self.check(model.part_n(model.part_p(model.make_q(6))), "mkQ(6).p.n", ["Q6", "P6", "A6"], 6)
        self.check(model.element(model.part_a(model.make_q(6)), 1), "mkQ(6).a[1]", ["Q6", "P6", "A6"], "c6")
        self.check(model.first(model.ARRAYS["q.a"]), "first(q.a)", [], "q0")
        at = model.element_at(model.make_a(3), model.make_int(4, 1))
        self.check(model.length(at), "i32(len(mkA(3)[ni(4, 1)]))", ["A3", "i4"], 2)
        chosen = model.conditional(model.make_bool(1, False), model.array_literal(model.X, model.X), model.Z)
        self.check(model.element(chosen, 1), "(nb(1, false) ? [x, x] : z)[1]", ["b1"], 5)
        self.check(model.at(model.ARRAYS["a"], model.X_BIT), "at(a, x % 2)", [], "a1")

    def test_operands_run_from_left_to_right(self) -> None:
        one, two = model.make_int(1, 3), model.make_int(2, 4)
        self.check(model.add(one, two), "(ni(1, 3) + ni(2, 4))", ["i1", "i2"], 7)
        self.check(model.pair(one, two), "pair(ni(1, 3), ni(2, 4))", ["i1", "i2"], 13)
        self.check(model.compare(one, "<", two), "ni(1, 3) < ni(2, 4)", ["i1", "i2"], True)
        for operator, less, equal, more in ((">", 0, 0, 1), ("<", 1, 0, 0), ("==", 0, 1, 0), ("!=", 1, 0, 1)):
            values = [model.compare(model.constant(n), operator, model.constant(3)) for n in (2, 3, 4)]
            self.assertEqual([model.evaluate(node)[1] for node in values], [less, equal, more], operator)
        self.assertEqual([model.evaluate(model.greater(model.constant(n), 3))[1] for n in (3, 4)], [False, True])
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

    def test_a_template_shows_its_values_in_order(self) -> None:
        self.check(model.template(model.make_int(1, 3)), '$"[{ni(1, 3)}]"', ["i1"], "[3]")
        two = model.template(model.make_int(1, 3), model.make_int(2, 4))
        self.check(two, '$"[{ni(1, 3)} {ni(2, 4)}]"', ["i1", "i2"], "[3 4]")

    def test_fields_run_as_written_not_as_declared(self) -> None:
        literal = model.p_literal(model.make_string(1), model.make_int(2, 5), n_first=True)
        self.check(literal, "P { n: ni(2, 5), s: ns(1) }", ["i2", "s1"], model.P("t1", 5))

    def test_a_number_past_32_bits_is_an_error_of_the_model(self) -> None:
        large = model.constant(2**31 - 1)
        self.assertEqual(model.evaluate(model.add(large, model.constant(0)))[1], 2**31 - 1)
        for node in (model.add(large, model.constant(1)), model.pair(large, model.constant(0))):
            with self.assertRaises(OverflowError):
                model.evaluate(node)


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


NEW_P = model.Node("one()", lambda _: model.P("n", 1))
NEW_A = model.Node("two()", lambda _: ["n0", "n1"])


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
        chooser.numbers = [0, 0, 0]
        node = chooser.loop(1, 1)
        self.assertEqual(node.text, "for (let l1: i32 = 0; l1 < 2 && nb(1, true); l1++) { x += ni(5, 1); }")
        self.assertEqual(self.lines(node), (["b1", "i5", "b1", "i5"], 3))

    def test_the_call_runs_before_the_bound_when_it_stands_first(self) -> None:
        chooser = fixed_statement(GROW, "always")
        chooser.numbers = [0, 1, 2]
        node = chooser.loop(1, 1)
        self.assertEqual(node.text, "{ let l1: i32 = 0; while (nb(1, true) && l1 < 2) { l1++; x += ni(5, 1); } }")
        self.assertEqual(self.lines(node), (["b1", "i5", "b1", "i5", "b1"], 3))

    def test_a_do_loop_runs_before_it_tests(self) -> None:
        chooser = fixed_statement(GROW, "never")
        chooser.numbers = [0, 1, 3]
        node = chooser.loop(1, 1)
        self.assertEqual(node.text, "{ let l1: i32 = 0; do { l1++; x += ni(5, 1); } while (nb(1, false) && l1 < 2); }")
        self.assertEqual(self.lines(node), (["i5", "b1"], 2))

    def leaving(self, kind: str) -> tuple[values.Values, model.Node]:
        """A chooser in a loop, and a `kind` behind a condition that holds."""
        chooser = fixed_statement(GROW, "always")
        chooser.loops = chooser.leavable = 1
        chooser.integer = lambda depth: model.make_int(8, 4)  # type: ignore[method-assign]
        chooser.one_of = lambda options: kind if "return" in options else options[0]  # type: ignore[method-assign]
        return chooser, chooser.leave()

    def loop_around(self, kind: str, form: int) -> model.Node:
        """A loop whose body leaves with `kind` before it reaches `GROW`."""
        _, leave = self.leaving(kind)
        chooser = fixed_statement(GROW, "always")
        parts = iter([values.SHOW, leave, GROW])
        chooser.statement = lambda depth: next(parts)  # type: ignore[method-assign]
        chooser.numbers = [2, 3, form]
        return chooser.loop(1, 1)

    def test_continue_skips_the_rest_of_the_round(self) -> None:
        for form, text in enumerate(["for (", "for (", "while (", "do {"]):
            node = self.loop_around("continue", form)
            self.assertIn(text, node.text)
            self.assertIn("if (nb(1, true)) { continue; } x += ni(5, 1); }", node.text)
            lines, x = self.lines(node)
            self.assertEqual(([line for line in lines if line[0] != "="], x), (["b1", "b1"], 1), text)

    def test_break_ends_the_loop(self) -> None:
        for form in range(4):
            lines, x = self.lines(self.loop_around("break", form))
            self.assertEqual(([line for line in lines if line[0] != "="], x), (["b1"], 1), form)

    def test_return_ends_the_function(self) -> None:
        state = model.State(True)
        with self.assertRaises(values.Return) as caught:
            self.loop_around("return", 0).run(state)
        self.assertEqual(str(caught.exception), "4")
        self.assertEqual(state.lines[1:], ["b1", "i8"])

    def test_break_in_a_switch_leaves_only_the_switch(self) -> None:
        for kind, error in (("break", None), ("continue", values.Continue), ("return", values.Return)):
            _, leave = self.leaving(kind)
            chooser = fixed_statement(leave, "always")
            chooser.integer = lambda depth: model.constant(0)  # type: ignore[method-assign]
            chooser.numbers = [0, 1]
            node = chooser.switch(1)
            state = model.State(True)
            if error is None:
                node.run(state)
                self.assertEqual(state.lines, ["b1"], "a `break` does not fall into the next case")
            else:
                self.assertRaises(error, node.run, state)

    def test_only_a_loop_offers_continue(self) -> None:
        offered: list[list[str]] = []
        chooser = fixed_statement(GROW, "always")
        chooser.integer = lambda depth: model.constant(1)  # type: ignore[method-assign]
        chooser.one_of = lambda options: (offered.append(sorted(set(options))), "return")[1]  # type: ignore
        for loops, leavable in ((0, 0), (0, 1), (1, 1)):
            chooser.loops, chooser.leavable = loops, leavable
            chooser.leave()
        self.assertEqual(offered, [["return"], ["break", "return"], ["break", "continue", "return"]])

    def test_the_third_condition_calls_only_after_the_first_round(self) -> None:
        chooser = fixed_statement(GROW, "always")
        chooser.numbers = [0, 2, 0]
        node = chooser.loop(1, 1)
        self.assertIn("l1 < 1 || (l1 < 3 && nb(1, true))", node.text)
        self.assertEqual(self.lines(node), (["i5", "b1", "i5", "b1", "i5"], 4))

    def test_the_statements_of_a_block_run_in_order(self) -> None:
        chooser = fixed_statement(GROW, "always")
        parts = iter([GROW, model.Node("say();", lambda state: state.say("second"))])
        chooser.statement = lambda depth: next(parts)  # type: ignore[method-assign]
        self.assertEqual(self.lines(chooser.sequence(0, 2))[0], ["i5", "second"])

    def test_a_compound_assignment_reads_its_target_first(self) -> None:
        chooser = Fixed(0)
        chooser.integer = lambda depth: model.step_x(False)  # type: ignore[method-assign]
        node = chooser.add_to(1)
        self.assertEqual((node.text, self.lines(node)), ("x += (x++);", ([], 2)))
        chooser = Fixed(1)
        chooser.integer = lambda depth: model.UPDATE_P  # type: ignore[method-assign]
        node, state = chooser.add_to(1), model.State(True)
        node.run(state)
        self.assertEqual((node.text, state.p), ("p.n += upP(borrow p);", model.P("up", 15)))
        chooser = Fixed(2, 3, 1)
        chooser.integer = lambda depth: model.make_int(9, 3)  # type: ignore[method-assign]
        node, state = chooser.add_to(1), model.State(True)
        node.run(state)
        self.assertEqual((node.text, state.lines, state.z), ("z[ni(1, 1)] += ni(9, 3);", ["i1", "i9"], [4, 8]))

    def test_a_moved_variable_gets_a_new_value(self) -> None:
        expected = {
            "x = eat(take s); s = ns(1);": (["eat S", "s1"], "s", "t1"),
            "x = eat(take p.s); p.s = ns(1);": (["eat ps", "s1"], "p", model.P("t1", 7)),
            "x = eatP(take p); p = mkP(1);": (["eatP ps 7", "P1"], "p", model.P("p1", 1)),
            "x = eatA(take a); a = mkA(1);": (["eatA a0 a1", "A1"], "a", ["a1", "c1"]),
        }
        for index, (text, (lines, name, value)) in enumerate(expected.items()):
            node, state = Fixed(index, 1).moved(), model.State(True)
            node.run(state)
            self.assertEqual((node.text, state.lines, getattr(state, name)), (text, lines, value))
        chooser = Fixed(0, 0)
        chooser.boolean = lambda depth: CONDITIONS["never"]  # type: ignore[method-assign]
        node = chooser.moved()
        self.assertEqual(node.text, "x = (nb(1, false) ? eat(take s) : ni(2, 0)); s = ns(1);")
        self.assertEqual(self.lines(node), (["b1", "i2", "s1"], 0))

    def test_the_variables_of_a_block_are_lent_from_left_to_right(self) -> None:
        chooser = Fixed()
        chooser.struct = lambda depth: model.make_p(4)  # type: ignore[method-assign]
        chooser.array = lambda depth: model.make_a(5)  # type: ignore[method-assign]
        node = chooser.locals(1)
        self.assertEqual(
            node.text,
            "{ let one1: P = mkP(4); let two1: String[2] = mkA(5); "
            "x = lendP(one1) + lendA(two1) + see(first(two1)) + lendA(two1); }",
        )
        lines = ["P4", "A5", "lendP p4 4", "lendA a5 c5", "see a5", "lendA a5 c5"]
        self.assertEqual(self.lines(node), (lines, 4 + 3 + 2 + 3))

    def test_a_store_changes_its_own_place(self) -> None:
        before = model.State(True)
        fields = ("x", "s", "t", "p", "a", "q", "z")
        changes = {}
        for index in range(10):
            chooser = Fixed(1, index)
            chooser.integer = lambda depth: model.constant(77)  # type: ignore[method-assign]
            chooser.string = lambda depth: model.text("new")  # type: ignore[method-assign]
            chooser.struct = lambda depth: NEW_P  # type: ignore[method-assign]
            chooser.array = lambda depth: NEW_A  # type: ignore[method-assign]
            chooser.whole = lambda depth: model.make_q(3)  # type: ignore[method-assign]
            node, state = chooser.statement(0), model.State(True)
            node.run(state)
            changed = {name: getattr(state, name) for name in fields if getattr(state, name) != getattr(before, name)}
            changes[node.text.split(" = ")[0]] = changed
        new_p, q = model.P("n", 1), before.q
        self.assertEqual(
            changes,
            {
                "x": {"x": 77},
                "s": {"s": "new"},
                "p": {"p": new_p},
                "p.s": {"p": model.P("new", 7)},
                "a": {"a": ["n0", "n1"]},
                "q.p": {"q": model.Q(new_p, q.a, 9)},
                "q": {"q": model.Q(model.P("p3", 3), ["a3", "c3"], 3)},
                "q.a[1]": {"q": model.Q(q.p, ["q0", "new"], 9)},
                "z[0]": {"z": [77, 5]},
                "a[0]": {"a": ["new", "a1"]},
            },
        )

    def test_a_function_shows_its_variables_unless_it_returned(self) -> None:
        chooser = Fixed(1)
        chooser.statement = lambda depth: GROW  # type: ignore[method-assign]
        result, body, run = chooser.function()
        state = model.State(True)
        self.assertEqual((result, run(state)), ("i32", "2"))
        self.assertTrue(body.startswith("x += ni(5, 1);\n    println(") and body.endswith("return x;"))
        self.assertEqual(state.lines, ["i5", "= 2 S T ps 7 a0 a1 qp 8 q0 q1 9 4 5"])
        chooser = Fixed(1)
        _, leave = self.leaving("return")
        chooser.statement = lambda depth: leave  # type: ignore[method-assign]
        _, _, run = chooser.function()
        state = model.State(True)
        self.assertEqual((run(state), state.lines), ("4", ["b1", "i8"]))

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
        state = model.State(True)
        fixed_statement(GROW, "always").deferred(1).run(state)
        self.assertEqual(state.lines, ["i5", "d1"])

    def test_an_index_runs_before_the_stored_value(self) -> None:
        chooser = Fixed(2)
        chooser.string = lambda depth: model.string_of(model.at(model.ARRAYS["a"], model.step_x(False)))  # type: ignore
        state = model.State(True)
        node = chooser.store_element(1)
        self.assertEqual(node.text, "a[x % 2] = stringOf(at(a, (x++)));")
        node.run(state)
        self.assertEqual(state.a, ["a0", "a1"])

    def test_every_kept_view_reads_what_it_was_given(self) -> None:
        expected = [
            ('v1 = view(ns(3)); see(v1);', ["s3", "see t3"]),
            ('v1 = (nb(1, true) ? view(ns(3)) : view(t)); see(v1);', ["b1", "s3", "see t3"]),
            ("let v1: str[2] = [view(ns(3)), view(ns(4))]; see(v1[1]);", ["s3", "s4", "see t4"]),
            ("let v1: str = mkP(2).s; see(v1);", ["P2", "see p2"]),
            ("for (borrow r in v1) { r = [mkP(2).s]; see(r[0]); }", ["P2", "see p2"]),
            ("if (nb(1, true)) { v1 = (nb(1, true) ? view(ns(3)) : view(ns(4))); } see(v1);", ["b1", "b1", "s3", "see t3"]),
        ]
        for form, (text, lines) in enumerate(expected):
            chooser = Fixed(form)
            chooser.boolean = lambda depth: CONDITIONS["always"]  # type: ignore[method-assign]
            node, state = chooser.kept_view(), model.State(True)
            node.run(state)
            self.assertIn(text, node.text)
            self.assertEqual(state.lines, lines, node.text)


class FixedPointers(Fixed, pointers.Pointers):
    """The `pointers` family with choices by hand."""


class PointerTests(unittest.TestCase):
    """A pointer is another name for the variable it points to."""

    def after(self, node: model.Node) -> tuple[model.State, dict[str, object]]:
        """The variables after `node`, and those it changed."""
        before, state = model.State(True), model.State(True)
        node.run(state)
        names = ("x", "s", "t", "p", "a", "q", "z")
        return state, {name: getattr(state, name) for name in names if getattr(state, name) != getattr(before, name)}

    def test_a_store_through_a_pointer_changes_its_variable(self) -> None:
        changes = {}
        for index in range(14):
            chooser = FixedPointers(0, index)
            chooser.integer = lambda depth: model.constant(77)  # type: ignore[method-assign]
            chooser.string = lambda depth: model.text("new")  # type: ignore[method-assign]
            chooser.struct = lambda depth: NEW_P  # type: ignore[method-assign]
            chooser.array = lambda depth: NEW_A  # type: ignore[method-assign]
            chooser.whole = lambda depth: model.make_q(3)  # type: ignore[method-assign]
            node = chooser.statement(0)
            changes[node.text.split(" = ")[0]] = self.after(node)[1]
        new_p, q = model.P("n", 1), model.State(True).q
        self.assertEqual(
            changes,
            {
                "*pp": {"p": new_p},
                "pp.s": {"p": model.P("new", 7)},
                "(*pp).n": {"p": model.P("ps", 77)},
                "*ps": {"s": "new"},
                "pq.p": {"q": model.Q(new_p, q.a, 9)},
                "pq.a[1]": {"q": model.Q(q.p, ["q0", "new"], 9)},
                "*pq": {"q": model.Q(model.P("p3", 3), ["a3", "c3"], 3)},
                "*pa": {"a": ["n0", "n1"]},
                "*a1": {"a": ["a0", "new"]},
                "(*pz)[0]": {"z": [77, 5]},
                "pp[0]": {"p": new_p},
                "kp.p.s": {"p": model.P("new", 7)},
                "*kp.p": {"p": new_p},
            },
        )

    def test_reads_through_a_pointer(self) -> None:
        groups = [pointers.NUMBERS, pointers.STRINGS, pointers.STRUCTS, pointers.ARRAYS]
        found = {node.text: model.evaluate(node) for group in groups for node in group}
        self.assertEqual({text for text, (lines, _) in found.items() if lines}, set())
        self.assertEqual(
            {text: value for text, (_, value) in found.items()},
            {
                "pp.n": 7,
                "(*pp).n": 7,
                "pq.p.n": 8,
                "pq.m": 9,
                "(*pz)[1]": 5,
                "kp.p.n": 7,
                "*ps": "S",
                "pp.s": "ps",
                "(*pp).s": "ps",
                "pq.p.s": "qp",
                "pq.a[1]": "q1",
                "*a0": "a0",
                "(*pa)[1]": "a1",
                "kp.p.s": "ps",
                "*pp": model.P("ps", 7),
                "*gp": model.P("ps", 7),
                "pq.p": model.P("qp", 8),
                "*pa": ["a0", "a1"],
                "pq.a": ["q0", "q1"],
            },
        )

    def test_a_variable_stored_into_itself_keeps_its_value(self) -> None:
        for index in range(len(pointers.SELF_STORES)):
            node = FixedPointers(index).itself()
            self.assertEqual(self.after(node)[1], {}, node.text)

    def test_a_callee_changes_the_variable_behind_the_pointer(self) -> None:
        for node in pointers.UPDATES:
            state, changed = self.after(node)
            self.assertEqual((state.lines, changed), ([], {"p": model.P("up", 8)}), node.text)
        # The new value counts after the callee changed the old one.
        for node in pointers.RENEWS:
            store = FixedPointers().store("*pp", node, lambda e, v: setattr(e, "p", v))
            self.assertEqual(self.after(store)[1], {"p": model.P("new", 12)}, node.text)

    def test_a_callee_reads_the_variable_the_module_points_to(self) -> None:
        for node in pointers.TEXTS:
            self.assertEqual(model.evaluate(node), ([], "ps+"), node.text)
        self.assertEqual(model.evaluate(pointers.COPY_G), ([], model.P("ps+", 7)))

    def test_a_callee_changes_an_element_through_a_slice(self) -> None:
        store = FixedPointers().store("a[0]", pointers.UPDATE_SLICE, lambda e, v: e.a.__setitem__(0, v))
        self.assertEqual(self.after(store)[1], {"a": ["ns", "a1"]})
        self.assertEqual(self.after(pointers.UPDATE_SLICE)[1], {"a": ["us", "a1"]})

    def test_a_store_reaches_what_its_pointer_named_first(self) -> None:
        wanted = [
            model.P("ap", 6),
            model.P("ap", 6),
            model.P("as", 7),
            model.P("as", 7),
            model.P("ps", 3),
            model.P("ps", 10),
            model.P("as", 4),
        ]
        for index, value in enumerate(wanted):
            node = FixedPointers(index).aimed()
            self.assertEqual(self.after(node)[1], {"p": value}, node.text)

    def test_a_lambda_stores_into_the_array_it_captured(self) -> None:
        node = FixedPointers(1, 1).captured_store()
        self.assertEqual(node.text, "([borrow a] (i: i32) => { a[i] = plus(a[1]); return i; })(1);")
        self.assertEqual(self.after(node)[1], {"a": ["a0", "a1+"]})

    def test_statements_that_name_one_storage_twice(self) -> None:
        q = model.State(True).q
        wanted = [
            {"t": "ps", "p": model.P("sw", 7)},
            {"t": "ps", "p": model.P("sd", 7)},
            {"p": model.P("ps+", 7)},
            {"p": model.P("up", 8), "q": model.Q(model.P("ps", 8), q.a, 9)},
            {"p": model.P("ps+", 7)},
            {"a": ["nt", "a1"]},
            {"a": ["a0", "nt"]},
            {"t": "q1", "q": model.Q(q.p, ["q0", "rf"], 9)},
            {"q": model.Q(model.P("q1", 3), ["q0", "rf"], 9)},
            {"x": 3, "q": model.Q(q.p, ["q0", "rf"], 9)},
            {"s": "m2++"},
            {"x": 3},
            {"x": 7, "p": model.P("up", 8)},
            {"x": 4},
            {"z": [5, 5]},
        ]
        for index, changed in enumerate(wanted):
            node = FixedPointers(index).shared()
            self.assertEqual(self.after(node)[1], changed, node.text)

    def test_a_literal_of_numbers_reads_the_array_it_replaces(self) -> None:
        with unittest.mock.patch.object(values.Values, "integer", lambda chooser, depth: model.make_int(2, 6)):
            for index in range(len(pointers.REREADS)):
                node = FixedPointers(index).reread()
                self.assertIn("ni(2, 6)", node.text)
                state, changed = self.after(node)
                self.assertEqual((state.lines, changed), (["i2"], {"z": [6, 4]}), node.text)

    def test_a_literal_takes_parts_of_the_variable_it_replaces(self) -> None:
        wanted = {
            0: ("{ let r: raw P = &p; p = P { s: r.s, n: 1 }; }", {"p": model.P("ps", 1)}),
            1: ("{ let r: raw P = &p; *r = P { s: (*r).s, n: 1 }; }", {"p": model.P("ps", 1)}),
            2: (
                "{ let r: raw Q = &q; q = Q { p: r.p, a: mkA(1), m: 1 }; }",
                {"q": model.Q(model.P("qp", 8), ["a1", "c1"], 1)},
            ),
            3: (
                "{ let r: raw Q = &q; q = Q { p: mkP(1), a: r.a, m: 1 }; }",
                {"q": model.Q(model.P("p1", 1), ["q0", "q1"], 1)},
            ),
            4: (
                "{ let r: raw String = &a[1]; let r0: raw String = &a[0]; a = [*r, *r0]; }",
                {"a": ["a1", "a0"]},
            ),
        }
        with unittest.mock.patch.object(values.Values, "integer", lambda chooser, depth: model.constant(1)):
            for index, (text, changed) in wanted.items():
                node = FixedPointers(index, 1).rebuilt()
                self.assertEqual((node.text, self.after(node)[1]), (text, changed))

    def test_an_arm_may_be_the_literal_or_a_new_value(self) -> None:
        with unittest.mock.patch.object(values.Values, "integer", lambda chooser, depth: model.constant(1)):
            with unittest.mock.patch.object(values.Values, "boolean", lambda chooser, depth: CONDITIONS["never"]):
                fresh, kept = FixedPointers(0, 0, 0).rebuilt(), FixedPointers(0, 0, 1).rebuilt()
        self.assertIn("p = (nb(1, false) ? P { s: r.s, n: 1 } : mkP(2));", fresh.text)
        self.assertEqual(self.after(fresh)[1], {"p": model.P("p2", 2)})
        self.assertIn("p = (nb(1, false) ? mkP(2) : P { s: r.s, n: 1 });", kept.text)
        self.assertEqual(self.after(kept)[1], {"p": model.P("ps", 1)})

    def test_a_lambda_runs_its_argument_before_its_body(self) -> None:
        argument = model.make_int(2, 5)
        with unittest.mock.patch.object(values.Values, "integer", lambda chooser, depth: argument):
            node = FixedPointers().captured()
        self.assertEqual(node.text, "([borrow s] (k: i32) => lend(s) + k)(ni(2, 5))")
        self.assertEqual(model.evaluate(node), (["i2", "lend S"], 6))

    def test_a_callee_returns_through_a_pointer_to_its_parameter(self) -> None:
        chooser = FixedPointers(0)
        chooser.whole = lambda depth: model.make_q(3)  # type: ignore[method-assign]
        array = chooser.array(1)
        self.assertEqual((array.text, model.evaluate(array)[1]), ("backA(mkQ(3))", ["a3", "c3"]))

    def test_a_function_declares_its_pointers_first(self) -> None:
        text = packs.function("pointers", 1).text
        self.assertIn(f"unsafe {{ {pointers.POINTERS}\n", text)


def run_model(*arguments: str) -> tuple[int, str]:
    """Runs the `model` subcommand and returns its exit status and output."""
    output = io.StringIO()
    with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
        status = fuzz.main(["model", *arguments])
    return status, output.getvalue()


# A compiler for the tests: it returns `<profile>.c` from its own directory,
# with a macro for each function of the program (`HAS_fn2`), and stops as `stops.txt` there says: a message for each function name, and one
# for a program with several functions.
FAKE_COMPILER = """#!/usr/bin/env python3
import re, sys
from pathlib import Path

home = Path(__file__).parent
profile, output = sys.argv[sys.argv.index("--profile") + 1], sys.argv[sys.argv.index("-o") + 1]
names = re.findall(r"^func (fn\\d+)\\(", Path(sys.argv[-1]).read_text(), re.MULTILINE)
for line in (home / "stops.txt").read_text().splitlines():
    name, _, message = line.partition("=")
    if name in names or (name == "several" and len(names) > 1):
        print(message, file=sys.stderr)
        sys.exit(101)
macros = "".join(f"#define HAS_{name}\\n" for name in names)
Path(output).write_text(macros + (home / f"{profile}.c").read_text())
"""
NESTED = "internal compiler error: IR verifier: nested effect in g::f at block 0 statement 2"
MISSING = "internal compiler error: IR verifier: missing drop in g::f at block 4 statement 0"


def c_program(output: str, extra: str = "", status: int = 0) -> str:
    """A C program that prints `output`, runs `extra` and returns `status`."""
    lines, inside = "", False
    for line in output.split("\n"):
        if re.fullmatch(r"#fn\d+", line):
            lines += ("#endif\n" if inside else "") + f"#ifdef HAS_{line[1:]}\n"
            inside = True
        lines += f"    puts({json.dumps(line)});\n"
    lines += "#endif\n" if inside else ""
    return (
        "#include <stdio.h>\n#include <stdlib.h>\nvoid *volatile kept;\n"
        "static void keep(void) { int local = 7; kept = &local; }\n"
        f"int main(void) {{\n    (void)keep;\n{lines}    {extra}\n    return {status};\n}}\n"
    )


def predicted(pack: packs.Pack) -> str:
    return "\n".join(f"#{f.name}\n{f.expected}" for f in pack.functions)


class FixedArrays(Fixed, arrays.Arrays):
    """The `arrays` family with choices by hand."""


class ArrayTests(unittest.TestCase):
    """The parameter is a copy, and a returned view shows the caller's array."""

    def after(self, chosen: int, own: bool) -> tuple[str, arrays.Frame]:
        """A statement whose stored value is 7, and the memory after it."""
        node = FixedArrays(0, 0, 0, 7, 0, 0, 0, 0, chosen).step(0, own)
        frame = arrays.Frame([4, 5, 6], [4, 5, 6], 2)
        node.run(frame, model.State(True))
        return node.text, frame

    def test_a_store_elsewhere_leaves_the_parameter(self) -> None:
        homes = [[4, 5, 6], [7, 5, 6], [7, 5, 6], [7, 5, 6], [4, 7, 6], [6, 7, 8], [4, 5, 6], [4, 5, 6]]
        for chosen, home in enumerate(homes):
            text, frame = self.after(chosen, own=False)
            self.assertEqual((frame.b, frame.home), ([4, 5, 6], home), text)

    def test_a_change_of_the_parameter_leaves_the_callers_array(self) -> None:
        owns = [
            [7, 5, 6],
            [4, 5, 7],
            [11, 5, 6],
            [5, 5, 6],
            [7, 4, 1],
            [7, 7, 7],
            [6, 7, 8],
            [4, 7, 6],
            [7, 5, 6],
            [4, 7, 6],
            [6, 5, 6],
            [6, 4, 5],
        ]
        for chosen, own in enumerate(owns):
            text, frame = self.after(8 + chosen, own=True)
            self.assertEqual((frame.b, frame.home), (own, [4, 5, 6]), text)

    def test_an_operand_reads_the_copy_after_the_array_changed(self) -> None:
        # (poke(0, 0) + b[0])
        node = FixedArrays(0, 0, 6, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 2).number(2)
        self.assertEqual(node.text, "(poke(0, 0) + b[0])")
        frame = arrays.Frame([4, 5, 6], [4, 5, 6], 2)
        self.assertEqual(node.run(frame, model.State(True)), 4)
        self.assertEqual(frame.home, [0, 5, 6])

    def test_a_view_begins_where_the_function_says(self) -> None:
        found = {FixedArrays(1, chosen).viewer("v", i)[1].indices(3)[:2] for chosen in range(5) for i in range(3)}
        self.assertEqual(found, {(1, 3), (0, 2)})

    def test_a_function_prints_what_its_caller_keeps(self) -> None:
        chooser = arrays.Arrays(1)
        _, body, run = chooser.function()
        self.assertIn("func cb1(", chooser.declarations)
        self.assertIn("func vw1(b: i32[3], i: i32): i32[]", chooser.declarations)
        self.assertIn("cb1(", body)
        state = model.State(True)
        run(state)
        self.assertTrue(state.lines[-1].startswith("m "))


class JudgeTests(unittest.TestCase):
    """What the tool says about a compiler with one planted defect."""

    def setUp(self) -> None:
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.home = Path(scratch.name)
        self.pack = packs.pack("values", 2, 2)
        self.script("clc", FAKE_COMPILER)
        self.plant(c_program(predicted(self.pack)))
        (self.home / "stops.txt").write_text("", encoding="utf-8")

    def script(self, name: str, text: str) -> str:
        path = self.home / name
        path.write_text(text, encoding="utf-8")
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return str(path)

    def plant(self, source: str, profile: str = "host") -> None:
        (self.home / f"{profile}.c").write_text(source, encoding="utf-8")

    def stop(self, **messages: str) -> None:
        text = "".join(f"{name}={message}\n" for name, message in messages.items())
        (self.home / "stops.txt").write_text(text, encoding="utf-8")

    def judge(self, *arguments: str) -> tuple[int, str]:
        clc = str(self.home / "clc")
        return run_model("--family", "values", "--packs", "1", "--size", "2", "--seed-start", "2", "--clc", clc, *arguments)

    def test_a_right_program_passes(self) -> None:
        status, output = self.judge()
        self.assertEqual((status, output), (0, "fuzz-model: functions=2 m68k-packs=0 findings=0 not-judged=0\n"))

    def test_each_defect_of_the_program_is_reported(self) -> None:
        output = predicted(self.pack)
        defects = {
            "a leak": (c_program(output, "kept = malloc(17); kept = NULL;"), "sanitizer", "17 byte"),
            "a returned frame": (c_program(output, "keep(); if (*(int *)kept == 7) { puts(\"\"); }"), "sanitizer", "stack-use"),
            "an overflow": (c_program(output, "volatile int n = 2147483647; n = n + 1;"), "sanitizer", "runtime error"),
            "a status": (c_program(output, status=3), "crash", "exit 3"),
            "C that does not build": ("int main(void) { return x; }\n", "invalid-c", "error:"),
            "a last line": (c_program(output.rsplit("\n", 1)[0] + "\n> 987"), "wrong-output: fn3 on host", "observed: > 987"),
            "text after a value": (c_program(output + "#more"), "wrong-output", "#more"),
            "text before the first name": (c_program("early\n" + output), "wrong-output", "observed: early"),
            "bytes that are no text": (c_program(output, 'putchar(0xff);'), "wrong-output", "xff"),
            "no output": (c_program(""), "wrong-output", "observed: "),
        }
        for name, (source, kind, detail) in defects.items():
            with self.subTest(name):
                self.plant(source)
                status, report = self.judge()
                self.assertEqual(status, 1, report)
                self.assertIn(kind if ":" in kind else f"{kind}: fn", report)
                self.assertIn(detail, report)

    def test_a_program_that_never_ends_is_reported(self) -> None:
        self.plant(c_program(predicted(self.pack), "for (;;) { }"))
        with unittest.mock.patch.object(fuzz, "SANITIZER_RUN_TIMEOUT", 1):
            status, report = self.judge()
        self.assertEqual(status, 1)
        self.assertIn("hang: fn", report)

    def test_a_failure_of_the_functions_together_is_reported(self) -> None:
        for name, message in (("another stop", MISSING), ("a rejection", "error E10031: cannot modify")):
            with self.subTest(name):
                self.stop(several=message)
                status, report = self.judge()
                self.assertEqual(status, 1)
                self.assertIn(": fn2 to fn3 on host\n2 functions in one program\n", report)
                self.assertIn(message, report)
                self.assertIn("findings=1", report)

    def test_only_the_named_stop_is_allowed(self) -> None:
        self.plant(c_program(predicted(packs.pack("values", 2, 1))))
        self.stop(fn3=NESTED)
        status, report = self.judge("--stops", "nested-effect")
        self.assertEqual(status, 0, report)
        self.assertIn("findings=0 not-judged=1", report)
        self.assertEqual(self.judge()[0], 1)
        self.stop(fn3=MISSING)
        status, report = self.judge("--stops", "nested-effect")
        self.assertEqual(status, 1)
        self.assertIn("missing drop", report)

    def test_a_run_that_judges_nothing_fails(self) -> None:
        self.stop(fn2=NESTED, fn3=NESTED)
        status, report = self.judge("--stops", "nested-effect")
        self.assertEqual(status, 1)
        self.assertIn("no function was judged", report)
        for arguments in (["--packs", "0"], ["--size", "0"], ["--size", "-5"]):
            with self.assertRaises(SystemExit):
                self.judge(*arguments)

    def test_an_error_of_the_tool_keeps_the_other_findings(self) -> None:
        self.plant(c_program("wrong"))
        real, calls = packs.check, []

        def check(*arguments: object) -> list[packs.Finding]:
            calls.append(arguments)
            if len(calls) == 1:
                raise ValueError("broken")
            return real(*arguments)  # type: ignore[arg-type]

        with unittest.mock.patch.object(packs, "check", check):
            status, report = self.judge("--packs", "2")
        self.assertEqual(status, 1)
        self.assertIn("ValueError('broken')", report)
        self.assertIn("wrong-output: fn", report)

    def test_the_target_runs_too(self) -> None:
        # The compiler for the target copies a shell script, which `vamos` runs.
        build = self.script("target-cc", '#!/bin/sh\nwhile [ "$1" != -o ]; do shift; done\ncp "$3" "$2"\n')
        run = self.script("target-run", '#!/bin/sh\nexec sh "$1"\n')
        right = "".join(f"echo '{line}'\n" for line in predicted(self.pack).split("\n"))
        orphan = "echo '12:00:00.000 mem_alloc:WARNING:  orphan: [@001000 +000010]' >&2\n"
        with unittest.mock.patch.multiple(fuzz, AMIGA_CC=build, VAMOS=run):
            for name, script, status, text in (
                ("right", right, 0, "m68k-packs=1 findings=0"),
                ("wrong", right + "echo more\n", 1, "on hosted-amiga"),
                ("leak", right + orphan, 1, "orphan"),
            ):
                with self.subTest(name):
                    self.plant(script, "hosted-amiga")
                    observed, report = self.judge("--target-packs", "4")
                    self.assertEqual(observed, status, report)
                    self.assertIn(text, report)
                    self.plant("exit 1\n", "hosted-amiga")
                    self.assertEqual(self.judge()[0], 0)

    def test_a_missing_compiler_is_an_error_of_the_run(self) -> None:
        command = [sys.executable, fuzz.__file__, "model", "--clc", str(self.home / "none")]
        result = subprocess.run(command, capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("compiler not found", result.stderr)


class DivisionTest(unittest.TestCase):
    """The arithmetic of the `divisions` family against the rules of the language."""

    def test_a_quotient_is_cut_off_towards_zero(self):
        pairs = [(7, 2, 3, 1), (-7, 2, -3, -1), (7, -2, -3, 1), (-7, -2, 3, -1), (-128, -1, 128, 0)]
        for left, right, quotient, remainder in pairs:
            self.assertEqual(divisions.quotient(left, right), quotient, (left, right))
            self.assertEqual(divisions.remainder(left, right), remainder, (left, right))

    def test_a_value_wraps_in_its_type(self):
        for ty, value, wrapped in [("i8", 128, -128), ("i8", -129, 127), ("u8", -1, 255), ("i32", 1 << 31, -(1 << 31)), ("u32", -1, 0xFFFFFFFF)]:
            self.assertEqual(divisions.wrapped(ty, value), wrapped, (ty, value))

    def test_no_division_of_a_function_stops(self):
        for seed in range(1, 60):
            chooser = divisions.Divisions(seed)
            _, _, run = chooser.function()
            for flag in (True, False):
                state = model.State(flag)
                run(state)
                self.assertTrue(state.lines, seed)


if __name__ == "__main__":
    unittest.main()
