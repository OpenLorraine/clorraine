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
free it on every return path, as `cl_dos_pathinfo_new` does. An allocation failure returns each
function's existing failure value (NULL, or a count of -1, per its stdlib doc).

## Chip memory below V36

**Decision per AR-18:** when `SysBase->LibNode.lib_Version < 36`:

- `cl_device_set_buffer` (`:4264`) allocates `MEMF_CHIP | MEMF_PUBLIC | MEMF_CLEAR`.
- `cl_device_do_io` (`:4305-4335`), for `length != 0` and
  `(TypeOfMem(data) & MEMF_CHIP) == 0`: allocate a chip bounce buffer of `length`, copy the
  caller's bytes in, run the request over it, copy `length` bytes back to the caller (the shim does
  not know the transfer direction), and free it. The bounce is held in the device record
  (`device->bounce`, `device->bounce_length`), so the device's existing exit-registry release
  frees it if a Ctrl-C ends the program inside `cl_wait_io_or_break`.
- A failed bounce allocation returns -1 without sending the request, as an invalid argument does.
- At V36 and later, and for chip buffers, both paths are unchanged.
- Docs: `deviceSetBuffer` says the buffer is chip memory below Kickstart 2.0;
  `deviceDoIO` says that below Kickstart 2.0 a buffer outside chip memory is copied through chip
  memory, so its bytes are the same after the call. **Ruling per AR-18:** the spec's
  "writes directly into the caller's buffer" still holds for the caller; no spec text change.

## Error Handling

| Error Case | Handling Strategy | AR Ref |
| ---------- | ----------------- | ------ |
| `Lock` fails | FALSE, nothing changed | AR-17 |
| Restore record cannot be registered | undo the change, FALSE | AR-17 |
| FIB allocation fails | the function's existing failure value | AR-22 |
| Bounce allocation fails | -1, request not sent | AR-18 |
| Ctrl-C during a bounced request | request aborted and reaped first (existing), bounce freed by the device release | AR-18 |

## Testing Requirements
ST-18..ST-20 in [07](07-testing-strategy.md).
