"""A model of a small part of the language, for programs with a known output.

A `Node` is a piece of source text and a function that evaluates it on a
`State`, the variables of the function it stands in. The rules are those of
the specification: operands, arguments, fields, elements and placeholders run
in source order; `&&`, `||` and `? :` run the condition and then exactly one
side; a compound assignment reads its target first, and an index of a target
runs before the value; a lend changes nothing in the caller unless the
parameter is a writable lend of a value that owns something.

Every helper of the prelude prints a line when it runs, so the output shows
the order of all parts and any part that should not have run. The model never
looks at a compiler or at C.
"""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass, field
from typing import Any


def i32(value: int) -> int:
    """`value`, which must fit: the language wraps, and this model does not."""
    if not -(2**31) <= value < 2**31:
        raise OverflowError(f"{value} is no i32")
    return value


PRELUDE = """module g;
import { println } from std.io;
import { slice, Array, arrayNew } from std.mem;
import { String, stringOf } from std.text;
struct P { s: String; n: i32; }
struct Q { p: P; a: String[2]; m: i32; }
struct W { v: str[2]; n: i32; }
struct N { v: i32[2]; n: i32; }
func nb(k: i32, v: bool): bool { println($"b{k}"); return v; }
func given(v: i32): i32 { return v; }
func ni(k: i32, v: i32): i32 { println($"i{k}"); return v; }
func ns(k: i32): String { println($"s{k}"); return stringOf($"t{k}"); }
func same(take s: String): String { println("same"); return s; }
func plus(s: String): String { return stringOf($"{s}+"); }
func eat(take s: String): i32 { println($"eat {s}"); return i32(len(s)); }
func lend(s: String): i32 { println($"lend {s}"); return i32(len(s)); }
func view(s: String): str { return s; }
func see(v: str): i32 { println($"see {v}"); return i32(len(v)); }
func mkP(k: i32): P { println($"P{k}"); return P { s: stringOf($"p{k}"), n: k }; }
func eatP(take p: P): i32 { println($"eatP {p.s} {p.n}"); return p.n; }
func lendP(p: P): i32 { println($"lendP {p.s} {p.n}"); return p.n; }
func upP(borrow p: P): i32 { p.s = stringOf("up"); p.n = p.n + 1; return p.n; }
func reP(borrow p: P): P { p.s = stringOf("re"); return P { s: stringOf("new"), n: p.n + 5 }; }
let gp: raw P = null;
func hold(p: raw P): void { gp = p; }
func upG(): i32 { return unsafe upP(borrow *gp); }
func reG(): P { return unsafe reP(borrow *gp); }
func textG(): String { let r: raw P = gp; return unsafe plus(r.s); }
func copyG(): P { let r: raw P = gp; return unsafe P { s: plus(r.s), n: r.n }; }
struct K { p: raw P; }
func textR(p: raw P): String { return unsafe plus(p.s); }
func upR(p: raw P): i32 { return unsafe upP(borrow *p); }
func reR(p: raw P): P { return unsafe reP(borrow *p); }
func reK(k: K): P { return reR(k.p); }
func swapR(take s: String, p: raw P): String { unsafe { (*p).s = stringOf("sw"); } return s; }
func upS(borrow v: String[]): String { v[0] = stringOf("us"); return stringOf("ns"); }
let aim: raw P = null;
func aimS(p: raw P): String { aim = p; return stringOf("as"); }
func aimP(p: raw P): P { aim = p; return P { s: stringOf("ap"), n: 6 }; }
func aimN(p: raw P): i32 { aim = p; return 3; }
let aimz: raw i32 = null;
func aimZ(p: raw i32): i32 { aimz = p; return 0; }
func renT(p: raw String): String { unsafe { *p = stringOf("rt"); } return stringOf("nt"); }
func idS(take s: String): String { return s; }
func putS(take w: String[], i: i32, p: raw String): void { w[i] = renT(p); }
func backS(v: i32[]): i32[] { return v; }
func fromF<F: func(): String>(borrow p: P, f: F): void { p.s = f(); }
func swapD(p: raw P, take s: String): String { unsafe { (*p).s = stringOf("sd"); } return s; }
func putL(take s: String, borrow p: P): void { p.s = plus(s); }
func backZ(z: i32[2]): i32[2] { unsafe { let p = &z; return *p; } }
func backA(take q: Q): String[2] { unsafe { let p = &q.a; return *p; } }
func mkA(k: i32): String[2] { println($"A{k}"); return [stringOf($"a{k}"), stringOf($"c{k}")]; }
func eatA(take a: String[2]): i32 { println($"eatA {a[0]} {a[1]}"); return 2; }
func lendA(a: String[2]): i32 { println($"lendA {a[0]} {a[1]}"); return 3; }
func first(a: String[2]): str { return a[0]; }
func at(a: String[2], i: i32): str { return a[i]; }
func mkQ(k: i32): Q { println($"Q{k}"); return Q { p: mkP(k), a: mkA(k), m: k }; }
func lendQ(q: Q): i32 { println($"lendQ {q.p.s} {q.a[1]} {q.m}"); return q.m; }
func mkV(k: i32): str[2] { println($"V{k}"); return ["v", "vv"]; }
func lendW(w: W): i32 { println($"lendW {w.v[0]} {w.v[1]} {w.n}"); return w.n; }
func pair(a: i32, b: i32): i32 { return a * 3 + b; }
func lendN(n: N): i32 { println($"lendN {n.v[0]} {n.v[1]} {n.n}"); return n.n; }
func upZ(borrow z: i32[]): i32 { z[0] = z[0] + 1; return z[0]; }
func sum(v: i32[]): i32 { let n: i32 = 0; for (borrow e in v) { n = n + e; } println($"sum {n}"); return n; }
func join(v: String[]): i32 { for (borrow e in v) { println($"- {e}"); } return i32(len(v)); }
"""

