# B1 Fixes and Tooling

> **Document**: 03-02-b1-tooling.md
> **Parent**: [Index](00-index.md)

## #126 — `assert` and `panic` dot calls (AR-18, AR-38, AR-45)

`x.assert(m)` resolves to `assert(x, m)`, and `m.panic()` to `panic(m)`, when no method, field or
UFCS function of that name applies. A callable struct field named `assert` keeps its call.

- **Sema.** A dedicated branch reuses the free form's checks: the `"assert"`/`"panic"` arms at
  `sema/expr.rs:2164-2176`. `n.assert(…)` with `n: i32` therefore reports `E10218`, as `assert(n, …)` does.
  - Adding the names to `intrinsic_dot_call` (`sema/call.rs:1797`) would report `E10200` instead,
    so the plan does not do that.
  - `m.panic()` is routed only for `str`, `static str` and `String` receivers. Other receivers keep
    `E10212`. The free form's invalid C for `panic(3)` is filed (AR-39).
  - Sema records each routed call in a `SemaOutput` entry (like `type_casts`, `sema/mod.rs:74`).
  - Both intrinsics are `void`, so the dot form is valid only as an expression statement. In any
    other position it reports in sema, as the free form does there; it is never lowered as an
    ordinary call.
- **`own/` (AR-45).** `emit_expr_statement` (`own/statements.rs:259-269`) routes a recorded dot
  call, beside the existing `s.len()` dot-intrinsic route.
  - The free-form arm bodies (`:310-366`) are factored into helpers. These take the condition or
    message value from the existing dot-receiver lowering (`lower_dot_receiver`,
    `own/call.rs:63-160`; receiver ordering at `:405-412`).
  - The receiver is pinned against later effects in the message, as the free form pins its
    condition operand (`:318-338`): `G.assert(flip())` reads `G` first. A qualified receiver has
    no `Expr` of its own, so the pin uses `call_operand_pins` (`own/sequencing.rs:401-431`), which
    classifies it as a read, the cautious class.
  - The route covers every position `emit_expr_statement` serves, including a `for` step
    (`own/loops.rs:215`) and a void lambda body (`own/lower.rs:1887`).
  - The other `own/` walks (read, move, sequencing) see an ordinary dot call. An impl test proves
    that the dot and free forms emit byte-identical C.
- **Codegen (AR-18, widened by the owner).** `emit_call` (`codegen/function.rs:1340-1354`) applies
  its `"assert"`/`"panic"` arms only when the call has no receiver.
  - Today a statement-position call of a callable field named `assert` emits an assertion trap
    instead of calling the field, and `s.panic(2)` emits invalid C.
  - The guard changes C only for those programs. ST-29 shows the difference.
- Volatile dot calls are filed (AR-39).

## #127 — locals read in an outer store index (AR-44)

`indexed_target` (`own/expr.rs:5131-5166`) runs the read walk (`self.eval`) only on the innermost
index. That walk does the read checks, the move records and the use marking.

- **What goes wrong today:**
  - A local used only in an outer index gets a false `W10000`.
  - An uninitialized local there (`let d: i32; grid[d][1] = 3;`) is accepted; the inner-index twin
    reports `E10021`.
  - A use after move there (`grid[s.len()][1]` after `let t = s;`) is accepted; the twin reports
    `E10020`.
- **The fix:** every index of the store path runs the same walk, at any depth, through member steps
  (`s[a].v[0]`), for `=` and compound stores.
- **Compatibility:** the new `E10020`/`E10021` rejections are **Breaking:** entries.
- **The owner's contingent exception (AR-44):** a change in emitted C is allowed only if ST-29
  shows no C change, or shows only the removal of a drop of a definitely-moved binding. Any other
  difference stops the task for a ruling.

## #257 — runner scripts (AR-1)

`tools/gate/gate.py`:

- `asan-suite.sh` → `asan`;
- `ubsan-suite.sh` → `ubsan`;
- `drop-helpers.sh` and `bench-shape.sh` → `verify` (only `verify` runs them);
- `run-fault-amiga.sh` → `run-fault-amiga`, plus its existing `corpus-amiga` and `differential`.

`HOST_TOOLS` keeps `bench-base.sh` and `smoke-test.sh`.

## #251 — assessment probe 050

The contrast seed binds `strchr` (`func strchr(s: cstring, c: i32): u16;`), which no profile's
list holds after #252. Task 2.2.3 runs the probe inside the container (`probes/WS1/probe.py <dir>
--clc … --only 050 --contrast`) and records the result. The contrast must reach the C build and
fail there, not with `E11101`. No Rust test reads `plans/`.

## #39 — credits page (AR-35)

`site/project/credits.md`, grouped by role, built from the issue's table and
`THIRD_PARTY_NOTICES.md`.

- **What each entry says:** how Clorraine uses the project: shipped, downloaded by the installer,
  used in development and tests, or used for the site or videos.
- **Verification:** each entry's name, authors, role, licence and link are checked against the
  upstream's own README or site with read-only fetches. The URL and the date are recorded in the
  task evidence.
- **Licences:** an entry whose licence cannot be verified upstream carries none. The rule is
  applied the same way to every entry.
- **What the page must not do:** grant or claim anything beyond `THIRD_PARTY_NOTICES.md`; imply
  endorsement (only Copperline may be described as listing Clorraine); give licensed-media
  details.
- **Where it is linked:** a sidebar entry after "Licensing and provenance", a footer link, and a
  "See also" line in `site/project/licensing.md`.
- **Closing:** `make site-check` passes on `develop`. #39 is closed only when the page is live on
  `main`, at the release that deploys it, as its acceptance criteria require.

## WS0-001 (AR-10, AR-34)

Already fixed in d84c2883. Run `make bench-flags` once, record the result, and close under #88.
