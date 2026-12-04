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
  the 2.0+ backfill sentence names all four calls.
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

Authority: the owner chose "apply all recommendations" (2026-12-04) for every
fixed and deferred row. No finding was waived.

The memory-safety audit (16 ASan probes) and the emission-integrity audit (568
units over four profiles, 4,893 inline test programs) reported no finding in
the reviewed change.