# The variables every generated function starts with, as `State` has them.
VARIABLES = """    let x: i32 = 1; let s: String = stringOf("S"); let t: String = stringOf("T");
    let p: P = P { s: stringOf("ps"), n: 7 }; let a: String[2] = [stringOf("a0"), stringOf("a1")];
    let q: Q = Q { p: P { s: stringOf("qp"), n: 8 }, a: [stringOf("q0"), stringOf("q1")], m: 9 };
    let z: i32[2] = [4, 5];
"""


@dataclass
class P:
    """The prelude's struct `P`."""

    s: str
    n: int


@dataclass
class Q:
    """The prelude's struct `Q`."""

    p: P
    a: list[str]
    m: int


@dataclass
class W:
    """The prelude's struct `W`: two views and a number."""

    v: list[str]
    n: int


@dataclass
class N:
    """The prelude's struct `N`: two numbers in an array, and one more."""

    v: list[int]
    n: int


@dataclass
class State:
    """The variables of one call of a generated function, and its output."""

    f: bool
    lines: list[str] = field(default_factory=list)
    x: int = 1
    s: str = "S"
    t: str = "T"
    p: P = field(default_factory=lambda: P("ps", 7))
    a: list[str] = field(default_factory=lambda: ["a0", "a1"])
    q: Q = field(default_factory=lambda: Q(P("qp", 8), ["q0", "q1"], 9))
    z: list[int] = field(default_factory=lambda: [4, 5])
    # The variables a statement declares for itself, by name.
    own: dict[str, Any] = field(default_factory=dict)

    def say(self, line: str) -> None:
        self.lines.append(line)


@dataclass(frozen=True)
class Node:
    """Source text and what evaluating it does and yields."""

    text: str
    run: Callable[[State], Any]


def evaluate(node: Node, flag: bool = True) -> tuple[list[str], Any]:
    """The lines a node prints and its value, on fresh variables."""
    state = State(flag)
    value = node.run(state)
    return state.lines, value


