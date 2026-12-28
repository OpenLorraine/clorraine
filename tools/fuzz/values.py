"""The `values` family: expressions, stores and control flow over owned values.

`Values` turns a seed into one function. Every choice is a `fuzz.decide` of
the seed and a running index, so a seed names the same function everywhere.
"""

from __future__ import annotations

from collections.abc import Callable, Sequence
from typing import Any

import fuzz
import model
from model import Node, State


class Break(Exception):
    """A `break` of the innermost loop."""


class Continue(Exception):
    """A `continue` of the innermost loop."""


class Return(Exception):
    """A `return` inside a statement, with the value's text."""


SHOW = Node(
    'println($"= {x} {s} {t} {p.s} {p.n} {a[0]} {a[1]} {q.p.s} {q.p.n} {q.a[0]} {q.a[1]} {q.m} {z[0]} {z[1]}");',
    lambda e: e.say(
        f"= {e.x} {e.s} {e.t} {e.p.s} {e.p.n} {e.a[0]} {e.a[1]} {e.q.p.s} {e.q.p.n}"
        f" {e.q.a[0]} {e.q.a[1]} {e.q.m} {e.z[0]} {e.z[1]}"
    ),
)


def _shown(value: Any) -> str:
    """A value as a template placeholder writes it."""
    return str(value).lower() if isinstance(value, bool) else str(value)


