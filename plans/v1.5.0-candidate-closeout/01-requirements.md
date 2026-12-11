# Requirements: v1.5.0 Candidate close-out

> **Parent**: [Index](00-index.md)
> **Source**: [Owner-confirmed ambiguity register](00-ambiguity-register.md)

| Requirement | Outcome | Authority |
|---|---|---|
| R1 | Validate free and resolved-dot `assert`/`panic` arity, message types, and explicit nullable use; keep approved source compatibility and diagnostic precedence. Covers #270 and #262. | AR-01–AR-03, AR-11 |
| R2 | Give concrete `cstring` panic receivers the free-form call's behavior. Keep the three generic #269 cases open. | AR-04 |
| R3 | Check reads on the RHS of an explicit raw-dereference store under the ordinary initialization, move, and lend rules. | AR-05 |
| R4 | Judge a condition over recorded generic arithmetic by its concrete instance, including arithmetic in resolved dot `assert` and short-circuit conditions. | AR-06 |
| R5 | Reject invalid continuations after an enum member or the built-in Box type while preserving valid resolution. Include continued enum paths in constant-only contexts. Covers #265 and #282. | AR-01, AR-06 |
| R6 | Make `setDma` toggle only COPEN, align the frozen examples, and prove the transition in the existing A500 gate. | AR-07 |
| R7 | Correct screen-drawing clipping documentation and SDK capability minima. Covers #264 and #275. | AR-01, AR-10 |
| R8 | Verify each phase locally, preserve the oracle, update release documentation and limitations, and record the disposition of each issue. | AR-08, AR-09 |

## Scope and dependencies

- The [accepted backlog triage](00-ambiguity-register.md#accepted-backlog-triage-for-ar-01-and-ar-04)
  records work that remains open and its revisit point. The owner owns the
  generic #269 deferral; revisit when #203 can transmit per-instance callee identity.
- The [release gate rule](../v1.5.0-release/00-index.md#gate-rule) remains in force.
  AR-04 and AR-05 authorize bounded changes inside `own/`; existing per-instance
  diagnostics there remain in G0. No work on G1–G4 or B2 is a prerequisite.
- The frozen-spec modification set is limited to AR-02, AR-07, and AR-10.
   Published goldens and existing specification expectations stay fixed. The
   protocol inventory gains only the new A500 DMA fixture and its profile.
- Publication, version bumps, and installer acceptance are owned by
  `release-1.5.0` and the [release roadmap](../v1.5.0-release/00-index.md#definition-of-done).

## Acceptance criteria

1. R1–R7 pass the behavior and compatibility cases in the [testing strategy](07-testing-strategy.md).
2. Newly rejected code stops before C output. Newly accepted concrete calls
   pass strict C and runtime checks on the applicable paths in ST-21. Already
   accepted compiler controls retain their C, including the documented
   baseline emission limitations called out in ST-04 and ST-06.
3. Independent phase and close-out reviews have no unresolved critical or
   major findings. Both known-limitations pages and the changelog match verified
   behavior. The issue close decisions and board updates use AR-09.
4. The #281 guest readback passes before release handoff. State the actual
   tested profiles and ROMs; emulated chipset readback is not a hardware claim.
