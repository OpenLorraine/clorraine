# Current State: v1.5.0 Candidate follow-ups

> **Parent**: [Index](00-index.md)
> **Discovery baseline**: `1b981b46` (`develop`); probes used the `target/debug/clc` built from it

## Existing implementation

| Issue | Where | What happens today |
|---|---|---|
| #283 | `compiler/src/own/expr.rs` `check_assign`: the explicit-dereference branch (view arm `bind_view_projection_root(lowered)`, whole-array arm `consume_place`, `:2186-2195`) and the raw-binding indexed path (`emit_indexed_store` called at `:2518` for run-time indexes, view arm `:5484-5492`; `emit_assigned` at `:2527-2528` for constant indexes and members). `compiler/src/own/lower.rs:5590` (`bind_view_projection_root_mode`) and `:7478-7502` (`materialize_scoped_owner`) | An owning call result, a wholly owned conditional or a fresh struct's field gets a scoped owner in the innermost block. The stored view dangles after the block. Call-argument owners reached through a view-returning helper move to the body scope (`lower.rs:7513`): they stay valid in the function, but dangle after return if the pointer names caller storage. |
| #284 | `compiler/src/own/place.rs:165-193` (`write_place`, `is_readonly_param`) | Any write rooted at a read-only parameter, including a pointee write through a `raw` parameter, reports `E10024`. The raw global form has the first-hop rule `writes_through_raw_global` (`expr.rs:4950`). |
| #288 | `compiler/src/own/expr.rs:1971-1977` | `let prefixed = !projections.is_empty() && has_unsafe_prefix(target);` excludes a bare `*p` target, so `check_deref_raw` reports `E10600`. |
| #287 | `compiler/runtime/shim_host.c:39-68` (`cl_trap`, `cl_panic`) | Both write to stderr, flush stderr and `abort()`; a block-buffered stdout is discarded. The Amiga shim flushes stdout (`shim_hosted_amiga.c:1248,1279`), and the freestanding shim writes unbuffered (`shim_freestanding.c:249-283`). |

## Probe evidence (baseline compiler)

| Probe | Result |
|---|---|
| `unsafe { *pv = stringOf("temp"); }`, `flag ? s : stringOf(..)` | accepted; ASan heap-use-after-free |
| `*pv = view(stringOf(..))`, `*pv = s`, `*pv = "lit"` | accepted; clean (`keep-owner-raw-store` oracle) |
| `*pv = $"t{n}"` | accepted; no use-after-free; 21-byte leak in a helper (#289) |
| `pv[0] = stringOf("t")`, `pv[i] = …`, `q.names[0] = …`, `q.names = [stringOf(..), …]`, `h.ptr[0] = …` | accepted; heap-use-after-free on each path (iteration 2 probes) |
| `p[0] = stringOf("t")` through a read-only `p: raw str` | `E10024` today; R2 would accept it (R1 rejects it) |
| helper `*pv = view(stringOf(..))` with `pv` naming the caller's `v` | accepted; use-after-free after return (AR-13) |
| `unsafe { *pv = stringOf("t"); println(v); }` | accepted; clean (block-end lifetime; spec D5 says the statement end, AR-14) |
| `p.f = 4` with a read-only `p: raw S` | `E10024`; the local `q: raw S` copy emits `q->f = 4` and runs |
| `unsafe *p = 6`, `unsafe *p += 1` | `E10600`; `unsafe { *p = 6; }` accepted |
| host `println("before"); panic("b")`, stdout redirected | stdout empty; stderr `panic: b`; exit 134 |

## File-size verdicts

| File | Lines | Verdict |
|---|---|---|
| `compiler/src/own/expr.rs` | 5,899 | `deferred` — split belongs to G1 (#147 crate split); the release ladder forbids `own/` restructuring before B1+G0 (AR-11) |
| `compiler/src/own/place.rs` | 5,143 | `deferred` — same reason (AR-11) |
| `compiler/runtime/shim_host.c` | 740 | `keep-whole` — recorded in `codeops/file-size-decisions.md` (AR-11) |

## Dependencies and risks

- **Oracle risk (#287):** the host fault oracles that expect output before a fault use a test-only `probe_flush()`, which stays valid. The `spec/tests/run` fault goldens print nothing before faulting.
- **Lowering-coupled rule (#283):** the stopgap reads the lowering's owner placement (D-02 reopen triggers). G2 replaces it with the lowering fix.
- **Residuals:** #289 and #290 are filed; #286 and #285 stay open.