# ---------------------------------------------------------------------------
# Calls of the prelude
# ---------------------------------------------------------------------------


def _said(line: str, value: Any) -> Callable[[State], Any]:
    def run(state: State) -> Any:
        state.say(line)
        return value

    return run


def make_bool(k: int, value: bool) -> Node:
    return Node(f"nb({k}, {str(value).lower()})", _said(f"b{k}", value))


def make_int(k: int, value: int) -> Node:
    return Node(f"ni({k}, {value})", _said(f"i{k}", value))


def make_string(k: int) -> Node:
    return Node(f"ns({k})", _said(f"s{k}", f"t{k}"))


def _new_p(state: State, k: int) -> P:
    state.say(f"P{k}")
    return P(f"p{k}", k)


def _new_a(state: State, k: int) -> list[str]:
    state.say(f"A{k}")
    return [f"a{k}", f"c{k}"]


def _new_q(state: State, k: int) -> Q:
    state.say(f"Q{k}")
    p = _new_p(state, k)
    return Q(p, _new_a(state, k), k)


def make_p(k: int) -> Node:
    return Node(f"mkP({k})", lambda state: _new_p(state, k))


def make_a(k: int) -> Node:
    return Node(f"mkA({k})", lambda state: _new_a(state, k))


def make_q(k: int) -> Node:
    return Node(f"mkQ({k})", lambda state: _new_q(state, k))


def make_v(k: int) -> Node:
    return Node(f"mkV({k})", _said(f"V{k}", ["v", "vv"]))


def _unary(name: str, node: Node, line: Callable[[Any], str | None], value: Callable[[Any], Any]) -> Node:
    """A call with one argument: the argument runs, then the callee prints."""

    def run(state: State) -> Any:
        argument = node.run(state)
        text = line(argument)
        if text is not None:
            state.say(text)
        return value(argument)

    return Node(f"{name}({node.text})", run)


def same(node: Node) -> Node:
    return _unary("same", node, lambda _: "same", lambda v: v)


def plus(node: Node) -> Node:
    return _unary("plus", node, lambda _: None, lambda v: v + "+")


def eat(node: Node) -> Node:
    return _unary("eat", node, lambda v: f"eat {v}", len)


def lend(node: Node) -> Node:
    return _unary("lend", node, lambda v: f"lend {v}", len)


def view(node: Node) -> Node:
    return _unary("view", node, lambda _: None, lambda v: v)


def see(node: Node) -> Node:
    return _unary("see", node, lambda v: f"see {v}", len)


def string_of(node: Node) -> Node:
    return _unary("stringOf", node, lambda _: None, lambda v: v)


def eat_p(node: Node) -> Node:
    return _unary("eatP", node, lambda v: f"eatP {v.s} {v.n}", lambda v: v.n)


def lend_p(node: Node) -> Node:
    return _unary("lendP", node, lambda v: f"lendP {v.s} {v.n}", lambda v: v.n)


def eat_a(node: Node) -> Node:
    return _unary("eatA", node, lambda v: f"eatA {v[0]} {v[1]}", lambda _: 2)


def lend_a(node: Node) -> Node:
    return _unary("lendA", node, lambda v: f"lendA {v[0]} {v[1]}", lambda _: 3)


def lend_q(node: Node) -> Node:
    return _unary("lendQ", node, lambda v: f"lendQ {v.p.s} {v.a[1]} {v.m}", lambda v: v.m)


def lend_w(node: Node) -> Node:
    return _unary("lendW", node, lambda v: f"lendW {v.v[0]} {v.v[1]} {v.n}", lambda v: v.n)


def lend_n(node: Node) -> Node:
    return _unary("lendN", node, lambda v: f"lendN {v.v[0]} {v.v[1]} {v.n}", lambda v: v.n)


def sum_of(node: Node) -> Node:
    return _unary("sum", node, lambda v: f"sum {i32(sum(v))}", sum)


