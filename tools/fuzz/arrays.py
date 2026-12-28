"""The `arrays` family: functions that get a fixed array.

Every generated function comes with a function of its own that gets an array of
numbers, a pointer to the caller's first element and a writable slice of the
caller's array. It reads its parameter, changes it in every way the language
has, and changes the caller's array through the pointer, the slice and a pointer
of the module. The model is short: the parameter is a copy, made when the
function is called.

Another function lets a view of the array that it gets out: in its result, in a
container that the caller lent, or through a lambda. It leaves the array alone,
so the view shows the caller's array.
"""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass, field

import model
import values
from model import State

LENGTH = 3

# What the module has beside the model's prelude.
PRELUDE = """struct H { v: i32[3]; n: i32; }
let far: raw i32 = null;
let hits: i32 = 0;
func aimF(p: raw i32): void { far = p; }
func poke(i: i32, v: i32): i32 { unsafe { far[i] = v; } return v; }
func setV(borrow v: i32[], n: i32): i32 { v[1] = n; return v[0]; }
func sum3(b: i32[3]): i32 { let n: i32 = 0; for (e in b) { n = n * 2 + e; } return n; }
func upOwn(borrow b: i32[3], n: i32): i32 { b[1] = n; return sum3(b); }
func late(b: i32[3], i: i32, v: i32): i32 { let n: i32 = poke(i, v); return n + sum3(b); }
func each3<F: func(i32): i32>(b: i32[3], g: F): i32 { let n: i32 = 0; for (e in b) { n += g(e); } return n + b[2]; }
func mk3(k: i32): i32[3] { return [k, k + 1, k + 2]; }
func turn(b: i32[3]): i32[3] { return [b[2], b[0], b[1]]; }
func same3<T>(borrow b: T, v: T): T { b = v; return b; }
func part(b: i32[3], n: i32): i32[] { return n % 2 == 0 ? slice(b, 0, 2) : slice(b, 1, 3); }
func readV(borrow v: i32[]): i32 { return v[1]; }
func said(b: i32[3], k: i32): str { return b[1] % 2 == 0 ? "even" : "odd"; }
"""


@dataclass
class Frame:
    """The memory of one call of the generated callee."""

    b: list[int]
    # The caller's array, which the pointer, the slice and the module name.
    home: list[int]
    i: int
    n: int = 0


Number = Callable[[Frame, State], int]
Step = Callable[[Frame, State], None]


@dataclass(frozen=True)
class Piece:
    """Text of the callee and what it does."""

    text: str
    run: Callable[..., int | None] = field(compare=False)


def shown(b: list[int]) -> int:
    """What `sum3` returns."""
    n = 0
    for element in b:
        n = model.i32(n * 2 + element)
    return n


def _far_store(frame: Frame, index: int, value: int) -> int:
    frame.home[index] = value
    return value


