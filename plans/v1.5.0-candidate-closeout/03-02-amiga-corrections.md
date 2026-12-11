# Amiga Corrections: v1.5.0 Candidate close-out

> **Parent**: [Index](00-index.md)

## DMA overlay and proof (R6; AR-07)

Keep the private overlay to one 16-bit volatile field at the register's
address. Each wrapper branch does one DMACON write using the SETCLR protocol
in AR-07. Neither branch reads the write register or changes the master DMA
bit. `setColor`, existing exports, profile admission, and runtime exit
restoration stay as they are.

Add `examples/robustness/protocol/dma-control.clo` to the existing
`docker/scripts/a500-fault-cleanup-smoke.sh` cases before `chip-io`, which
stays last. Register only the new fixture with `Profile::Amiga13` in
`compiler/tests/amiga_protocol_spec_test.rs`; keep all existing rows and
assertions. The inventory runs the strict debug and release builds; the
A500 gate supplies the guest result.

Read `DMACONR & 0x07ff`, with `0x077f` selecting control bits other than
COPEN. Save the actual starting state separately from any seeded state. Use
independent bit-only writes to seed and restore COPEN. Confirm COPEN off
before the two wrapper calls; read back off → on → off with the other
control bits unchanged. Exercise restoration to an initially-on bit even
when the actual starting bit was off, and restore and read back the actual
bit before any output, including after a mismatch. Use the red and green
evidence in ST-17; the guest returns 20 or 0 respectively. The runner's
`IF FAIL` marker proves the failure class, not an exact exit code.

In ST-21 verify the emitted access as well as the readback: one volatile
16-bit store to `$DFF096` per branch (`$8080` or `$0080`) and no read of
that address. The [hardware manual](http://amigadev.elowar.com/read/ADCD_2.1/Hardware_Manual_guide/node002F.html)
defines these registers and bits. No new emulator runner is needed.

Align the three frozen examples and the volatile-MMIO corpus README with the
write-only overlay. The Amiga appendix uses the actual `setDma` export. Keep the
corpus's functional input and stdout unchanged. Fix the register-base
declaration in the stdlib appendix table and align `site/language/mmio.md`.
Compile the positive snippets in scratch, including the actual import/use
and wrapper examples; keep the deliberate negative overlay examples.
Review the private layout snapshot and refresh only the `CustomRegs` row
after focused DMA green and before the first workspace check (ST-20).
Describe the observed A500/KS1.3 chipset readback and keep the documented
no-auto-restore boundary for application writes.

## Screen drawing documentation (R7; AR-01, AR-10)

Correct only the screen `fill`/`draw` comments in `stdlib/std.amiga.graphics.clo`
and the approved paragraph in `spec/appendix-stdlib.md` §9. Screen callers
must keep coordinates within the bitmap. Window calls retain the existing
layer-clipping promise. Reconcile both limitations pages; no out-of-bounds
drawing probe is needed to verify a documentation correction.

## Registry minimums (R7; AR-01)

Add `2.04` to the allowed `min_os` values and published schema description.
Expose `min_os` in the generated per-capability table. Change Bundle 8 and
these rows to `2.04`, updating any conflicting minimum in the capability text:

- `SDK-INT-010`, `SDK-WBK-001`, `SDK-WBK-002`, `SDK-WBK-008`, `SDK-WBK-009`
- `SDK-TXT-005`, `SDK-INT-006`, `SDK-INT-007`, `SDK-EXE-010`, `SDK-WBK-003`

Keep Bundle 9 at `1.3`, `SDK-EXE-007` at `3.0`, and genuine V36 rows at `2.0`.
Keep tested-ROM labels and hardware requirements separate from the API
minimum. Verify all ten changed rows. Exercise each TSV's new vocabulary
and the added renderer column independently during red.

In the same checkpoint, regenerate `docs/amiga-sdk/coverage.md` via
`make sdk-registry`, and align the public `site/amiga/sdk-coverage.md`
Bundle 8 row (2.04, 5/5) and derived totals (82/82). Synchronize the same
published count in `site/amiga/index.md`, `site/status.md`,
`site/guide/roadmap.md`, `site/language/index.md`, and `site/project/brief.md`.
Clarify the Workbench, icon and expansion V37 minimum in `site/amiga/index.md` and
`site/amiga/profiles.md`. The general `hosted-amiga` build profile remains
2.0+, and the documented target runs retain their actual ROM versions.
