# Findings ledger: v1.4.1 residuals (Phase B and B2)

Review diff: `be371af3..796ce58b`. Fix diff: the T-08B.18 fix commit.

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | T-08B.18 | MAJOR | compiler/src/sema/ops.rs | fixed |
| RV-002 | T-08B.18 | MAJOR | compiler/src/sema/call.rs | fixed |
| AP-001 | T-08B.18 | MAJOR | docs/known-limitations.md, docs/amiga-sdk/registry.tsv | fixed |
| RV-003 | T-08B.18 | MINOR | compiler/src/sema/ops.rs | fixed |
| RV-004 | T-08B.18 | MINOR | compiler/src/parse/tests.rs | fixed |
| RV-005 | T-08B.18 | MINOR | compiler/src/parse/mod.rs | fixed |
| RV-006 | T-08B.18 | MINOR | compiler/src/sema/ops.rs | fixed |
| SR-001 | T-08B.18 | MINOR | compiler/src/own/instance_check.rs | fixed |
| SR-002 | T-08B.18 | MINOR | compiler/src/own/instance_check.rs | fixed |
| SR-003 | T-08B.18 | MINOR | compiler/src/sema/call.rs, compiler/src/sema/ops.rs | fixed |
| SR-004 | T-08B.18 | MINOR | compiler/src/parse/mod.rs | fixed |
| SR-005 | T-08B.18 | MINOR | compiler/src/sema/call.rs | fixed |
| SR-006 | T-08B.18 | MINOR | compiler/src/sema/ops.rs | fixed |
| EI-N01 | T-08B.18 | MINOR | compiler/src/sema/expr.rs | fixed |
| EI-N02 | T-08B.18 | MINOR | compiler/src/sema/expr.rs | fixed |
| AP-002 | T-08B.18 | MINOR | docs/known-limitations.md | fixed |
| AP-003 | T-08B.18 | MINOR | site/public/screenshots/gui31-showcase.png | deferred |
| AP-004 | T-08B.18 re-review | MINOR | docs/known-limitations.md, docs/amiga-sdk/registry.tsv | fixed |
| RR-001 | T-08B.18 re-review | MAJOR | compiler/src/sema/expr.rs | fixed |
| RR-002 | T-08B.18 re-review | MINOR | compiler/src/own/instance_check.rs | fixed |
| RR-003 | T-08B.18 re-review | MINOR | compiler/src/sema/ops.rs | fixed |
| RR-004 | T-08B.18 re-review | MINOR | compiler/src/sema/ops.rs, compiler/src/own/instance_check.rs | fixed |
| RR-006 | T-08B.18 re-review | MAJOR | compiler/src/sema/mod.rs, compiler/src/sema/expr.rs | fixed |
| RR-007 | T-08B.18 re-review | MINOR | compiler/src/sema/expr.rs | deferred |
| RR-008 | T-08B.18 re-review | MINOR | compiler/src/own/instance_check.rs | deferred |
| RR-009 | T-08B.18 re-review | MINOR | compiler/src/own/instance_check.rs | fixed |
| RR-010 | T-08B.18 re-review | MINOR | compiler/src/codegen | deferred |
| RR-011 | T-08B.18 re-review | MINOR | compiler/src/sema/call.rs | deferred |
| R2-001 | T-08B.18 re-review 2 | MAJOR | compiler/src/sema/ops.rs, compiler/src/own/instance_check.rs | fixed |
| R2-002 | T-08B.18 re-review 2 | MAJOR | compiler/src/sema/expr.rs, compiler/src/own/instance_check.rs | fixed |
| R2-003 | T-08B.18 re-review 2 | MINOR | compiler/src/sema/expr.rs | fixed |
| R2-004 | T-08B.18 re-review 2 | MINOR | compiler/src/own/instance_check.rs, compiler/src/sema/ops.rs | fixed |
| R3-001 | T-08B.18 re-review 3 | MAJOR | compiler/src/sema/expr.rs | fixed |
| R3-002 | T-08B.18 re-review 3 | MINOR | compiler/src/sema/expr.rs | fixed |
| R3-003 | T-08B.18 re-review 3 | MINOR | compiler/src/own/instance_check.rs | fixed |
| R3-004 | T-08B.18 re-review 3 | MINOR | compiler/src/sema/mod.rs, compiler/src/sema/expr.rs | fixed |
| R3-005 | T-08B.18 re-review 3 | MINOR | compiler/src/sema/ops.rs | deferred |
| R3-006 | T-08B.18 re-review 3 | MINOR | docs/known-limitations.md | fixed |
| R3-007 | T-08B.18 re-review 3 | MINOR | compiler/src/own/instance_check.rs | deferred |
| R3-008 | T-08B.18 re-review 3 | MINOR | compiler/src/codegen | deferred |
| PE-001 | T-08B.18 | MAJOR | compiler/src/own/instance_check.rs | deferred |
| PE-002 | T-08B.18 | MINOR | compiler/src/own/instance_check.rs | deferred |
| PE-003 | T-08B.18 | MINOR | compiler/src/sema/ops.rs | accepted |
| PE-004 | T-08B.18 | MINOR | comparison emission | deferred |

