"""The `pointers` family: the `values` family with raw pointers to its variables.

Every function starts with pointers to its own variables, and the module holds
one to `p`. Statements store through them, a value is stored into itself through
one, a literal takes parts of the variable it replaces, and callees change that
variable through a pointer, a writable lend or the module. The expected output
comes from the same model: a pointer is another name for a variable.

A program that reads what it moved out through a pointer is wrong by itself, and
the compiler refuses a pointer after a part of its target moved. So a value
leaves a variable only through a pointer of the statement's own, in a store that
gives the variable a new one, beside operands that read no owned value.
"""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

import model
import values
from model import Node, P, Q, State

# A pointer to an array has no written type, so those are inferred.
POINTERS = (
    "let pp: raw P = &p; let ps: raw String = &s; let pq: raw Q = &q; let pa = &a; let pz = &z;"
    " let a0: raw String = &a[0]; let a1: raw String = &a[1]; let kp: K = K { p: &p }; hold(&p);"
)

NUMBERS = [
    Node("pp.n", lambda e: e.p.n),
    Node("(*pp).n", lambda e: e.p.n),
    Node("pq.p.n", lambda e: e.q.p.n),
    Node("pq.m", lambda e: e.q.m),
    Node("(*pz)[1]", lambda e: e.z[1]),
    Node("kp.p.n", lambda e: e.p.n),
]
STRINGS = [
    Node("*ps", lambda e: e.s),
    Node("pp.s", lambda e: e.p.s),
    Node("(*pp).s", lambda e: e.p.s),
    Node("pq.p.s", lambda e: e.q.p.s),
    Node("pq.a[1]", lambda e: e.q.a[1]),
    Node("*a0", lambda e: e.a[0]),
    Node("(*pa)[1]", lambda e: e.a[1]),
    Node("kp.p.s", lambda e: e.p.s),
]
STRUCTS = [Node("*pp", lambda e: e.p), Node("pq.p", lambda e: e.q.p), Node("*gp", lambda e: e.p)]
ARRAYS = [Node("*pa", lambda e: e.a), Node("pq.a", lambda e: e.q.a)]

# Callees that change `p`: through a lend of the pointee, a pointer they get, by
# itself or in a struct, or the module's pointer.
UPDATES = [Node(text, model.UPDATE_P.run) for text in ("upP(borrow *pp)", "upG()", "upR(pp)", "upR(kp.p)")]
RENEWS = [Node(text, model.RENEW_P.run) for text in ("reP(borrow *pp)", "reG()", "reR(pp)", "reK(kp)", "reK(K { p: pp })")]
# Callees that read `p` through the module or a pointer they get.
TEXTS = [Node(text, lambda e: e.p.s + "+") for text in ("textG()", "textR(pp)", "textR(kp.p)")]
COPY_G = Node("copyG()", lambda e: P(e.p.s + "+", e.p.n))



def _update_slice(state: State) -> str:
    state.a[0] = "us"
    return "ns"


# A callee that changes an element of `a` through a slice.
UPDATE_SLICE = Node("upS(borrow slice(a, 0, 2))", _update_slice)

# Statements that begin with a pointer of the module at `p` and whose value
# points it at `q.p`: the store reaches `p`.
AIMED = [
    ("*aim = aimP(&q.p);", lambda e: setattr(e, "p", P("ap", 6))),
    ("aim[0] = aimP(&q.p);", lambda e: setattr(e, "p", P("ap", 6))),
    ("aim.s = aimS(&q.p);", lambda e: setattr(e.p, "s", "as")),
    ("(*aim).s = aimS(&q.p);", lambda e: setattr(e.p, "s", "as")),
    ("aim.n = aimN(&q.p);", lambda e: setattr(e.p, "n", 3)),
    ("aim.n += aimN(&q.p);", lambda e: setattr(e.p, "n", model.i32(e.p.n + 3))),
    ("*aim = P { s: aimS(&q.p), n: 4 };", lambda e: setattr(e, "p", P("as", 4))),
]


