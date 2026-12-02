# Findings Ledger: Deep type walks

| Finding | Phase | Severity | Area | Ruling |
|---|---|---|---|---|
| SR-001 | 1 | CRITICAL | types/table/sizes.rs, sema/items.rs | fixed (AR-31) |
| EI-001 | 1 | MAJOR | types/table/sizes.rs | fixed (merged with SR-001) |
| SR-002 | 1 | MAJOR | docs/known-limitations.md, CHANGELOG.md, spec/15-profiles.md | fixed (narrowed #172 row) |
| RV-001 | 1 | MAJOR | docs/known-limitations.md, site/guide/known-limitations.md | fixed (merged with SR-002) |
| EI-002 | 1 | MINOR | docs/known-limitations.md | fixed (merged with SR-002) |
| SR-003 | 1 | MINOR | sema/items.rs | fixed |
| SR-004 | 1 | MINOR | sema/items.rs | fixed |
| RV-002 | 1 | MINOR | types/table.rs, CHANGELOG.md | fixed |
| RV-003 | 1 | MINOR | types/table.rs | fixed |
| MS-none | 1 | — | memory-safety audit | clean |
| RV-101 | 1 | MAJOR | types/table/sizes.rs (re-review) | fixed (AR-31 refined) |
| RV-102 | 1 | MAJOR | types/table/sizes.rs, consts/mod.rs (re-review) | fixed (AR-31 refined) |
| RV-103 | 1 | MAJOR | types/table.rs (re-review) | fixed (AR-31 refined) |
| RV-104 | 1 | MINOR | sema/items.rs (re-review) | fixed |
| RV-201 | 2 | MAJOR | types/facts/cycles.rs, types/table/sizes.rs | fixed (AR-32): the path search enters only instances that lead back into the cycle, counts only generic ones, and falls back to the declaration path; the by-value fact is read again from the final field types |
| SR-201 | 2 | MINOR | types/facts/cycles.rs | fixed (merged with RV-201) |
| RV-202 | 2 | MINOR | types/facts/cycles.rs | fixed: membership through a set; 10k/20k/40k rings compile in 0.70/1.43/3.01 s of CPU (was 1.5/4.2/20.2 s in the classification alone) |
| RV-203 | 2 | MINOR | types/facts/engine_tests.rs | fixed: the doubling chain and the D/U/V shape compared, with at least three growth sites asserted |
| SR-202 | 2 | MINOR | types/facts/cycles.rs | fixed (AR-33): a growth memo per declaration |
| SR-203 | 2 | MINOR | spec/07-structs.md | owner question: #182 (once per group, not per cycle) |
| SR-204 | 2 | MINOR | types/facts/cycles.rs, spec/07-structs.md | comment fixed (module-name order); spec wording in #182 |
| MS-none | 2 | — | memory-safety audit | clean; pre-existing #183 (fixed-array reassign leak) and #184 (`Array<Self>` drop hang) filed |
| PE-201 | 2 | — | #168 | pre-existing `func(A): A` + `Box<A>?` hang, commented on #168, added to Phase 3 |
| OPS-201 | 2 | — | types/facts/reference.rs | the old-vs-new comparison's reference walk built doubling terms without a size bound and exhausted host memory twice (kernel OOM kills at 15:07 and 15:16); bounded at the instance limits, and tests and probes now run under an address-space cap |
| EI-none | 2 | — | emission-integrity audit | clean: 196-pair set identical; 2,036 tracked pairs identical; 159 of 6,444 inline programs differ, all intended; pre-existing `C {}` missing-braces shape added to #179 |
| RV-301 | 2 (fix re-review) | MINOR | CHANGELOG.md | fixed: "the path is never empty; past the instance budget, a hop through a generic struct outside the cycle is named by the field that holds it" |
| RV-302 | 2 (fix re-review) | MINOR | plans/deep-type-walks/03-02-facts-engine.md | fixed: the growth memo bullet follows AR-33 |
| PE-301 | 1 (found in the Phase 2 fix re-review) | — | sema/mod.rs `check_written_size`, types/table.rs `measure_struct` | regression from c350970f: a wrapping generic chain `S_k<T> { f: S_{k-1}<W<T>>; }` takes 15 s CPU for 1,000 declarations (base 1.85 s) because each field's instance chain is measured again down to the 96-level cap for every declaration; scheduled into Phase 3 with a red-phase measurement and a pin |