def join(node: Node) -> Node:
    """Prints each string of a slice on a line of its own."""

    def run(state: State) -> int:
        elements = node.run(state)
        for element_ in elements:
            state.say(f"- {element_}")
        return len(elements)

    return Node(f"join({node.text})", run)


def slice_from(array: Node, low: Node) -> Node:
    """The elements of an array of two from `low` on: the array runs first."""

    def run(state: State) -> list[Any]:
        elements = array.run(state)
        return elements[low.run(state) :]

    return Node(f"slice({array.text}, usize({low.text}), 2)", run)


def first(node: Node) -> Node:
    return _unary("first", node, lambda _: None, lambda v: v[0])


def at(array: Node, index: Node) -> Node:
    def run(state: State) -> str:
        elements = array.run(state)
        return elements[index.run(state)]

    return Node(f"at({array.text}, {index.text})", run)


def length(node: Node) -> Node:
    return Node(f"i32(len({node.text}))", lambda state: len(node.run(state)))


def pair(left: Node, right: Node) -> Node:
    def run(state: State) -> int:
        a = left.run(state)
        return i32(a * 3 + right.run(state))

    return Node(f"pair({left.text}, {right.text})", run)


def _update_p(state: State) -> int:
    state.p.s = "up"
    state.p.n += 1
    return state.p.n


def _renew_p(state: State) -> P:
    state.p.s = "re"
    return P("new", state.p.n + 5)


def _update_z(state: State) -> int:
    state.z[0] = i32(state.z[0] + 1)
    return state.z[0]


# Writable lends of a struct that owns a string and of a slice: the caller sees
# the change.
UPDATE_P = Node("upP(borrow p)", _update_p)
RENEW_P = Node("reP(borrow p)", _renew_p)
UPDATE_Z = Node("upZ(borrow slice(z, 0, 2))", _update_z)


# ---------------------------------------------------------------------------
# Reads
# ---------------------------------------------------------------------------


def constant(value: int) -> Node:
    return Node(str(value), lambda _: value)


def text(value: str) -> Node:
    return Node(f'"{value}"', lambda _: value)


FLAG = Node("f", lambda state: state.f)
X = Node("x", lambda state: state.x)
X_BIT = Node("x % 2", lambda state: state.x % 2)
P_N = Node("p.n", lambda state: state.p.n)
Q_M = Node("q.m", lambda state: state.q.m)
Z_1 = Node("z[1]", lambda state: state.z[1])
Z = Node("z", lambda state: state.z)
STRINGS = {
    "s": Node("s", lambda state: state.s),
    "t": Node("t", lambda state: state.t),
    "p.s": Node("p.s", lambda state: state.p.s),
    "q.p.s": Node("q.p.s", lambda state: state.q.p.s),
    "a[0]": Node("a[0]", lambda state: state.a[0]),
    "a[1]": Node("a[1]", lambda state: state.a[1]),
    "q.a[1]": Node("q.a[1]", lambda state: state.q.a[1]),
}
ARRAYS = {"a": Node("a", lambda state: state.a), "q.a": Node("q.a", lambda state: state.q.a)}
WHOLE = Node("q", lambda state: state.q)
STRUCTS = {"p": Node("p", lambda state: state.p), "q.p": Node("q.p", lambda state: state.q.p)}


def step_x(prefix: bool) -> Node:
    """`++x` or `x++` as a value."""

    def run(state: State) -> int:
        old = state.x
        state.x = i32(old + 1)
        return state.x if prefix else old

    return Node("(++x)" if prefix else "(x++)", run)


def part_s(node: Node) -> Node:
    return Node(f"{node.text}.s", lambda state: node.run(state).s)


def part_n(node: Node) -> Node:
    return Node(f"{node.text}.n", lambda state: node.run(state).n)


def part_p(node: Node) -> Node:
    return Node(f"{node.text}.p", lambda state: node.run(state).p)


def part_a(node: Node) -> Node:
    return Node(f"{node.text}.a", lambda state: node.run(state).a)


