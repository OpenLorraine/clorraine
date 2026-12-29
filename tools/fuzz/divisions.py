"""The `divisions` family: division and remainder of integers of every width.

Every function starts with one variable of each integer type, often at the end
of its range, and divides expressions over them: casts, bit operations, shifts,
choices and constants. Arithmetic wraps, the operation is as wide as its wider
operand, and the quotient is cut off towards zero. No function stops: a divisor
that is zero, or a quotient that does not fit, gets another divisor.

A check that the generated C does not need is a warning, and warnings are errors
in the strict build, so a pack that builds also shows that no check is idle.
"""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

import values
from model import State

# Each type with its sign and its width.
TYPES = {"i8": (True, 8), "u8": (False, 8), "i16": (True, 16), "u16": (False, 16), "i32": (True, 32), "u32": (False, 32)}


# What the module has beside the model's prelude: an enum of each sign, with the
# ends of its range among its members.
PRELUDE = """enum Up : u8 { None = 0, One = 1, Most = 255 }
enum Down : i16 { Least = -32768, Minus = -1, Two = 2 }
"""
MEMBERS = {"Up": {"None": 0, "One": 1, "Most": 255}, "Down": {"Least": -32768, "Minus": -1, "Two": 2}}


def bounds(ty: str) -> tuple[int, int]:
    signed, bits = TYPES[ty]
    return (-(1 << (bits - 1)), (1 << (bits - 1)) - 1) if signed else (0, (1 << bits) - 1)


def wrapped(ty: str, value: int) -> int:
    """`value` in the range of the type."""
    signed, bits = TYPES[ty]
    value &= (1 << bits) - 1
    return value - (1 << bits) if signed and value >> (bits - 1) else value


def quotient(left: int, right: int) -> int:
    whole = abs(left) // abs(right)
    return whole if (left < 0) == (right < 0) else -whole


def remainder(left: int, right: int) -> int:
    return left - quotient(left, right) * right


@dataclass(frozen=True)
class Number:
    """Source text of a type, and its value when `f` is set or not."""

    text: str
    ty: str
    run: Callable[[bool], int]


def _binary(operator: str, ty: str, left: Number, right: Number, apply: Callable[[int, int], int]) -> Number:
    return Number(
        f"({left.text} {operator} {right.text})", ty, lambda f: wrapped(ty, apply(left.run(f), right.run(f)))
    )