def _swapped(mark: str) -> Callable[[State], None]:
    """`t` takes the text of `p`, and the callee stores `mark` in its place."""

    def run(state: State) -> None:
        state.t, state.p.s = state.p.s, mark

    return run


def _grown(state: State) -> None:
    state.p.s += "+"


def _updated_beside(state: State) -> None:
    text = state.p.s
    number = model.UPDATE_P.run(state)
    state.q.p = P(text, number)


def _taken_element(taken: Callable[[State, str], None]) -> Callable[[State], None]:
    """An element of `q.a` is taken when `f` holds, and gets a new text."""

    def run(state: State) -> None:
        if state.f:
            taken(state, state.q.a[1])
        state.q.a[1] = "rf"

    return run


def _eaten(state: State, text: str) -> None:
    state.say(f"eat {text}")
    state.x += 2


def _nested_number(state: State) -> None:
    state.x = state.p.n if state.f else 1
    if state.f:
        model.UPDATE_P.run(state)


# Statements that name one storage twice: a value taken out of `p` beside a
# callee that changes `p`, a lambda that holds a pointer to it, a slice whose
# array the callee reaches, and an index that moves its own base.
SHARED = [
    ("let r: raw P = &p; t = swapR((*r).s, r);", _swapped("sw")),
    ("let r: raw P = &p; t = r.swapD((*r).s);", _swapped("sd")),
    ("let r: raw P = &p; putL((*r).s, borrow *r);", _grown),
    ("let r: raw P = &p; q.p = P { s: (*r).s, n: upR(r) };", _updated_beside),
    ("fromF(borrow p, [pp]() => { unsafe { return plus((*pp).s); } });", _grown),
    ("putS(slice(a, 0, 2), 0, a0);", lambda e: e.a.__setitem__(0, "nt")),
    ("putS(slice(a, 0, 2), x % 2, &a[x % 2]);", lambda e: e.a.__setitem__(e.x % 2, "nt")),
    (
        'let r: raw Q = &q; t = f ? idS((*r).a[1]) : t; q.a[1] = stringOf("rf");',
        _taken_element(lambda e, text: setattr(e, "t", text)),
    ),
    (
        'let r: raw Q = &q; q.p = f ? P { s: (*r).a[1], n: 3 } : q.p; q.a[1] = stringOf("rf");',
        _taken_element(lambda e, text: setattr(e.q, "p", P(text, 3))),
    ),
    (
        'let r: raw Q = &q; if (f && eat((*r).a[1]) > 0) { x += 2; } q.a[1] = stringOf("rf");',
        _taken_element(_eaten),
    ),
    (
        'let m: String[2][2] = [[stringOf("m0"), stringOf("m1")], [stringOf("m2"), stringOf("m3")]];'
        ' m[1][0] = f ? plus(m[1][0]) : stringOf("no"); s = plus(m[1][0]);',
        lambda e: setattr(e, "s", "m2++" if e.f else "no+"),
    ),
    (
        "let m: i32[2][2] = [[1, 2], [3, 4]]; for (borrow e in m) { e = [9, m[1][0]]; } x = m[1][1];",
        lambda e: setattr(e, "x", 3),
    ),
    (
        'let u: Q = f ? Q { p: P { s: stringOf("u"), n: p.n }, a: [stringOf("u0"), stringOf("u1")], m: upP(borrow p) }'
        ' : Q { p: P { s: stringOf("v"), n: 1 }, a: [stringOf("v0"), stringOf("v1")], m: 1 }; x = u.p.n;',
        _nested_number,
    ),
    ("aimz = &z[0]; x = aimz[aimZ(&p.n)];", lambda e: setattr(e, "x", e.z[0])),
    ("aimz = &z[0]; aimz[aimZ(&p.n)] += 1;", lambda e: e.z.__setitem__(0, model.i32(e.z[0] + 1))),
]

# Literals of numbers that read the array they replace; `{}` is a number.
REREADS = [
    "z = [{}, backS(slice(z, 0, 2))[0]];",
    "z = [{}, (*pz)[0]];",
    "*pz = [{}, z[0]];",
]