def part_v(node: Node) -> Node:
    return Node(f"{node.text}.v", lambda state: node.run(state).v)


# ---------------------------------------------------------------------------
# Operators and literals
# ---------------------------------------------------------------------------


def conditional(condition: Node, then: Node, other: Node) -> Node:
    return Node(
        f"({condition.text} ? {then.text} : {other.text})",
        lambda state: then.run(state) if condition.run(state) else other.run(state),
    )


def logical_and(left: Node, right: Node) -> Node:
    return Node(f"({left.text} && {right.text})", lambda state: left.run(state) and right.run(state))


def logical_or(left: Node, right: Node) -> Node:
    return Node(f"({left.text} || {right.text})", lambda state: left.run(state) or right.run(state))


def negation(node: Node) -> Node:
    return Node(f"!({node.text})", lambda state: not node.run(state))


def greater(node: Node, bound: int) -> Node:
    return Node(f"{node.text} > {bound}", lambda state: node.run(state) > bound)


_COMPARE = {
    ">": lambda a, b: a > b,
    "<": lambda a, b: a < b,
    "==": lambda a, b: a == b,
    "!=": lambda a, b: a != b,
}


def compare(left: Node, operator: str, right: Node) -> Node:
    def run(state: State) -> bool:
        a = left.run(state)
        return _COMPARE[operator](a, right.run(state))

    return Node(f"{left.text} {operator} {right.text}", run)


def add(left: Node, right: Node) -> Node:
    def run(state: State) -> int:
        a = left.run(state)
        return i32(a + right.run(state))

    return Node(f"({left.text} + {right.text})", run)


def _literal(name: str, make: Callable[[Any, int], Any], owned: tuple[str, Node], n: Node, n_first: bool) -> Node:
    """A struct literal; the fields run in the order they are written in."""

    def run(state: State) -> Any:
        if n_first:
            number = n.run(state)
            return make(owned[1].run(state), number)
        value = owned[1].run(state)
        return make(value, n.run(state))

    fields = [f"{owned[0]}: {owned[1].text}", f"n: {n.text}"]
    return Node(f"{name} {{ {', '.join(reversed(fields) if n_first else fields)} }}", run)


def p_literal(s: Node, n: Node, n_first: bool = False) -> Node:
    return _literal("P", P, ("s", s), n, n_first)


def w_literal(v: Node, n: Node, n_first: bool = False) -> Node:
    return _literal("W", W, ("v", v), n, n_first)


def n_literal(v: Node, n: Node, n_first: bool = False) -> Node:
    return _literal("N", N, ("v", copied(v)), n, n_first)


def q_literal(p: Node, a: Node, m: Node) -> Node:
    def run(state: State) -> Q:
        part, strings = p.run(state), a.run(state)
        return Q(part, strings, m.run(state))

    return Node(f"Q {{ p: {p.text}, a: {a.text}, m: {m.text} }}", run)


def copied(array: Node) -> Node:
    """An array of numbers that a literal takes: it keeps what it read."""
    return Node(array.text, lambda state: list(array.run(state)))


def array_literal(one: Node, two: Node) -> Node:
    def run(state: State) -> list[Any]:
        value = one.run(state)
        return [value, two.run(state)]

    return Node(f"[{one.text}, {two.text}]", run)


def element(array: Node, index: int) -> Node:
    return Node(f"{array.text}[{index}]", lambda state: array.run(state)[index])


def element_at(array: Node, index: Node) -> Node:
    """An element at a computed index: the array runs, then the index."""

    def run(state: State) -> Any:
        elements = array.run(state)
        return elements[index.run(state)]

    return Node(f"{array.text}[{index.text}]", run)


def template(*nodes: Node) -> Node:
    """A template with the nodes as its placeholders, in order."""
    placeholders = " ".join(f"{{{node.text}}}" for node in nodes)
    return Node(f'$"[{placeholders}]"', lambda state: f"[{' '.join(str(node.run(state)) for node in nodes)}]")
