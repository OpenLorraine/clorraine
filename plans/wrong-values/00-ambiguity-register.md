# Ambiguity Register: Wrong values and memory errors (T-15.1)

> **Status**: 🔄 OPEN (discovery)
> **Mode**: auto-design (technical decisions delegated by the owner on 2026-12-24), strict scope
> **CodeOps Artifact Schema**: 1

| # | Category | Question | Decision | Authority | Status |
|---|---|---|---|---|---|
| AR-01 | Scope | How is T-15 split, and in which order | Four plans: wrong values and memory errors; generic code per instance; valid programs that do not build; references that outlive their value. All before the speed batch. No release is due | Owner, 2026-12-24 | ✅ Resolved |
| AR-02 | Scope | What this plan starts with | The generator of random programs becomes a permanent gate; then the regressions since v1.5.0 (#371, #372, #421, #422); then evaluation order (#420); then the other issues | Owner, 2026-12-24 | ✅ Resolved |
| AR-03 | Behavior | Two enums, or an enum and a struct, of one name in two modules (#148) | Rejected with `E11101`, as two structs are. #148 stays open for real support of both, for enums and structs together, as a plan of its own | Owner, 2026-12-24 | ✅ Resolved |
| AR-04 | Behavior (language) | A lambda that is called where an initializer writes it and reads a later binding of its module (#377) | Such a lambda counts as reading what its body reads, so that binding is initialized first. A lambda that is only stored orders nothing within its module. `spec/10-modules.md` section 6 gets one sentence | Owner, 2026-12-24 | ✅ Resolved |
| AR-05 | Testing (spec tests) | The two entries of `KNOWN_DEVIATIONS` in `cleanup_shapes_runtime_spec_test.rs` (#312, #331) | Both are removed: the programs print what the specification says | Owner, 2026-12-24 | ✅ Resolved |
| AR-06 | Authority | Technical design choices while planning and executing | Delegated and recorded here; language rules, scope and changes to specification tests stay with the owner | Owner, 2026-12-24 | ✅ Resolved |