class Arrays(values.Values):
    """Chooses a callee, the array that it gets, and what the caller prints."""

    # True when the callee may change its parameter.
    writable = False

    # -- the callee ----------------------------------------------------------

    def number(self, depth: int) -> Piece:
        k, v = self.below(LENGTH), self.below(9)
        simple = [
            lambda: Piece(str(v), lambda frame, state: v),
            lambda: Piece("i", lambda frame, state: frame.i),
            lambda: Piece(f"b[{k}]", lambda frame, state: frame.b[k]),
            lambda: Piece("b[i]", lambda frame, state: frame.b[frame.i]),
            lambda: Piece(f"w[{k}]", lambda frame, state: frame.home[k]),
            lambda: Piece(f"r[{k}]", lambda frame, state: frame.home[k]),
        ]
        if depth <= 0:
            return self.one_of(simple)()

        def total() -> Piece:
            return Piece("sum3(b)", lambda frame, state: shown(frame.b))

        def poked() -> Piece:
            value = self.number(depth - 1)
            return Piece(f"poke({k}, {value.text})", lambda frame, state: _far_store(frame, k, value.run(frame, state)))

        def added() -> Piece:
            left, right = self.number(depth - 1), self.number(depth - 1)
            text = f"({left.text} + {right.text})"

            def run(frame: Frame, state: State) -> int:
                first = left.run(frame, state)
                return model.i32(first + right.run(frame, state))

            return Piece(text, run)

        def chosen() -> Piece:
            left, right = self.number(depth - 1), self.number(depth - 1)

            def run(frame: Frame, state: State) -> int:
                return (left if frame.b[k] % 2 == 0 else right).run(frame, state)

            return Piece(f"(b[{k}] % 2 == 0 ? {left.text} : {right.text})", run)

        def own_copy() -> Piece:
            value = self.number(depth - 1)

            def run(frame: Frame, state: State) -> int:
                copy = list(frame.b)
                copy[1] = value.run(frame, state)
                return shown(copy)

            return Piece(f"upOwn(borrow b, {value.text})", run)

        def read_late() -> Piece:
            value = self.number(depth - 1)

            def run(frame: Frame, state: State) -> int:
                copy = list(frame.b)
                stored = _far_store(frame, k, value.run(frame, state))
                return model.i32(stored + shown(copy))

            return Piece(f"late(b, {k}, {value.text})", run)

        def viewed() -> Piece:
            return Piece(f"part(b, {v})[1]", lambda frame, state: frame.b[v % 2 + 1])

        def lent_view() -> Piece:
            # A read-only parameter has no writable view.
            if self.writable:
                return Piece("readV(borrow slice(b, 1, 3))", lambda frame, state: frame.b[2])
            return Piece("backS(slice(b, 0, 3))[2]", lambda frame, state: frame.b[2])

        def over() -> Piece:
            text = f"each3(b, [i] (e: i32) => e + poke({k}, i))"

            def run(frame: Frame, state: State) -> int:
                n = 0
                copy = list(frame.b)
                for element in copy:
                    n = model.i32(n + element + _far_store(frame, k, frame.i))
                return model.i32(n + copy[2])

            return Piece(text, run)

        return self.one_of([*simple[2:4], total, poked, poked, added, added, chosen, own_copy, read_late, viewed, lent_view, over])()

    def step(self, depth: int, own: bool) -> Piece:
        """A statement; `own` allows those that change the parameter."""
        k, value, at = self.below(LENGTH), self.number(self.below(3)), self.number(0)

        def store(text: str, put: Callable[[Frame, int], None]) -> Callable[[], Piece]:
            def run(frame: Frame, state: State) -> None:
                put(frame, value.run(frame, state))

            return lambda: Piece(text.replace("{}", value.text), run)

        def whole(frame: Frame, state: State) -> None:
            first = value.run(frame, state)
            frame.b[:] = [first, frame.b[k], 1]

        def update(frame: Frame, state: State) -> None:
            old = frame.b[k]
            frame.b[k] = model.i32(old + value.run(frame, state))

        def every(target: Callable[[Frame], list[int]]) -> Step:
            def run(frame: Frame, state: State) -> None:
                for at in range(LENGTH):
                    target(frame)[at] = model.i32(target(frame)[at] + frame.i)

            return run

        def captured(frame: Frame, state: State) -> None:
            frame.b[at.run(frame, state) % LENGTH] = 6

        def exchanged(frame: Frame, state: State) -> None:
            frame.b[:] = [frame.b[2], frame.b[0], frame.b[1]]

        outside = [
            store("n += {};", lambda frame, v: setattr(frame, "n", model.i32(frame.n + v))),
            store(f"r[{k}] = {{}};", lambda frame, v: frame.home.__setitem__(k, v)),
            store("*r = {};", lambda frame, v: frame.home.__setitem__(0, v)),
            store(f"w[{k}] = {{}};", lambda frame, v: frame.home.__setitem__(k, v)),
            store("setV(borrow w, {});", lambda frame, v: frame.home.__setitem__(1, v)),
            lambda: Piece("for (borrow e in w) { e += i; }", every(lambda frame: frame.home)),
            store("hits += {};", lambda frame, v: None),
            lambda: Piece("for (borrow e in b) { n += e; }", lambda frame, state: setattr(frame, "n", model.i32(frame.n + sum(frame.b)))),
        ]
        inside = [
            store(f"b[{k}] = {{}};", lambda frame, v: frame.b.__setitem__(k, v)),
            store("b[i] = {};", lambda frame, v: frame.b.__setitem__(frame.i, v)),
            lambda: Piece(f"b[{k}] += {value.text};", update),
            lambda: Piece(f"b[{k}]++;", lambda frame, state: frame.b.__setitem__(k, model.i32(frame.b[k] + 1))),
            lambda: Piece(f"b = [{value.text}, b[{k}], 1];", whole),
            store("b = [; {}];", lambda frame, v: frame.b.__setitem__(slice(None), [v] * LENGTH)),
            lambda: Piece("for (borrow e in b) { e += i; }", every(lambda frame: frame.b)),
            store(f"{{ let v: i32[] = slice(b, 1, 3); v[{k % 2}] = {{}}; }}", lambda frame, v: frame.b.__setitem__(1 + k % 2, v)),
            store(f"{{ let p: raw i32 = &b[{k}]; *p = {{}}; }}", lambda frame, v: frame.b.__setitem__(k, v)),
            store("setV(borrow slice(b, 0, 3), {});", lambda frame, v: frame.b.__setitem__(1, v)),
            # The argument is simple: a view of `b` there is refused.
            lambda: Piece(f"([borrow b] (t: i32) => {{ b[t % 3] = 6; return t; }})({at.text});", captured),
            lambda: Piece("b = turn(b);", exchanged),
        ]

        def guarded() -> Piece:
            inner = self.step(depth - 1, own)

            def run(frame: Frame, state: State) -> None:
                if frame.b[k] > 4:
                    inner.run(frame, state)

            return Piece(f"if (b[{k}] > 4) {{ {inner.text} }}", run)

        def repeated() -> Piece:
            inner, count = self.step(depth - 1, own), f"j{self.name()}"

            def run(frame: Frame, state: State) -> None:
                for _ in range(2):
                    inner.run(frame, state)

            return Piece(f"for (let {count}: i32 = 0; {count} < 2; ++{count}) {{ {inner.text} }}", run)

        nested = [guarded, repeated] if depth > 0 else []
        return self.one_of([*outside, *(inside if own else []), *nested])()

    def callee(self, name: str) -> tuple[str, str, Callable[[Frame, State], int]]:
        """The text of the callee, the mode of its array, and what it does."""
        mode = self.one_of(["", "const ", "borrow ", "borrow ", "take ", "take "])
        self.writable = mode in ("borrow ", "take ")
        steps = [self.step(2, self.writable) for _ in range(1 + self.below(4))]
        last = self.number(2)
        body = " ".join(step.text for step in steps)
        show = 'println($"b {b[0]} {b[1]} {b[2]} {n}");' if self.below(2) == 0 else ""
        text = (
            f"func {name}({mode}b: i32[3], r: raw i32, borrow w: i32[], i: i32): i32 {{ unsafe {{ let n: i32 = 0;"
            f" {body} {show} return n + {last.text}; }} }}\n"
        )

        def run(frame: Frame, state: State) -> int:
            for step in steps:
                step.run(frame, state)
            if show:
                state.say(f"b {frame.b[0]} {frame.b[1]} {frame.b[2]} {frame.n}")
            before = frame.n
            return model.i32(before + last.run(frame, state))

        return text, mode, run

    def keeper(self, name: str) -> tuple[str, str]:
        """A function that keeps a view of the whole array elsewhere, and the
        statements that call it with `{}` and leave the view in `v`."""
        kept = "let c: Array<i32[]> = arrayNew<i32[]>();"
        return self.one_of(
            [
                (
                    f"func {name}(borrow c: Array<i32[]>, b: i32[3]): void {{ let v: i32[] = slice(b, 0, 3); c.push(v); }}\n",
                    f"{kept} {name}(borrow c, {{}}); let v: i32[] = c.get(0)[0];",
                ),
                (
                    f"func {name}(b: i32[3]): Array<i32[]> {{ {kept} c.push(slice(b, 0, 3)); return c; }}\n",
                    f"let c: Array<i32[]> = {name}({{}}); let v: i32[] = c.get(0)[0];",
                ),
                (
                    f"func {name}<F: func(i32[]): void>(b: i32[3], g: F): void {{ g(slice(b, 0, 3)); }}\n",
                    f"let v: i32[] = backS(slice({{}}, 0, 1)); {name}({{}}, [borrow v] (w: i32[]) => {{ v = w; }});",
                ),
            ]
        )

    def viewer(self, name: str, i: int) -> tuple[str, slice]:
        """A function that returns a view of the array, and the view for `i`."""
        low = self.below(2)
        rest = slice(low, LENGTH)
        text, view = self.one_of(
            [
                (f"return slice(b, {low}, 3);", rest),
                (f"let v: i32[] = slice(b, {low}, 3); return v;", rest),
                ("return part(b, i);", slice(i % 2, i % 2 + 2)),
                (f"return i == 0 ? slice(b, 0, 2) : slice(b, {low}, 3);", slice(0, 2) if i == 0 else rest),
                (f"if (i > 5) {{ return slice(b, 0, 1); }} return backS(slice(b, {low}, 3));", rest),
            ]
        )
        return f"func {name}(b: i32[3], i: i32): i32[] {{ {text} }}\n", view

    # -- the caller ----------------------------------------------------------

    def function(self) -> tuple[str, str, Callable[[State], int]]:
        name, view = f"cb{self.seed}", f"vw{self.seed}"
        text, mode, call = self.callee(name)
        i, value = self.below(LENGTH), self.below(9)
        viewer, seen = self.viewer(view, i)
        looked = f"let v: i32[] = {view}({{}}, {i});"
        if self.below(3) == 0:
            (viewer, looked), seen = self.keeper(view), slice(0, LENGTH)
        self.declarations = text + viewer
        # The last argument may change the array that the first one read.
        moved = self.one_of([None, None, self.below(LENGTH)])
        lent = "borrow " if mode == "borrow " else ""
        # The array that is passed; the first four are the one that the callee
        # also reaches otherwise.
        passed, home, setup = self.one_of(
            [
                ("m", "m", "let m: i32[3] = [4, 5, 6];"),
                ("m", "m", "let m: i32[3] = [4, 5, 6];"),
                ("g[1]", "g[1]", "let g: i32[2][3] = [[1, 2, 3], [4, 5, 6]];"),
                ("h.v", "h.v", "let h: H = H { v: [4, 5, 6], n: 1 };"),
                ("mk3(4)", "m", "let m: i32[3] = [4, 5, 6];"),
                ("[4, 5, 6]", "m", "let m: i32[3] = [4, 5, 6];"),
            ]
        )
        fresh = passed != home
        argument = passed if fresh and lent == "" else f"{lent}{home if fresh else passed}"
        by_value = self.below(4) == 0
        called = "k" if by_value else name
        kept = f"let k: func({mode}i32[3], raw i32, borrow i32[], i32): i32 = {name}; " if by_value else ""
        swapped = self.below(3) == 0
        # The result cannot name the array, so the later argument comes too late.
        said = self.one_of([None, None, "{}", 'f ? {} : "none"', '!f && len({}) == 3 ? "yes" : "no"'])
        if said and home == "g[1]":
            # A debug compiler stops on an update of a row's element in an arm.
            said = "{}"
        body = (
            f"unsafe {{ {setup} aimF(&{home}[0]); {kept}"
            f"let o: i32 = {called}({argument}, &{home}[0], borrow slice({home}, 0, 3), {i if moved is None else f'poke({moved}, {i})'});"
            f' println($"m {{{home}[0]}} {{{home}[1]}} {{{home}[2]}}");'
            + (f" println({said.format(f'said({home}, {home}[1]++)')});" if said else "")
            + f" {looked.replace('{}', home)} poke({value % 3}, {value}); println($\"v {{v[0]}} {{v[1]}} {{len(v)}}\");"
            + (f" {home} = turn({home});" if swapped else "")
            + f' println($"m {{{home}[0]}} {{{home}[1]}} {{{home}[2]}} {{same3<i32[3]>(borrow {home}, mk3(o))[0]}}");'
            " return o; }"
        )

        def run(state: State) -> int:
            array = [4, 5, 6]
            own = list(array)
            if moved is not None:
                array[moved] = i
            result = call(Frame(own, array, i), state)
            state.say(f"m {array[0]} {array[1]} {array[2]}")
            if said:
                word = "even" if array[1] % 2 == 0 else "odd"
                called = said == "{}" or state.f == said.startswith("f")
                if not said.startswith("!"):
                    state.say(word if called else "none")
                else:
                    state.say("yes" if called and word == "odd" else "no")
                if called:
                    array[1] = model.i32(array[1] + 1)
            array[value % 3] = value
            part = array[seen]
            state.say(f"v {part[0]} {part[1]} {len(part)}")
            if swapped:
                array[:] = [array[2], array[0], array[1]]
            state.say(f"m {array[0]} {array[1]} {array[2]} {result}")
            return result

        return "i32", body, run

