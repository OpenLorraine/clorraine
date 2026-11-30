# DOS and devices: Amiga shim protocol fixes

> **Document**: 03-04-dos-and-devices.md
> **Parent**: [Index](00-index.md)

## Overview

Three fixes in the DOS and device wrappers: the current directory (FR-11), `FileInfoBlock`
alignment (FR-12), and chip memory for device I/O below V36 (FR-13).

## Current directory

**Decision per AR-17:** the shim owns at most one directory lock and never releases the one the
program started with.

```c
static BPTR cl_dos_start_dir;      /* the launcher's lock, never unlocked by the shim */
static int  cl_dos_dir_changed;    /* set once the first change has registered the restore */
static void cl_dos_restore_dir(void *unused); /* CurrentDir(start); UnLock the shim's lock */
```

- `cl_dos_set_current_dir` (`shim_hosted_amiga.c:756-773`): `Lock` the path; on failure return
  FALSE with nothing changed.
- First successful change: `old = CurrentDir(lock)`; keep `old` in `cl_dos_start_dir` (it may be 0,
  the boot root, spec `appendix-stdlib.md:1355`); register `cl_dos_restore_dir` with
  `cl_res_track`. When the registration fails, follow the registry contract: `CurrentDir(old)`,
  `UnLock(lock)`, return FALSE.
- Later changes: `old = CurrentDir(lock)`; `UnLock(old)` (it is the shim's previous lock).
- `cl_dos_restore_dir` runs from the exit hook on a normal return, a fault, a panic, and Ctrl-C:
  `UnLock(CurrentDir(cl_dos_start_dir))`.
- The `setCurrentDir` doc comment says the program's starting directory is restored when it exits.
- **AR-29:** a Workbench-launched program is not exercised by a gate; known limitations say so.

## FileInfoBlock alignment

**Decision per AR-22:** `cl_dos_volumeinfo_new` (`:621`), `cl_dos_current_dir_name` (`:779`), and
`cl_dos_parent_dir_name` (`:805`) allocate the block with
`AllocMem(sizeof(struct FileInfoBlock), MEMF_PUBLIC | MEMF_CLEAR)` (longword-aligned by exec) and
free it on every return path, as `cl_dos_pathinfo_new` does. On an allocation failure:
- `cl_dos_current_dir_name` and `cl_dos_parent_dir_name` return 0, their existing "nothing
  copied" value (`:782-797`, `:808-827`; the stdlib docs say "returns the number copied");
- `cl_dos_volumeinfo_new` needs the block only for its `Examine` fallback name (`:656`). It
  allocates the block on that path only. If that allocation fails, it keeps its result with an
  empty name, the same result a failed `Examine` gives today; a successful `Info` is never turned
  into NULL.

Each pin is function-scoped and asserts that no `struct FileInfoBlock fib;` local remains.

## Chip memory below V36

**Decision per AR-18:** when `SysBase->LibNode.lib_Version < 36`:

- `cl_device_set_buffer` (`:4264`) allocates `MEMF_CHIP | MEMF_PUBLIC | MEMF_CLEAR`.
- `cl_device_do_io` (`:4310-4333`), for `length != 0` and
  `(TypeOfMem(data) & MEMF_CHIP) == 0` (`TypeOfMem` is V33; a 0 result, memory in no list, also
  bounces): allocate a chip bounce buffer of `length`, copy the caller's bytes in, run the
  request over it, and after the wait returns copy `length` bytes back to the caller (the shim
  does not know the transfer direction; after a write the bytes are identical) and free it. The
  bounce is held in the device record (`device->bounce`, `device->bounce_length`).
- On Ctrl-C inside `cl_wait_io_or_break` (`:322-340`) the request is aborted and reaped before
  the exit (existing). The device's exit release, `cl_release_device` → `cl_device_close`
  (`:4142-4171`), today frees only `device->buffer`. It gains: free `device->bounce` (when
  non-NULL) after the request is reaped and before `CloseDevice`. The normal path and this release
  are pinned, function-scoped. Ctrl-C during a bounced request has no gate case; its evidence is
  that pin, recorded in 07.
- A failed bounce allocation returns -1 without sending the request, as an invalid argument does.
- At V36 and later, and for chip buffers, both paths are unchanged.
- The existing pins `amiga_exec_impl_test.rs:427`
  (`device->buffer = AllocMem(length, MEMF_PUBLIC | MEMF_CLEAR);`) and `:431`
  (`device->request.io_Data = data;`) change in the same task as the code they pin (4.2.3).
- A command whose device keeps `io_Data` after the request completes (for example
  `IND_ADDHANDLER`) was already outside the safe surface, because the caller's slice can be
  freed later. Below V36 the bounce makes that pointer dangle at once. Known limitations say so.
- Docs: `deviceSetBuffer` says the buffer is chip memory below Kickstart 2.0;
  `deviceDoIO` says that below Kickstart 2.0 a buffer outside chip memory is copied through chip
  memory, so its bytes are the same after the call. **Ruling per AR-18:** the spec's
  "writes directly into the caller's buffer" still holds for the caller; no spec text change.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| `Lock` fails | FALSE, nothing changed | AR-17 |
| Restore record cannot be registered | undo the change, FALSE | AR-17 |
| FIB allocation fails | name helpers: 0 (nothing copied); volume info: result kept with an empty name | AR-22 |
| Bounce allocation fails | -1, request not sent | AR-18 |
| Ctrl-C during a bounced request | request aborted and reaped first (existing); `cl_device_close` frees the bounce after the reap | AR-18 |

## Testing Requirements
ST-18..ST-20 in [07](07-testing-strategy.md).