# Each variable stored into itself, by the pointer it goes through: it keeps its
# value.
SELF_STORES = [
    ("raw P = &p", "p = *r;"),
    ("raw P = &p", "p.s = r.s;"),
    ("raw P = &p", "r.s = r.s;"),
    ("raw String = &s", "s = *r;"),
    ("raw String = &a[0]", "a[0] = *r;"),
    ("raw Q = &q", "q = *r;"),
    ("raw Q = &q", "q.a = r.a;"),
    ("raw Q = &q", "q.p = r.p;"),
]


class Pointers(values.Values):
    """Chooses the nodes of one function that also uses pointers."""

    def integer(self, depth: int) -> Node:
        if depth <= 0 or self.below(4) > 0:
            return super().integer(depth)
        sub = depth - 1
        return self.pick(
            [
                lambda: self.one_of(NUMBERS),
                lambda: model.lend(self.one_of(STRINGS)),
                lambda: model.length(self.one_of(STRINGS)),
                lambda: model.see(model.view(self.one_of(STRINGS))),
                lambda: model.lend_p(self.one_of(STRUCTS)),
                lambda: model.lend_a(self.one_of(ARRAYS)),
                lambda: self.one_of(UPDATES),
                lambda: self.one_of(UPDATES),
                lambda: self.captured(),
                lambda: model.element(self.copied_numbers(sub), self.below(2)),
            ]
        )

    def captured(self) -> Node:
        """A lambda that lends `s` and is called at once.

        Its argument is simple: a choice between arrays there is refused (issue #451).
        """
        argument = values.Values.integer(self, 0)

        def run(state: State) -> int:
            added = argument.run(state)
            state.say(f"lend {state.s}")
            return model.i32(len(state.s) + added)

        return Node(f"([borrow s] (k: i32) => lend(s) + k)({argument.text})", run)

    def copied_numbers(self, depth: int) -> Node:
        """An array that a callee returns through a pointer to its parameter."""
        numbers = self.numbers(depth)
        return Node(f"backZ({numbers.text})", lambda state: list(numbers.run(state)))

    def struct(self, depth: int) -> Node:
        return self.one_of([*RENEWS, COPY_G]) if depth > 0 and self.below(4) == 0 else super().struct(depth)

    def string(self, depth: int) -> Node:
        if depth <= 0 or self.below(6) > 0:
            return super().string(depth)
        return self.one_of([*TEXTS, UPDATE_SLICE])

    def array(self, depth: int) -> Node:
        if depth <= 0 or self.below(5) > 0:
            return super().array(depth)
        whole = self.whole(depth - 1)
        return Node(f"backA({whole.text})", lambda state: whole.run(state).a)

    def statement(self, depth: int) -> Node:
        if depth > 0 and self.below(2) == 0:
            return super().statement(depth)
        size = self.one_of([1, 2, 2])
        return self.pick(
            [
                lambda: self.store("*pp", self.struct(size), lambda e, v: setattr(e, "p", v)),
                lambda: self.store("*pp", self.struct(size), lambda e, v: setattr(e, "p", v)),
                lambda: self.store("pp.s", self.string(size), lambda e, v: setattr(e.p, "s", v)),
                lambda: self.store("(*pp).n", self.integer(size), lambda e, v: setattr(e.p, "n", v)),
                lambda: self.store("*ps", self.string(size), lambda e, v: setattr(e, "s", v)),
                lambda: self.store("pq.p", self.struct(size), lambda e, v: setattr(e.q, "p", v)),
                lambda: self.store("pq.a[1]", self.string(size), lambda e, v: e.q.a.__setitem__(1, v)),
                lambda: self.store("*pq", self.whole(size), lambda e, v: setattr(e, "q", v)),
                lambda: self.store("*pa", self.array(size), lambda e, v: setattr(e, "a", v)),
                lambda: self.store("*a1", self.string(size), lambda e, v: e.a.__setitem__(1, v)),
                lambda: self.store("(*pz)[0]", self.integer(size), lambda e, v: e.z.__setitem__(0, v)),
                lambda: self.store("pp[0]", self.struct(size), lambda e, v: setattr(e, "p", v)),
                lambda: self.store("kp.p.s", self.string(size), lambda e, v: setattr(e.p, "s", v)),
                lambda: self.store("*kp.p", self.struct(size), lambda e, v: setattr(e, "p", v)),
                self.aimed,
                self.aimed,
                self.captured_store,
                self.shared,
                self.shared,
                self.reread,
                self.itself,
                self.itself,
                self.rebuilt,
                self.rebuilt,
                self.rebuilt,
            ]
        )

    def aimed(self) -> Node:
        store, change = self.one_of(AIMED)
        return Node(f"{{ aim = &p; {store} }}", change)

    def shared(self) -> Node:
        text, change = self.one_of(SHARED)
        return Node(f"{{ {text} }}", change)

    def reread(self) -> Node:
        text, number = self.one_of(REREADS), values.Values.integer(self, 0)

        def run(state: State) -> None:
            first = number.run(state)
            state.z = [first, state.z[0]]

        return Node("{ " + text.replace("{}", number.text) + " }", run)

    def captured_store(self) -> Node:
        """A lambda that stores into the array it captured."""
        index, other = self.an_index(), self.below(2)

        def run(state: State) -> None:
            state.a[index.run(state)] = state.a[other] + "+"

        return Node(f"([borrow a] (i: i32) => {{ a[i] = plus(a[{other}]); return i; }})({index.text});", run)

    def itself(self) -> Node:
        pointer, store = self.one_of(SELF_STORES)
        return Node(f"{{ let r: {pointer}; {store} }}", lambda state: None)

    def rebuilt(self) -> Node:
        """A store of a literal that takes parts of the variable it replaces."""
        number, one = values.Values.integer(self, 0), self.name()

        def struct(state: State) -> P:
            text = state.p.s
            return P(text, number.run(state))

        def with_struct(state: State) -> Q:
            part = state.q.p
            array = model.make_a(one).run(state)
            return Q(part, array, number.run(state))

        def with_array(state: State) -> Q:
            part = model.make_p(one).run(state)
            array = state.q.a
            return Q(part, array, number.run(state))

        to_p = lambda e, v: setattr(e, "p", v)  # noqa: E731
        pointer, target, text, run, other, put = self.one_of(
            [
                ("raw P = &p", "p", f"P {{ s: r.s, n: {number.text} }}", struct, model.make_p, to_p),
                ("raw P = &p", "*r", f"P {{ s: (*r).s, n: {number.text} }}", struct, model.make_p, to_p),
                (
                    "raw Q = &q",
                    "q",
                    f"Q {{ p: r.p, a: mkA({one}), m: {number.text} }}",
                    with_struct,
                    model.make_q,
                    lambda e, v: setattr(e, "q", v),
                ),
                (
                    "raw Q = &q",
                    "q",
                    f"Q {{ p: mkP({one}), a: r.a, m: {number.text} }}",
                    with_array,
                    model.make_q,
                    lambda e, v: setattr(e, "q", v),
                ),
                (
                    "raw String = &a[1]; let r0: raw String = &a[0]",
                    "a",
                    "[*r, *r0]",
                    lambda e: [e.a[1], e.a[0]],
                    model.make_a,
                    lambda e, v: setattr(e, "a", v),
                ),
            ]
        )
        value = Node(text, run)
        if self.below(2) == 0:
            fresh = other(self.name())
            condition = values.Values.boolean(self, 0)
            pair = (value, fresh) if self.below(2) == 0 else (fresh, value)
            value = model.conditional(condition, *pair)
        stored = self.store(target, value, put)
        return Node(f"{{ let r: {pointer}; {stored.text} }}", stored.run)

    def function(self) -> tuple[str, str, Callable[[State], Any]]:
        result, body, run = super().function()
        return result, f"unsafe {{ {POINTERS}\n    {body} }}", run