class Divisions(values.Values):
    """Chooses the numbers of one function."""

    def variables(self) -> tuple[str, dict[str, int]]:
        """One variable of each type, whose value the C compiler cannot see."""
        found = {}
        for ty in TYPES:
            low, high = bounds(ty)
            found[ty] = self.one_of([low, low, high, low + 1, high - 1, 0, 1, 7, self.below(100)])
        start = " ".join(f"let n{ty}: {ty} = {ty}(given({self.literal('i32', wrapped('i32', value))}));" for ty, value in found.items())
        return start, found

    def literal(self, ty: str, value: int) -> str:
        """A constant of the type; the least number has no literal of its own."""
        if ty == "i32" and value == bounds("i32")[0]:
            return "(-2147483647 - 1)"
        return f"{ty}({value})"

    def number(self, ty: str, depth: int) -> Number:
        low, high = bounds(ty)
        constant = self.one_of([low, high, 1, 2, 3, 10, high // 2])
        simple = [
            lambda: Number(f"n{ty}", ty, lambda f: self.own[ty]),
            lambda: Number(f"n{ty}", ty, lambda f: self.own[ty]),
            lambda: Number(self.literal(ty, constant), ty, lambda f: constant),
        ]
        if depth <= 0:
            return self.one_of(simple)()
        sub = depth - 1

        def cast() -> Number:
            inner = self.number(self.one_of(list(TYPES)), sub)
            return Number(f"{ty}({inner.text})", ty, lambda f: wrapped(ty, inner.run(f)))

        def member() -> Number:
            enum = self.one_of(list(MEMBERS))
            return Number(f"{ty}(e{enum})", ty, lambda f: wrapped(ty, MEMBERS[enum][self.members[enum]]))

        def bits() -> Number:
            left, right = self.number(ty, sub), self.number(ty, 0)
            operator, apply = self.one_of(
                [("&", lambda a, b: a & b), ("|", lambda a, b: a | b), ("^", lambda a, b: a ^ b)]
            )
            if operator == "|" and right.text == self.literal(ty, high):
                # An `|` with all bits of a narrow type fails the strict build
                # beside a quotient.
                operator, apply = "&", lambda a, b: a & b
            return _binary(operator, ty, left, right, apply)

        def shifted() -> Number:
            left, count = self.number(ty, sub), self.below(TYPES[ty][1])
            return Number(f"({left.text} >> {count})", ty, lambda f: left.run(f) >> count)

        def arithmetic() -> Number:
            left, right = self.number(ty, sub), self.number(ty, 0)
            operator, apply = self.one_of([("+", lambda a, b: a + b), ("-", lambda a, b: a - b), ("*", lambda a, b: a * b)])
            return _binary(operator, ty, left, right, apply)

        def choice() -> Number:
            then, other = self.number(ty, sub), self.number(ty, sub)
            return Number(f"(f ? {then.text} : {other.text})", ty, lambda f: (then if f else other).run(f))

        return self.one_of([*simple[:2], cast, cast, member, bits, bits, shifted, arithmetic, choice, lambda: self.divided(ty, sub)])()

    def divided(self, ty: str, depth: int) -> Number:
        """A quotient or a remainder of type `ty`: one operand has that type,
        and the other may be narrower."""
        signed, bits = TYPES[ty]
        narrower = [other for other, (sign, width) in TYPES.items() if sign == signed and width <= bits]
        left, right = self.number(ty, depth), self.number(self.one_of(narrower), depth)
        if self.below(3) == 0 and right.ty != ty:
            left, right = self.number(right.ty, depth), self.number(ty, depth)
        low = bounds(ty)[0]

        def stops(divisor: Number) -> bool:
            return any(divisor.run(f) == 0 or (signed and divisor.run(f) == -1 and left.run(f) == low) for f in (True, False))

        if stops(right):
            odd, plain = right, right
            right = Number(f"({plain.text} | {plain.ty}(1))", plain.ty, lambda f: odd.run(f) | 1)
        if stops(right):
            right = Number(self.literal(ty, 3), ty, lambda f: 3)
        operator, apply = self.one_of([("/", quotient), ("/", quotient), ("%", remainder)])
        return _binary(operator, ty, left, right, apply)

    def function(self) -> tuple[str, str, Callable[[State], Any]]:
        start, self.own = self.variables()
        self.members = {enum: self.one_of(list(values)) for enum, values in MEMBERS.items()}
        # A call hides the value from the C compiler.
        start += "".join(f" let e{enum}: {enum} = given(1) == 1 ? {enum}.{name} : {enum}.{next(iter(MEMBERS[enum]))};" for enum, name in self.members.items())
        shown = [self.divided(self.one_of(list(TYPES)), self.below(4)) for _ in range(1 + self.below(4))]
        # A compound assignment divides its target.
        ty = self.one_of(["i32", "u32", "i16"])
        divided = self.divided(ty, 1)
        steps, stored = [], divided
        for _ in range(self.below(3)):
            divisor = self.one_of([2, 3, 7, bounds(ty)[1]])
            operator, apply = self.one_of([("/=", quotient), ("%=", remainder)])
            steps.append(f"v {operator} {self.literal(ty, divisor)};")
            stored = Number("v", ty, lambda f, before=stored, by=divisor, do=apply: wrapped(ty, do(before.run(f), by)))
        text = " ".join(f"{{{number.text}}}" for number in shown)
        body = f'{start} let v: {ty} = {divided.text}; {" ".join(steps)} println($"{text} {{v}}"); return i32(v);'

        def run(state: State) -> int:
            state.say(" ".join(str(number.run(state.f)) for number in [*shown, stored]))
            return wrapped("i32", stored.run(state.f))

        return "i32", body, run
