# Requirements: single drop authority

> **Parent**: [Index](00-index.md)
> **Source**: [RD-02](../../requirements/RD-02-single-drop-authority.md)

## Scope of this plan

All eleven source criteria apply. [AR-01 and AR-02](00-ambiguity-register.md)
bound the work to the G2 ownership migration and its six approved corrections
(#291 and the place-read part of #306 were made first, before phase 1;
the conditional part of #306 is task 4.2.9).
The [board snapshot](02-current-state.md#issue-snapshot) owns membership. The
issue dispositions and comparison evidence belong in `05-findings.md` during
execution. Keep sequencing changes for G3 and the standalone IR crate for G4.

## Plan-local decisions

| Criteria | Design | Verification in [07](07-testing-strategy.md) |
|---|---|---|
| 1, 3 | AR-04, [inventory](02-current-state.md#decision-inventory), [actions](03-02-actions.md) | ST-04, ST-05, ST-11 |
| 2, 4 | AR-02/05, [comparison](03-03-proof.md) | ST-06, ST-07, ST-12 |
| 5, 6 | AR-06, [verifier](03-03-proof.md#verifier) | ST-08–10 |
| 7 | AR-07, [metrics](03-04-measurements.md) | ST-01 |
| 8–10 | AR-01/08/09, [execution](99-execution-plan.md) | ST-12, ST-13 |
| 11 | AR-03/06, [instances](03-01-instances.md) | ST-02, ST-03, ST-10 |

## Acceptance criteria

Use the [source checklist](../../requirements/RD-02-single-drop-authority.md#acceptance-criteria)
as written. A clean corpus alone cannot establish that the verifier rejects
malformed instances. Use the negative controls in 07.