class Values:
    """Chooses the nodes of one function."""

    def __init__(self, seed: int):
        self.seed = seed
        self.choices = 0
        self.names = 0
        # Functions that the generated one calls.
        self.declarations = ""
        self.in_template = False
        # What `break` and `continue` may leave here: how many loops and how
        # many loops or switches enclose the statement being chosen.
        self.loops = 0
        self.leavable = 0

    # -- choices -----------------------------------------------------------

    def below(self, bound: int) -> int:
        self.choices += 1
        return fuzz.decide(self.seed, self.choices, "values", bound)

    def one_of(self, options: Sequence[Any]) -> Any:
        return options[self.below(len(options))]

    def pick(self, options: Sequence[Callable[[], Node]]) -> Node:
        return self.one_of(options)()

    def name(self) -> int:
        self.names += 1
        return self.names

    # -- expressions -------------------------------------------------------

    def choice(self, sub: Callable[[int], Node], depth: int) -> Node:
        condition = self.boolean(depth - 1)
        then = sub(depth - 1)
        return model.conditional(condition, then, sub(depth - 1))

    def boolean(self, depth: int) -> Node:
        base = [
            lambda: model.make_bool(self.name(), self.below(2) == 0),
            lambda: model.greater(model.X, self.below(5)),
            lambda: model.FLAG,
        ]
        if depth <= 0:
            return self.pick(base)
        sub = depth - 1
        return self.pick(
            [
                base[0],
                lambda: self.comparison(sub),
                lambda: model.logical_and(self.boolean(sub), self.boolean(sub)),
                lambda: model.logical_or(self.boolean(sub), self.boolean(sub)),
                lambda: model.negation(self.boolean(sub)),
                lambda: self.choice(self.boolean, depth),
                lambda: model.logical_and(self.boolean(sub), model.greater(self.integer(sub), self.below(4))),
                lambda: model.logical_or(self.boolean(sub), model.greater(self.integer(sub), self.below(4))),
            ]
        )

    def comparison(self, depth: int) -> Node:
        """A comparison. C compilers reject one of a value with itself."""
        left, operator, right = self.integer(depth), self.one_of([">", "<", "==", "!="]), self.integer(depth)
        if left.text == right.text:
            right = model.make_int(self.name(), self.below(6))
        return model.compare(left, operator, right)

    def integer(self, depth: int) -> Node:
        base = [
            lambda: model.constant(self.below(10)),
            lambda: model.X,
            lambda: model.make_int(self.name(), self.below(6)),
            lambda: model.P_N,
            lambda: model.Q_M,
            lambda: model.Z_1,
        ]
        if depth <= 0:
            return self.pick(base)
        sub = depth - 1
        strings, arrays, structs = model.STRINGS, model.ARRAYS, model.STRUCTS
        return self.pick(
            base[2:]
            + [
                lambda: model.add(self.integer(sub), self.integer(sub)),
                lambda: self.choice(self.integer, depth),
                lambda: model.eat(self.string(sub)),
                lambda: model.lend(self.string(sub)),
                lambda: model.lend(strings[self.one_of(["s", "t", "p.s", "q.p.s", "a[0]", "q.a[1]"])]),
                lambda: model.see(self.a_view(sub)),
                lambda: model.length(self.string(sub)),
                lambda: model.eat_p(self.struct(sub)),
                lambda: model.lend_p(self.struct(sub)),
                lambda: model.lend_p(structs[self.one_of(["p", "q.p"])]),
                lambda: model.eat_a(self.array(sub)),
                lambda: model.lend_a(self.array(sub)),
                lambda: model.lend_a(arrays[self.one_of(["a", "q.a"])]),
                lambda: model.lend(self.lent_string(sub)),
                lambda: model.length(self.lent_string(sub)),
                lambda: model.part_n(self.struct(sub)),
                lambda: model.part_n(self.lent_struct(sub)),
                lambda: model.lend_p(self.lent_struct(sub)),
                lambda: model.lend_a(self.lent_array(sub)),
                lambda: model.lend_q(self.lent_whole(sub)),
                lambda: model.lend_w(self.words_and_number(sub)),
                lambda: model.length(self.measured(sub)),
                lambda: model.pair(self.integer(sub), self.integer(sub)),
                lambda: model.UPDATE_P,
                lambda: model.step_x(self.below(2) == 0),
                lambda: model.element(self.numbers(depth), self.below(2)),
                lambda: model.element(self.numbers(depth), self.below(2)),
                lambda: model.element(self.number_row(depth), self.below(2)),
                lambda: model.element(model.part_v(self.numbers_and_number(sub)), self.below(2)),
                lambda: model.lend_n(self.numbers_and_number(sub)),
                lambda: model.sum_of(model.slice_from(self.numbers(depth), self.an_index())),
                lambda: model.join(model.slice_from(self.lent_array(sub), self.an_index())),
                lambda: model.UPDATE_Z,
            ]
        )

    def lent_string(self, depth: int) -> Node:
        """A string that is read where it is: an element, a variable, or a choice."""
        arrays, strings = model.ARRAYS, model.STRINGS
        base = [
            lambda: model.element_at(arrays[self.one_of(["a", "q.a"])], self.an_index()),
            lambda: model.element_at(self.lent_array(depth), self.an_index()),
            lambda: model.element(self.lent_array(depth), self.below(2)),
            lambda: model.part_s(self.lent_struct(depth)),
            lambda: strings[self.one_of(["s", "p.s", "q.p.s"])],
        ]
        if depth <= 0:
            return self.pick(base)
        other = self.pick([lambda: self.lent_string(depth - 1), lambda: self.string(depth - 1)])
        return self.pick(
            base
            + [
                lambda: model.conditional(self.boolean(depth - 1), self.lent_string(depth - 1), other),
                lambda: model.conditional(self.boolean(depth - 1), other, self.lent_string(depth - 1)),
            ]
        )

    def lent(self, base: Sequence[Callable[[], Node]], again: Callable[[int], Node], depth: int) -> Node:
        """One of `base`, or a choice between two values that are only read."""
        if depth <= 0:
            return self.pick(base)
        return self.pick([*base, lambda: self.choice(again, depth), lambda: self.choice(again, depth)])

    def lent_array(self, depth: int) -> Node:
        """An array of strings that is read where it is, or a new one."""
        base = [
            lambda: model.ARRAYS[self.one_of(["a", "q.a"])],
            lambda: model.make_a(self.name()),
            lambda: model.part_a(self.lent_whole(depth - 1)),
            lambda: model.array_literal(self.string(depth - 1), self.string(depth - 1)),
            lambda: model.element(model.array_literal(self.array(depth - 1), self.array(depth - 1)), self.below(2)),
        ]
        return self.lent(base, self.lent_array, depth)

    def lent_struct(self, depth: int) -> Node:
        """A `P` that is read where it is, or a new one."""
        base = [
            lambda: model.STRUCTS[self.one_of(["p", "q.p"])],
            lambda: model.make_p(self.name()),
            lambda: model.p_literal(self.string(depth - 1), self.integer(depth - 1)),
            lambda: model.part_p(self.lent_whole(depth - 1)),
        ]
        return self.lent(base, self.lent_struct, depth)

    def lent_whole(self, depth: int) -> Node:
        """The variable `q`, or a new `Q`."""
        return self.lent([lambda: model.WHOLE, lambda: model.make_q(self.name())], self.lent_whole, depth)

    def measured(self, depth: int) -> Node:
        """An array whose length is taken: the length is known, the rest runs."""
        return self.pick(
            [
                lambda: self.lent_array(depth),
                lambda: self.numbers(depth),
                lambda: model.array_literal(self.string(depth - 1), self.string(depth - 1)),
                # The first element gives a literal its type; a constant text
                # would make it an array of `static str`.
                lambda: model.array_literal(model.view(self.string(depth - 1)), self.a_view(depth - 1)),
            ]
        )

    def numbers(self, depth: int) -> Node:
        """An array of two numbers: a literal, or a choice with `z`."""
        sub = depth - 1
        literal = lambda: model.array_literal(self.integer(sub), self.integer(sub))  # noqa: E731
        if depth <= 0:
            return model.Z
        return self.pick(
            [
                literal,
                lambda: model.conditional(self.boolean(sub), literal(), model.Z),
                lambda: model.conditional(self.boolean(sub), model.Z, literal()),
                lambda: model.conditional(self.boolean(sub), literal(), literal()),
            ]
        )

    def number_row(self, depth: int) -> Node:
        """One of the two rows of a literal of arrays of numbers."""
        rows = [model.copied(self.numbers(depth - 1)) for _ in range(2)]
        return model.element(model.array_literal(*rows), self.below(2))

    def numbers_and_number(self, depth: int) -> Node:
        return model.n_literal(self.numbers(depth), self.integer(depth), n_first=self.below(2) == 0)

    def string(self, depth: int) -> Node:
        new = lambda: model.make_string(self.name())  # noqa: E731
        if depth <= 0:
            return new()
        sub = depth - 1
        options = [
            new,
            lambda: model.same(self.string(sub)),
            lambda: self.choice(self.string, depth),
            lambda: model.string_of(self.a_view(sub)),
            lambda: model.plus(model.STRINGS[self.one_of(["s", "p.s", "a[1]"])]),
            lambda: model.part_s(model.make_p(self.name())),
            lambda: model.part_s(model.part_p(model.make_q(self.name()))),
        ]
        if not self.in_template:
            options.append(lambda: self.a_template(sub))
        return self.pick(options)

    def a_template(self, depth: int) -> Node:
        """A template; the language has none inside another's placeholder."""
        self.in_template = True
        nodes = [self.integer(depth) for _ in range(1 + self.below(2))]
        self.in_template = False
        return model.template(*nodes)

    def a_view(self, depth: int) -> Node:
        strings, arrays = model.STRINGS, model.ARRAYS
        index = lambda: self.one_of([model.constant(0), model.constant(1), model.X_BIT])  # noqa: E731
        base = [
            lambda: model.text(f"w{self.name()}"),
            lambda: model.view(strings[self.one_of(["s", "t", "p.s", "a[0]", "q.a[1]"])]),
            lambda: model.first(arrays[self.one_of(["a", "q.a"])]),
            lambda: model.at(arrays["a"], index()),
        ]
        return self.pick(base if depth <= 0 else base + [lambda: self.choice(self.a_view, depth)])

    def words(self, depth: int) -> Node:
        """An array of two views, of which some keep a new string alive.

        No view names a variable: the compiler refuses a struct literal with
        one as an argument (E10033).
        """
        sub = depth - 1
        new = lambda: model.view(self.string(sub))  # noqa: E731
        base = [
            lambda: model.make_v(self.name()),
            lambda: model.array_literal(new(), self.pick([new, lambda: model.text(f"w{self.name()}")])),
        ]
        return self.pick(base if depth <= 0 else [*base, lambda: self.choice(self.words, depth)])

    def words_and_number(self, depth: int) -> Node:
        return model.w_literal(self.words(depth), self.integer(depth), n_first=self.below(2) == 0)

    def struct(self, depth: int) -> Node:
        new = lambda: model.make_p(self.name())  # noqa: E731
        if depth <= 0:
            return new()
        sub = depth - 1
        return self.pick(
            [
                new,
                lambda: model.p_literal(self.string(sub), self.integer(sub)),
                lambda: model.p_literal(self.string(sub), self.integer(sub), n_first=True),
                lambda: self.choice(self.struct, depth),
                lambda: model.part_p(model.make_q(self.name())),
                lambda: model.RENEW_P,
            ]
        )

    def array(self, depth: int) -> Node:
        new = lambda: model.make_a(self.name())  # noqa: E731
        if depth <= 0:
            return new()
        sub = depth - 1
        return self.pick(
            [
                new,
                lambda: model.array_literal(self.string(sub), self.string(sub)),
                lambda: self.choice(self.array, depth),
                lambda: model.part_a(model.make_q(self.name())),
            ]
        )

    def whole(self, depth: int) -> Node:
        """A new `Q`, whose fields may read the one it replaces."""
        if depth <= 0:
            return model.make_q(self.name())
        sub = depth - 1
        return self.pick(
            [
                lambda: model.q_literal(self.struct(sub), self.array(sub), self.integer(sub)),
                lambda: model.q_literal(self.struct(sub), self.array(sub), model.length(self.lent_string(sub))),
                lambda: self.choice(self.whole, depth),
            ]
        )

    # -- statements --------------------------------------------------------

    def store(self, target: str, value: Node, put: Callable[[State, Any], None]) -> Node:
        return Node(f"{target} = {value.text};", lambda state: put(state, value.run(state)))

    def an_index(self) -> Node:
        """An index of an array of two, sometimes one that prints."""
        return self.pick(
            [
                lambda: model.constant(0),
                lambda: model.constant(1),
                lambda: model.X_BIT,
                lambda: model.make_int(self.name(), self.below(2)),
            ]
        )

    def store_element(self, depth: int) -> Node:
        index, value = self.an_index(), self.string(depth)

        def run(state: State) -> None:
            position = index.run(state)
            state.a[position] = value.run(state)

        return Node(f"a[{index.text}] = {value.text};", run)

    def add_to(self, depth: int) -> Node:
        """A compound assignment: the index runs, then the read, then the value."""
        target = self.one_of(["x", "p.n", "z"])
        index = self.an_index() if target == "z" else model.constant(0)
        value = self.integer(depth)

        def run(state: State) -> None:
            position = index.run(state)
            if target == "x":
                old = state.x
                state.x = model.i32(old + value.run(state))
            elif target == "p.n":
                old = state.p.n
                state.p.n = model.i32(old + value.run(state))
            else:
                old = state.z[position]
                state.z[position] = model.i32(old + value.run(state))

        place = f"z[{index.text}]" if target == "z" else target
        return Node(f"{place} += {value.text};", run)

    def moved(self) -> Node:
        """A move out of a variable, on one path or on all, and a store after it."""
        one = self.name()
        name, callee, new, put = self.one_of(
            [
                ("s", model.eat, model.make_string, lambda e, v: setattr(e, "s", v)),
                ("p.s", model.eat, model.make_string, lambda e, v: setattr(e.p, "s", v)),
                ("p", model.eat_p, model.make_p, lambda e, v: setattr(e, "p", v)),
                ("a", model.eat_a, model.make_a, lambda e, v: setattr(e, "a", v)),
            ]
        )
        source = {**model.STRINGS, **model.STRUCTS, **model.ARRAYS}[name]
        call = callee(Node(f"take {name}", source.run))
        if self.below(2) == 0:
            call = model.conditional(self.boolean(1), call, model.make_int(self.name(), self.below(6)))
        value = new(one)

        def run(state: State) -> None:
            state.x = call.run(state)
            put(state, value.run(state))

        return Node(f"x = {call.text}; {name} = {value.text};", run)

    def discard(self, text: str, value: Node) -> Node:
        def run(state: State) -> None:
            value.run(state)

        return Node(text, run)

    def locals(self, depth: int) -> Node:
        """New variables that the rest of a block lends, reads and drops."""
        k, one, two = self.name(), self.struct(depth), self.array(1)

        def run(state: State) -> None:
            u = one.run(state)
            w = two.run(state)
            state.say(f"lendP {u.s} {u.n}")
            state.say(f"lendA {w[0]} {w[1]}")
            state.say(f"see {w[0]}")
            state.say(f"lendA {w[0]} {w[1]}")
            state.x = u.n + 6 + len(w[0])

        text = (
            f"{{ let one{k}: P = {one.text}; let two{k}: String[2] = {two.text}; "
            f"x = lendP(one{k}) + lendA(two{k}) + see(first(two{k})) + lendA(two{k}); }}"
        )
        return Node(text, run)

    def kept_view(self) -> Node:
        """A view of a new string that a variable or an array keeps.

        A value that a local or a literal captures through a view belongs to a
        generated owner, which lives as long as the variable. In a loop that
        writes the elements of an array the owner ends with the round, so the
        view is read before that. A view
        of an existing string names `t`, which nothing stores to: a loop that
        stores to what a view of an earlier round names is refused.
        """
        k, new = self.name(), lambda: model.view(model.make_string(self.name()))
        part = model.part_s(model.make_p(self.name()))
        start, named = f'let v{k}: str = "w{k}";', model.view(model.STRINGS["t"])
        form = self.below(5 if self.loops > 0 else 6)
        if form == 5:
            # The variable outlives the block that stores the view.
            inside = self.boolean(1)
            stored = model.conditional(self.boolean(1), new(), self.pick([new, lambda: model.view(part), lambda: named]))
            words = f"{start} if ({inside.text}) {{ v{k} = {stored.text}; }} see(v{k});"
            value = Node("", lambda state: stored.run(state) if inside.run(state) else f"w{k}")
        elif form == 0:
            value = new()
            words = f"{start} v{k} = {value.text}; see(v{k});"
        elif form == 1:
            value = model.conditional(self.boolean(1), new(), named)
            words = f"{start} v{k} = {value.text}; see(v{k});"
        elif form == 2:
            both = model.array_literal(new(), new())
            value = model.element(both, 1)
            words = f"let v{k}: str[2] = {both.text}; see(v{k}[1]);"
        elif form == 3:
            value = part
            words = f"let v{k}: str = {value.text}; see(v{k});"
        else:
            value = part
            words = f'let v{k}: str[1][1] = [["w{k}"]]; for (borrow r in v{k}) {{ r = [{value.text}]; see(r[0]); }}'
        return self.discard(f"{{ {words} }}", model.see(value))

    def sequence(self, depth: int, count: int) -> Node:
        parts = [self.statement(depth) for _ in range(count)]

        def run(state: State) -> None:
            for part in parts:
                part.run(state)

        return Node(" ".join(part.text for part in parts), run)

    def branch(self, depth: int, size: int) -> Node:
        condition = self.boolean(size)
        then = self.sequence(depth - 1, 1 + self.below(2))
        other = self.sequence(depth - 1, 1)
        return Node(
            f"if ({condition.text}) {{ {then.text} }} else {{ {other.text} }}",
            lambda state: then.run(state) if condition.run(state) else other.run(state),
        )

    def switch(self, depth: int) -> Node:
        """Three labels; a body without `break` falls into the next one."""
        value = self.integer(1)
        self.leavable += 1
        bodies = [self.statement(depth - 1) for _ in range(3)]
        self.leavable -= 1
        falls = [self.below(3) == 0, self.below(3) == 0, False]

        def run(state: State) -> None:
            label = value.run(state) % 3
            while True:
                try:
                    bodies[label].run(state)
                except Break:
                    return
                if not falls[label]:
                    return
                label += 1

        labels = ["case 0", "case 1", "default"]
        clauses = [
            f"{label}: {body.text}" + ("" if fall else " break;") for label, body, fall in zip(labels, bodies, falls)
        ]
        return Node(f"switch ({value.text} % 3) {{ {' '.join(clauses)} }}", run)

    def deferred(self, depth: int) -> Node:
        k, body = self.name(), self.statement(depth - 1)

        def run(state: State) -> None:
            try:
                body.run(state)
            finally:
                state.say(f"d{k}")

        return Node(f'{{ defer {{ println("d{k}"); }} {body.text} }}', run)

    def leave(self) -> Node:
        """`break`, `continue` or `return` behind a condition."""
        condition = self.boolean(1)
        kinds = ["return"] + ["break"] * (self.leavable > 0) * 2 + ["continue"] * (self.loops > 0) * 2
        kind = self.one_of(kinds)
        value = self.integer(1) if kind == "return" else None

        def run(state: State) -> None:
            if not condition.run(state):
                return
            if value is not None:
                raise Return(_shown(value.run(state)))
            raise Break if kind == "break" else Continue

        words = kind if value is None else f"return {value.text}"
        return Node(f"if ({condition.text}) {{ {words}; }}", run)

    def loop_body(self, depth: int) -> Node:
        self.loops += 1
        self.leavable += 1
        body = self.sequence(depth - 1, 1 + self.below(3))
        self.loops -= 1
        self.leavable -= 1
        return body

    def loop(self, depth: int, size: int) -> Node:
        """A loop of any form that runs at most three rounds."""
        k = self.name()
        counter = Node(f"l{k}", lambda state: state.own[f"l{k}"])
        extra, body = self.boolean(size), self.loop_body(depth)
        low = Node(f"l{k} < 2", lambda state: counter.run(state) < 2)
        condition = self.one_of(
            [
                Node(f"{low.text} && {extra.text}", lambda state: low.run(state) and extra.run(state)),
                Node(f"{extra.text} && {low.text}", lambda state: extra.run(state) and low.run(state)),
                Node(
                    f"l{k} < 1 || (l{k} < 3 && {extra.text})",
                    lambda state: counter.run(state) < 1 or (counter.run(state) < 3 and extra.run(state)),
                ),
                low,
            ]
        )
        form = self.one_of(["for", "for", "while", "do"])

        def count(state: State) -> None:
            state.own[f"l{k}"] += 1

        def round_(state: State) -> bool:
            """Runs the body; false when it leaves the loop."""
            try:
                body.run(state)
            except Break:
                return False
            except Continue:
                pass
            return True

        def run(state: State) -> None:
            state.own[f"l{k}"] = 0
            if form == "do":
                while True:
                    count(state)
                    if not round_(state) or not condition.run(state):
                        return
            while condition.run(state):
                if form == "while":
                    count(state)
                if not round_(state):
                    return
                if form == "for":
                    count(state)

        if form == "for":
            return Node(f"for (let l{k}: i32 = 0; {condition.text}; l{k}++) {{ {body.text} }}", run)
        if form == "while":
            return Node(f"{{ let l{k}: i32 = 0; while ({condition.text}) {{ l{k}++; {body.text} }} }}", run)
        return Node(f"{{ let l{k}: i32 = 0; do {{ l{k}++; {body.text} }} while ({condition.text}); }}", run)

    def statement(self, depth: int) -> Node:
        size = self.one_of([1, 2, 2, 3])
        options: list[Callable[[], Node]] = [
            lambda: self.store("x", self.integer(size), lambda e, v: setattr(e, "x", v)),
            lambda: self.store("s", self.string(size), lambda e, v: setattr(e, "s", v)),
            lambda: self.store("p", self.struct(size), lambda e, v: setattr(e, "p", v)),
            lambda: self.store("p.s", self.string(size), lambda e, v: setattr(e.p, "s", v)),
            lambda: self.store("a", self.array(size), lambda e, v: setattr(e, "a", v)),
            lambda: self.store("q.p", self.struct(size), lambda e, v: setattr(e.q, "p", v)),
            lambda: self.store("q", self.whole(size), lambda e, v: setattr(e, "q", v)),
            lambda: self.store("q.a[1]", self.string(size), lambda e, v: e.q.a.__setitem__(1, v)),
            lambda: self.store("z[0]", self.integer(size), lambda e, v: e.z.__setitem__(0, v)),
            lambda: self.store_element(size),
            lambda: self.add_to(size),
            lambda: self.moved(),
            lambda: self.leave(),
            lambda: self.call_statement(size),
            lambda: self.locals(size),
            lambda: self.kept_view(),
        ]
        if self.loops > 0:
            options += [lambda: self.leave()] * 3
        if depth > 0:
            options += [
                lambda: self.branch(depth, size),
                lambda: self.loop(depth, size),
                lambda: self.loop(depth, size),
                lambda: self.loop(depth, size),
                lambda: self.deferred(depth),
                lambda: self.switch(depth),
            ]
        return self.pick(options)

    def call_statement(self, size: int) -> Node:
        value = self.pick(
            [
                lambda: model.see(self.a_view(size)),
                lambda: model.eat_p(self.struct(size)),
                lambda: self.words_and_number(size),
                lambda: model.p_literal(self.string(size), self.integer(size), n_first=self.below(2) == 0),
            ]
        )
        return self.discard(f"{value.text};", value)

    # -- functions ---------------------------------------------------------

    def function(self) -> tuple[str, str, Callable[[State], str]]:
        """The result type, the body, and what a call yields as text."""
        if self.below(3) == 0:
            result, value = self.one_of(
                [("i32", self.integer), ("bool", self.boolean), ("String", self.string)]
            )
            node = value(3)
            return result, f"return {node.text};", lambda state: _shown(node.run(state))
        node = self.statement(self.one_of([0, 1, 1, 2]))

        def run(state: State) -> str:
            try:
                node.run(state)
            except Return as returned:
                return str(returned)
            SHOW.run(state)
            return _shown(state.x)

        return "i32", f"{node.text}\n    {SHOW.text}\n    return x;", run
