# Current State: v1.5.0 Candidate close-out

> **Parent**: [Index](00-index.md)
> **Baseline**: `develop` at `fec22d59`

| Surface | Baseline observation | Evidence |
|---|---|---|
| Intrinsic arguments (#270, #262) | Free calls walk arguments without checking arity or message types. The dot path resolves fields and functions before trying its intrinsic. Runtime rendering handles several existing string representations. | `compiler/src/sema/expr.rs:2289–2300`, `sema/call.rs:1334–1481`, `codegen/function.rs:1432–1478` |
| Concrete / generic dot receivers (#269) | The concrete checker excludes `cstring`. The ownership receiver walker checks both named and postfix receivers as non-null. Generic diagnostics cannot pass a different call target to lowering for each instance. | `compiler/src/sema/call.rs:1470`, `own/call_check.rs:360–402`, `own/instance_check.rs:2772`, `own/statements.rs:245` |
| Raw-deref RHS (#271) | Target pointer and indexes are already read. The RHS walk only marks dereference sources, bypassing ordinary reads especially when the RHS has no raw dereference. The self-copy branch exits separately. | `compiler/src/own/expr.rs:1859–1875,1934–1968,5428–5452`; prior AR-44 |
| Condition over an operation (#280) | The condition recorder misses the operation as a value; a provisional numeric type can also make sema report before the audit knows whether the operation has a result. The switch recorder provides a comparable pattern and the audit already tracks typed and untyped prior rejections. | `compiler/src/sema/ops.rs:155–193,915–942`, `sema/stmt.rs:449–494`, `own/instance_check.rs:4574–4619` |
| Continued paths (#265, #282) | Separate value and receiver walks accept a continued enum member as the wrong member or miss an exact-length `std.mem.Box` check. Constant folding also takes the last enum path segment. Legal imported enum members use a judgment-only type. | `compiler/src/sema/expr.rs:325–390,1078–1179,1294–1332`; `compiler/src/consts/mod.rs:510–517`; `compiler/src/sema/items.rs:255–275,433–465` |
| DMA, drawing, registry (#281, #264, #275) | The DMA overlay is based at the wrong address and uses read-modify-write. Screen drawing has no clipping layer. The registry cannot store or display the V37 minimum per capability. | `stdlib/std.amiga.custom.clo:19–44`, `compiler/runtime/shim_hosted_amiga.c:2245–2264`, `tools/amiga-sdk/registry.sh:40,194–200` |

## IR and release boundary

| Work | What survives | What may be replaced |
|---|---|---|
| #270/#262, #265/#282, #280 | Source diagnostics and the spec tests. G1 relocates compiler components without changing their results. | Future type or symbol storage may move; the plan does not require the existing layout. |
| #271, concrete #269 | Yes: source evaluation and read rules, and observable call results. | G2/G3 can replace ownership traversal, effect ordering, and intrinsic lowering; G4 replaces the C rendering. Generic callee selection remains with #203, upstream of that renderer. |
| #281, #264, #275 | Stdlib behavior, target readback, and corrected documentation/metadata. | None of G1–G4 or B2 implements these fixes. |

## Evidence captured during planning

- Bounded host compile-only probes accepted the #280 arithmetic condition
  shapes and invalid enum/Box continuations; the local `std` shadow also
  compiled as a valid control. No rejected-program executable is needed to
  check the source diagnostics.
- Existing SDK test runs passed: `b1_g0_completion_spec_test` (26),
  `template_placeholder_residuals_iii_spec_test` (49), and the one-argument
  assertion control in `conditional_projection_integrity_spec_test` (1).
- `./spec/check.sh`, the SDK registry tests and the gate selector's 22 unit
  tests passed. These checks confirm the baseline; the red/green tests and full
  gates are execution tasks.

Preflight also confirmed existing C-build failures for accepted opaque text
projections in free `panic` and for valid aliased/module-qualified enum
reads. The plan retains their source acceptance and C as baseline limits;
ST-04 and ST-06 use buildable twins for the runnable controls. A provisional
raw arithmetic dot `assert` can report `E10218` even when its concrete
instance has a callable field. Only a declaration that already resolves the
ordinary call can lower it correctly; that generic field residual stays
with #203. The current Amiga protocol suite passes its two checks but
requires an explicit profile entry for every added program in
`examples/robustness/protocol/`.
