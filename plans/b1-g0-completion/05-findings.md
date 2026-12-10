# Findings Ledger: B1 + G0 Completion

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| RV-001 | 1 | MAJOR | codegen.rs reserved words | fixed (e3b353c9) |
| RV-002 / SR-001 | 1 | MAJOR | sema/stmt.rs, own/instance_check.rs switch | fixed in part (e3b353c9); residue documented, AR-47 |
| RV-003 / SR-002 | 1 | MAJOR | sema/expr.rs lambda captures | fixed (e3b353c9) |
| SR-003 | 1 | MAJOR | sema/expr.rs std.mem.Box path | fixed (e3b353c9) |
| RV-004 | 1 | MINOR | docs #258 residue | fixed (e3b353c9, documented) |
| RV-005 | 1 | MINOR | spec test site helper | accepted (expectation unchanged; owner acknowledgement requested) |
| RV-006 | 1 | MINOR | own/instance_check.rs labels | fixed (e3b353c9) |
| SR-004 | 1 | MINOR | sema/ops.rs conditional report count | accepted |
| SR-005 | 1 | MINOR | sema/expr.rs std.mem.Box callee code | accepted |
| SA-M (memory-safety) | 1 | — | ASan probes, compiler code | no findings |
| SR-E-001 | 1 | MINOR | sema/expr.rs conditional with a null or opaque arm | fixed (documented, #258 row) |
| SR-E-002 | 1 | MINOR | sema/expr.rs std.mem.Box receiver | fixed |
| SR-E-003 | 1 | MINOR | codegen.rs __VA_ARGS__, __VA_OPT__ | fixed |
| SR-E-004 | 1 | MINOR | sema member reads through a judged local | fixed (documented, #258 row) |
| SR-E-005 | 1 | MINOR | spec suite module doc vs ffi controls | fixed (module doc matches 07; expectations unchanged) |
| PE-1 | 1 | pre-existing | sema enum member path | filed #265 |
| PE-2 | 1 | pre-existing | codegen ffi built-in functions | filed #266 |
| PE-3 | 1 | pre-existing | generic bool == enum, -Werror | commented on #221 |
| RV-101 | 1 (re-review) | MAJOR | own/instance_check.rs, sema/stmt.rs switch chains | fixed (one correction under auto-design; AR-47 amended) |
| RV-102 | 1 (re-review) | MINOR | docs #247 row | fixed |
| RV-103 | 1 (re-review) | pre-existing | indexed member read truncation | commented on #217; #217 row amended |
| RV-001 / SR-001 | 2 | MAJOR | own/expr.rs store-index walk order | fixed (outer walk before the right-hand side); AR-44 extended by the owner: every index, innermost and raw-deref included |
| PE-1 (sem.) / PE-1 (corr.) | 2 | pre-existing | own/expr.rs innermost index after the RHS (false E10020; accepted use after move) | fixed under AR-44 as extended; #267 fixed with it |
| PE-2 (corr.) | 2 | pre-existing | own/expr.rs raw-deref store indexes never read | fixed under AR-44 as extended |
| RV-002 | 2 | MINOR | own/expr.rs null narrowing cleared by a dot intrinsic | fixed (AR-49) |
| RV-003 | 2 | MINOR | own/statements.rs dot receiver pin | fixed (AR-49; identity case with effectful messages) |
| RV-004 / SR-002 | 2 | MINOR | sema/call.rs module-binding receiver; generic and cstring receivers | module binding fixed; the rest documented, filed #269 |
| SR-003 | 2 | MINOR | docs volatile dot calls | fixed (#261 rows) |
| SR-004 | 2 | MINOR | sema/call.rs extra E10012 on a null-arm receiver | accepted (rejected either way) |
| RV-005 | 2 | MINOR | CHANGELOG field note | fixed |
| RV-006 | 2 | MINOR | own/expr.rs misattached doc comment | fixed |
| RV-007 | 2 | MINOR | member-ending store untested | fixed (impl cases; `should_read_the_indexes_of_a_member_ending_store_target` pins the phase's #127 walk, so it fails on e3b353c9, not on ac17df0d — re-review RV-103) |
| RV-008 | 2 | MINOR | gate.py docstring, AGENTS.md | fixed |
| RV-009 | 2 | MINOR | credits.md Picasso96 wording | fixed |
| RV-010 | 2 | MINOR | plan progress header | fixed |
| PE-2 (sem.) / PE-5 (corr.) | 2 | pre-existing | #258 row: `q.assert(m)` builds | fixed (row corrected) |
| PE-3 (sem.), PE-5 (sem.) | 2 | pre-existing | intrinsic arity and message types | filed #270 |
| PE-4 (sem.) | 2 | pre-existing | panic not diverging for definite initialization | filed #268 |
| PE-6 (sem.) | 2 | pre-existing | switch-audit diagnostic counts on rejected operations | accepted (rejected either way) |
| PE-3 (corr.) | 2 | pre-existing | `c.v + c.w + 1` truncation | commented on #217 |
| PE-4 (corr.) | 2 | pre-existing | `std.mem.Box.v.len()` | commented on #248 |
| MS (no ID) | 2 | — | memory-safety audit of the phase diff | no findings |
| MS-001 | 2 | pre-existing (MAJOR) | own/expr.rs raw-deref store never checks its right-hand side | filed #271; documented (known limitations §8); not in this phase's scope |
| MS-002 | 2 | MINOR | the global-target and raw-deref walks never ran under a sanitizer | fixed (impl cases run both) |
| EI (corpus) | 2 | — | base/head emission, four profiles | 281 identical, 0 changed, 0 verdict changes; inline programs: only the intended guard and B1 cases |
| EI-001 | 2 | MAJOR | own/statements.rs constant receiver read storage | fixed (folded as the free form; C identity case with own, qualified, imported, and module constants) |
| EI-002 | 2 | MAJOR | own/expr.rs store walk outside a prefix `unsafe` | fixed (the walk raises the unsafe depth; the raw path's index reads sit inside its prefix bump) |
| P-1 (emission) | 2 | pre-existing | `unsafe row[*q] = 3` false E10600 | fixed with EI-002 (CHANGELOG) |
| P-2 (emission) | 2 | pre-existing | raw-deref store reads an uninitialized local | added to #271 |
| RV-101 (re-review) | 2 | MINOR | CHANGELOG Breaking note lacks the index-clears-narrowing E10010 | fixed |
| RV-102 (re-review) | 2 | MINOR | the store walk runs under the right-hand side's literal-view context | accepted (delegated): a frame literal inside an index (`qs[Q { vs: [s], n: 1 }.n] = qs[0]`) is accepted, as its read twin is; the base's E10033 there was a false rejection; C unchanged |
| RV-103 (re-review) | 2 | MINOR | one case pins the phase change, not the fix | recorded (RV-007 row) |
| re-review | 2 | — | fix commits ac17df0d..6620426b | pass; no critical or major finding |
| RV (phase 3) | 3 | — | correctness review | pass |
| RV-001 (p3) | 3 | MINOR | `Write` "as `Read` does" wording (`Read` returns 0) | fixed (comments, CHANGELOG, test doc) |
| RV-002 (p3) | 3 | MINOR | two more spec lines said 2.0+ for the Workbench modules | fixed by the owner's ruling (AR-21 extended again); three stdlib headers added to phase 4 |
| RV-003 (p3) | 3 | MINOR | the `cl_buffer_write` decision recorded only in a task note | fixed (AR-50; 03-03, ST-20, 03-04 aligned) |
| RV-004 (p3) | 3 | MINOR | stale freestanding header comment | fixed |
| MS (phase 3) | 3 | — | memory-safety audit | no findings in the change |
| MS-001 (p3) / PE-1 (p3) | 3 | pre-existing (MINOR) | host `Write(f, NULL, 0)` passed NULL to `fwrite` | fixed under WS5-021 (AR-50) |
| PE-2 (p3) | 3 | pre-existing | `readFile`/`writeBytes` of 2 GiB or more | filed #272; documented |
| EI (phase 3) | 3 | — | emission audit | program C unchanged on all four profiles (runtime text only); hosted-amiga identical |
| EI-001 (p3) | 3 | MINOR | freestanding `memmove` conflicts with a user `ffi memmove` binding (#243 class) | documented (#243 row, site); commented on #243 |
| PE-1 (p3 emission) | 3 | pre-existing | freestanding m68k debug link of float code | filed #273; documented |
| RV-001 (p4) / AP-001 | 4 | MAJOR | services: a held ARexx command replied at exit reported RC 0 | fixed (`cl_rexx_succeed` returns while exiting; pinned) |
| RV-002 (p4) | 4 | MINOR | `layerEndUpdate` doc | fixed |
| RV-003 (p4) | 4 | MINOR | commodities port rule missing from the module doc | fixed |
| RV-004 (p4) | 4 | MINOR | plan completion stamps not from the commits; task verify not rerun | fixed (stamps from commit times; task verify run: all suites green) |
| AP-002 | 4 | MINOR | AppIcon tag list must be NULL before V44 (wb.doc) | fixed |
| AP-003 | 4 | MINOR | sockets documented unbreakable; bsdsocket's default break mask returns -1 on Ctrl-C | fixed (§16, CHANGELOG) |
| AP-004 | 4 | MINOR | `delayTicks(0)` stopped reporting a handler fault | fixed (zero delay checks the fault, still no `Delay(0)`) |
| AP-005 | 4 | MINOR | per-item AppWindow docs stale | fixed |
| AP pre-existing | 4 | pre-existing | ASL leading `/` treated as absolute | filed #274 |
| AP open question 1 | 4 | — | the SDK registry cannot record 2.04 | filed #275 |
| AP pre-existing | 4 | pre-existing | graphics `fill`/`draw` docs claim clipping | commented on #264 (the fill doc now also gives the corner order) |
| AP open question 2 | 4 | — | pointer-corner mask | each A500 gate passed a fresh run with the mask; the phase gate's `verify` reruns all three |
| MS (phase 4) | 4 | — | memory-safety audit (host ASan with fault injection, `vamos`, host harnesses of the ASL and AppWindow code) | no findings; the AppWindow control reproduces the base's use-after-free the phase fixes |
| MS pre-existing (p4) | 4 | pre-existing | at exit a playing sample is freed before its channel is finished | filed #276 |
| EI (phase 4) | 4 | — | emission audit | program C changes only by `#line` shifts and the `std.mem` bodies; every leg builds (vbcc `optional-network` link: documented) |
| EI-001 (p4) | 4 | MINOR | `bufferNew(<constant ≥ 2^31>)` failed m68k `-O2 -Werror` (inlined `malloc`) | fixed (the Amiga entry refuses a size above `0x7fffffff`) |
| EX-001 (execution probe) | 4 | MAJOR | #256's `fflush` on an input stream: under vbcc an ordinary relative seek after a read failed and moved to the end | fixed (AR-51: settle with `fseek(stream, 0L, SEEK_CUR)`); vbcc `vamos` case added; write streams unchanged on GCC and vbcc |
| EI note (p4) | 4 | — | `vamos` can fail a seek in a vbcc build | the #256 recovery is now shown there (vbcc case); docs narrowed |
| EI P3 (p4) | 4 | pre-existing | libnix accepts a negative absolute seek | filed #277; documented |
| EI P2 (p4) | 4 | pre-existing | vbcc `-O2` folds `x / x` to 1 | filed #278; documented |
| EX pre-existing | 4 | pre-existing | vbcc `readFile` at end of file writes 255 into the buffer | filed #279; documented |
| re-review (p4) | 4 | — | fix commits 9b513cc7..d9284ec3 | pass; no critical or major finding |
| RV-201 | 4 | MINOR | #277 wider than documented (libnix hides any failed DOS `Seek` on a read stream; the move to the end is `vamos`) | fixed (rows, site bullet, `seekFile` doc); evidence added to #277, retitled |
| RV-202 | 4 | MINOR | the vbcc case failed instead of skipping without `vc` | fixed |
| RV-203 | 4 | MINOR | task notes called the flush harmless | fixed (superseded by AR-51) |
| EI-001 pin | 4 | — | the 2 GiB guard had no pin | added |
| gate (p4) | 4 | — | `make gate BASE=8297373e` (asan, verify, site-check) | all passed; ASL path exact on A600/KS2.05 |
| SR (close-out) | 5 | — | whole-plan semantics review | pass |
| SR-501 | 5 | MINOR | parenthesized or conditional imported-enum receivers of dot `assert`/`panic` undocumented (as on the base) | fixed (#258 row and site bullet widened); reproductions added to #258 |
| SR :1357 judgment | 5 | — | the layers update row was true but incomplete | owner ruling: rewritten (AR-21, third extension) |
| SR PE-1 (close-out) | 5 | pre-existing | generic condition over arithmetic of member reads not judged per instance | filed #280 |
| SR PE-2 (close-out) | 5 | pre-existing | `openWorkbenchWindowSizable` documented as 2.0+ | owner ruling: 2.04+ (V37) in the spec row and known limitations |
| RV (close-out) | 5 | — | whole-plan correctness review | pass; R1-R10 covered |
| RV-501 | 5 | MINOR | stale CHANGELOG #258 sentence | fixed |
| RV-502 | 5 | MINOR | site #258 bullet contradicted the docs row | fixed |
| RV-503 | 5 | MINOR | `site/language/profiles.md` repeated the old 2.0+ spec row | fixed |
| RV-504 | 5 | MINOR | spec rows stale after phase 4 (serial order, AppWindow rule) | owner rulings: serial row respelled (AR-21); AppWindow strict rule kept, the runtime retain documented as a safety net (AR-52) |
| RV-505 | 5 | MINOR | `seekFile`/`fileLength` docs missed the unseekable-stream caveat | fixed |
| RV-506 | 5 | MINOR | assessment identifier in a test doc comment | fixed |
| RV-507 | 5 | MINOR | ST-15/ST-16 red-first evidence missing | recorded in task 2.1.2 |
| RV-508 | 5 | MINOR | CHANGELOG lacked #257 and #39 | fixed |
| AP (close-out) | 5 | — | whole-plan amiga-platform review | pass; shim parity host/nix20/nix13/vbcc and every Kickstart minimum checked |
| AP-501 | 5 | MINOR | site summary still said 2.0 for sizable Workbench windows | fixed (site; the stdlib doc names the 2.04 minimum) |
| AP-502 | 5 | MINOR | broker activation, serial baud, raster restore, and the failed-begin `EndUpdate(FALSE)` stated without a not-proven note (AR-41) | fixed (§5 and §16 notes) |
| AP open question 1 | 5 | — | the assets mask also hides the caption's first glyph | gate comment narrowed |
| AP open question 2 | 5 | — | `docs/amiga-sdk/a500-boing.png` unreferenced by scripts | kept: the recorded evidence of the amiga-sdk-native-video plan |
| AP PE-AP-1 | 5 | pre-existing (MAJOR) | `std.amiga.custom.setDma` writes BLTDDAT, not DMACON, without SETCLR; the spec example has the same layout | filed #281 (Candidate, Spec ruling); documented with a `writeVolatile16` workaround |
| MS (close-out) | 5 | — | whole-plan memory-safety audit with fault-injection sweeps | no findings |
| EI (close-out, ST-29) | 5 | — | whole-plan emission audit: corpus (976 unit-profiles) and 5,254 inline programs on four profiles; builds on every leg; name lists (SDK and rc24 legs) | no findings; program C changes only in the allowed classes (runtime text, `#line`, the `std.mem` bodies, the `emit_call` guard); every accepted-to-rejected change has a CHANGELOG entry |
| gate (close-out, ST-30) | 5 | — | `make gate BASE=bdce7792` (asan, verify, site-check) | all passed |
| issue closes (5.4) | 5 | — | owner: close all as listed | 14 issues closed with their commits; #92 and #88 closed; #93 ticked; #248 residue → #282 |
| release decision (5.5) | 5 | — | owner: fix the Candidate set first | #269, #270, #271, #280, #281 (after its spec ruling), #282 → next plan, then release-1.5.0 |