Key: RV = correctness review; SR = semantics review; AP = Amiga platform
review (its SR-001–SR-003); EI-N = behavior changes the emission audit noted;
PE = defects that also exist on v1.4.0.

- RV-001: `x && 1` in a generic body was accepted after #163. `&&`/`||`
  operands now keep the literal's own type; spec case
  `should_keep_the_condition_rule_for_a_literal_operand_of_and_or`.
- RV-002 = SR-005: the #197 overlay check now covers generic dot calls
  (receiver and arguments) and parameters that wrap a type parameter
  (`G<T>`); spec case `should_reject_an_overlay_passed_by_value_on_every_generic_call_path`.
- AP-001, AP-002: the docs and the registry no longer claim the target gate
  proves the #141 waits; the source-shape test is the regression check, and
  the 2.0+ backfill sentence names all four calls. AP-004 (re-review): no
  target field, `last` and `same` included, has been shown to fail without
  the waits, and the docs and the registry now say so.
- RV-003 = SR-006 (and the correctness review's PE-2): a literal beside an
  opaque member read is recorded and judged per instance against the
  member's resolved type.
- RV-004: parser unit tests for the owed `=`; they also found that a `[` or
  `?` after the owed `=` was read as a type suffix, now fixed.
- RV-005, SR-004: the #160 scan stops at a `(` right after a nested list
  closes; the false `E20009` is gone and 2,000 crossings in one list take
  11.7 s against 11.1 s for the control (was 34.6 s against 13.2 s).
- RV-006: `pointer_arithmetic` has its doc comment back; the `OpaqueOperand`
  doc names both users.
- SR-001, SR-002: an operation whose operand holds an operation already
  rejected at the same instance adds no report, and neither does the
  conversion of its result.
- SR-003: a type parameter heading a dotted call or an assignment target
  reports `E10219` once.
- EI-N01: `f64(5000000000)` is accepted again; the #211 rule applies to
  integer cast targets only.
- EI-N02: `Color.green` inside `func f<Color>` resolves to the module enum
  again; a type parameter is rejected as a value only when the name has no
  module meaning.
- AP-003 → #214 (recapture the screenshot). PE-001 (generic comparisons and
  unary operators on struct, `str`, or `bool` instances; EI-PRE-001,
  MEM-PRE-001, correctness PE-1, semantics PE-1/PE-2) → #212. PE-002
  (mixed-sign generic arithmetic, semantics PE-3) → #213. PE-003 (a float or
  enum compared with `bool`, semantics PE-4) is out of scope under AR-3.
  PE-004 (`x < 0` on `u8` fails `-Werror=type-limits`, MEM-PRE-002) is #111.
  Each deferred compiler row has a known-limitations row.

Re-review of `372286da` (one pass; correctness, semantics, emission
integrity, Amiga). RR = re-review findings, fixed in the follow-up commit:

- RR-001 (correctness RV-001 = semantics SR-002): the `Color.green`
  exemption also let a bare type parameter named like a module struct or
  enum through as a value. Only a dotted path headed by a module enum keeps
  the module meaning now; bare names and struct-headed paths report
  `E10219`.
- RR-002 (semantics SR-001, correctness RV-002): the "built from a rejected
  operation" rule now needs the operand or value to be that operation
  (same span, parentheses included), so `xs[i + 1]` and `g(x + 1)` are
  judged as usual.
- RR-003 (semantics SR-003): `T.v++` reports `E10219` once.
- RR-004 (correctness RV-003, RV-004): only a member read with a recorded
  projection counts as a read on a type-parameter value, and a
  parenthesized read (`(c.v) + 300`) finds its projection.
- RR-006 (semantics PE-A, correctness PE-2; on v1.4.0 too, but in the #211
  rule): a cast now reports a literal whose magnitude needs more than 32
  bits in either direction, and a float target reports a negative literal
  below `i32::MIN`, which the emitted C would wrap.
- RR-007 → #215 (a struct or enum name used as a value in concrete code),
  RR-008 → #216 (a condition on a type-parameter value is not checked per
  instance); both on v1.4.0, with known-limitations rows.
- RR-001 is also the emission re-audit's EI-001 (major).
- RR-009 (emission EI-002): a literal beside a float member read that does
  not fit `i32` is reported again (`E10202`), as on v1.4.0; the change had
  let it through to the `i32` emission.
