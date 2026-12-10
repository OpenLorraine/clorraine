# Execution Plan: B1 + G0 Completion

> **Document**: 99-execution-plan.md
> **Parent**: [Index](00-index.md)
> **Last Updated**: 2026-12-10 21:36 (complete)
> **Progress**: 40/40 tasks (100%)
> **CodeOps Artifact Schema**: 1

## Overview

Implement the remaining in-control B1 and G0 items (01 R1–R10) in five phases (AR-11, AR-37).

**🚨 Update this document after EACH completed task!**

## Implementation Phases

| Phase | Title | Tasks |
| ----- | ----- | ----- |
| 1 | G0 checker gaps (#258, #244, #246, #247, #248, #249, #250, #252) | 10 |
| 2 | B1 fixes and tooling (#126, #127, #257, #251, #39, WS0-001) | 9 |
| 3 | Runtime and spec, host and freestanding (WS5-021, WS6-003, spec rows) | 6 |
| 4 | Amiga shims (#105, #256, WS6-003, WS5-021, WS5-020, WS5-015, WS5-019, #107) | 10 |
| 5 | Close-out | 5 |

**Total: 40 tasks across 5 phases**

> **⚠️ EXECUTION RULE:** the task checkboxes below are the single source of truth. On
> implementation mark `[~]` with a timestamp; on verify pass promote to `[x]`; update the Progress
> header and Last Updated after every task; on a blocker mark `[!]` with `Blocked: <reason>`.
> Timestamps come from `date '+%Y-%m-%d %H:%M'`.

---

## Phase 1: G0 checker gaps

> **Phase baseline tree**: dbd161ff7cb0a5134157996782c3e9c6fc7e049c (HEAD bdce7792; scope: strict)
> **Reasoning**: high — checker rules across sema, the instance audit, and the codegen-stage ffi check; parity with existing twins

### Step 1.1: Specification tests
**Reference**: 03-01 · AR-3, AR-4, AR-16, AR-17, AR-23, AR-25..AR-28, AR-36, AR-42
- [x] 1.1.1 Write ST-1..ST-10 in `compiler/tests/b1_g0_completion_spec_test.rs`; create `compiler/tests/b1_g0_completion_impl_test.rs` (module doc, no cases yet); write ST-11 complete (both kinds, alias filter, exact both ways, pinned SDK legs) in `compiler/tests/c_name_integrity_impl_test.rs` ✅ (completed: 2026-12-09 22:37)
- [x] 1.1.2 Run them on the phase baseline — red except the controls (07 §Coverage Goals); record the observed outputs ✅ (completed: 2026-12-09 22:37). Red: spec suite 12 failed / 4 controls passed (ST-3 controls and qualified label `E10224`, ST-6 controls, ST-10 controls). ST-1/2/3/4/7/10 imported or bound forms accepted (exit 0); ST-5 accepted; ST-6 concrete and generic report the label `E10200` (`c.v` accepted); ST-8 two identical `E10212`; ST-9 `z += null` accepted and `z += 1` at the value (4:10). ST-11: 10,388 `missing:` pairs (6,711 new names; ~8,230 lines with today's 1,522), 0 `stale:`; `c_name_integrity_impl_test` 24/25, the candidate suites green

### Step 1.2: Implementation
- [x] 1.2.1 #258 judgment lookup at every twin site (conversions before the opaque-member return, labels, binary/unary/compound/ordering operators, conditions, `text()` and templates, array and conditional elements) and the judgment-only binding type (an initializer judged as the enum: a member, a conditional of members, a copy); `case lib.Color.blue:` keeps `E10224` — `sema/expr.rs`, `sema/stmt.rs`, `sema/ops.rs`, `sema/call.rs` (03-01 §#258) ✅ (completed: 2026-12-09 22:45). ST-1..ST-3 and the controls green; host corpus C identical to the baseline (44 units), and an accepted imported-enum program emits identical C
- [x] 1.2.2 #244, #248, #249 (both shapes) — `sema/expr.rs`, `sema/call.rs` (03-01) ✅ (completed: 2026-12-09 22:48). ST-4, ST-7, ST-8 green; library and candidate suites green; host corpus C identical
- [x] 1.2.3 #246, #247 (unknown/type-parameter exemption, opaque-operand record for every generic scrutinee shape, label suppression at a rejected instance), #250 — `sema/ops.rs`, `sema/stmt.rs`, `sema/mod.rs`, `own/instance_check.rs` (03-01) ✅ (completed: 2026-12-09 22:52). ST-5, ST-6, ST-9 green; library and candidate suites green; host and hosted-amiga corpus C identical (165 units). Mechanical test correction: ST-6's site helper matched the `c` inside `switch`; the case now locates the scrutinee after `switch (` (expectation unchanged)
- [x] 1.2.4 #252: object-like macros in `c_macros.txt` (whole-unit derivation, reserved-shaped names listed, the alias filter, exact match on the pinned SDK legs); the keyword set (GCC's reserved words for the pinned GCC versions, each probed on the pinned legs, everywhere; vbcc words on `hosted-amiga`) with its help; the rc24 subset check recorded; binary search; retire `should_list_no_object_like_macro_when_the_sdk_legs_define_it`; update the "function-like" comments — `codegen.rs`, `codegen/c_macros.txt`, `c_name_integrity_impl_test.rs`, `candidate_fixes_impl_test.rs` (03-01 §#252); rc24-only macros resolved by the owner (AR-46) ✅ (completed: 2026-12-09 23:07). ST-10, ST-11 green; c_macros.txt 8,271 lines / 287,562 bytes (41 lines with `:rc24` tokens, AR-46); keyword set: 118 GCC words probed on the six SDK legs, Ubuntu GCC 15.2 and rc24 GCC 16.2.1b, 31 vbcc words probed with `vc +aos68k`; rc24 case green on the host; four-profile corpus C identical (281 units, no verdict change)
- [x] 1.2.5 ST-1..ST-11 green; the workspace suites stay green ✅ (completed: 2026-12-09 23:21). cargo test --workspace: 5,392 passed, 0 failed, 5 ignored

### Step 1.3: Implementation tests & hardening
- [x] 1.3.1 Impl cases: alias imports (`import { Color as C }`, rejection cases only: accepted alias values hit #150), a local shadowing the head, generic instances, once-per-site, a `popen`-style alias macro stays bindable and a `__*_va` stub does not — `compiler/tests/b1_g0_completion_impl_test.rs` ✅ (completed: 2026-12-09 23:23). 6 impl cases green
- [x] 1.3.2 Known limitations, `docs/` and `site/guide/known-limitations.md` (§8 rows removed or narrowed; the #258 residue: generic calls, array-literal bindings, qualified/alias values, the qualified label; §7 macro text, the whole-unit over-approximation, and that a newer host GCC can add keywords; #252 typedef/object names); CHANGELOG ("now rejected"; **Breaking:** for every #258 parity rejection of a program that builds today, #246, and the hosted-amiga suffix-only macro names); file the AR-39 follow-ups ✅ (completed: 2026-12-09 23:27). known limitations §7 (macros of both kinds, the alias filter, the rc24 tag, reserved words, the whole-unit over-approximation, newer GCC, #260), §8 (#244/#259 and #258 narrowed; #246-#250, #252 removed; #262 added), §18 #263, §20 #264, and the site summary; CHANGELOG rejections and Breaking items; issues #259-#264 filed (Inbox, proposed Release/Batch); docs_guide_spec_test green
- [x] 1.3.3 Phase review: correctness + memory-safety + emission-integrity (ST-29 over the phase) + semantics, in waves of two when the load is 10+; fixes for critical/major findings ✅ (completed: 2026-12-10 00:39). Reviews: correctness (RV-001..RV-006), semantics (SR-001..SR-005), emission-integrity (no C change over 281 corpus units on four profiles; SR-E-001..SR-E-005 minor), memory-safety (no findings); major fixes e3b353c9, re-review RV-101 corrected in b52f4a01; ledger 05-findings.md. Phase gate `make gate BASE=dbd161ff…` passed on e3b353c9 (check, ubsan, asan, corpus-amiga, differential); b52f4a01 is in phase 2's gate range (base e3b353c9)

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test --test c_name_integrity_impl_test --test candidate_fixes_spec_test --test candidate_fixes_impl_test"`
**Task verify evidence**: task 1.1.1 creates both new suites (the impl suite empty); `c_name_integrity_impl_test` runs 25 tests today (2026-12-09)
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 2: B1 fixes and tooling

> **Phase baseline tree**: commit e3b353c9 (gate base and review range `e3b353c9..HEAD`; the range starts with the phase 1 correction b52f4a01, gated here; scope: strict)
> **Reasoning**: high — an approved `own/` route for intrinsic dot calls plus small tooling edits

### Step 2.1: Specification tests
**Reference**: 03-02 · AR-18, AR-34, AR-35, AR-38, AR-44, AR-45
- [x] 2.1.1 Write ST-12, ST-13 in the spec suite; ST-14 in `tools/gate/tests/test_gate.py` ✅ (completed: 2026-12-10 00:41). ST-12, ST-13 in the spec suite; ST-14 in test_gate.py
- [x] 2.1.2 Run them on the phase baseline — red except the controls; record ✅ (completed: 2026-12-10 00:41). Red: ST-12 6 cases fail (dot forms E10212; the field control's C fails, cl_panic), `n.panic()` control passes; ST-13 2 cases fail (W10000 for d/e; outer uninitialized/moved accepted); ST-14 runner-script case fails, existing-selection controls pass ({check} for bench-base.sh, smoke-test.sh). ST-15 and ST-16 (recorded at close-out, review RV-507): on e3b353c9 probe 050's contrast seed `func strlen(s: cstring): u16;` was rejected with `E11101` (since #240), so the contrast never reached its C build (#251's report); the credits page, its sidebar entry, footer link, and licensing line did not exist, so ST-16's build had nothing of #39 to check

### Step 2.2: Implementation
- [x] 2.2.1 #126: the sema branch and its `SemaOutput` record (`panic` for string receivers only); the `own/` statement route with the factored free-form helpers and the receiver pin; the `emit_call` receiver guard (AR-18 widened) — `sema/call.rs`, `sema/expr.rs`, `sema/mod.rs`, `own/statements.rs`, `own/call.rs`, `codegen/function.rs` (03-02) ✅ (completed: 2026-12-10 00:46). ST-12 green; dot and free forms emit identical C (statement, for step, lambda body, global/call/local receivers); a type-parameter receiver reports E10218 per instance as the free form; four-profile corpus C identical (281 units)
- [x] 2.2.2 #127: the read walk on every index of the store path (any depth, member steps, compound stores) — `own/expr.rs`; stop for a ruling if ST-29 shows a C change beyond AR-44's exception (03-02) ✅ (completed: 2026-12-10 00:51). ST-13 green; the walk covers whole-element and member-ending assignment targets (`rows[a].v = …`), not an increment's operand, which its statement walks whole (walking it again falsely rejected `grid[eat(take s)][0]++`; the base's same false E10020 for the innermost index filed as #267); emitted C unchanged over the four-profile corpus and the move/compound/member probes (AR-44: no C change)
- [x] 2.2.3 #257 rules and `HOST_TOOLS`; #251 probe seed, then run probe 050 with `probe.py --only 050 --contrast` in the container and record it (ST-15); ST-12..ST-14 green — `tools/gate/`, `plans/independent-assessment/probes/WS1/050-ffi-all-modules.expected` ✅ (completed: 2026-12-10 00:52). #257: runner rules (asan-suite.sh→asan, ubsan-suite.sh→ubsan, drop-helpers.sh and bench-shape.sh→verify, run-fault-amiga.sh +run-fault-amiga), HOST_TOOLS keeps bench-base.sh and smoke-test.sh; make gate-test 22/22. #251: seed binds strchr; ST-15 `probe.py --only 050 --contrast` in the image: PASS (C build rc=1, conflicting types for 'strchr'). ST-12..ST-14 green
- [x] 2.2.4 #39 credits page, sidebar, footer, licensing link; each entry checked upstream (read-only fetches; URL and date recorded); `make site-check` (ST-16) — `site/` (03-02) ✅ (completed: 2026-12-10 00:56). `site/project/credits.md` (six groups, per-entry fields), sidebar entry after Licensing, footer link, licensing "See also"; 17 upstream links return 200; facts in §Task evidence; ST-16 `make site-check` passes
- [x] 2.2.5 WS0-001: `make bench-flags` recorded (ST-17) ✅ (completed: 2026-12-10 01:18). ST-17: `make bench-flags` exit 0, "floors and constructors: passed"; host/lookup .text 24437 → 19459 (−20.4%), the `.text` floor of AR-10; every hosted-amiga and hosted-amiga-13 program −79% to −94%; freestanding unchanged. #88 closes at close-out (AR-34)

### Step 2.3: Implementation tests & hardening
- [x] 2.3.1 Impl cases: the dot and free forms emit byte-identical C (an expression statement, a `for` step, a void lambda body); `panic` on a `String` with an owned message (evaluated and dropped, under ASan); nested and generic receivers; a dot call in a value position reports as the free form; a local used in both indexes — impl suite ✅ (completed: 2026-12-10 01:18). 7 cases (21 in the suite): whole-unit C identity of the dot and free forms across a statement, a `for` step, a void lambda body, nested-field, indexed and string-field receivers, and a generic `bool` instance; an owned `String` message, taken and untaken, same C and behaviour (ASan under `RDC_ASAN`); value position E10217 for both; both indexes read (control) and an uninitialized local reported at each read (base: once). The generic `x.panic()` keeps `E10212` (AR-48). Each non-control case fails on the base
- [x] 2.3.2 Known limitations, `docs/` and `site/guide/known-limitations.md` (§8 #126 and #127 rows; the field miscompile note), CHANGELOG (**Breaking:** the #127 `E10020`/`E10021` rejections); phase review: correctness + memory-safety + emission-integrity (the #126 route, the guard, ST-29) + semantics, in waves of two when the load is 10+; fixes ✅ (completed: 2026-12-10 08:08). Docs: #126/#127/#267 CHANGELOG entries (Breaking: uninitialized, moved, and narrowing-clearing index rejections), the field note, rows for #261, #269, #271, the #258 correction. Reviews: correctness + semantics (wave 1: 2 majors, both the store-walk order), memory-safety (no findings in the diff; MS-001 pre-existing → #271), emission-integrity (corpus 281 identical; EI-001, EI-002 majors fixed), one re-review of the fixes (pass). Owner rulings 2026-12-10: AR-44 extended (every store index before the right-hand side, #267 fixed), AR-21 extended (11-memory rows). Fix commits f2ba61b8, d95b1c2c, 6620426b; ledger 05-findings.md. Gate `make gate BASE=e3b353c9` (check, ubsan, asan, corpus-amiga, differential, site-check): all passed

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test"` and `make gate-test`
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 3: Runtime and spec (host, freestanding)

> **Phase baseline tree**: commit 7ee02eaf (gate base and review range `7ee02eaf..HEAD`; scope: strict)
> **Reasoning**: medium — local shim edits and owner-ruled spec text

### Step 3.1: Specification tests
**Reference**: 03-03 · AR-6, AR-21, AR-33
- [x] 3.1.1 Write ST-19 in the spec suite; ST-20, ST-21 in the impl suite ✅ (completed: 2026-12-10 08:09). ST-19 (spec), ST-20 host and freestanding pins and ST-21 (both `Box` chapters, AR-21 as extended) in the impl suite
- [x] 3.1.2 Run them on the phase baseline — red; record ✅ (completed: 2026-12-10 08:09). Red on 7ee02eaf: ST-19 prints `-nan` for `0.0/0.0`; ST-20 finds no `n == 0` guard in host `cl_memcpy` and no freestanding `memmove`; ST-21 finds no non-finite float row; every other case passes (spec 24, impl 32)

### Step 3.2: Implementation
- [x] 3.2.1 WS6-003 host `cl_text_f64`; WS5-021 host `cl_memcpy`, `cl_buffer_write`, `cl_buffer_append` guards and the `Write` length check, freestanding `memmove`, `_start` only in the m68k, x86-64 Linux, and AArch64 Linux branches; new shim names in `c_names.txt` (and macros in `c_macros.txt`) — `shim_host.c`, `shim_freestanding.c`, `codegen/c_names.txt` (03-03) ✅ (completed: 2026-12-10 08:09). ST-19, ST-20 green; `cl_buffer_write` guards only its copy, so an empty write keeps today's length rule (delegated); `memmove` and the shim names were already in `c_names.txt`, and no shim macro was added, so neither list changes; c_name_integrity, freestanding and stage suites green
- [x] 3.2.2 Spec rows (AR-6, AR-21 as reopened and extended): `spec/04-expressions.md`, `spec/appendix-stdlib.md` (§5 text row, the `Box` rows :89-92, the ASL rows :919/:923), `spec/11-memory.md` (the `Box` rows :109-112, AR-21 as extended), `spec/appendix-amiga.md` (:27, :235-250); `./spec/check.sh`; ST-19..ST-21 green ✅ (completed: 2026-12-10 08:10). 04 §float text; appendix-stdlib text row, `Box` rows, ASL save mode 2.04+; 11-memory `Box` rows; appendix-amiga :27 and the five V37 rows (utility, gadtools, asl, regions, commodities; each opens V37 in the shims); `./spec/check.sh` OK; ST-19..ST-21 green; no site or docs page repeats these rows

### Step 3.3: Implementation tests & hardening
- [x] 3.3.1 Impl cases: `f32` non-finite values; a NaN with a payload; `-0.0` keeps its `%g` text ✅ (completed: 2026-12-10 08:11). 3 cases (38 in the suite): `f32` non-finite values through a template and `text()`; three payload NaNs (quiet, signaling, negative) from an extra C source through `ffi`; `-0.0`, `1.5`, `1e+20`, `-0.000123` keep their `%g` text (control). The first two fail on 7ee02eaf (`-nan`)
- [x] 3.3.2 Known limitations (`docs/` and `site/guide/`); CHANGELOG; phase review: correctness + memory-safety + emission-integrity (the `c_names.txt` change; ST-29 over the phase), in waves of two when the load is 10+; fixes ✅ (completed: 2026-12-10 10:10). Docs: CHANGELOG (non-finite text, `Write` and copy edges, freestanding `memmove`/`_start`, the spec rows); known limitations: #272 (2 GiB transfers), #273 (freestanding m68k float link), #243 extended to freestanding. Reviews: correctness (pass, 4 minors fixed), memory-safety (no findings; the empty `Write` null buffer fixed under AR-50), emission-integrity (program C unchanged on all four profiles; EI-001 documented). Owner ruling 2026-12-10: AR-21 extended to `15-profiles.md` and `appendix-stdlib.md:605`. Fix commit e7995722; gate `make gate BASE=7ee02eaf` (check, ubsan, asan, corpus-amiga, differential): all passed

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test --test c_name_integrity_impl_test"` and `./spec/check.sh`
**Verify (gate)**: `make gate BASE=<phase baseline tree>`

---

## Phase 4: Amiga shims

> **Phase baseline tree**: commit 8297373e (gate base and review range `8297373e..HEAD`; scope: strict)
> **Reasoning**: high — Kickstart 1.3–3.1 protocols, FS-UAE goldens, and the break path

### Step 4.1: Specification tests
**Reference**: 03-04 · AR-7, AR-9, AR-12, AR-15 (narrowed), AR-19..AR-22, AR-29..AR-32, AR-40, AR-41
- [x] 4.1.1 Write ST-18 in the spec suite; ST-20's Amiga half and ST-22..ST-27 in the impl suite; run #107's probe on the baseline (A1200/KS3.1, OpenAL wave writer, dominant frequency near 440 Hz) and record the recording (ST-28 red) ✅ (completed: 2026-12-10 10:18). ST-18 (spec suite, plain host leg); ST-20's Amiga half, ST-22, ST-23 (`vamos`, both Amiga profiles), ST-24..ST-27 and the #105 pins (impl suite). ST-28 baseline: rc24 + host FS-UAE 3.2.35 on A1200/KS3.1 with OpenAL Soft's wave writer; the unchanged probe has 0 windows at 440 Hz, the `audioControl` control 1.0 s at 440.0 Hz (red, reproduces #107)
- [x] 4.1.2 Run them on the phase baseline — red; record (including today's `asl-path.txt` from the A600 addons run) ✅ (completed: 2026-12-10 10:18). Red on 8297373e: ST-18 traps `E1: out of memory` under `ulimit -v`; ST-22 traps the same under `vamos`; ST-23 prints libnix's `NaN`; every pin finds the old body; all other cases pass (spec 25, impl 38). The A600 addons `asl-path.txt` is recorded from a baseline `make sdk-a600-addons` run

### Step 4.2: Implementation
- [x] 4.2.1 #105 (both shims, `std.mem`; the 1-byte rule for size 0); WS6-003 and WS5-021 hosted-amiga halves (the three copy helpers, `Write`) — `shim_host.c`, `shim_hosted_amiga.c`, `stdlib/std.mem.clo`, `codegen/c_names.txt` (03-04) ✅ (completed: 2026-12-10 10:20). `cl_buffer_try_new` in both shims (1-byte rule; the descriptor freed when the data fails), bound by `bufferNew` and `bufferFrom` (null before writing), `cl_buffer_new` unchanged; Amiga `cl_memcpy`/`cl_buffer_append`/`cl_buffer_write`/`Write` per AR-50; Amiga `cl_text_f64` bit tests; `c_names.txt` += `cl_buffer_try_new`. ST-18, ST-20 (Amiga), ST-22, ST-23, #105 pins green; c_name_integrity green. Baseline `asl-path.txt` (recorded for 4.1.2): `CNEXT:asl.txt/asl.txt`
- [x] 4.2.2 #256 seek/tell/length (write-stream flush first; the failure paths) — `shim_hosted_amiga.c`, `stdlib/std.amiga.dos.clo` (03-04) ✅ (completed: 2026-12-10 10:21). `cl_dos_seek`, `cl_dos_tell`, `cl_dos_file_length`: the error read first, a flush that newly fails keeps its error, an error the call set is cleared and the position restored, a failing restore keeps its error; a pre-seek `ftell` failure returns without seeking. ST-24 green. `vamos` probe: ordinary seeks on read and write streams behave as before on both Amiga profiles (the added flush is harmless on a read stream; superseded: under vbcc it was not, see AR-51). Docs: `std.amiga.dos` seek/length text, the #256 row (now a not-proven-on-a-target note) and site bullet
- [x] 4.2.3 WS5-020 `***Break` extension as AR-15 narrowed it (user-visible audio waits, device waits, sliced `delayTicks`; requesters, the alert, clipboard, sockets documented as unbreakable); WS5-015 broker activation — the shims, `std.amiga.exec` and `std.amiga.interrupt` docs (03-04) ✅ (completed: 2026-12-10 10:24). `delayTicks` in slices of at most 10 ticks with `cl_check_break()` and `cl_irq_check_fault()` after each (no `Delay(0)`); `cl_audio_finish_channel(…, breakable)`: `audioStop` breakable, the drop plain; serial/parallel/printer transfers through `cl_device_wait_or_break` (`SendIO`, `cl_wait_io_or_break`, `WaitIO`), `c_names.txt` += it; `ActivateCxObj(broker, TRUE)` after `CxBroker`. ST-25, ST-26 green; the old `the_unbreakable_waits_are_unchanged` pin rewritten for the narrowed list (intended change). Docs: §16 breakable waits (the unbreakable ones with reasons; not proven on a target), `delayTicks`, `audioStop`, devices, interrupt-fault bullet
- [x] 4.2.4 WS5-019 a, c–g, i, j, m, o per the 03-04 table (with the stdlib module-header, `std.amiga.layers.clo:87`, `std.amiga.workbench.clo`, and `std.amiga.arexx.clo` doc text; `a600-addons-smoke.sh:273` an exact path comparison); n and p closed with evidence; the `amiga_*_impl_test` pins updated as intended changes ✅ (completed: 2026-12-10 10:29). a (begin records success; end FALSE after a failed begin, nothing when none is open), c (`raster_set` from `dmaconr`; the free clears only `DMAF_RASTER`), d (`cl_order_rect` in the three fills), e (32767 in the three text paths), f (V44 tag only on V44+; `ASLFR_Flags1 = FRF_DOSAVEMODE`), g (AppWindow record retains its window), i (slack copy, `DH0:` drawer, AddPart join; `a600-addons-smoke.sh` exact `CNEXT:asl.txt`), j (`cl_rexx_succeed` in reply and the two drop branches), m (baud after `OpenDevice`), o (`narrator.device`); n and p closed with evidence (03-04). `c_names.txt` += `cl_order_rect`, `cl_app_window`, `cl_rexx_succeed`. Pins updated as intended changes: `amiga_crash_safety_impl_test` (begin/end), `amiga_fault_cleanup_impl_test` (AppWindow tracking), `amiga_workbench_impl_test` (AppWindow window). ST-27 green but for b (4.2.5); ten Amiga examples build with m68k GCC `-Werror` and vbcc. Docs: stdlib headers 2.04+ (gadtools, asl, regions, commodities, workbench, icon, expansion), asl, layers, workbench, arexx, devices; known limitations §5 (ARexx RC 0, ASL save mode, AppWindow order: not proven on a target) and §16 chip state
- [x] 4.2.5 WS5-019 b `openDisplay` (AR-9, AR-20): re-derive the crop geometry from a kept `screen.png` and update `a500-{boing,assets,text}-smoke.sh`; recapture the six goldens in `docs/amiga-sdk/` and `site/public/screenshots/a500-{boing,assets,text}.webp`; correct `std.amiga.video.clo:289-293` and the shim comment at `:6002` ✅ (completed: 2026-12-10 10:54). `openDisplay` passes 0, 0 (the showcases' `openDisplayAt(…, 0, 0)` position); the display is now whole in the gate window at 640x512+160+14 (Boing, scroller) and 640x400+160+14 (ILBM picture), re-derived from kept captures of the held frames. The system pointer sprite sits over the display's top-left corner and changes its image during the hold, so the three gates mask that 48x48 corner in crop and golden. Three frame goldens and the three site webps recaptured; the three line goldens still match unchanged. `sdk-a500-boing`, `-assets`, `-text` pass on a fresh run. ST-27 green (two pins corrected to skip a comment naming the replaced symbol)
- [x] 4.2.6 #107 per AR-30 (inline `BEGINIO` under GCC, the vbcc stub, the hello no-link pin, the comment); ST-28 recorded; ST-18, ST-22..ST-28 green ✅ (completed: 2026-12-10 10:59). `audioPlay` starts its write with `cl_begin_io` (GCC: inline jump through the device's BEGINIO vector, a6 the device base, a1 the request; vbcc: amiga.lib `BeginIO`), so `ADIOF_PERVOL` (1<<4) reaches audio.device; the comment corrected (SendIO zeroed `io_Flags`); `BeginIO` added to hello's no-link pin; `c_names.txt` += `cl_begin_io`. ST-28 green: the unchanged probe now plays 1.1 s at 440.0 Hz on A1200/KS3.1 (rc24, FS-UAE 3.2.35, OpenAL wave writer; baseline 0 s), the `audioControl` control 1.0 s at 440.0 Hz. An audio program builds with m68k GCC at -O0/-O2 (no amiga.lib BeginIO member) and vbcc on both Amiga profiles; `sdk-a500-paddle` passes. ST-18, ST-22..ST-28 green

### Step 4.3: Implementation tests & hardening
- [x] 4.3.1 Impl cases: a seek error after an earlier read error keeps `-1`; `bufferNew(0)` and `bufferFrom` of an empty slice return a non-null empty buffer; the break helpers' coverage list and the plain `WaitIO` in the audio release path ✅ (completed: 2026-12-10 10:59). 4 cases (50 in the suite): ordinary seeks on written and read files under `vamos` on both Amiga profiles (control: the added flush is harmless; superseded by AR-51 for vbcc, whose case was added at 4.3.2); an earlier error survives a failed seek (every clear is guarded by `!had_error`; `Read` keeps -1); `bufferFrom` of an empty slice is an empty non-null buffer and a full copy holds its bytes (control); `audioPlay` starts its write through `cl_begin_io` (fails on 8297373e). `bufferNew(0)` is ST-18/ST-22; the break helpers' coverage and the audio drop's plain wait are ST-25 and the rewritten fault-cleanup pin. The `vamos` helper now runs each program in its scratch directory
- [x] 4.3.2 Known limitations, `docs/` and `site/guide/` (§16 break coverage and the unbreakable waits, the interrupt-fault `delayTicks` bullet, DMACON, #256, the "not proven on a target" notes per AR-41); CHANGELOG (the visible `openDisplay` change, the 2.04 ASL save mode); phase review: correctness + memory-safety + amiga-platform reviewer + emission-integrity (`c_names.txt`/`c_macros.txt`; ST-29 over the phase), in waves of two when the load is 10+; fixes ✅ (completed: 2026-12-10 13:08). Docs: CHANGELOG (visible `openDisplay` change, ASL save mode from 2.04, Ctrl-C coverage, #105, #107, #256, broker, WS5-019), known limitations §5/§16 and rows #256 (narrowed), #276-#279. Reviews: correctness (RV-001 major: held ARexx command RC 0 at exit) + amiga-platform (AP-001 same; AP-002..005 minors), fixed in 636c57ba; memory-safety (no findings; #276 filed) + emission-integrity (EI-001 minor) and an execution probe (EX-001 major: the #256 `fflush` on read streams broke vbcc relative seeks), fixed in d9284ec3 (AR-51); one re-review of the fixes (pass; RV-201..203 minors fixed with the EI-001 pin). Gate `make gate BASE=8297373e` on d9284ec3 (asan, verify, site-check): all passed; the A600/KS2.05 run returned the ASL path exactly `CNEXT:asl.txt` (base `CNEXT:asl.txt/asl.txt`). The re-review doc and test edits after the gate are covered by the close-out gate's `verify`

**Task verify**: `make -C docker exec CMD="cargo test --test b1_g0_completion_spec_test --test b1_g0_completion_impl_test --test runtime_size_spec_test --test c_name_integrity_impl_test --test amiga_fault_cleanup_impl_test --test amiga_crash_safety_impl_test --test amiga_workbench_impl_test --test amiga_protocol_impl_test --test amiga_optional_impl_test --test amiga_video_impl_test --test amiga_exec_impl_test"`
**Verify (gate)**: `make gate BASE=<phase baseline tree>` (selects `asan` and `verify`)

---

## Phase 5: Close-out

> **Phase baseline tree**: commit bae78946 (whole-plan review range and close-out gate base `bdce7792..HEAD`; scope: strict)
> **Reasoning**: medium — whole-plan gate and bookkeeping

- [x] 5.1 Whole-diff review (correctness + semantics, which also confirms `spec/appendix-stdlib.md:1357`, + amiga-platform, then memory-safety + emission-integrity running ST-29's base/head emission diff; waves of two when the load is 10+); fixes for critical/major findings ✅ (completed: 2026-12-10 15:49). Wave 1: correctness (pass; R1–R10 covered; RV-501..508 minors) + semantics (pass; SR-501 minor; the :1357 row true but incomplete). Owner rulings 2026-12-10: the layers row rewritten, `openWorkbenchWindowSizable` 2.04+ (V37), the `openSerial` order respelled (AR-21, third extension); the strict AppWindow rule kept, the runtime's retain a safety net (AR-52). Every minor fixed; #280 filed, #258 commented. Wave 2: amiga-platform (pass; AP-501, AP-502 minors fixed; #281 filed) + memory-safety (no findings, fault-injection sweeps). Wave 3: emission-integrity, ST-29 over the whole plan (no findings; program C changes only in the allowed classes; every verdict change in the CHANGELOG)
- [x] 5.2 Known limitations re-evaluated (`docs/` and `site/guide/`); CHANGELOG reconciled with the commits; release index and roadmap updated ✅ (completed: 2026-12-10 15:49). Known limitations re-evaluated with every phase and the close-out minors (#258 widened; #256/#277 narrowed; sizable window 2.04; AppWindow safety net; seek caveat); CHANGELOG reconciled with the 39 commits (#257 and #39 entries added; the stale #258 sentence fixed); release index: plan row, the owner-approved pre-gate exceptions, the follow-ups #259–#280; roadmap updated
- [x] 5.3 Close-out gate after the fixes and docs: preview `make gate BASE=<plan baseline> DRY=1`, then run it once (ST-30) ✅ (completed: 2026-12-10 18:09). ST-30: preview selected `asan`, `verify`, `site-check`; `make gate BASE=bdce7792` on d9cc3683: all passed (18 FS-UAE gates OK; the A600/KS2.05 ASL path exactly `CNEXT:asl.txt`); no tracked file changed
- [x] 5.4 Ask the owner once, then close the fixed issues with their commits (#258 stays open, narrowed; #39 closes when its page is live on `main`), tick the #92/#93/#88 items, close finished trackers; board cards to Done (AR-13) ✅ (completed: 2026-12-10 21:36). Owner (2026-12-10): close all as listed. Closed with their commits, cards to Done: #244, #246, #248, #249, #250, #252, #126, #127, #267, #105, #107, #256, #257, #251. #248's residue (`std.mem.Box.v.len()`) split to #282 (Candidate/G0). Trackers: #92 (WS5-015/019/020/021 ticked; all items done) and #88 (WS0-001) closed; #93 WS6-003/005 ticked, open for WS6-004. Open, narrowed: #258, #247, #217; #39 until the credits page is live on `main`
- [x] 5.5 Release decision point for the owner (AR header: release decided after this cycle) ✅ (completed: 2026-12-10 21:36). Owner (2026-12-10): fix the Candidate set first, then release: #269, #270, #271, #280, and #281 after its spec ruling (#282, filed at close-out, is in the same Candidate/G0 batch). The next step is a plan for that set (`make-plan`), then `release-1.5.0`

**Verify (gate)**: `make gate BASE=<plan baseline>` (selects `asan` and `verify` once), run by 5.3 after the review fixes and the docs

---

## Dependencies

```
Phase 1 → Phase 2 → Phase 3 → Phase 4 → Phase 5
```

Phase 1 lands #252 before phase 2 re-checks #251's seed; phase 3 keeps every hosted-amiga edit
for phase 4 so `verify` runs at phase 4 and close-out only (AR-37). Phase 5 reviews, fixes, and updates
the docs before its single gate, so every fix and doc edit is gated.

## Success Criteria

1. ✅ ST-1..ST-30 pass, each seen failing first except the named controls
2. ✅ `make gate` per phase; one close-out `make gate`
3. ✅ No warnings; no dead code
4. ✅ Known limitations, CHANGELOG, spec rows, release index, roadmap updated
5. ✅ Reviews with no open critical or major finding
6. ✅ Fixed issues closed after the owner's confirmation; follow-ups filed

## Task Evidence

### 2.2.4 — #39 upstream checks (read-only, 2026-12-10)

| Entry | Checked at | Fact used |
|---|---|---|
| m68k-amigaos-gcc | github.com/AmigaPorts/m68k-amigaos-gcc (README, repo licence) | "the AmigaPorts continuation of bebbo's amiga-gcc"; GPL-2.0; Bebbo's name from his GitHub profile (`Stefan "Bebbo" Franke`) |
| vbcc, vasm, vlink | compilers.de/vbcc.html, compilers.de/vlink.html | vbcc by Volker Barthelmann; vlink "written by Frank Wille"; no licence stated, so none given |
| AmigaOS 3.2 NDK | aminet.net/package/dev/misc/NDK3.2 | author Hyperion Entertainment CVBA; no licence stated, so none given |
| FS-UAE | github.com/FrodeSolheim/fs-uae, fs-uae.net | Frode Solheim; GPL-2.0 or later |
| amitools / vamos | github.com/cnvogelg/amitools; AmigaPorts fork (GitHub API: fork of cnvogelg) | Christian Vogelgsang; GPL-2.0 or later |
| Copperline | copperline.dev/projects/ | GPL v3 or later; lists Clorraine (the only "lists Clorraine" wording) |
| AROS | AROS Public License 1.1 text; github.com/aros-development-team/AROS | AROS Development Team; APL 1.1 |
| P96Develop | aminet.net/package/dev/misc/P96Develop; THIRD_PARTY_NOTICES.md | author Jens Schönfeld (jens@icomp.de, so iComp); uploader Thomas Richter; P96 API by Alexander Kneer and Tobias Abt; CC BY 4.0 |
| bumbershoot | github.com/michaelcmartin/bumbershoot | Michael C. Martin; MIT; Hamurabi is his C99 port |
| VitePress, Shiki, VHS | GitHub API (vuejs/vitepress, shikijs/shiki, charmbracelet/vhs) | MIT each |
| FFmpeg | ffmpeg.org/legal.html | LGPL-2.1 or later, optional GPL-2.0-or-later parts |
| Google Chrome, Aminet | google.com/chrome, aminet.net | no licence given (Chrome); Aminet by Urban Müller and the Aminet team |
