# Exec and services: Amiga shim protocol fixes

> **Document**: 03-01-exec-and-services.md
> **Parent**: [Index](00-index.md)

## Overview

Four fixes in exec-level and service wrappers: the interrupt servers' return (FR-1), the PCMCIA
resource (FR-2), the NV store length (FR-3), and public memory for cross-task objects (FR-4).

## Interrupt servers

### Current Architecture
`is_Code` points at a `void` C function that calls the handler; its return flags are whatever the
handler or the epilogue left (02 §#72).

### Proposed Changes
**Decision per AR-10:** `is_Code` points at a three-word m68k stub held as const data, and
`is_Data` holds the C dispatch function:

```c
/* Exec calls a server with A1 = is_Data. The stub calls the dispatch function through A1,
   then sets Z with moveq #0,d0, so servers after this one on the chain still run. */
static const UWORD cl_server_stub[3] = { 0x4E91, 0x7000, 0x4E75 }; /* jsr (a1); moveq #0,d0; rts */
```

- One stub serves both servers. `cl_vblank_code` and `cl_ports_code` stay plain C functions with
  no parameters and no return value; they are stored in `is_Data`.
- The casts go through `ULONG`: `is_Code = (VOID (*)())(ULONG)cl_server_stub;`
  `is_Data = (APTR)(ULONG)cl_vblank_code;` so neither gcc `-std=c99 -Werror` nor vbcc warns about
  object/function pointer conversion.
- Exec allows a server to change D0, D1, A0, A1, A5, A6; the dispatch function is a normal C call
  and saves the rest.
- The stub is in the program's loaded hunks; `LoadSeg` clears the CPU caches after loading on
  2.0+, and the 68000 has none, so the stub's bytes are visible as code (AR-12's A1200 leg proves it).

**Decision per AR-11:** the PORTS server always returns "not handled" (Z set). The `void` handler
cannot report a source. The `std.amiga.interrupt` doc comment says the PORTS handler runs on
every level-2 interrupt that no higher-priority server claims (expansion cards, and CIA-A
interrupts the CIA-A server above it passes on), never claims one itself, and must be short.

### Registration
`cl_add_handler`/`cl_add_port_handler` (`:958-996`) keep priority 0, names, and the exit-hook
check; only `is_Code`/`is_Data` change. `cl_remove_handler` and the exit hook are unchanged.

## card.resource

**Decision per AR-9:** delete `RemResource(card)` in `cl_card_present` and `cl_card_status`
(`_20.c:438`, `:453`). Resources have no close; `CardResource` keeps the opened base for the
`ReadCardStatus` call and is then cleared as today. The pin in
`amiga_workbench_impl_test.rs:519-532` becomes an absence assertion, and the pins of the gate
line `svc: … status 0 key 1` at `:669` and `:689` move with the gate scripts to the observed
status (task 1.2.5). If that status is non-zero, the `cardStatus` doc in
`std.amiga.expansion.clo:64-66` ("a bare machine with no card returns 0") is corrected in the
same task.

## NV store

**Decision per AR-20:** when `length % 10 != 0`, `cl_nv_store` allocates `units * 10` bytes
(`MEMF_PUBLIC | MEMF_CLEAR`), copies `length` bytes, calls `StoreNV` on the copy, and frees it.
When `length % 10 == 0` it passes the caller's slice as today, and `length == 0` keeps today's
call (zero units). An allocation failure returns FALSE, as a failed store does today. The
`storeNonvolatile` doc says the padding is zero.

## Public memory

**Decision per AR-21:** `MEMF_ANY` becomes `MEMF_PUBLIC` at the sites AR-21 names:
- the semaphore (`optional.c:43-44`);
- `cl_service_strdup` (`optional_services.c:34`), which holds the commodity strings and also the
  ARexx host and extension names that ARexx reads;
- the commodity record (`:83`);
- the ARexx handle and lifetime record (`:467`, `:472`).

The list is AR-1's baseline, not a survey of every object another task can see (Intuition's
gadget and menu records and `cl_rexx_receive`'s record at `:601-602` keep their memory type).
`cl_free_semaphore` keeps its behaviour; its comment and the `freeSemaphore` doc restate the
caller's rule. No owner check is added. The impl pins are scoped to each changed function with
the `body()` helper and assert that no `MEMF_ANY` remains there.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| Handler pointer NULL when the server runs | dispatch function returns; stub still sets Z | AR-10 |
| `card.resource` absent | unchanged: `cardPresent` false, `cardStatus` 0 | AR-9 |
| NV pad allocation fails | store not attempted; `storeNonvolatile` returns false | AR-20 |
| Semaphore freed while owned | caller contract (spec §14.4); unchanged | AR-21 |

## Testing Requirements
ST-1..ST-6 in [07](07-testing-strategy.md); impl pins listed there.