- RR-010 → #217 (emission P-1: a generic member read plus a literal is
  emitted as `i32` arithmetic; on v1.4.0 too), RR-011 → #218 (emission P-4:
  a function name as a dot-call receiver; on v1.4.0 too); both with
  known-limitations rows. Emission P-3 is #203.
- Owner note (correctness PE-4): under AR-17 a literal next to a float
  instance is accepted (`x + 1` at `f64`), while the concrete `f + 1`
  reports `E10200`; this is the ruled behavior, recorded here only.

Second re-review of `d7d04ae1` (owner-approved extra pass; correctness,
semantics, emission integrity). R2 = its findings, fixed in the next
commit:

- R2-001 (correctness RV-001 = semantics SR-003 = emission EI-R2-001,
  major): RR-004's
  containment match picked a projection nested in an index or argument
  (`g(c.v).v`, `c.a[c.v].v`, `id(c, i32(d.v)).v`), rejecting valid
  programs and accepting invalid ones. The read's own projection is now
  matched at its exact span (the dotted name, or the postfix read) and
  carried in the record.
- R2-002 (semantics SR-004, SR-005, PE-B; major): a negated literal below
  `i32::MIN` in a float context is emitted through `i32` and wrapped. A
  float cast now reports it directly in any radix (`f64(-0xFFFFFFFF)`),
  and at a float instance a literal beside a bare parameter or a member
  read reports it in `==` too (`x == -4000000000`).
- R2-003 (correctness RV-002 = semantics SR-001 = emission EI-R2-002): `Color.len()` in
  `func f<Color>` reports as its concrete twin; the receiver typing keeps
  the module enum.
- R2-004 (correctness RV-003, RV-PRE-1 = semantics SR-002, PE-A): an
  operation reports nothing more when either operand is an operation
  already rejected at that instance, and a `-` or `~` around a rejected
  operation is its dependent (`-(x + 1) + 2`, `let r: i32 = -(x + 1)`).

Third re-review of `f7d1719a` (owner-approved; correctness, semantics,
emission integrity). R3 = its findings:

- R3-001 (major; semantics SR-001 = correctness RV-001 = emission
  EI-R3-001): the R2-003
  receiver shortcut skipped the lambda capture rule for a local or
  parameter named like a module enum (`let Color = …; [] () => Color.len()`
  returned `0`). The shortcut now applies only when the head is a type
  parameter with no value meaning.
- R3-002 (semantics SR-002 = correctness RV-002): `f64(-0x100000000)`
  reports once; the cast adds no report when the literal already reports
  itself inside the operand.
- R3-003 (correctness RV-003): beside a rejected operation, `+ - * /` judge
  nothing more, while `% & | ^ << >>` still judge the other operand
  (`y & (x + 1)` reports twice, as its concrete twin).
- R3-004 (correctness RV-004): two stale comments.
- R3-005 → #219 (correctness PE-1; on v1.4.0 too): a concrete float
  compared with a negated hex literal below `i32::MIN` wraps; row added.
- R3-006 (semantics PE-A, correctness PE-2; on v1.4.0 too): member reads
  through an element or a call result are not checked per instance; the
  #217 row is narrowed and #217 commented.
- R3-007 → #220 (semantics PE-B, correctness PE-4; on v1.4.0 too): a literal
  compared with a rejected operation adds an `E10200`; diagnostics only.
- R3-008 → #221 (emission pre-existing): self-comparison and mixed-sign
  equality fail the strict C build; row added. `~x` at an `f64` instance
  was added to #212.
- Owner question (correctness PE-5): a concrete `Color.red.code()` reports
  `E10212`, while `let k = Color.red; k.code()` works; on v1.4.0 too.

Final narrow check of `0b96ec4b` (owner: ship if clean; correctness,
semantics, emission integrity): no critical, major, or minor finding in
the diff. The two report-only notes (the dependent-operation comment
overstated parity with the concrete checker; one unwrapped line) were
applied as comment changes. Pre-existing defects it found were filed or
recorded: two type-parameter operands of different number kinds → #213
(row widened); diagnostics-only chain and negation cases → #220; the
integer-only operator cascade → #222; a template placeholder of a generic
member-read operation → #223 (row added); `(c.v / 2) >> c.w` → #217.

Gate on `0b96ec4b`: `make check` (176 suites, 0 failures), `make asan`,
`make ubsan`, `make sdk-a500-fault-cleanup`, `make sdk-a600-addons`, all
green.

Authority: the owner chose "apply all recommendations" (2026-12-04) for every
fixed and deferred row. No finding was waived.

The memory-safety audit (16 ASan probes) and the emission-integrity audit (568
units over four profiles, 4,893 inline test programs) reported no finding in
the reviewed change.
