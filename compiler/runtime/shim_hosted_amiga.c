/* Hosted-Amiga runtime shim for generated Clorraine C.
 *
 * The shim has the same surface as the host shim but carries the AmigaOS ABI
 * types (`BPTR`, `APTR`, `LONG`, `ULONG`, and the rest) that `exec/types.h`
 * and `dos/dos.h` declare. It contains no ownership logic: it only provides
 * the helpers the emitted translation unit calls and the C-side VBlank server
 * the standard-library interrupt dispatcher installs.
 *
 * The IO, memory, and text helpers use the libc the toolchain's libnix runtime
 * supplies (`nix20` for `hosted-amiga`, `nix13` for `hosted-amiga-13`), matching
 * the platform norm. The shim also calls `dos.library` (delay, locks, files),
 * `exec.library` (ports, messages, interrupts), `graphics.library`, and
 * `intuition.library`. The DOS calls are inline library-vector calls written
 * in the shim (vbcc keeps standard-argument prototypes) rather than the ones
 * `proto/dos.h` declares, whose `Open`, `Close`, `Read`, and `Write` would
 * conflict with the ABI functions the standard library declares and the shim
 * defines.
 */

#include <exec/types.h>
#include <exec/interrupts.h>
#include <exec/io.h>
#include <exec/memory.h>
#include <exec/ports.h>
#include <exec/tasks.h>
#include <hardware/intbits.h>
#include <proto/exec.h>
/* amiga.lib's helpers (`CreateTask` for workers) are declared here rather
 * than in proto/exec.h. */
#include <clib/alib_protos.h>
#include <proto/graphics.h>
#include <proto/intuition.h>
#include <intuition/intuition.h>
#include <intuition/screens.h>
#include <graphics/rastport.h>
#include <graphics/gfx.h>
#include <graphics/gfxbase.h>
#include <graphics/gfxmacros.h>
#include <graphics/layers.h>
#include <graphics/sprite.h>
#include <graphics/text.h>
#include <graphics/view.h>
#include <hardware/custom.h>
#include <hardware/dmabits.h>
#include <devices/audio.h>
#include <devices/timer.h>
#include <proto/diskfont.h>
#include <proto/layers.h>
/* `dos/dos.h` declares the `BPTR` file-handle type the ABI mapping uses; the
 * generated code emits no AmigaOS typedef of its own, so the shim must supply
 * it. `stdbool.h` supplies the C99 `bool` the Clorraine boolean lowers to. */
#include <dos/dos.h>
#include <dos/filehandler.h>
#include <limits.h>
#include <setjmp.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>


/* The dos.library calls the shim makes. `proto/dos.h` cannot be included: its
 * `Open`/`Close`/`Read`/`Write` prototypes conflict with the libc-backed ABI
 * functions the standard library declares, and its call macros would rewrite
 * user identifiers in the program that follows the shim.
 *
 * Under GCC each call is a small inline function that jumps through the
 * library vector, exactly as the NDK inline headers do (the same registers
 * and clobbers). A program then carries a DOS call only where it makes one:
 * an `extern` prototype would resolve to an amiga.lib stub, and the linker
 * pulls in that archive member for every reference in the shim, even one in a
 * helper section collection later drops. vbcc keeps the prototypes and its own
 * stubs. The names match the NDK prototypes; `char *` is used instead of
 * `STRPTR` so the shim's caller arguments and the declarations agree without a
 * pointer-sign warning. */
#ifndef __VBCC__
#include <dos/dosextens.h>
extern struct DosLibrary *DOSBase;

/* A dos.library call with one argument in d1 and a result in d0. */
#define CL_DOS_CALL1(offset, result_type, arg1_type, arg1)                   \
    register result_type cl_result __asm("d0");                             \
    register void *cl_base __asm("a6") = DOSBase;                            \
    register arg1_type cl_d1 __asm("d1") = (arg1);                           \
    __asm volatile("jsr %/a6@(-" #offset ":W)"                               \
                   : "=d"(cl_result), "+d"(cl_d1)                           \
                   : "a"(cl_base)                                           \
                   : "fp0", "fp1", "cc", "memory", "a0", "a1");             \
    return cl_result

/* A dos.library call with arguments in d1 and d2 and a result in d0. */
#define CL_DOS_CALL2(offset, result_type, arg1_type, arg1, arg2_type, arg2) \
    register result_type cl_result __asm("d0");                             \
    register void *cl_base __asm("a6") = DOSBase;                            \
    register arg1_type cl_d1 __asm("d1") = (arg1);                           \
    register arg2_type cl_d2 __asm("d2") = (arg2);                           \
    __asm volatile("jsr %/a6@(-" #offset ":W)"                               \
                   : "=d"(cl_result), "+d"(cl_d1)                           \
                   : "a"(cl_base), "d"(cl_d2)                               \
                   : "fp0", "fp1", "cc", "memory", "a0", "a1");             \
    return cl_result

/* A dos.library call with one argument in d1 and no result. */
#define CL_DOS_CALL1_VOID(offset, arg1_type, arg1)                           \
    register void *cl_base __asm("a6") = DOSBase;                            \
    register arg1_type cl_d1 __asm("d1") = (arg1);                           \
    __asm volatile("jsr %/a6@(-" #offset ":W)"                               \
                   : "+d"(cl_d1)                                            \
                   : "a"(cl_base)                                           \
                   : "fp0", "fp1", "cc", "memory", "d0", "a0", "a1")

static inline LONG DeleteFile(char *name) { CL_DOS_CALL1(72, LONG, char *, name); }
static inline LONG Rename(char *oldName, char *newName)
{
    CL_DOS_CALL2(78, LONG, char *, oldName, char *, newName);
}
static inline BPTR Lock(char *name, LONG type) { CL_DOS_CALL2(84, BPTR, char *, name, LONG, type); }
static inline void UnLock(BPTR lock) { CL_DOS_CALL1_VOID(90, BPTR, lock); }
static inline LONG Examine(BPTR lock, struct FileInfoBlock *fileInfoBlock)
{
    CL_DOS_CALL2(102, LONG, BPTR, lock, struct FileInfoBlock *, fileInfoBlock);
}
static inline LONG Info(BPTR lock, struct InfoData *parameterBlock)
{
    CL_DOS_CALL2(114, LONG, BPTR, lock, struct InfoData *, parameterBlock);
}
static inline BPTR CreateDir(char *name) { CL_DOS_CALL1(120, BPTR, char *, name); }
static inline BPTR CurrentDir(BPTR lock) { CL_DOS_CALL1(126, BPTR, BPTR, lock); }
static inline void DateStamp(struct DateStamp *stamp) { CL_DOS_CALL1_VOID(192, struct DateStamp *, stamp); }
static inline void Delay(LONG timeout) { CL_DOS_CALL1_VOID(198, LONG, timeout); }
static inline BPTR ParentDir(BPTR lock) { CL_DOS_CALL1(210, BPTR, BPTR, lock); }
#else
extern LONG __stdargs DeleteFile(char *name);
extern LONG __stdargs Rename(char *oldName, char *newName);
extern BPTR __stdargs Lock(char *name, LONG type);
extern void __stdargs UnLock(BPTR lock);
extern LONG __stdargs Examine(BPTR lock, struct FileInfoBlock *fileInfoBlock);
extern LONG __stdargs Info(BPTR lock, struct InfoData *parameterBlock);
extern BPTR __stdargs CreateDir(char *name);
extern BPTR __stdargs CurrentDir(BPTR lock);
extern void __stdargs DateStamp(struct DateStamp *stamp);
extern void __stdargs Delay(LONG timeout);
extern BPTR __stdargs ParentDir(BPTR lock);
#endif

/* Start a device request through the device's own BEGINIO vector, as
 * amiga.lib's BeginIO does: unlike SendIO, which zeroes io_Flags, it passes
 * the request's flags to the device. Under GCC the call jumps through the
 * vector inline (a6 the device base, a1 the request), for the same reason the
 * DOS calls above do; vbcc calls its amiga.lib stub. */
#ifndef __VBCC__
static inline void cl_begin_io(struct IORequest *request)
{
    register struct IORequest *cl_a1 __asm("a1") = request;
    register void *cl_base __asm("a6") = request->io_Device;
    __asm volatile("jsr %/a6@(-30:W)"
                   : "+a"(cl_a1)
                   : "a"(cl_base)
                   : "fp0", "fp1", "cc", "memory", "d0", "d1", "a0");
}
#else
static inline void cl_begin_io(struct IORequest *request)
{
    BeginIO(request);
}
#endif

/* A message port with amiga.lib's `CreatePort` semantics: a fresh signal,
 * public memory, and `AddPort` for a named port. It is written here so the
 * library member is not linked into every program that carries the shim. */
static struct MsgPort *cl_port_new(char *name, LONG priority)
{
    BYTE signal = AllocSignal(-1);
    struct MsgPort *port;
    if (signal == -1) {
        return NULL;
    }
    port = (struct MsgPort *)AllocMem(sizeof(struct MsgPort), MEMF_PUBLIC | MEMF_CLEAR);
    if (port == NULL) {
        FreeSignal(signal);
        return NULL;
    }
    port->mp_Node.ln_Name = name;
    port->mp_Node.ln_Pri = (BYTE)priority;
    port->mp_Node.ln_Type = NT_MSGPORT;
    port->mp_Flags = PA_SIGNAL;
    port->mp_SigBit = (UBYTE)signal;
    port->mp_SigTask = FindTask(NULL);
    if (name != NULL) {
        AddPort(port);
    } else {
        port->mp_MsgList.lh_Head = (struct Node *)&port->mp_MsgList.lh_Tail;
        port->mp_MsgList.lh_Tail = NULL;
        port->mp_MsgList.lh_TailPred = (struct Node *)&port->mp_MsgList.lh_Head;
    }
    return port;
}

/* Delete a port made by `cl_port_new`, with amiga.lib's `DeletePort`
 * semantics: unpublish a named port, poison the node and list so a stale
 * reference faults visibly, and free the signal and memory. */
static void cl_port_delete(struct MsgPort *port)
{
    if (port->mp_Node.ln_Name != NULL) {
        RemPort(port);
    }
    port->mp_Node.ln_Type = 0xff;
    port->mp_MsgList.lh_Head = (struct Node *)-1;
    FreeSignal((LONG)port->mp_SigBit);
    FreeMem(port, sizeof(struct MsgPort));
}

/* Suspends the calling task for `ticks` vertical-blank intervals, in slices
 * of at most 10 ticks: a break, or a handler's fault raised meanwhile, ends the
 * wait after the current slice. A zero-length slice is never issued, since
 * dos.library documents `Delay(0)` as unreliable before 2.0. */
static void cl_irq_check_fault(void);
static void cl_check_break(void);
void cl_delay_ticks(ULONG ticks)
{
    /* A zero delay waits for nothing but still reports a handler's fault. */
    if (ticks == 0) {
        cl_irq_check_fault();
        return;
    }
    while (ticks > 0) {
        ULONG slice = ticks > 10 ? 10 : ticks;
        Delay((LONG)slice);
        ticks -= slice;
        cl_check_break();
        cl_irq_check_fault();
    }
}

/* Returns the DOS tick counter (1/50 s on PAL) as one 32-bit value. */
ULONG cl_dos_ticks(void)
{
    struct DateStamp stamp;
    DateStamp(&stamp);
    return (ULONG)stamp.ds_Days * 24UL * 60UL * 3000UL +
           (ULONG)stamp.ds_Minute * 3000UL +
           (ULONG)stamp.ds_Tick;
}

/* --- Exit-time release of OS resources. ---------------------------------
 *
 * A runtime fault, a panic, or a break leaves through libnix `exit(20)` and
 * skips every Clorraine drop, and even a normal return leaves behind what no
 * drop covers. AmigaOS reclaims nothing a program leaves behind: a lock, a
 * port, a library open, or a block of memory stays allocated until the next
 * reboot. So every OS resource the runtime hands to the program gets one
 * record here, and one `atexit` hook releases whatever is still recorded, on
 * every kind of exit.
 *
 * A record is a node embedded in the shim's own wrapper struct, or a small
 * side record for a raw OS pointer such as a lock or a port. The hook pops the
 * newest record and only then calls its release function, so dependents go
 * before what they depend on (a console before its window, a message before
 * its port). When a release faults, the fault path's own `exit(20)` makes
 * libnix run the exit list again, which calls the hook again; the popped
 * record is already gone, so the second run finishes the remaining records and
 * releases nothing twice.
 *
 * Contract for every handle kind:
 * - acquire first, then register with `cl_res_add` (embedded node) or
 *   `cl_res_track` (side record), naming a typed `void (void *)` release
 *   function, never a cast deleter;
 * - when registration fails, undo the acquisition and return the API's
 *   existing failure;
 * - unregister where the resource is really freed or handed to another owner,
 *   never in a close that can defer;
 * - assume no release order other than reverse acquisition.
 *
 * A new handle kind always joins this registry. The hook's fixed phases
 * (interrupt servers, worker tasks, chip state, and library bases) take no new
 * kinds.
 *
 * The hook is installed on the first registration, so a program that never
 * acquires an OS resource links none of this in a release build. The fault and
 * panic paths never name the hook for the same reason. */

/* One release record. */
typedef struct cl_res {
    struct cl_res *prev;
    struct cl_res *next;
    void (*release)(void *handle);
    void *handle;
    UBYTE side;   /* 1: an AllocMem'd side record the registry frees */
    UBYTE linked; /* 0 once popped or removed, so removal is idempotent */
} cl_res;

/* The record list, oldest first. */
static cl_res *cl_res_head;
static cl_res *cl_res_tail;

static UBYTE cl_exit_hook_installed;

/* Set for the whole exit-hook run. */
static UBYTE cl_exiting;

/* External like the other shim entry points, so the hook stays visible in a
 * linked program's symbol table; section GC still drops it from a program that
 * never registers anything. */
void cl_exit_hook(void);

/* Install the exit hook once. Returns 0 when libnix cannot record it. */
static int cl_exit_hook_install(void)
{
    if (!cl_exit_hook_installed) {
        if (atexit(cl_exit_hook) != 0) {
            return 0;
        }
        cl_exit_hook_installed = 1;
    }
    return 1;
}

/* Append `node` as the newest record. */
static void cl_res_link(cl_res *node, void (*release)(void *), void *handle)
{
    node->release = release;
    node->handle = handle;
    node->next = NULL;
    node->prev = cl_res_tail;
    if (cl_res_tail != NULL) {
        cl_res_tail->next = node;
    } else {
        cl_res_head = node;
    }
    cl_res_tail = node;
    node->linked = 1;
}

/* Unlink a linked record. */
static void cl_res_unlink(cl_res *node)
{
    if (node->prev != NULL) {
        node->prev->next = node->next;
    } else {
        cl_res_head = node->next;
    }
    if (node->next != NULL) {
        node->next->prev = node->prev;
    } else {
        cl_res_tail = node->prev;
    }
    node->prev = NULL;
    node->next = NULL;
    node->linked = 0;
}

/* Record a handle through a node embedded in its wrapper. The node must be
 * zeroed (the wrappers are allocated cleared) or previously removed. Returns 0
 * when the exit hook cannot be installed; nothing is linked then. */
int cl_res_add(cl_res *node, void (*release)(void *), void *handle)
{
    if (!cl_exit_hook_install()) {
        return 0;
    }
    node->side = 0;
    cl_res_link(node, release, handle);
    return 1;
}

/* Remove an embedded record; a no-op for a node that is not linked. */
void cl_res_remove(cl_res *node)
{
    if (node->linked) {
        cl_res_unlink(node);
    }
}

/* Record a raw OS pointer through a side record. Returns 0 when the record
 * cannot be allocated or the hook cannot be installed; nothing is linked. */
int cl_res_track(void (*release)(void *), void *handle)
{
    cl_res *node;

    if (!cl_exit_hook_install()) {
        return 0;
    }
    node = (cl_res *)AllocMem((ULONG)sizeof *node, MEMF_PUBLIC | MEMF_CLEAR);
    if (node == NULL) {
        return 0;
    }
    node->side = 1;
    cl_res_link(node, release, handle);
    return 1;
}

/* Remove and free the newest side record for `handle` with this release
 * function. The release function names the kind, so two kinds whose handles
 * share a pointer value never match each other. Returns 1 when a record was
 * found. */
int cl_res_untrack(void (*release)(void *), void *handle)
{
    cl_res *node;

    for (node = cl_res_tail; node != NULL; node = node->prev) {
        if (node->side && node->release == release && node->handle == handle) {
            cl_res_unlink(node);
            FreeMem(node, (ULONG)sizeof *node);
            return 1;
        }
    }
    return 0;
}

/* The kinds of fault a worker task or an interrupt handler records. */
#define CL_FAULT_NONE 0
#define CL_FAULT_TRAP 1
#define CL_FAULT_PANIC 2

/* --- Faults inside an interrupt handler. ---------------------------------
 *
 * A handler registered with `addHandler` or `addPortHandler` runs in
 * interrupt context, where printing or calling `exit` crashes the machine.
 * Each server's dispatch records an escape before it calls the handler. A
 * runtime fault or panic raised while a handler runs records the first such
 * fault, marks that handler faulted so its server stops calling it, signals
 * the main task, and jumps back to the dispatch, which returns to Exec. Only
 * `Signal`, which Exec allows from an interrupt, is called there.
 *
 * The main task reports the fault exactly as its own: the `error CODE:
 * message` or `panic: message` line and exit code 20, through the usual exit
 * path. It does so at its next breakable wait, `delayTicks`, or
 * `waitVBlank`, whose waits include the signal; a program that never reaches
 * one gets the line from the exit hook instead, with its own exit code. */

/* The escape of the innermost running handler, or NULL outside every
 * handler. A level-3 VBlank can interrupt a level-2 ports handler, so each
 * dispatch saves the outer escape and restores it. */
static jmp_buf *cl_irq_escape;

/* The first fault a handler raised: its kind (CL_FAULT_*), its code and
 * static message for a trap, or a copy of a panic message, which may live in
 * the handler's own frame. */
static volatile UBYTE cl_irq_fault_kind;
static const char *cl_irq_fault_code;
static const char *cl_irq_fault_message;
static unsigned char cl_irq_panic_text[120];
static unsigned long cl_irq_panic_len;
static UBYTE cl_irq_fault_reported;

/* The main task and the signal a handler's fault wakes it with; the signal
 * is allocated by the main task when it registers its first handler. */
static struct Task *cl_irq_main_task;
static BYTE cl_irq_signal = -1;

static void cl_write_fault_line(const char *code, const char *message);

/* Set when the program registers a handler, so a program without one never
 * links the escape path from its fault and panic calls. */
static void (*cl_irq_fault_fn)(UBYTE kind, const char *code,
                               const unsigned char *message, unsigned long len);

/* Record a fault raised inside a handler and leave the handler. Called only
 * while `cl_irq_escape` is set, so it never returns. */
static void cl_irq_fault(UBYTE kind, const char *code, const unsigned char *message,
                         unsigned long len)
{
    if (cl_irq_fault_kind == CL_FAULT_NONE) {
        cl_irq_fault_code = code;
        if (kind == CL_FAULT_TRAP) {
            cl_irq_fault_message = (const char *)message;
        } else {
            unsigned long index;
            if (len > sizeof cl_irq_panic_text) {
                len = sizeof cl_irq_panic_text;
            }
            for (index = 0; index < len; index++) {
                cl_irq_panic_text[index] = message[index];
            }
            cl_irq_panic_len = len;
        }
        cl_irq_fault_kind = kind;
        if (cl_irq_main_task != NULL && cl_irq_signal >= 0) {
            Signal(cl_irq_main_task, 1UL << cl_irq_signal);
        }
    }
    longjmp(*cl_irq_escape, 1);
}

/* Print a handler's fault in the main task, once. */
static int cl_irq_print_fault(void)
{
    if (cl_irq_fault_kind == CL_FAULT_NONE || cl_irq_fault_reported) {
        return 0;
    }
    cl_irq_fault_reported = 1;
    fflush(stdout);
    if (cl_irq_fault_kind == CL_FAULT_TRAP) {
        cl_write_fault_line(cl_irq_fault_code, cl_irq_fault_message);
    } else {
        fwrite("panic: ", 1, 7, stdout);
        if (cl_irq_panic_len > 0) {
            fwrite(cl_irq_panic_text, 1, (size_t)cl_irq_panic_len, stdout);
        }
        fwrite("\n", 1, 1, stdout);
    }
    fflush(stdout);
    return 1;
}

/* Leave the main task with a handler's fault, if one is pending. A pending
 * Ctrl-C is cleared first: libnix's output calls check for a break and would
 * end the program as `***Break` before the fault line is written. */
static void cl_irq_check_fault(void)
{
    if (cl_irq_fault_kind != CL_FAULT_NONE && !cl_irq_fault_reported && !cl_exiting) {
        SetSignal(0, SIGBREAKF_CTRL_C);
        (void)cl_irq_print_fault();
        exit(20);
    }
}

/* The signal bit a handler's fault wakes the main task with, or 0. */
static ULONG cl_irq_mask(void)
{
    return cl_irq_signal >= 0 ? 1UL << cl_irq_signal : 0;
}

/* --- Ctrl-C in the blocking waits. ----------------------------------------
 *
 * A Ctrl-C while the program blocks in one of the shim's breakable waits ends
 * it the way libnix ends a program that sees a break during stdio: the
 * `***Break` line and exit code 20. The exit hook then releases the OS
 * resources as for a fault. While the hook runs, no wait includes the break,
 * so its releases always finish. */

/* Leave after a Ctrl-C, or with a handler's fault when one woke the wait.
 * The break is cleared first so libnix's own stdio check does not report it
 * a second time. */
static void cl_break_exit(void)
{
    cl_irq_check_fault();
    SetSignal(0, SIGBREAKF_CTRL_C);
    fflush(stdout);
    fwrite("***Break\n", 1, 9, stdout);
    fflush(stdout);
    exit(20);
}

/* The bits a breakable wait adds to its mask: Ctrl-C and a handler's fault;
 * none during the exit. */
static ULONG cl_break_mask(void)
{
    return cl_exiting ? 0 : SIGBREAKF_CTRL_C | cl_irq_mask();
}

/* Leave now if a break is already pending. */
static void cl_check_break(void)
{
    if ((SetSignal(0, 0) & cl_break_mask()) != 0) {
        cl_break_exit();
    }
}

/* Wait for any signal in `mask` or a break; a break leaves, and wins over
 * signals that arrived with it. Returns the signals received. */
static ULONG cl_wait_or_break(ULONG mask)
{
    ULONG received = Wait(mask | cl_break_mask());

    if ((received & cl_break_mask()) != 0) {
        cl_break_exit();
    }
    return received;
}

/* WaitPort with a break: returns once a message is queued on `port`. A break
 * is checked before the port, so a queued message never hides it. */
static void cl_wait_port_or_break(struct MsgPort *port)
{
    cl_check_break();
    while (IsListEmpty(&port->mp_MsgList)) {
        (void)cl_wait_or_break(1UL << port->mp_SigBit);
    }
}

/* Wait for a sent request to come back, or a break. On a break the request
 * is aborted and reaped first, so no device writes into memory the exit is
 * about to release. */
static void cl_wait_io_or_break(struct IORequest *request, int *pending)
{
    ULONG port_bit = 1UL << request->io_Message.mn_ReplyPort->mp_SigBit;
    ULONG received = SetSignal(0, 0);

    /* A break already pending wins even over a request that has finished. */
    for (;;) {
        if ((received & cl_break_mask()) != 0) {
            (void)AbortIO(request);
            (void)WaitIO(request);
            *pending = 0;
            cl_break_exit();
        }
        if (CheckIO(request) != NULL) {
            return;
        }
        received = Wait(port_bit | cl_break_mask());
    }
}

/* The base globals the shim itself opened, oldest first. A base that is
 * already non-null belongs to whoever opened it (libnix opens many bases at
 * startup and closes them itself), so only a null-to-open transition here is
 * recorded. Sized for every distinct base global the shim files open. */
#define CL_LIB_TABLE_MAX 20
static void *cl_lib_slots[CL_LIB_TABLE_MAX];
static ULONG cl_lib_count;

/* Open the library for the base global at `slot` (`&Base`) unless it is
 * already open, and record a base opened here so the exit hook closes it.
 * The slot is read and written through memcpy because every base global has
 * its own struct pointer type. Returns the base, or NULL when the library
 * cannot be opened or recorded. */
void *cl_lib_open(void *slot, const char *name, ULONG version)
{
    void *base;

    memcpy(&base, slot, sizeof base);
    if (base != NULL) {
        return base;
    }
    if (cl_lib_count >= CL_LIB_TABLE_MAX || !cl_exit_hook_install()) {
        return NULL;
    }
    base = (void *)OpenLibrary((STRPTR)name, version);
    if (base == NULL) {
        return NULL;
    }
    cl_lib_slots[cl_lib_count++] = slot;
    memcpy(slot, &base, sizeof base);
    return base;
}

/* --- Amiga DOS: file positioning, locks, paths, and volumes. ------------ */

/* A BCPL pointer stores an address divided by four. `InfoData.id_VolumeNode`
 * and `DeviceNode.dn_Name` are BCPL pointers, so they need this conversion
 * before they can be dereferenced as C pointers. */
#define CL_BADDR(value) ((APTR)((ULONG)(value) << 2))

/* The longest volume name a BSTR can carry. */
#define CL_DOS_NAME_CAP 256

/* One captured FileInfoBlock. The lock that filled it is not retained. */
typedef struct cl_dos_pathinfo {
    struct FileInfoBlock fib;
    ULONG name_len;
    cl_res res;
} cl_dos_pathinfo;

/* One captured InfoData plus the copied volume name and byte totals. */
typedef struct cl_dos_volumeinfo {
    struct InfoData info;
    UBYTE name[CL_DOS_NAME_CAP];
    ULONG name_len;
    LONG free_bytes;
    LONG used_bytes;
    cl_res res;
} cl_dos_volumeinfo;

/* Bounded text length for a NUL-terminated DOS field. */
static ULONG cl_dos_text_length(const char *text, ULONG maximum)
{
    ULONG length = 0;

    while (length < maximum && text[length] != '\0') {
        length++;
    }
    return length;
}

/* Copy at most `capacity` name bytes, never a NUL. */
static LONG cl_dos_copy_name(APTR buffer, ULONG capacity, const UBYTE *name,
                             ULONG length)
{
    if (buffer == NULL || capacity == 0 || name == NULL) {
        return 0;
    }
    if (length > capacity) {
        length = capacity;
    }
    memcpy(buffer, name, (size_t)length);
    return (LONG)length;
}

/* Convert a block count to bytes without wrapping the signed result. */
static LONG cl_dos_bytes(LONG blocks, LONG bytes_per_block)
{
    if (blocks <= 0 || bytes_per_block <= 0) {
        return 0;
    }
    if (blocks > LONG_MAX / bytes_per_block) {
        return LONG_MAX;
    }
    return blocks * bytes_per_block;
}

/* Move the libc stream behind `file`; the File contract is a FILE pointer.
 *
 * A failed seek leaves the stream as it was. The stream is settled first with
 * a seek to its own position: a write stream's pending bytes go out there, and
 * a write that fails keeps its error, so a lost write is never cleared. On a
 * read stream that seek keeps the position; `fflush` would not do, since C
 * leaves it undefined on an input stream, and vbcc's drops the read buffer.
 * A seek that fails clears the error it set and returns to the position read
 * before it; a failing restore keeps the error. An error the stream already
 * had stays: a read error keeps reporting -1. */
BOOL cl_dos_seek(BPTR file, LONG offset, LONG whence)
{
    FILE *stream = (FILE *)(intptr_t)file;
    int origin;
    int had_error;
    long position;

    if (stream == NULL) {
        return FALSE;
    }
    if (whence == 0) {
        origin = SEEK_SET;
    } else if (whence == 1) {
        origin = SEEK_CUR;
    } else if (whence == 2) {
        origin = SEEK_END;
    } else {
        return FALSE;
    }
    had_error = ferror(stream) != 0;
    if (fseek(stream, 0L, SEEK_CUR) != 0 && !had_error && ferror(stream)) {
        return FALSE;
    }
    position = ftell(stream);
    if (position < 0) {
        if (!had_error) {
            clearerr(stream);
        }
        return FALSE;
    }
    if (fseek(stream, (long)offset, origin) == 0) {
        return TRUE;
    }
    if (!had_error) {
        clearerr(stream);
        (void)fseek(stream, position, SEEK_SET);
    }
    return FALSE;
}

/* The current libc stream position, or -1. A failing position read clears
 * only the error it set itself. */
LONG cl_dos_tell(BPTR file)
{
    FILE *stream = (FILE *)(intptr_t)file;
    int had_error;
    long position;

    if (stream == NULL) {
        return -1;
    }
    had_error = ferror(stream) != 0;
    position = ftell(stream);
    if (position < 0) {
        if (!had_error) {
            clearerr(stream);
        }
        return -1;
    }
    return (LONG)position;
}

/* The stream length, restoring the original position, or -1. The stream is
 * settled as the seek settles it, and the failure rules are the seek's: a
 * write error stays, an error the call set is cleared, and a failing restore
 * keeps its error. */
LONG cl_dos_file_length(BPTR file)
{
    FILE *stream = (FILE *)(intptr_t)file;
    int had_error;
    long position;
    long end;

    if (stream == NULL) {
        return -1;
    }
    had_error = ferror(stream) != 0;
    if (fseek(stream, 0L, SEEK_CUR) != 0 && !had_error && ferror(stream)) {
        return -1;
    }
    position = ftell(stream);
    if (position < 0) {
        if (!had_error) {
            clearerr(stream);
        }
        return -1;
    }
    end = -1;
    if (fseek(stream, 0L, SEEK_END) == 0) {
        end = ftell(stream);
    }
    if (end < 0 && !had_error) {
        clearerr(stream);
    }
    if (fseek(stream, position, SEEK_SET) != 0) {
        return -1;
    }
    return end < 0 ? -1 : (LONG)end;
}

/* The exit release of a lock the program holds. */
static void cl_release_lock(void *handle)
{
    UnLock((BPTR)handle);
}

/* A shared DOS lock, or zero. */
BPTR cl_dos_lock(char *path)
{
    BPTR lock;

    if (path == NULL) {
        return 0;
    }
    lock = Lock(path, SHARED_LOCK);
    if (lock != 0 && !cl_res_track(cl_release_lock, (void *)lock)) {
        UnLock(lock);
        return 0;
    }
    return lock;
}

/* Release a lock; null-safe. */
void cl_dos_unlock(BPTR lock)
{
    if (lock != 0) {
        cl_res_untrack(cl_release_lock, (void *)lock);
        UnLock(lock);
    }
}

void cl_dos_pathinfo_free(void *handle);
void cl_dos_volumeinfo_free(void *handle);

/* Capture one path's FileInfoBlock, releasing the lock before returning. */
void *cl_dos_pathinfo_new(char *path)
{
    BPTR lock;
    cl_dos_pathinfo *info;

    if (path == NULL) {
        return NULL;
    }
    lock = Lock(path, SHARED_LOCK);
    if (lock == 0) {
        return NULL;
    }
    info = (cl_dos_pathinfo *)AllocMem(
        (ULONG)sizeof *info, MEMF_ANY | MEMF_CLEAR);
    if (info == NULL) {
        UnLock(lock);
        return NULL;
    }
    if (!Examine(lock, &info->fib)) {
        FreeMem(info, (ULONG)sizeof *info);
        UnLock(lock);
        return NULL;
    }
    UnLock(lock);
    info->name_len = cl_dos_text_length(
        (const char *)info->fib.fib_FileName,
        (ULONG)sizeof info->fib.fib_FileName);
    if (!cl_res_add(&info->res, cl_dos_pathinfo_free, info)) {
        FreeMem(info, (ULONG)sizeof *info);
        return NULL;
    }
    return info;
}

/* Release one path-info handle; null-safe. */
void cl_dos_pathinfo_free(void *handle)
{
    cl_dos_pathinfo *info = (cl_dos_pathinfo *)handle;

    if (info != NULL) {
        cl_res_remove(&info->res);
        FreeMem(info, (ULONG)sizeof *info);
    }
}

/* True when the captured entry is a directory. */
BOOL cl_dos_pathinfo_is_dir(void *handle)
{
    const cl_dos_pathinfo *info = (const cl_dos_pathinfo *)handle;

    if (info == NULL) {
        return FALSE;
    }
    return info->fib.fib_DirEntryType > 0 ? TRUE : FALSE;
}

/* The captured entry size in bytes. */
LONG cl_dos_pathinfo_size(void *handle)
{
    const cl_dos_pathinfo *info = (const cl_dos_pathinfo *)handle;

    if (info == NULL) {
        return 0;
    }
    return info->fib.fib_Size;
}

/* Copy the captured entry name, bounded by the caller's buffer. */
LONG cl_dos_pathinfo_name(void *handle, APTR buffer, ULONG capacity)
{
    const cl_dos_pathinfo *info = (const cl_dos_pathinfo *)handle;

    if (info == NULL) {
        return 0;
    }
    return cl_dos_copy_name(buffer, capacity,
                            (const UBYTE *)info->fib.fib_FileName,
                            info->name_len);
}

/* Capture volume information and the volume name. The lock stays held until
 * both the InfoData and the Examine fallback have finished. */
void *cl_dos_volumeinfo_new(char *path)
{
    BPTR lock;
    cl_dos_volumeinfo *info;
    struct FileInfoBlock *fib;

    if (path == NULL) {
        return NULL;
    }
    lock = Lock(path, SHARED_LOCK);
    if (lock == 0) {
        return NULL;
    }
    info = (cl_dos_volumeinfo *)AllocMem(
        (ULONG)sizeof *info, MEMF_ANY | MEMF_CLEAR);
    if (info == NULL) {
        UnLock(lock);
        return NULL;
    }
    if (!Info(lock, &info->info)) {
        FreeMem(info, (ULONG)sizeof *info);
        UnLock(lock);
        return NULL;
    }
    if (info->info.id_VolumeNode != 0) {
        struct DeviceNode *node = (struct DeviceNode *)CL_BADDR(
            info->info.id_VolumeNode);
        if (node != NULL && node->dn_Name != 0) {
            const UBYTE *name = (const UBYTE *)CL_BADDR(node->dn_Name);
            if (name != NULL) {
                ULONG length = name[0];
                if (length > CL_DOS_NAME_CAP) {
                    length = CL_DOS_NAME_CAP;
                }
                memcpy(info->name, name + 1, (size_t)length);
                info->name_len = length;
            }
        }
    }
    /* The fallback name needs a FileInfoBlock, which DOS requires to be
     * longword-aligned, so it is allocated. Without one the name stays
     * empty, as after a failed Examine. */
    if (info->name_len == 0) {
        fib = (struct FileInfoBlock *)AllocMem(
            (ULONG)sizeof *fib, MEMF_PUBLIC | MEMF_CLEAR);
        if (fib != NULL) {
            if (Examine(lock, fib)) {
                ULONG length = cl_dos_text_length(
                    (const char *)fib->fib_FileName,
                    (ULONG)sizeof fib->fib_FileName);
                memcpy(info->name, fib->fib_FileName, (size_t)length);
                info->name_len = length;
            }
            FreeMem(fib, (ULONG)sizeof *fib);
        }
    }
    info->free_bytes = cl_dos_bytes(
        info->info.id_NumBlocks - info->info.id_NumBlocksUsed,
        info->info.id_BytesPerBlock);
    info->used_bytes = cl_dos_bytes(info->info.id_NumBlocksUsed,
                                    info->info.id_BytesPerBlock);
    UnLock(lock);
    if (!cl_res_add(&info->res, cl_dos_volumeinfo_free, info)) {
        FreeMem(info, (ULONG)sizeof *info);
        return NULL;
    }
    return info;
}

/* Release one volume-info handle; null-safe. */
void cl_dos_volumeinfo_free(void *handle)
{
    cl_dos_volumeinfo *info = (cl_dos_volumeinfo *)handle;

    if (info != NULL) {
        cl_res_remove(&info->res);
        FreeMem(info, (ULONG)sizeof *info);
    }
}

/* Copy the captured volume name, bounded by the caller's buffer. */
LONG cl_dos_volume_name(void *handle, APTR buffer, ULONG capacity)
{
    const cl_dos_volumeinfo *info = (const cl_dos_volumeinfo *)handle;

    if (info == NULL) {
        return 0;
    }
    return cl_dos_copy_name(buffer, capacity, info->name, info->name_len);
}

/* The captured free byte count. */
LONG cl_dos_volume_free(void *handle)
{
    const cl_dos_volumeinfo *info = (const cl_dos_volumeinfo *)handle;

    if (info == NULL) {
        return 0;
    }
    return info->free_bytes;
}

/* The captured used byte count. */
LONG cl_dos_volume_used(void *handle)
{
    const cl_dos_volumeinfo *info = (const cl_dos_volumeinfo *)handle;

    if (info == NULL) {
        return 0;
    }
    return info->used_bytes;
}

/* Create one directory and release the lock CreateDir returns. */
BOOL cl_dos_make_dir(char *path)
{
    BPTR lock;

    if (path == NULL) {
        return FALSE;
    }
    lock = CreateDir(path);
    if (lock == 0) {
        return FALSE;
    }
    UnLock(lock);
    return TRUE;
}

/* Delete one file or empty directory. */
BOOL cl_dos_delete_file(char *path)
{
    if (path == NULL) {
        return FALSE;
    }
    return DeleteFile(path) ? TRUE : FALSE;
}

/* Rename one path. */
BOOL cl_dos_rename(char *old_path, char *new_path)
{
    if (old_path == NULL || new_path == NULL) {
        return FALSE;
    }
    return Rename(old_path, new_path) ? TRUE : FALSE;
}

/* The directory the program started in. Its lock belongs to whoever started
 * the program (the Shell, or Workbench), so the runtime never unlocks it; it
 * may be 0, the boot volume's root. */
static BPTR cl_dos_start_dir;

/* Set once the first change has recorded the restore. */
static int cl_dos_dir_changed;

/* Put the program back in its starting directory and unlock the directory
 * lock the runtime made. Runs from the exit registry on every exit. */
static void cl_dos_restore_dir(void *unused)
{
#ifndef __VBCC__
    (void)unused;
#endif
    if (cl_dos_dir_changed) {
        UnLock(CurrentDir(cl_dos_start_dir));
        cl_dos_dir_changed = 0;
    }
}

/* Change the process current directory. The runtime holds at most one
 * directory lock of its own: the first change keeps the starting directory and
 * records its restore for the exit, and a later change unlocks the runtime's
 * previous lock. When the restore cannot be recorded, the change is undone and
 * false is returned. */
BOOL cl_dos_set_current_dir(char *path)
{
    BPTR lock;
    BPTR old_lock;

    if (path == NULL) {
        return FALSE;
    }
    lock = Lock(path, SHARED_LOCK);
    if (lock == 0) {
        return FALSE;
    }
    old_lock = CurrentDir(lock);
    if (cl_dos_dir_changed) {
        UnLock(old_lock);
        return TRUE;
    }
    if (!cl_res_track(cl_dos_restore_dir, &cl_dos_start_dir)) {
        (void)CurrentDir(old_lock);
        UnLock(lock);
        return FALSE;
    }
    cl_dos_start_dir = old_lock;
    cl_dos_dir_changed = 1;
    return TRUE;
}

/* Copy the current directory name through a temporary lock. The
 * FileInfoBlock is allocated because DOS requires it longword-aligned; when it
 * cannot be allocated nothing is copied. */
LONG cl_dos_current_dir_name(APTR buffer, ULONG capacity)
{
    BPTR lock;
    struct FileInfoBlock *fib;
    LONG copied = 0;

    if (buffer == NULL || capacity == 0) {
        return 0;
    }
    fib = (struct FileInfoBlock *)AllocMem(
        (ULONG)sizeof *fib, MEMF_PUBLIC | MEMF_CLEAR);
    if (fib == NULL) {
        return 0;
    }
    lock = Lock("", SHARED_LOCK);
    if (lock != 0) {
        if (Examine(lock, fib)) {
            ULONG length = cl_dos_text_length(
                (const char *)fib->fib_FileName,
                (ULONG)sizeof fib->fib_FileName);
            copied = cl_dos_copy_name(buffer, capacity,
                                      (const UBYTE *)fib->fib_FileName, length);
        }
        UnLock(lock);
    }
    FreeMem(fib, (ULONG)sizeof *fib);
    return copied;
}

/* Copy the parent directory name through a current-directory lock. The
 * FileInfoBlock is allocated, as in cl_dos_current_dir_name; when it cannot
 * be allocated nothing is copied. */
LONG cl_dos_parent_dir_name(APTR buffer, ULONG capacity)
{
    BPTR current_lock;
    BPTR parent_lock;
    struct FileInfoBlock *fib;
    LONG copied = 0;

    if (buffer == NULL || capacity == 0) {
        return 0;
    }
    fib = (struct FileInfoBlock *)AllocMem(
        (ULONG)sizeof *fib, MEMF_PUBLIC | MEMF_CLEAR);
    if (fib == NULL) {
        return 0;
    }
    current_lock = Lock("", SHARED_LOCK);
    if (current_lock != 0) {
        parent_lock = ParentDir(current_lock);
        if (parent_lock != 0 && Examine(parent_lock, fib)) {
            ULONG length = cl_dos_text_length(
                (const char *)fib->fib_FileName,
                (ULONG)sizeof fib->fib_FileName);
            copied = cl_dos_copy_name(buffer, capacity,
                                      (const UBYTE *)fib->fib_FileName, length);
        }
        if (parent_lock != 0) {
            UnLock(parent_lock);
        }
        UnLock(current_lock);
    }
    FreeMem(fib, (ULONG)sizeof *fib);
    return copied;
}

/* Zero one object through its address. A macro so a call site writes the
 * single argument `cl_zero(&value)`; `sizeof` supplies the byte count. */
#define cl_zero(pointer) memset((void *)(pointer), 0, sizeof(*(pointer)))

/* IEEE-754 NaN test on the raw bit pattern.
 *
 * The platform soft-float comparisons are not IEEE for NaN, so the exponent
 * and mantissa are inspected directly. A `double` parameter accepts a `float`
 * argument through the usual promotion. */
static inline int cl_isnan(double value)
{
    uint64_t bits = 0;
    memcpy(&bits, &value, sizeof bits);
    if ((bits & UINT64_C(0x7ff0000000000000)) != UINT64_C(0x7ff0000000000000)) {
        return 0;
    }
    return (bits & UINT64_C(0x000fffffffffffff)) != 0;
}

/* Set once the program creates a worker task. A worker is a plain Exec task
 * that must not print or exit, so a fault on one is recorded for its parent
 * instead; programs without workers keep this null and never link that path. */
static void (*cl_worker_fault_fn)(UBYTE kind, const char *code,
                                  const unsigned char *message,
                                  unsigned long len);

/* Write the fault line `error CODE: message` to stdout. Plain `fputs` keeps
 * libnix's formatted-output engine, with its floating-point conversions, out
 * of every program that only needs this line. */
static void cl_write_fault_line(const char *code, const char *message)
{
    fputs("error ", stdout);
    fputs(code, stdout);
    fputs(": ", stdout);
    fputs(message, stdout);
    fputc('\n', stdout);
}

/* Leave the process after a runtime fault. The Amiga fault contract writes the
 * first line `error CODE: message` to stdout and then exits, so the run-fault
 * leg reads it from the program's standard output. */
static inline void cl_trap(const char *code, const char *message)
{
    if (cl_irq_escape != NULL) {
        cl_irq_fault_fn(CL_FAULT_TRAP, code, (const unsigned char *)message, 0);
    }
    if (cl_worker_fault_fn != NULL) {
        cl_worker_fault_fn(CL_FAULT_TRAP, code, (const unsigned char *)message, 0);
    }
    cl_write_fault_line(code, message);
    fflush(stdout);
    exit(20);
}

/* Abort on a failed source assertion.
 *
 * The assertion condition is evaluated at its call site; this helper only
 * reports the fixed runtime fault, matching the other trap helpers. */
static inline void cl_assert_fail(void)
{
    cl_trap("E11213", "assertion failed");
}

/* Hardware volatile accesses. The macros expand after the generated typedefs
 * define the u8/u16/u32 scalar names, and keep each access a single
 * volatile-qualified read or write. */
#define cl_volatile_read8(address) (*(volatile u8 *)(address))
#define cl_volatile_read16(address) (*(volatile u16 *)(address))
#define cl_volatile_read32(address) (*(volatile u32 *)(address))
#define cl_volatile_write8(address, value) (*(volatile u8 *)(address) = (u8)(value))
#define cl_volatile_write16(address, value) (*(volatile u16 *)(address) = (u16)(value))
#define cl_volatile_write32(address, value) (*(volatile u32 *)(address) = (u32)(value))

/* The byte length of a NUL-terminated C string. The pointer forms of a panic
 * message keep printing their text through the length-based runtime. */
static inline unsigned long cl_cstring_len(const char *text)
{
    /* A null cstring is the empty state; strlen has no null contract. */
    return text == 0 ? 0 : (unsigned long)strlen(text);
}

/* Leave the process after a user-level panic. The message is passed as pointer
 * and length, so a view or handle needs no NUL terminator; the bytes are
 * written exactly as they are. */
static inline void cl_panic(const unsigned char *message, unsigned long len)
{
    if (cl_irq_escape != NULL) {
        cl_irq_fault_fn(CL_FAULT_PANIC, NULL, message, len);
    }
    if (cl_worker_fault_fn != NULL) {
        cl_worker_fault_fn(CL_FAULT_PANIC, NULL, message, len);
    }
    fwrite("panic: ", 1, 7, stdout);
    /* A zero-length message is the empty view or the zero-state String; its
     * pointer is NULL, which is not a valid fwrite buffer even for zero
     * bytes. */
    if (len > 0) {
        fwrite(message, 1, (size_t)len, stdout);
    }
    fwrite("\n", 1, 1, stdout);
    fflush(stdout);
    exit(20);
}

/* The C-side VBlank dispatcher surface.
 *
 * The standard-library interrupt dispatcher registers a capture-less Clorraine
 * function here. A handler is a plain function pointer, and the server
 * trampoline calls it and returns, so the handler stays allocation-free,
 * drop-free, and panic-free as the interrupt contract requires.
 *
 * There is one server slot per kind, so registering a handler replaces the
 * current one of that kind. Each registration gets a fresh non-zero token from
 * one shared counter, so a token from a replaced registration can never remove
 * the handler installed after it. `cl_remove_handler` clears the live token,
 * which makes a second removal a no-op. */
typedef void (*cl_handler_fn)(void);

static cl_handler_fn cl_vblank_handler;
static struct Interrupt cl_vblank_server;
static ULONG cl_vblank_token;
static UBYTE cl_vblank_faulted;

static cl_handler_fn cl_ports_handler;
static struct Interrupt cl_ports_server;
static ULONG cl_ports_token;
static UBYTE cl_ports_faulted;

static ULONG cl_next_token = 1;

/* Exec calls an interrupt server with A1 = is_Data, and a server that returns
 * with the Z flag clear claims the interrupt, which ends the pass down the
 * chain. A C function returns with whatever flags its last instruction left,
 * so each server's is_Code is these three words and its is_Data is the C
 * dispatch function below: jsr (a1); moveq #0,d0; rts. The stub calls the
 * dispatch function, then sets Z, so the servers after a Clorraine server
 * always run. The dispatch function is an ordinary C call and saves the
 * registers Exec expects a server to keep. */
static const UWORD cl_server_stub[3] = { 0x4E91, 0x7000, 0x4E75 };

/* Call `handler` with an escape for a fault it raises. A faulted handler is
 * not called again; the escape it leaves through marks it. Only `escape` is
 * written after `setjmp`, and through a pointer, so nothing the jump returns
 * to is indeterminate. */
static void cl_irq_dispatch(cl_handler_fn handler, UBYTE *faulted)
{
    jmp_buf escape;
    jmp_buf *outer = cl_irq_escape;

    if (handler == NULL || *faulted) {
        return;
    }
    cl_irq_escape = &escape;
    if (setjmp(escape) == 0) {
        handler();
    } else {
        *faulted = 1;
    }
    cl_irq_escape = outer;
}

/* The VBlank server's dispatch function, called through the stub. */
static void cl_vblank_code(void)
{
    cl_irq_dispatch(cl_vblank_handler, &cl_vblank_faulted);
}

/* The ports server's dispatch function, called through the stub. A handler
 * cannot report whether its hardware raised the interrupt, so the server
 * never claims one: the handler runs on every level-2 interrupt that no
 * higher-priority server claims, and the servers after it still run. */
static void cl_ports_code(void)
{
    cl_irq_dispatch(cl_ports_handler, &cl_ports_faulted);
}

/* Prepare the main task to hear about a handler's fault: remember it and
 * take one signal for the wake-up. Without a free signal the fault is still
 * reported, at the next wait that returns or at exit. */
static void cl_irq_prepare(void)
{
    cl_irq_fault_fn = cl_irq_fault;
    cl_irq_main_task = FindTask(NULL);
    if (cl_irq_signal < 0) {
        cl_irq_signal = AllocSignal(-1);
    }
}

/* Take the next non-zero token so a wrapped counter never names a
 * registration with the token's "no handler" sentinel. */
static ULONG cl_take_token(void)
{
    ULONG token = cl_next_token;

    cl_next_token++;
    if (cl_next_token == 0) {
        cl_next_token = 1;
    }
    return token;
}

/* Installs `handler` as the VBlank server, replacing any current one.
 *
 * A null handler is rejected so an accidental unregister cannot leave a
 * dangling callback. The server primitives return no status on this NDK, so
 * no result is checked. */
ULONG cl_add_handler(cl_handler_fn handler)
{
    if (handler == NULL || !cl_exit_hook_install()) {
        return 0;
    }
    if (cl_vblank_handler != NULL) {
        RemIntServer(INTB_VERTB, &cl_vblank_server);
    }
    cl_irq_prepare();
    cl_vblank_faulted = 0;
    cl_vblank_handler = handler;
    cl_vblank_token = cl_take_token();
    cl_vblank_server.is_Node.ln_Type = NT_INTERRUPT;
    cl_vblank_server.is_Node.ln_Pri = 0;
    cl_vblank_server.is_Node.ln_Name = (char *)"clorraine.vblank";
    cl_vblank_server.is_Data = (APTR)(ULONG)cl_vblank_code;
    cl_vblank_server.is_Code = (VOID (*)())(ULONG)cl_server_stub;
    AddIntServer(INTB_VERTB, &cl_vblank_server);
    return cl_vblank_token;
}

/* Installs `handler` as the ports interrupt server, replacing any current one.
 * The VBlank slot is independent. */
ULONG cl_add_port_handler(cl_handler_fn handler)
{
    if (handler == NULL || !cl_exit_hook_install()) {
        return 0;
    }
    if (cl_ports_handler != NULL) {
        RemIntServer(INTB_PORTS, &cl_ports_server);
    }
    cl_irq_prepare();
    cl_ports_faulted = 0;
    cl_ports_handler = handler;
    cl_ports_token = cl_take_token();
    cl_ports_server.is_Node.ln_Type = NT_INTERRUPT;
    cl_ports_server.is_Node.ln_Pri = 0;
    cl_ports_server.is_Node.ln_Name = (char *)"clorraine.ports";
    cl_ports_server.is_Data = (APTR)(ULONG)cl_ports_code;
    cl_ports_server.is_Code = (VOID (*)())(ULONG)cl_server_stub;
    AddIntServer(INTB_PORTS, &cl_ports_server);
    return cl_ports_token;
}

/* Removes the server whose slot owns `id`. Idempotent: a second removal, a
 * zero token, or a stale token does nothing. The shared counter makes the two
 * live tokens distinct, so at most one slot matches. */
void cl_remove_handler(ULONG id)
{
    if (id == 0) {
        return;
    }
    if (id == cl_vblank_token && cl_vblank_handler != NULL) {
        RemIntServer(INTB_VERTB, &cl_vblank_server);
        cl_vblank_handler = NULL;
        cl_vblank_token = 0;
        return;
    }
    if (id == cl_ports_token && cl_ports_handler != NULL) {
        RemIntServer(INTB_PORTS, &cl_ports_server);
        cl_ports_handler = NULL;
        cl_ports_token = 0;
    }
}

/* Heap allocation with the allocator contract: a failure traps. The size is a
 * `size_t`, so a caller that computes a block size in `size_t` never has it
 * truncated back to the 32-bit `ULONG` an AmigaOS word would hold. */
void *cl_alloc(size_t size)
{
    void *block = malloc(size == 0 ? 1 : size);
    if (block == NULL) {
        cl_trap("E1", "out of memory");
    }
    return block;
}

/* Release a block from `cl_alloc`. Null-safe. */
void cl_free(void *block)
{
    free(block);
}

/* Allocate one zeroed box block. The language's empty state is all-zero, so
 * the first store's old-value drop is a no-op. An allocation failure keeps the
 * `cl_alloc` contract: it traps. */
void *cl_box_alloc(ULONG size)
{
    void *block = cl_alloc((size_t)size);
    memset(block, 0, size == 0 ? 1 : (size_t)size);
    return block;
}

/* Release a box block. Null-safe. */
void cl_box_free(void *block)
{
    cl_free(block);
}

/* Byte copy and compare helpers the library may bind. An empty copy touches
 * no memory, so a null pointer is legal there, as C's `memcpy` does not allow. */
void *cl_memcpy(void *dst, const void *src, ULONG n)
{
    if (n == 0) {
        return dst;
    }
    return memcpy(dst, src, (size_t)n);
}

int cl_memcmp(const void *left, const void *right, ULONG n)
{
    return memcmp(left, right, (size_t)n);
}

/* A Buffer is a stable descriptor: callers hold the descriptor pointer while
 * its byte block may be reallocated, so borrowing the descriptor stays sound.
 * The generated `ClBuffer` typedef is an opaque pointer, so these definitions
 * spell the underlying C types directly; the prototypes the emitter writes
 * later are compatible with them. They are not `static`, because a program
 * that does not use `std.mem` still sees the definitions and must not fail
 * `-Wunused-function`. */
typedef struct cl_buffer_block {
    unsigned char *data;
    ULONG len;
    ULONG cap;
} cl_buffer_block;

/* Allocate a buffer with `size` readable bytes. An allocation failure traps,
 * matching the allocator contract. */
void *cl_buffer_new(ULONG size)
{
    cl_buffer_block *buffer = (cl_buffer_block *)cl_alloc(sizeof *buffer);
    buffer->data = (unsigned char *)cl_alloc(size);
    buffer->len = size;
    buffer->cap = size;
    return buffer;
}

/* Allocate a buffer with `size` readable bytes without trapping: a failure
 * of either allocation returns NULL and leaves nothing allocated. A size of 0
 * still takes one byte, as `cl_alloc` does, so an empty buffer is not null.
 * No Amiga object can reach 2 GiB, so a larger size is refused before
 * `malloc`, whose inlined call GCC would otherwise reject for a constant
 * size above the largest object. */
void *cl_buffer_try_new(ULONG size)
{
    cl_buffer_block *buffer;

    if (size > 0x7fffffffUL) {
        return NULL;
    }
    buffer = (cl_buffer_block *)malloc(sizeof *buffer);
    if (buffer == NULL) {
        return NULL;
    }
    buffer->data = (unsigned char *)malloc(size == 0 ? 1 : size);
    if (buffer->data == NULL) {
        free(buffer);
        return NULL;
    }
    buffer->len = size;
    buffer->cap = size;
    return buffer;
}

/* Release a buffer's data and descriptor. Null-safe. */
void FreeBuffer(void *handle)
{
    cl_buffer_block *buffer = (cl_buffer_block *)handle;
    if (buffer == NULL) {
        return;
    }
    cl_free(buffer->data);
    cl_free(buffer);
}

/* The first byte of a buffer's storage. */
void *cl_buffer_ptr(void *handle)
{
    return ((cl_buffer_block *)handle)->data;
}

/* The number of live bytes in a buffer. */
ULONG cl_buffer_len(void *handle)
{
    return ((cl_buffer_block *)handle)->len;
}

/* The capacity a growth request lands on. A sequence of one-element reserves
 * would otherwise copy the whole block on every call, so the capacity doubles
 * from a floor of eight bytes until the request fits. When a doubling would
 * overflow the capacity type, the exact request is the only safe answer. */
static ULONG cl_buffer_grown_cap(ULONG cap, ULONG needed)
{
    ULONG grown = cap == 0 ? 8 : cap;
    while (grown < needed) {
        if (grown > ULONG_MAX / 2) {
            return needed;
        }
        grown *= 2;
    }
    return grown;
}

/* Grow a buffer's capacity to at least `cap` bytes. The capacity rounds up to
 * the next doubling step, so repeated one-element stores cost amortized
 * constant time instead of copying the whole block each time. The grown region
 * is fresh storage; zero it so a container element store reads the canonical
 * empty state instead of allocator garbage. */
void cl_buffer_reserve(void *handle, ULONG cap)
{
    cl_buffer_block *buffer = (cl_buffer_block *)handle;
    if (cap <= buffer->cap) {
        return;
    }
    ULONG old_cap = buffer->cap;
    ULONG grown_cap = cl_buffer_grown_cap(old_cap, cap);
    unsigned char *grown = (unsigned char *)realloc(buffer->data, (size_t)grown_cap);
    if (grown == NULL) {
        cl_trap("E1", "out of memory");
    }
    memset(grown + old_cap, 0, (size_t)(grown_cap - old_cap));
    buffer->data = grown;
    buffer->cap = grown_cap;
}

/* Append `n` bytes from `src` to a buffer, growing it as needed. An empty
 * append reads nothing, so `src` may be null, as an empty view's pointer is. */
void cl_buffer_append(void *handle, APTR src, ULONG n)
{
    cl_buffer_block *buffer = (cl_buffer_block *)handle;
    if (n == 0) {
        return;
    }
    if (n > ULONG_MAX - buffer->len) {
        cl_trap("E1", "buffer too large");
    }
    ULONG needed = buffer->len + n;
    if (needed > buffer->cap) {
        cl_buffer_reserve(handle, needed);
    }
    memcpy(buffer->data + buffer->len, src, (size_t)n);
    buffer->len = needed;
}

/* Write `n` bytes from `src` at `off`, growing the buffer as needed. The
 * offset and count are both bounded so `off + n` cannot wrap and the copy stays
 * inside the buffer. An empty write copies nothing, so `src` may be null, and
 * still extends the length to `off` as any other write does. */
void cl_buffer_write(void *handle, ULONG off, APTR src, ULONG n)
{
    cl_buffer_block *buffer = (cl_buffer_block *)handle;
    if (n > ULONG_MAX - off) {
        cl_trap("E11211", "index out of range");
    }
    ULONG needed = off + n;
    if (needed > buffer->cap) {
        cl_buffer_reserve(handle, needed);
    }
    if (n > 0) {
        memcpy(buffer->data + off, src, (size_t)n);
    }
    if (needed > buffer->len) {
        buffer->len = needed;
    }
}

/* A String is one heap block laid out as `[len: u32][cap: u32][bytes][NUL]`.
 * The handle points at the block start, so the payload bytes begin right after
 * the two counts and a trailing NUL keeps them usable as a C string.
 *
 * In-place growth is deferred, and growing the block would move the handle, so
 * a builder reserves the final size in `cl_string_new` and its appends fit.
 * `cl_string_append` therefore refuses to grow rather than leave the caller
 * with a stale handle. */
typedef struct cl_string_block {
    ULONG len;
    ULONG cap;
} cl_string_block;

/* The first payload byte of a string block. */
static unsigned char *cl_string_bytes(cl_string_block *string)
{
    return (unsigned char *)(string + 1);
}

/* Allocate an empty string with room for `cap` payload bytes.
 *
 * The block size is computed in `size_t` so a capacity near the top of the
 * 32-bit range cannot wrap the allocation size down to a short block; a
 * capacity whose block cannot be represented is rejected with the E1 fault. */
void *cl_string_new(ULONG cap)
{
    if ((size_t)cap > SIZE_MAX - sizeof(cl_string_block) - 1) {
        cl_trap("E1", "string too large");
    }
    cl_string_block *string =
        (cl_string_block *)cl_alloc(sizeof *string + (size_t)cap + 1);
    string->len = 0;
    string->cap = cap;
    cl_string_bytes(string)[0] = '\0';
    return string;
}

/* Append `n` bytes from `src`. The caller must have reserved the capacity. */
void cl_string_append(void *handle, APTR src, ULONG n)
{
    cl_string_block *string = (cl_string_block *)handle;
    if (n > string->cap - string->len) {
        cl_trap("E1", "string capacity exceeded");
    }
    /* A zero-length append may carry a null view pointer; skip the copy so
     * the call is valid under UndefinedBehaviorSanitizer. */
    if (n != 0) {
        memcpy(cl_string_bytes(string) + string->len, src, (size_t)n);
    }
    string->len += n;
    cl_string_bytes(string)[string->len] = '\0';
}

/* The first payload byte of a string; the trailing NUL makes it a C string.
 * The all-zero handle is the empty state (O7), so its pointer is NULL. */
void *cl_string_ptr(void *handle)
{
    if (handle == NULL) {
        return NULL;
    }
    return cl_string_bytes((cl_string_block *)handle);
}

/* The number of live payload bytes in a string. The zero state is empty. */
ULONG cl_string_len(void *handle)
{
    if (handle == NULL) {
        return 0;
    }
    return ((cl_string_block *)handle)->len;
}

/* Release a string block. Null-safe. */
void FreeString(void *handle)
{
    if (handle != NULL) {
        cl_free(handle);
    }
}

/* Copy `n` bytes into a fresh string of exactly that size. */
static void *cl_string_from(const void *bytes, ULONG n)
{
    void *string = cl_string_new(n);
    cl_string_append(string, (APTR)bytes, n);
    return string;
}

/* Copy a whole string block into a fresh, independent block. The caller owns
 * the copy and releases it through the string deleter. The all-zero handle is
 * the empty state (O7), so its copy is an empty string. */
void *cl_string_copy(void *handle)
{
    cl_string_block *string = (cl_string_block *)handle;
    if (string == NULL) {
        return cl_string_new(0);
    }
    return cl_string_from(cl_string_bytes(string), string->len);
}

/* The decimal writer is defined below the builder; these prototypes keep the
 * builder's write path above its callers. */
static ULONG cl_format_u32(unsigned char *dst, unsigned int value);
static ULONG cl_format_i32(unsigned char *dst, int value);
void *cl_text_f64(double value);

/* Kind codes for a scalar piece: `len` holds the code and `ptr` is NULL.
 * The codes start above the byte lengths a zero view can collide with, so a
 * `ptr == NULL, len == 0` piece is the empty byte piece, not a scalar. */
#define CL_STR_KIND_I32 2u
#define CL_STR_KIND_U32 3u

typedef struct cl_str_part {
    const unsigned char *ptr;
    ULONG len;
    union {
        void *owned;
        int i;
        unsigned int u;
    } value;
} ClStrPart;

/* Wrap an owned string as a template piece. The builder takes the string over
 * and releases it, so the caller must not use the handle afterwards. */
static inline ClStrPart cl_str_part_owned(void *string)
{
    ClStrPart part;
    part.ptr = (const unsigned char *)cl_string_ptr(string);
    part.len = cl_string_len(string);
    part.value.owned = string;
    return part;
}

/* A borrowed byte piece. A zero-length view is valid here; the scalar kinds
 * start at 2 so it is never read as a scalar. */
static inline ClStrPart cl_str_part_bytes(const unsigned char *ptr, ULONG len)
{
    ClStrPart part;
    part.ptr = ptr;
    part.len = len;
    part.value.owned = NULL;
    return part;
}

static inline ClStrPart cl_str_part_i32(int value)
{
    ClStrPart part;
    part.ptr = NULL;
    part.len = CL_STR_KIND_I32;
    part.value.i = value;
    return part;
}

static inline ClStrPart cl_str_part_u32(unsigned int value)
{
    ClStrPart part;
    part.ptr = NULL;
    part.len = CL_STR_KIND_U32;
    part.value.u = value;
    return part;
}

/* A bool piece points at the static text; no allocation is needed. */
static inline ClStrPart cl_str_part_bool(int value)
{
    static const unsigned char truth[5] = "true";
    static const unsigned char falsehood[6] = "false";
    ClStrPart part;
    part.ptr = value ? truth : falsehood;
    part.len = value ? 4u : 5u;
    part.value.owned = NULL;
    return part;
}

/* A float piece keeps the documented `%g` conversion and its one temporary;
 * the builder releases the temporary after copying the bytes. */
static inline ClStrPart cl_str_part_f64(double value)
{
    return cl_str_part_owned(cl_text_f64(value));
}

/* Concatenate template pieces into one owned string.
 *
 * The first pass reserves the maximum width of every scalar piece (11 bytes
 * for an i32, 10 for a u32) and the exact length of every byte piece. The
 * second pass writes the digits or copies the bytes, then sets `len` and `cap`
 * to the written count so a later append still traps. The bytes a `String` or
 * `str` placeholder needs are copied at part construction, before a sibling
 * placeholder can release the source. */
void *cl_string_concat(const ClStrPart *parts, ULONG count)
{
    ULONG index;
    ULONG total = 0;
    for (index = 0; index < count; index++) {
        ULONG extra = parts[index].len;
        if (parts[index].ptr == NULL && parts[index].len >= CL_STR_KIND_I32) {
            extra = parts[index].len == CL_STR_KIND_I32 ? 11u : 10u;
        }
        ULONG next = total + extra;
        if (next < total) {
            cl_trap("E1", "string too large");
        }
        total = next;
    }
    cl_string_block *string = (cl_string_block *)cl_string_new(total);
    unsigned char *dst = cl_string_bytes(string);
    ULONG len = 0;
    for (index = 0; index < count; index++) {
        const ClStrPart *part = &parts[index];
        if (part->ptr == NULL && part->len >= CL_STR_KIND_I32) {
            if (part->len == CL_STR_KIND_I32) {
                len += cl_format_i32(dst + len, part->value.i);
                continue;
            }
            len += cl_format_u32(dst + len, part->value.u);
            continue;
        }
        if (part->len != 0) {
            memcpy(dst + len, part->ptr, (size_t)part->len);
        }
        len += part->len;
        if (part->value.owned != NULL) {
            cl_free(part->value.owned);
        }
    }
    string->len = len;
    string->cap = len;
    dst[len] = '\0';
    return string;
}

/* The decimal writer assumes the modeled 32-bit `int`; a target with a wider
 * or narrower int must fail the build instead of silently truncating text. */
#if INT_MAX != 2147483647 || UINT_MAX != 4294967295u
#error "the decimal formatter assumes a 32-bit int and unsigned int"
#endif

/* Write `value` as unsigned decimal digits at `dst` and return the count.
 *
 * The digits are produced least-significant first, then copied into reading
 * order. The buffer holds the ten digits of `UINT_MAX`. */
static ULONG cl_format_u32(unsigned char *dst, unsigned int value)
{
    unsigned char digits[10];
    ULONG count = 0;
    /* The 68000 has no 32/32 divide, so every 32-bit `/ 10` is a library
     * call. Only the digits above 0xFFFF take that path; the rest use the
     * 16-bit `divu`, which the compiler emits for unsigned short operands. */
    while (value > 0xFFFFu) {
        digits[count++] = (unsigned char)('0' + (value % 10u));
        value /= 10u;
    }
    {
        unsigned short small = (unsigned short)value;
        /* `count == 0` makes the first pass unconditional, so zero prints
         * "0". */
        while (small != 0 || count == 0) {
            unsigned short quotient = (unsigned short)(small / 10u);
            digits[count++] = (unsigned char)('0' + (small - quotient * 10u));
            small = quotient;
        }
    }
    ULONG index;
    for (index = 0; index < count; index++) {
        dst[index] = digits[count - 1 - index];
    }
    return count;
}

/* Write a signed decimal at `dst` and return the count.
 *
 * `0u - (unsigned int)value` produces the magnitude of `INT_MIN` without
 * signed overflow; negating in signed arithmetic would be undefined. */
static ULONG cl_format_i32(unsigned char *dst, int value)
{
    ULONG written = 0;
    unsigned int magnitude = (unsigned int)value;
    if (value < 0) {
        dst[written++] = '-';
        magnitude = 0u - magnitude;
    }
    return written + cl_format_u32(dst + written, magnitude);
}

/* The text converters build the same String layout the templates desugar to,
 * so a template and an explicit `text` call format a value identically.
 *
 * The integer converters allocate the maximum decimal width and write the
 * digits in place: `len` and `cap` are then set to the written count, so the
 * block's logical capacity is exact and the trailing NUL closes the payload. */
void *cl_text_i32(LONG value)
{
    cl_string_block *string = (cl_string_block *)cl_string_new(11);
    unsigned char *dst = cl_string_bytes(string);
    ULONG written = (ULONG)cl_format_i32(dst, (int)value);
    string->len = written;
    string->cap = written;
    dst[written] = '\0';
    return string;
}

void *cl_text_u32(ULONG value)
{
    cl_string_block *string = (cl_string_block *)cl_string_new(10);
    unsigned char *dst = cl_string_bytes(string);
    ULONG written = (ULONG)cl_format_u32(dst, (unsigned int)value);
    string->len = written;
    string->cap = written;
    dst[written] = '\0';
    return string;
}

/* Six significant digits: `%g` is the C default-precision spelling of that.
 * A non-finite value prints `nan`, `inf`, or `-inf` on every profile, so it is
 * told apart by its bits before `%g`, whose spelling of them (libnix's `NaN`)
 * varies with the C library. */
void *cl_text_f64(double value)
{
    char buffer[32];
    unsigned long long bits;
    memcpy(&bits, &value, sizeof bits);
    if ((bits & 0x7ff0000000000000ULL) == 0x7ff0000000000000ULL) {
        if ((bits & 0x000fffffffffffffULL) != 0) {
            return cl_string_from("nan", 3);
        }
        if ((bits >> 63) != 0) {
            return cl_string_from("-inf", 4);
        }
        return cl_string_from("inf", 3);
    }
    int written = snprintf(buffer, sizeof buffer, "%g", value);
    if (written < 0) {
        cl_trap("E1", "text formatting failed");
    }
    return cl_string_from(buffer, (ULONG)written);
}

void *cl_text_bool(int value)
{
    static const char truth[] = "true";
    static const char falsehood[] = "false";
    if (value) {
        return cl_string_from(truth, sizeof truth - 1);
    }
    return cl_string_from(falsehood, sizeof falsehood - 1);
}

/* Build a string from a borrowed byte range; the compiler passes a `str` as
 * its pointer and length so no view struct crosses the shim boundary. */
void *cl_text_str(const void *bytes, ULONG n)
{
    return cl_string_from(bytes, n);
}

/* `0x`-prefixed uppercase hex, with no leading zeros beyond the value. */
void *cl_text_hex_u32(ULONG value)
{
    static const char digits[] = "0123456789ABCDEF";
    char buffer[10];
    ULONG count = 1;
    ULONG remaining = value;
    while (remaining >= 16) {
        remaining >>= 4;
        count++;
    }
    buffer[0] = '0';
    buffer[1] = 'x';
    ULONG index = 0;
    while (index < count) {
        ULONG shift = 4 * (count - 1 - index);
        buffer[2 + index] = digits[(value >> shift) & 0x0f];
        index++;
    }
    return cl_string_from(buffer, 2 + count);
}

/* Pad `src` on the left to `width` bytes with `fill`. */
void *cl_text_pad_left(APTR src, ULONG n, ULONG width, UBYTE fill)
{
    ULONG total = width > n ? width : n;
    void *string = cl_string_new(total);
    ULONG pad = total - n;
    while (pad > 0) {
        cl_string_append(string, &fill, 1);
        pad--;
    }
    cl_string_append(string, src, n);
    return string;
}

/* Pad `src` on the right to `width` bytes with `fill`. */
void *cl_text_pad_right(APTR src, ULONG n, ULONG width, UBYTE fill)
{
    ULONG total = width > n ? width : n;
    void *string = cl_string_new(total);
    ULONG pad = total - n;
    cl_string_append(string, src, n);
    while (pad > 0) {
        cl_string_append(string, &fill, 1);
        pad--;
    }
    return string;
}

/* A file handle is a `BPTR`, an integer word on this ABI, while the libc the
 * shim mirrors names its stream with a pointer. The pointer round-trips through
 * `intptr_t`, which is the same width, so no information is lost. The generated
 * code spells the `File` contract handle as `BPTR` and compares it with zero. */
#define CL_MODE_NEWFILE 1006

/* Open `path` for reading or writing; a failure returns zero. */
BPTR Open(char *path, LONG mode)
{
    const char *spelling = (mode == CL_MODE_NEWFILE) ? "wb" : "rb";
    FILE *file = fopen(path, spelling);
    return (BPTR)(intptr_t)file;
}

/* Close a file handle. Null-safe, because the generated drop is null-safe but
 * a caller may also close an already-empty handle. */
void Close(BPTR file)
{
    if (file != 0) {
        fclose((FILE *)(intptr_t)file);
    }
}

/* Read up to `length` bytes into `buffer` and return the count moved: `0` at
 * the end of the file, `-1` on a read error that moved no bytes. The stream's
 * error indicator stays set and is checked first, so after a read that moved
 * some bytes and then failed, the next call returns `-1`. */
LONG Read(BPTR file, APTR buffer, LONG length)
{
    size_t got;
    if (length <= 0) {
        return 0;
    }
    /* A stream that already failed reports the error again, whatever the C
     * library would do with another read. */
    if (ferror((FILE *)(intptr_t)file)) {
        return -1;
    }
    got = fread(buffer, 1, (size_t)length, (FILE *)(intptr_t)file);
    if (got == 0 && ferror((FILE *)(intptr_t)file)) {
        return -1;
    }
    return (LONG)got;
}

/* Write `length` bytes from `buffer` and return the count moved. */
LONG Write(BPTR file, APTR buffer, LONG length)
{
    /* A negative length (a view of 2 GiB or more, whose length wrapped) is an
     * error; an empty write moves nothing and leaves its buffer alone, which
     * an empty view leaves null. */
    if (length < 0) {
        return -1;
    }
    if (length == 0) {
        return 0;
    }
    return (LONG)fwrite(buffer, 1, (size_t)length, (FILE *)(intptr_t)file);
}

/* Write `n` bytes to standard output without a trailing newline. */
void cl_write(APTR buffer, ULONG n)
{
    if (n > 0) {
        fwrite(buffer, 1, (size_t)n, stdout);
    }
}

/* Write `n` bytes to standard output followed by a newline. */
void cl_write_line(APTR buffer, ULONG n)
{
    if (n > 0) {
        fwrite(buffer, 1, (size_t)n, stdout);
    }
    fputc('\n', stdout);
}

/* --- Amiga graphics: a custom screen and drawing calls. -------------------
 *
 * The `Screen` contract handle is an opaque pointer; `cl_open_screen` returns
 * the `intuition.library` screen or NULL. The drawing helpers take that handle
 * back and drive the `graphics.library` RastPort calls. The two library bases
 * are opened on the first screen open and stay open for the life of the task. */

struct GfxBase *GfxBase = NULL;
struct IntuitionBase *IntuitionBase = NULL;
struct Library *DiskfontBase = NULL;
struct Library *LayersBase = NULL;

/* The sprite module clears attached channels when their screen closes. */
static void cl_sprite_screen_closing(struct Screen *screen);

/* Set by the datatypes module once a picture has been laid out for a
 * screen: it releases those pictures (and the pens they took on the screen's
 * colour map) before the screen closes. Null in every other program, so the
 * datatypes code is not linked through this path. */
static void (*cl_screen_closing_fn)(struct Screen *screen);

/* Release what depends on the screen, detach its sprite channels, and close
 * it. */
static void cl_release_screen(void *handle)
{
    struct Screen *screen = (struct Screen *)handle;

    if (cl_screen_closing_fn != NULL) {
        cl_screen_closing_fn(screen);
    }
    cl_sprite_screen_closing(screen);
    CloseScreen(screen);
}

/* Open a custom screen; NULL on failure. */
static void *cl_open_screen_mode(LONG width, LONG height, UBYTE depth,
                                 char *title, UWORD view_modes)
{
    struct Screen *opened;

    if (cl_lib_open(&GfxBase, "graphics.library", 33) == NULL ||
        cl_lib_open(&IntuitionBase, "intuition.library", 33) == NULL) {
        return NULL;
    }

    struct NewScreen screen;
    memset(&screen, 0, sizeof screen);
    screen.LeftEdge = 0;
    screen.TopEdge = 0;
    screen.Width = (WORD)width;
    screen.Height = (WORD)height;
    screen.Depth = depth;
    screen.DetailPen = 0;
    screen.BlockPen = 1;
    screen.ViewModes = view_modes;
    screen.Type = CUSTOMSCREEN;
    screen.Font = NULL;
    /* Intuition keeps the `DefaultTitle` pointer in the opened screen's
     * `Screen.Title` field; it does not copy the text. The caller must
     * therefore keep the title string alive for as long as the screen is open. */
    screen.DefaultTitle = (STRPTR)title;
    screen.Gadgets = NULL;
    screen.CustomBitMap = NULL;
    opened = OpenScreen(&screen);
    if (opened != NULL && !cl_res_track(cl_release_screen, opened)) {
        CloseScreen(opened);
        return NULL;
    }
    return (void *)opened;
}

/* Open a custom screen with the classic low-resolution pixel mode. */
void *cl_open_screen(LONG width, LONG height, UBYTE depth, char *title)
{
    return cl_open_screen_mode(width, height, depth, title, 0);
}

/* Open a custom screen with hires pixels, so a 640-wide screen is 640 pixels
 * wide on the display instead of a 640-pixel low-res screen doubled to 1280. */
void *cl_open_screen_hires(LONG width, LONG height, UBYTE depth, char *title)
{
    return cl_open_screen_mode(width, height, depth, title, HIRES);
}

/* Set screen color `pen` from 4-bit R/G/B components. */
void cl_set_color(void *screen_handle, UBYTE pen, UBYTE r, UBYTE g, UBYTE b)
{
    struct Screen *screen = (struct Screen *)screen_handle;
    if (screen != NULL && pen < 32) {
        SetRGB4(&screen->ViewPort, (LONG)pen, r >> 4, g >> 4, b >> 4);
    }
}

/* Order a rectangle's corners: RectFill's result is undefined when a
 * minimum exceeds its maximum, so the fills accept the corners either way. */
static void cl_order_rect(LONG *x1, LONG *y1, LONG *x2, LONG *y2)
{
    LONG swap;

    if (*x1 > *x2) {
        swap = *x1;
        *x1 = *x2;
        *x2 = swap;
    }
    if (*y1 > *y2) {
        swap = *y1;
        *y1 = *y2;
        *y2 = swap;
    }
}

/* Fill the rectangle (`x1`,`y1`)-(`x2`,`y2`) with color `pen`. */
void cl_fill(void *screen_handle, LONG x1, LONG y1, LONG x2, LONG y2, UBYTE pen)
{
    struct Screen *screen = (struct Screen *)screen_handle;
    if (screen != NULL) {
        cl_order_rect(&x1, &y1, &x2, &y2);
        SetAPen(&screen->RastPort, (ULONG)pen);
        RectFill(&screen->RastPort, x1, y1, x2, y2);
    }
}

/* Draw the line (`x1`,`y1`)-(`x2`,`y2`) with color `pen`: Move then Draw. */
void cl_draw(void *screen_handle, LONG x1, LONG y1, LONG x2, LONG y2, UBYTE pen)
{
    struct Screen *screen = (struct Screen *)screen_handle;
    if (screen != NULL) {
        SetAPen(&screen->RastPort, (ULONG)pen);
        Move(&screen->RastPort, x1, y1);
        Draw(&screen->RastPort, x2, y2);
    }
}

/* Fill the whole screen with color `pen`. */
void cl_clear(void *screen_handle, UBYTE pen)
{
    struct Screen *screen = (struct Screen *)screen_handle;
    if (screen != NULL) {
        SetAPen(&screen->RastPort, (ULONG)pen);
        RectFill(&screen->RastPort, 0, 0, (LONG)screen->Width - 1,
                 (LONG)screen->Height - 1);
    }
}

/* Close a screen. Null-safe. Detaches any sprite channels first. */
void cl_close_screen(void *screen_handle)
{
    if (screen_handle != NULL) {
        cl_res_untrack(cl_release_screen, screen_handle);
        cl_release_screen(screen_handle);
    }
}

/* --- Amiga Intuition: windows and the IDCMP event loop. -------------------
 *
 * A `Window` contract handle is a private `cl_window` wrapper, not the raw
 * `struct Window *`: the wrapper owns the copied title, the gadget and menu
 * nodes, the pointer image, and the last decoded event. The window borrows the
 * caller's screen; the caller must close the window before the screen. */

#define CL_WINDOW_TEXT_MAX 64
#define CL_WINDOW_BODY_MAX 28
#define CL_ALERT_MESSAGE_MAX (CL_WINDOW_BODY_MAX + 5)
#define CL_WINDOW_POINTER_BYTES 72

typedef struct cl_window_event {
    LONG kind;        /* EVENT_* */
    LONG code;        /* raw IntuiMessage.Code */
    UWORD qualifier;
    LONG mouse_x;     /* inner-window coordinate */
    LONG mouse_y;
    LONG gadget;      /* user id, 0 when none */
    LONG menu;        /* user id, 0 when none */
} cl_window_event;

typedef struct cl_gadget_node {
    struct cl_gadget_node *next;
    struct Gadget *gadget;
    struct Image *normal_image;   /* button only */
    struct Image *select_image;   /* button only */
    struct Border *box;           /* string only */
    WORD *box_xy;                 /* string only */
    struct IntuiText *label;
    char *label_text;
    struct StringInfo *string_info; /* string only */
    char *string_buffer;            /* string only */
    ULONG string_buffer_size;       /* string only */
    LONG id;
} cl_gadget_node;

typedef struct cl_menu_item_node {
    struct cl_menu_item_node *next;
    struct MenuItem *item;
    struct IntuiText *label;
    char *label_text;
    LONG id;
} cl_menu_item_node;

typedef struct cl_menu_node {
    struct cl_menu_node *next;
    struct Menu *menu;
    cl_menu_item_node *items;
    char *title;
} cl_menu_node;

typedef struct cl_window {
    struct Window *window;
    struct Screen *public_screen; /* non-null when the window uses a public screen */
    char *title;
    UWORD *pointer;
    int pointer_shown;
    cl_gadget_node *gadgets;
    cl_menu_node *menus;
    cl_window_event last_event;
    int console_refs;   /* open console.device handles on this window */
    int ui_refs;        /* gadtools/BOOPSI handles on this window */
    int close_pending;  /* the Window handle closed while a child was open */
    UBYTE sizable;      /* a sizable Workbench window: refresh and resize events are delivered */
    cl_res res;         /* recorded from open until the window is destroyed */
} cl_window;

static void cl_window_free_gadgets(cl_window *handle);
static void cl_window_free_menus(cl_window *handle);
static cl_gadget_node *cl_window_find_gadget(cl_window *handle, LONG id);
static cl_menu_node *cl_window_find_menu(cl_window *handle, LONG index);
static int cl_window_id_taken(cl_window *handle, LONG id);
void cl_close_window(void *window_handle);

/* Record an open window, closing it again when it cannot be recorded (a new
 * window has no child references, so the close is immediate). The exit
 * release is the same user-facing close, so a window a child still refers to
 * stays open rather than being freed under that child. */
static void *cl_window_recorded(cl_window *handle)
{
    if (!cl_res_add(&handle->res, cl_close_window, handle)) {
        cl_close_window(handle);
        return NULL;
    }
    return handle;
}

/* Copy a NUL-terminated string with a hard byte bound. Returns NULL when the
 * source is null or longer than `max`; the allocation is `alloc_size` bytes and
 * is always freed with the same size. */
static char *cl_window_copy_text(const char *text, ULONG max, ULONG alloc_size)
{
    ULONG length = 0;
    char *copy;

    if (text == NULL) {
        return NULL;
    }
    while (text[length] != '\0') {
        length++;
        if (length > max) {
            return NULL;
        }
    }
    copy = (char *)AllocMem(alloc_size, MEMF_CLEAR);
    if (copy == NULL) {
        return NULL;
    }
    memcpy(copy, text, length);
    copy[length] = '\0';
    return copy;
}

/* Open a window on a custom screen. Returns NULL on invalid geometry, an
 * over-long title, or an Intuition failure. The title is copied. */
void *cl_open_window(void *screen_handle, LONG x, LONG y, LONG width,
                     LONG height, char *title)
{
    struct Screen *screen = (struct Screen *)screen_handle;
    cl_window *handle;
    struct NewWindow nw;
    char *title_copy;

    if (screen == NULL || title == NULL) {
        return NULL;
    }
    if (x < 0 || y < 0 || width <= 0 || height <= 0) {
        return NULL;
    }
    if (width > (LONG)screen->Width || height > (LONG)screen->Height) {
        return NULL;
    }
    if (x > (LONG)screen->Width - width || y > (LONG)screen->Height - height) {
        return NULL;
    }
    title_copy =
        cl_window_copy_text(title, CL_WINDOW_TEXT_MAX, CL_WINDOW_TEXT_MAX + 1);
    if (title_copy == NULL) {
        return NULL;
    }
    handle = (cl_window *)AllocMem((ULONG)sizeof *handle, MEMF_CLEAR);
    if (handle == NULL) {
        FreeMem(title_copy, CL_WINDOW_TEXT_MAX + 1);
        return NULL;
    }
    handle->title = title_copy;

    memset(&nw, 0, sizeof nw);
    nw.LeftEdge = (WORD)x;
    nw.TopEdge = (WORD)y;
    nw.Width = (WORD)width;
    nw.Height = (WORD)height;
    nw.DetailPen = 0;
    nw.BlockPen = 1;
    nw.IDCMPFlags = IDCMP_CLOSEWINDOW | IDCMP_GADGETUP | IDCMP_MENUPICK
                  | IDCMP_MOUSEBUTTONS | IDCMP_RAWKEY | IDCMP_VANILLAKEY
                  | IDCMP_ACTIVEWINDOW | IDCMP_INACTIVEWINDOW
                  | IDCMP_REFRESHWINDOW;
    nw.Flags = WFLG_DRAGBAR | WFLG_DEPTHGADGET | WFLG_CLOSEGADGET
             | WFLG_ACTIVATE | WFLG_GIMMEZEROZERO;
    nw.FirstGadget = NULL;
    nw.CheckMark = NULL;
    nw.Title = (STRPTR)title_copy;
    nw.Screen = screen;
    nw.BitMap = NULL;
    nw.MinWidth = 0;
    nw.MinHeight = 0;
    nw.MaxWidth = 0;
    nw.MaxHeight = 0;
    nw.Type = CUSTOMSCREEN;

    handle->window = OpenWindow(&nw);
    if (handle->window == NULL) {
        FreeMem(title_copy, CL_WINDOW_TEXT_MAX + 1);
        FreeMem(handle, (ULONG)sizeof *handle);
        return NULL;
    }
    /* WFLG_ACTIVATE normally suffices, but an explicit activation makes the
     * menu strip visible on a custom screen even when another window had the
     * screen's input focus at open time. */
    WindowToFront(handle->window);
    ActivateWindow(handle->window);
    return cl_window_recorded(handle);
}

/* Open a window on the default public screen (normally Workbench).
 *
 * This is the native Intuition path: the window and standard GadTools gadgets
 * use the user's Workbench palette and DrawInfo rather than an application
 * ColorMap. The public screen stays locked until the wrapper is destroyed.
 *
 * `LockPubScreen` and `UnlockPubScreen` are Kickstart 2.0 calls. The 1.3
 * headers do not declare them, so the prototypes are written here with the
 * same signatures as the 2.0 NDK; the version check below keeps the A500
 * path from calling a missing vector. */
#ifndef LockPubScreen
extern struct Screen * __stdargs LockPubScreen(CONST_STRPTR name);
extern void __stdargs UnlockPubScreen(CONST_STRPTR name, struct Screen *screen);
#endif
/* The size limits of a sizable window: outer minimum and maximum. */
typedef struct cl_window_limits {
    LONG min_width;
    LONG min_height;
    LONG max_width;
    LONG max_height;
} cl_window_limits;

static void *cl_open_workbench_window_with(LONG x, LONG y, LONG width, LONG height,
                                           const cl_window_limits *limits, char *title)
{
    cl_window *handle;
    struct NewWindow nw;
    struct Screen *public_screen;
    char *title_copy;

    if (title == NULL || width <= 0 || height <= 0) {
        return NULL;
    }
    if (cl_lib_open(&IntuitionBase, "intuition.library", 33) == NULL ||
        cl_lib_open(&GfxBase, "graphics.library", 33) == NULL) {
        return NULL;
    }
    /* Public screens are a 2.0 feature. Returning null keeps the call safe on
     * the A500/Kickstart 1.3 profile, whose intuition.library has no vector. */
    if (IntuitionBase->LibNode.lib_Version < 37) {
        return NULL;
    }
    public_screen = LockPubScreen(NULL);
    if (public_screen == NULL) {
        return NULL;
    }
    title_copy =
        cl_window_copy_text(title, CL_WINDOW_TEXT_MAX, CL_WINDOW_TEXT_MAX + 1);
    if (title_copy == NULL) {
        UnlockPubScreen(NULL, public_screen);
        return NULL;
    }
    handle = (cl_window *)AllocMem((ULONG)sizeof *handle, MEMF_CLEAR);
    if (handle == NULL) {
        FreeMem(title_copy, CL_WINDOW_TEXT_MAX + 1);
        UnlockPubScreen(NULL, public_screen);
        return NULL;
    }
    handle->title = title_copy;

    memset(&nw, 0, sizeof nw);
    nw.LeftEdge = (WORD)x;
    nw.TopEdge = (WORD)y;
    nw.Width = (WORD)width;
    nw.Height = (WORD)height;
    nw.DetailPen = 0;
    nw.BlockPen = 1;
    nw.IDCMPFlags = IDCMP_CLOSEWINDOW | IDCMP_GADGETUP | IDCMP_MENUPICK
                  | IDCMP_MOUSEBUTTONS | IDCMP_RAWKEY | IDCMP_VANILLAKEY
                  | IDCMP_ACTIVEWINDOW | IDCMP_INACTIVEWINDOW
                  | IDCMP_REFRESHWINDOW;
    nw.Flags = WFLG_DRAGBAR | WFLG_DEPTHGADGET | WFLG_CLOSEGADGET
             | WFLG_ACTIVATE | WFLG_GIMMEZEROZERO;
    if (limits != NULL) {
        /* A simple-refresh window keeps no copy of covered contents, so the
         * program redraws what Intuition reports as damaged. */
        nw.IDCMPFlags |= IDCMP_NEWSIZE;
        nw.Flags |= WFLG_SIZEGADGET | WFLG_SIMPLE_REFRESH;
    }
    nw.FirstGadget = NULL;
    nw.CheckMark = NULL;
    nw.Title = (STRPTR)title_copy;
    nw.Screen = public_screen;
    nw.BitMap = NULL;
    nw.MinWidth = limits != NULL ? (WORD)limits->min_width : 0;
    nw.MinHeight = limits != NULL ? (WORD)limits->min_height : 0;
    nw.MaxWidth = limits != NULL ? (UWORD)limits->max_width : 0;
    nw.MaxHeight = limits != NULL ? (UWORD)limits->max_height : 0;
    nw.Type = CUSTOMSCREEN;

    handle->window = OpenWindow(&nw);
    if (handle->window == NULL) {
        FreeMem(title_copy, CL_WINDOW_TEXT_MAX + 1);
        FreeMem(handle, (ULONG)sizeof *handle);
        UnlockPubScreen(NULL, public_screen);
        return NULL;
    }
    handle->public_screen = public_screen;
    handle->sizable = limits != NULL;
    WindowToFront(handle->window);
    ActivateWindow(handle->window);
    return cl_window_recorded(handle);
}

/* Open a fixed-size window on the default public screen. */
void *cl_open_workbench_window(LONG x, LONG y, LONG width, LONG height,
                               char *title)
{
    return cl_open_workbench_window_with(x, y, width, height, NULL, title);
}

/* Open a window on the default public screen with a sizing gadget. The outer
 * size starts at `width` x `height` and the user can size it between the
 * minimum and maximum, which must contain it; the limits are outer sizes, as
 * Intuition's are. Refresh and resize are delivered as events. */
void *cl_open_workbench_window_sizable(LONG x, LONG y, LONG width, LONG height,
                                       LONG min_width, LONG min_height,
                                       LONG max_width, LONG max_height,
                                       char *title)
{
    cl_window_limits limits;

    if (min_width <= 0 || min_height <= 0 || min_width > width || min_height > height
        || max_width < width || max_height < height
        || max_width > 0x7FFF || max_height > 0x7FFF) {
        return NULL;
    }
    limits.min_width = min_width;
    limits.min_height = min_height;
    limits.max_width = max_width;
    limits.max_height = max_height;
    return cl_open_workbench_window_with(x, y, width, height, &limits, title);
}

/* Release the wrapper-owned allocations and the Intuition window. */
static void cl_window_destroy(cl_window *handle)
{
    if (handle == NULL) {
        return;
    }
    cl_res_remove(&handle->res);
    if (handle->window != NULL) {
        if (handle->pointer_shown) {
            ClearPointer(handle->window);
        }
        if (handle->window->MenuStrip != NULL) {
            ClearMenuStrip(handle->window);
        }
        CloseWindow(handle->window);
    }
    if (handle->public_screen != NULL) {
        UnlockPubScreen(NULL, handle->public_screen);
        handle->public_screen = NULL;
    }
    cl_window_free_gadgets(handle);
    cl_window_free_menus(handle);
    if (handle->pointer != NULL) {
        /* ClearPointer took effect for the next frame; wait it out so sprite
         * DMA has moved to the default image before the chip memory goes. */
        WaitTOF();
        FreeMem(handle->pointer, CL_WINDOW_POINTER_BYTES);
    }
    if (handle->title != NULL) {
        FreeMem(handle->title, CL_WINDOW_TEXT_MAX + 1);
    }
    FreeMem(handle, (ULONG)sizeof *handle);
}

/* Close a window. Null-safe. A window still referenced by an open console
 * device or a gadtools/BOOPSI handle defers the actual close until the last
 * child reference is released. */
void cl_close_window(void *window_handle)
{
    cl_window *handle = (cl_window *)window_handle;

    if (handle == NULL) {
        return;
    }
    if (handle->console_refs > 0 || handle->ui_refs > 0) {
        handle->close_pending = 1;
        return;
    }
    cl_window_destroy(handle);
}

/* Drop one console reference; the last child reference performs a deferred
 * close. */
void cl_window_release(cl_window *handle)
{
    if (handle == NULL) {
        return;
    }
    if (handle->console_refs > 0) {
        handle->console_refs--;
    }
    if (handle->console_refs == 0 && handle->ui_refs == 0 &&
        handle->close_pending) {
        cl_window_destroy(handle);
    }
}

/* Keep a gadtools list or BOOPSI object's window alive until the handle is
 * dropped, so RemoveGList/SetGadgetAttrsA cannot touch freed memory. */
void cl_window_retain_ui(cl_window *handle)
{
    if (handle != NULL) {
        handle->ui_refs++;
    }
}

void cl_window_release_ui(cl_window *handle)
{
    if (handle == NULL) {
        return;
    }
    if (handle->ui_refs > 0) {
        handle->ui_refs--;
    }
    if (handle->ui_refs == 0 && handle->console_refs == 0 &&
        handle->close_pending) {
        cl_window_destroy(handle);
    }
}

/* Inner drawable width, or 0 on a null window. */
LONG cl_window_width(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;

    if (handle == NULL || handle->window == NULL) {
        return 0;
    }
    return (LONG)handle->window->GZZWidth;
}

/* Inner drawable height, or 0 on a null window. */
LONG cl_window_height(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;

    if (handle == NULL || handle->window == NULL) {
        return 0;
    }
    return (LONG)handle->window->GZZHeight;
}

/* Fill an inner-window rectangle. Null-safe. */
void cl_window_fill(void *window_handle, LONG x1, LONG y1, LONG x2, LONG y2,
                    UBYTE pen)
{
    cl_window *handle = (cl_window *)window_handle;

    if (handle == NULL || handle->window == NULL) {
        return;
    }
    cl_order_rect(&x1, &y1, &x2, &y2);
    SetAPen(handle->window->RPort, (ULONG)pen);
    RectFill(handle->window->RPort, x1, y1, x2, y2);
}

/* Draw an inner-window line. Null-safe. */
void cl_window_draw(void *window_handle, LONG x1, LONG y1, LONG x2, LONG y2,
                    UBYTE pen)
{
    cl_window *handle = (cl_window *)window_handle;

    if (handle == NULL || handle->window == NULL) {
        return;
    }
    SetAPen(handle->window->RPort, (ULONG)pen);
    Move(handle->window->RPort, x1, y1);
    Draw(handle->window->RPort, x2, y2);
}

/* Fill the whole inner window. Null-safe. */
void cl_window_clear(void *window_handle, UBYTE pen)
{
    cl_window *handle = (cl_window *)window_handle;

    if (handle == NULL || handle->window == NULL) {
        return;
    }
    SetAPen(handle->window->RPort, (ULONG)pen);
    RectFill(handle->window->RPort, 0, 0,
             (LONG)handle->window->GZZWidth - 1,
             (LONG)handle->window->GZZHeight - 1);
}

/* --- Intuition gadgets: buttons and one string field. -------------------
 *
 * Each node owns its classic `struct Gadget` and every render/label record
 * Intuition reads. The window closes before the nodes are freed, so the
 * Intuition list never points at released storage. */

static cl_gadget_node *cl_window_find_gadget(cl_window *handle, LONG id)
{
    cl_gadget_node *node;

    if (handle == NULL) {
        return NULL;
    }
    for (node = handle->gadgets; node != NULL; node = node->next) {
        if (node->id == id) {
            return node;
        }
    }
    return NULL;
}

static int cl_window_id_taken(cl_window *handle, LONG id)
{
    cl_menu_node *menu;

    if (cl_window_find_gadget(handle, id) != NULL) {
        return 1;
    }
    if (handle == NULL) {
        return 0;
    }
    for (menu = handle->menus; menu != NULL; menu = menu->next) {
        cl_menu_item_node *item;
        for (item = menu->items; item != NULL; item = item->next) {
            if (item->id == id) {
                return 1;
            }
        }
    }
    return 0;
}

static int cl_window_gadget_geometry_ok(cl_window *handle, LONG x, LONG y,
                                        LONG width, LONG height)
{
    if (handle == NULL || handle->window == NULL) {
        return 0;
    }
    if (x < 0 || y < 0 || width <= 0 || height <= 0) {
        return 0;
    }
    if (width > (LONG)handle->window->GZZWidth
        || height > (LONG)handle->window->GZZHeight) {
        return 0;
    }
    if (x > (LONG)handle->window->GZZWidth - width) {
        return 0;
    }
    if (y > (LONG)handle->window->GZZHeight - height) {
        return 0;
    }
    return 1;
}

static void cl_window_free_gadget(cl_gadget_node *node)
{
    if (node == NULL) {
        return;
    }
    if (node->string_buffer != NULL && node->string_buffer_size > 0) {
        FreeMem(node->string_buffer, node->string_buffer_size);
    }
    if (node->string_info != NULL) {
        FreeMem(node->string_info, (ULONG)sizeof *node->string_info);
    }
    if (node->box_xy != NULL) {
        FreeMem(node->box_xy, (ULONG)(10 * sizeof(WORD)));
    }
    if (node->box != NULL) {
        FreeMem(node->box, (ULONG)sizeof *node->box);
    }
    if (node->normal_image != NULL) {
        FreeMem(node->normal_image, (ULONG)sizeof *node->normal_image);
    }
    if (node->select_image != NULL) {
        FreeMem(node->select_image, (ULONG)sizeof *node->select_image);
    }
    if (node->label != NULL) {
        FreeMem(node->label, (ULONG)sizeof *node->label);
    }
    if (node->label_text != NULL) {
        FreeMem(node->label_text, CL_WINDOW_TEXT_MAX + 1);
    }
    if (node->gadget != NULL) {
        FreeMem(node->gadget, (ULONG)sizeof *node->gadget);
    }
    FreeMem(node, (ULONG)sizeof *node);
}

static void cl_window_free_gadgets(cl_window *handle)
{
    cl_gadget_node *node;

    if (handle == NULL) {
        return;
    }
    node = handle->gadgets;
    while (node != NULL) {
        cl_gadget_node *next = node->next;
        cl_window_free_gadget(node);
        node = next;
    }
    handle->gadgets = NULL;
}

static void cl_window_append_gadget(cl_window *handle, cl_gadget_node *node)
{
    cl_gadget_node **link = &handle->gadgets;

    while (*link != NULL) {
        link = &(*link)->next;
    }
    *link = node;
}

/* Append a boolean button. Returns FALSE on validation or allocation
 * failure; the caller's label is copied. */
BOOL cl_window_add_button(void *window_handle, LONG x, LONG y, LONG width,
                          LONG height, char *label, LONG id)
{
    cl_window *handle = (cl_window *)window_handle;
    cl_gadget_node *node;
    struct Gadget *gadget;
    struct Image *normal;
    struct Image *select;
    struct IntuiText *text;
    char *label_text;

    if (handle == NULL || handle->window == NULL || label == NULL || id < 1) {
        return FALSE;
    }
    if (!cl_window_gadget_geometry_ok(handle, x, y, width, height)) {
        return FALSE;
    }
    if (cl_window_id_taken(handle, id)) {
        return FALSE;
    }
    label_text =
        cl_window_copy_text(label, CL_WINDOW_TEXT_MAX, CL_WINDOW_TEXT_MAX + 1);
    if (label_text == NULL) {
        return FALSE;
    }
    node = (cl_gadget_node *)AllocMem((ULONG)sizeof *node, MEMF_CLEAR);
    if (node == NULL) {
        FreeMem(label_text, CL_WINDOW_TEXT_MAX + 1);
        return FALSE;
    }
    node->label_text = label_text;
    node->id = id;
    gadget = (struct Gadget *)AllocMem((ULONG)sizeof *gadget, MEMF_CLEAR);
    if (gadget == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->gadget = gadget;
    normal = (struct Image *)AllocMem((ULONG)sizeof *normal, MEMF_CLEAR);
    if (normal == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->normal_image = normal;
    select = (struct Image *)AllocMem((ULONG)sizeof *select, MEMF_CLEAR);
    if (select == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->select_image = select;
    text = (struct IntuiText *)AllocMem((ULONG)sizeof *text, MEMF_CLEAR);
    if (text == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->label = text;

    normal->LeftEdge = 0;
    normal->TopEdge = 0;
    normal->Width = (WORD)width;
    normal->Height = (WORD)height;
    normal->Depth = 1;
    normal->ImageData = NULL;
    normal->PlanePick = 0;
    normal->PlaneOnOff = 1;
    normal->NextImage = NULL;
    *select = *normal;
    select->PlaneOnOff = 2;

    text->FrontPen = 0;
    text->BackPen = 1;
    text->DrawMode = JAM1;
    text->LeftEdge = 0;
    text->TopEdge = 0;
    text->ITextFont = NULL;
    text->IText = (STRPTR)label_text;
    text->NextText = NULL;

    gadget->NextGadget = NULL;
    gadget->LeftEdge = (WORD)x;
    gadget->TopEdge = (WORD)y;
    gadget->Width = (WORD)width;
    gadget->Height = (WORD)height;
    gadget->Flags = GFLG_GADGIMAGE | GFLG_GADGHIMAGE;
    gadget->Activation = GACT_RELVERIFY;
    gadget->GadgetType = GTYP_BOOLGADGET;
    gadget->GadgetRender = normal;
    gadget->SelectRender = select;
    gadget->GadgetText = text;
    gadget->MutualExclude = 0;
    gadget->SpecialInfo = NULL;
    gadget->GadgetID = (UWORD)id;
    gadget->UserData = NULL;

    AddGList(handle->window, gadget, (ULONG)-1, 1, NULL);
    RefreshGList(gadget, handle->window, NULL, 1);
    cl_window_append_gadget(handle, node);
    return TRUE;
}

/* Append a string gadget. Returns FALSE on validation or allocation failure;
 * the label and initial text are copied. */
BOOL cl_window_add_string(void *window_handle, LONG x, LONG y, LONG width,
                          LONG height, char *label, char *initial,
                          LONG max_chars, LONG id)
{
    cl_window *handle = (cl_window *)window_handle;
    cl_gadget_node *node;
    struct Gadget *gadget;
    struct Border *box;
    struct IntuiText *text;
    struct StringInfo *info;
    char *label_text;
    char *string_buffer;
    WORD *box_xy;

    if (handle == NULL || handle->window == NULL || label == NULL
        || initial == NULL || id < 1) {
        return FALSE;
    }
    if (max_chars < 1 || max_chars > 64) {
        return FALSE;
    }
    if (!cl_window_gadget_geometry_ok(handle, x, y, width, height)) {
        return FALSE;
    }
    if (cl_window_id_taken(handle, id)) {
        return FALSE;
    }
    label_text =
        cl_window_copy_text(label, CL_WINDOW_TEXT_MAX, CL_WINDOW_TEXT_MAX + 1);
    if (label_text == NULL) {
        return FALSE;
    }
    string_buffer = cl_window_copy_text(initial, (ULONG)max_chars,
                                        (ULONG)max_chars + 1);
    if (string_buffer == NULL) {
        FreeMem(label_text, CL_WINDOW_TEXT_MAX + 1);
        return FALSE;
    }
    node = (cl_gadget_node *)AllocMem((ULONG)sizeof *node, MEMF_CLEAR);
    if (node == NULL) {
        FreeMem(label_text, CL_WINDOW_TEXT_MAX + 1);
        FreeMem(string_buffer, (ULONG)max_chars + 1);
        return FALSE;
    }
    node->label_text = label_text;
    node->string_buffer = string_buffer;
    node->string_buffer_size = (ULONG)max_chars + 1;
    node->id = id;
    gadget = (struct Gadget *)AllocMem((ULONG)sizeof *gadget, MEMF_CLEAR);
    if (gadget == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->gadget = gadget;
    box = (struct Border *)AllocMem((ULONG)sizeof *box, MEMF_CLEAR);
    if (box == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->box = box;
    box_xy = (WORD *)AllocMem((ULONG)(10 * sizeof(WORD)), MEMF_CLEAR);
    if (box_xy == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->box_xy = box_xy;
    text = (struct IntuiText *)AllocMem((ULONG)sizeof *text, MEMF_CLEAR);
    if (text == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->label = text;
    info = (struct StringInfo *)AllocMem((ULONG)sizeof *info, MEMF_CLEAR);
    if (info == NULL) {
        cl_window_free_gadget(node);
        return FALSE;
    }
    node->string_info = info;

    box_xy[0] = 0;
    box_xy[1] = 0;
    box_xy[2] = (WORD)(width - 1);
    box_xy[3] = 0;
    box_xy[4] = (WORD)(width - 1);
    box_xy[5] = (WORD)(height - 1);
    box_xy[6] = 0;
    box_xy[7] = (WORD)(height - 1);
    box_xy[8] = 0;
    box_xy[9] = 0;
    box->LeftEdge = 0;
    box->TopEdge = 0;
    box->FrontPen = 1;
    box->BackPen = 0;
    box->DrawMode = JAM2;
    box->Count = 5;
    box->XY = box_xy;
    box->NextBorder = NULL;

    text->FrontPen = 1;
    text->BackPen = 0;
    text->DrawMode = JAM1;
    text->LeftEdge = 0;
    text->TopEdge = 0;
    text->ITextFont = NULL;
    text->IText = (STRPTR)label_text;
    text->NextText = NULL;

    info->Buffer = (STRPTR)string_buffer;
    info->UndoBuffer = NULL;
    info->BufferPos = 0;
    info->MaxChars = (WORD)(max_chars + 1);
    info->DispPos = 0;
    info->NumChars = (WORD)strlen(string_buffer);
    info->UndoPos = 0;
    info->DispCount = 0;
    info->CLeft = 0;
    info->CTop = 0;
    info->Extension = NULL;

    gadget->NextGadget = NULL;
    gadget->LeftEdge = (WORD)x;
    gadget->TopEdge = (WORD)y;
    gadget->Width = (WORD)width;
    gadget->Height = (WORD)height;
    gadget->Flags = 0;
    /* Kickstart only sends IDCMP_GADGETUP for a string gadget that has
     * GACT_RELVERIFY set; Return otherwise deactivates the field silently.
     * GACT_IMMEDIATE keeps the field active from mouse-down. */
    gadget->Activation = GACT_IMMEDIATE | GACT_RELVERIFY;
    gadget->GadgetType = GTYP_STRGADGET;
    gadget->GadgetRender = box;
    gadget->SelectRender = box;
    gadget->GadgetText = text;
    gadget->MutualExclude = 0;
    gadget->SpecialInfo = info;
    gadget->GadgetID = (UWORD)id;
    gadget->UserData = NULL;

    AddGList(handle->window, gadget, (ULONG)-1, 1, NULL);
    RefreshGList(gadget, handle->window, NULL, 1);
    cl_window_append_gadget(handle, node);
    return TRUE;
}

/* Copy the current string field into the caller's buffer. Never trusts the
 * Intuition-edited buffer's NUL; the length comes from StringInfo.NumChars and
 * is clamped to MaxChars - 1 and the caller's capacity. */
LONG cl_window_string(void *window_handle, LONG id, APTR buffer, ULONG capacity)
{
    cl_window *handle = (cl_window *)window_handle;
    cl_gadget_node *node;
    LONG length;
    UBYTE *out = (UBYTE *)buffer;

    if (handle == NULL || buffer == NULL || capacity == 0) {
        return 0;
    }
    node = cl_window_find_gadget(handle, id);
    if (node == NULL || node->string_info == NULL) {
        return 0;
    }
    length = (LONG)node->string_info->NumChars;
    if (length < 0) {
        length = 0;
    }
    if (length > (LONG)node->string_info->MaxChars - 1) {
        length = (LONG)node->string_info->MaxChars - 1;
    }
    if ((ULONG)length > capacity) {
        length = (LONG)capacity;
    }
    memcpy(out, node->string_info->Buffer, (size_t)length);
    if ((ULONG)length < capacity) {
        out[length] = '\0';
    }
    return length;
}

/* --- Intuition menus: one classic menu strip. ---------------------------
 *
 * The window owns the menu headers and items. Every add reattaches the strip
 * so Intuition lays out the new chain; a failed attach unlinks and frees the
 * new node before the previous strip is restored. */

static cl_menu_node *cl_window_find_menu(cl_window *handle, LONG index)
{
    cl_menu_node *menu;
    LONG current = 0;

    if (handle == NULL || index < 0) {
        return NULL;
    }
    for (menu = handle->menus; menu != NULL; menu = menu->next) {
        if (current == index) {
            return menu;
        }
        current++;
    }
    return NULL;
}

static void cl_window_free_menu_item(cl_menu_item_node *node)
{
    if (node == NULL) {
        return;
    }
    if (node->label_text != NULL) {
        FreeMem(node->label_text, CL_WINDOW_TEXT_MAX + 1);
    }
    if (node->label != NULL) {
        FreeMem(node->label, (ULONG)sizeof *node->label);
    }
    if (node->item != NULL) {
        FreeMem(node->item, (ULONG)sizeof *node->item);
    }
    FreeMem(node, (ULONG)sizeof *node);
}

static void cl_window_free_menus(cl_window *handle)
{
    cl_menu_node *menu;

    if (handle == NULL) {
        return;
    }
    menu = handle->menus;
    while (menu != NULL) {
        cl_menu_node *next_menu = menu->next;
        cl_menu_item_node *item = menu->items;
        while (item != NULL) {
            cl_menu_item_node *next_item = item->next;
            cl_window_free_menu_item(item);
            item = next_item;
        }
        if (menu->title != NULL) {
            FreeMem(menu->title, CL_WINDOW_TEXT_MAX + 1);
        }
        if (menu->menu != NULL) {
            FreeMem(menu->menu, (ULONG)sizeof *menu->menu);
        }
        FreeMem(menu, (ULONG)sizeof *menu);
        menu = next_menu;
    }
    handle->menus = NULL;
}

/* Detach the strip before the menu chain is modified. Clearing an attached
 * strip after a NextMenu/NextItem change would let Intuition walk a mutating
 * list. */
static void cl_window_menu_detach(cl_window *handle)
{
    if (handle != NULL && handle->window != NULL
        && handle->window->MenuStrip != NULL) {
        ClearMenuStrip(handle->window);
    }
}

/* Return the first menu with at least one item, or NULL. Intuition does not
 * accept an empty FirstItem chain, so empty headers are skipped. */
static struct Menu *cl_window_menu_head(cl_window *handle)
{
    cl_menu_node *node;

    if (handle == NULL) {
        return NULL;
    }
    for (node = handle->menus; node != NULL; node = node->next) {
        if (node->menu->FirstItem != NULL) {
            return node->menu;
        }
    }
    return NULL;
}

/* Rebuild the Menu.NextMenu chain from the non-empty menus. */
static void cl_window_menu_link(cl_window *handle)
{
    cl_menu_node *node;
    struct Menu *previous = NULL;

    if (handle == NULL) {
        return;
    }
    for (node = handle->menus; node != NULL; node = node->next) {
        if (node->menu->FirstItem == NULL) {
            node->menu->NextMenu = NULL;
            continue;
        }
        if (previous != NULL) {
            previous->NextMenu = node->menu;
        }
        previous = node->menu;
    }
    if (previous != NULL) {
        previous->NextMenu = NULL;
    }
}

/* Attach the current chain. Only called with a detached strip. */
static BOOL cl_window_menu_set(cl_window *handle)
{
    struct Menu *head;

    if (handle == NULL || handle->window == NULL) {
        return FALSE;
    }
    head = cl_window_menu_head(handle);
    if (head == NULL) {
        return FALSE;
    }
    return SetMenuStrip(handle->window, head);
}

/* Menu geometry comes from the screen's font, which Intuition uses for the
 * menu bar and for item text with no font of its own. The padding on each
 * side of a title or label is one character width of that font, and a line
 * is the font height plus two pixels. */
static WORD cl_menu_pad(struct Screen *screen)
{
    return (WORD)screen->RastPort.TxWidth;
}

static WORD cl_menu_line(struct Screen *screen)
{
    return (WORD)(screen->RastPort.TxHeight + 2);
}

/* Pixel width of `text` in the screen's font. */
static WORD cl_menu_text_width(struct Screen *screen, const char *text, ULONG length)
{
    return (WORD)TextLength(&screen->RastPort, (STRPTR)text, length);
}

/* Widen the running label and command-key widths for one item. */
static void cl_menu_measure_item(struct Screen *screen, const cl_menu_item_node *node,
                                 WORD *label, WORD *key, BOOL *keyed)
{
    WORD width = cl_menu_text_width(screen, node->label_text,
                                    (ULONG)strlen(node->label_text));

    if (width > *label) {
        *label = width;
    }
    if ((node->item->Flags & COMMSEQ) != 0) {
        char command = (char)node->item->Command;
        width = cl_menu_text_width(screen, &command, 1);
        *keyed = TRUE;
        if (width > *key) {
            *key = width;
        }
    }
}

/* The width every item box of `menu` shares: the widest label plus the
 * padding on both sides, plus a command-key column when any item has a key.
 * The column holds Intuition's Amiga-key image (wider on a hires screen) and
 * the widest command character. `extra` is an item about to be added, or
 * NULL. */
static WORD cl_menu_item_width(struct Screen *screen, const cl_menu_node *menu,
                               const cl_menu_item_node *extra)
{
    const cl_menu_item_node *node;
    WORD label = 0;
    WORD key = 0;
    BOOL keyed = FALSE;
    WORD width;

    for (node = menu->items; node != NULL; node = node->next) {
        cl_menu_measure_item(screen, node, &label, &key, &keyed);
    }
    if (extra != NULL) {
        cl_menu_measure_item(screen, extra, &label, &key, &keyed);
    }
    width = (WORD)(label + 2 * cl_menu_pad(screen));
    if (keyed) {
        width = (WORD)(width + key
                       + ((screen->ViewPort.Modes & HIRES) != 0 ? COMMWIDTH : LOWCOMMWIDTH));
    }
    return width;
}

/* Give every item of `menu` the shared width. The strip is detached. */
static void cl_menu_set_item_widths(cl_menu_node *menu, WORD width)
{
    cl_menu_item_node *node;

    for (node = menu->items; node != NULL; node = node->next) {
        node->item->Width = width;
    }
}

/* Append a menu header. Returns its zero-based index, or -1 on failure.
 *
 * Headers sit side by side: each is its title's width plus a character width
 * of padding on each side, starting where the previous header ends, measured
 * from the bar's origin. A header that would end past the screen's width is
 * refused before anything is allocated. A header with no items is not
 * attached (Intuition does not accept a menu with an empty FirstItem chain),
 * but it keeps its place in the bar. The header is linked into the
 * Menu.NextMenu chain by the first addMenuItem call. */
LONG cl_window_add_menu(void *window_handle, char *title)
{
    cl_window *handle = (cl_window *)window_handle;
    struct Screen *screen;
    cl_menu_node *node;
    cl_menu_node *tail = NULL;
    struct Menu *menu;
    char *title_copy;
    LONG index = 0;
    WORD left = 0;
    WORD width;

    if (handle == NULL || handle->window == NULL || title == NULL) {
        return -1;
    }
    screen = handle->window->WScreen;
    for (node = handle->menus; node != NULL; node = node->next) {
        tail = node;
        left = (WORD)(node->menu->LeftEdge + node->menu->Width);
        index++;
    }
    if (strlen(title) > CL_WINDOW_TEXT_MAX) {
        return -1;
    }
    width = (WORD)(cl_menu_text_width(screen, title, (ULONG)strlen(title))
                   + 2 * cl_menu_pad(screen));
    if ((LONG)left + (LONG)width > (LONG)screen->Width) {
        return -1;
    }
    title_copy =
        cl_window_copy_text(title, CL_WINDOW_TEXT_MAX, CL_WINDOW_TEXT_MAX + 1);
    if (title_copy == NULL) {
        return -1;
    }
    node = (cl_menu_node *)AllocMem((ULONG)sizeof *node, MEMF_CLEAR);
    if (node == NULL) {
        FreeMem(title_copy, CL_WINDOW_TEXT_MAX + 1);
        return -1;
    }
    menu = (struct Menu *)AllocMem((ULONG)sizeof *menu, MEMF_CLEAR);
    if (menu == NULL) {
        FreeMem(title_copy, CL_WINDOW_TEXT_MAX + 1);
        FreeMem(node, (ULONG)sizeof *node);
        return -1;
    }
    node->menu = menu;
    node->title = title_copy;
    menu->MenuName = (STRPTR)title_copy;
    menu->Flags = MENUENABLED;
    menu->LeftEdge = left;
    menu->Width = width;
    menu->Height = cl_menu_line(screen);
    menu->FirstItem = NULL;
    menu->NextMenu = NULL;

    if (tail == NULL) {
        handle->menus = node;
    } else {
        tail->next = node;
    }
    return index;
}

/* Append a textual, enabled menu item. Returns FALSE on failure.
 *
 * Items are stacked one line apart under their header and share one width.
 * Intuition draws the menu box around the item boxes with the screen's menu
 * borders on each side, under the header at its place in the bar; an item
 * that would make that box pass the screen's right or bottom edge is refused
 * and the menu is left unchanged. */
static BOOL cl_window_add_menu_item_internal(void *window_handle,
                                            LONG menu_index, char *label,
                                            LONG id, LONG key, BOOL has_key)
{
    cl_window *handle = (cl_window *)window_handle;
    struct Screen *screen;
    cl_menu_node *menu;
    cl_menu_item_node *node;
    cl_menu_item_node *tail;
    struct MenuItem *item;
    struct IntuiText *text;
    char *label_text;
    WORD line;
    WORD top = 0;
    WORD width;

    if (handle == NULL || handle->window == NULL || label == NULL || id < 1) {
        return FALSE;
    }
    screen = handle->window->WScreen;
    line = cl_menu_line(screen);
    menu = cl_window_find_menu(handle, menu_index);
    if (menu == NULL) {
        return FALSE;
    }
    if (cl_window_id_taken(handle, id)) {
        return FALSE;
    }
    label_text =
        cl_window_copy_text(label, CL_WINDOW_TEXT_MAX, CL_WINDOW_TEXT_MAX + 1);
    if (label_text == NULL) {
        return FALSE;
    }
    node = (cl_menu_item_node *)AllocMem((ULONG)sizeof *node, MEMF_CLEAR);
    if (node == NULL) {
        FreeMem(label_text, CL_WINDOW_TEXT_MAX + 1);
        return FALSE;
    }
    node->label_text = label_text;
    node->id = id;
    item = (struct MenuItem *)AllocMem((ULONG)sizeof *item, MEMF_CLEAR);
    if (item == NULL) {
        cl_window_free_menu_item(node);
        return FALSE;
    }
    node->item = item;
    text = (struct IntuiText *)AllocMem((ULONG)sizeof *text, MEMF_CLEAR);
    if (text == NULL) {
        cl_window_free_menu_item(node);
        return FALSE;
    }
    node->label = text;

    /* Intuition fills a classic menu box with the screen's BlockPen, so the
     * label is drawn in the screen's DetailPen: the pair a screen chooses to
     * contrast, on a custom screen and on Workbench alike. */
    text->FrontPen = screen->DetailPen;
    text->BackPen = screen->BlockPen;
    text->DrawMode = JAM1;
    text->LeftEdge = cl_menu_pad(screen);
    text->TopEdge = 1;
    text->ITextFont = NULL;
    text->IText = (STRPTR)label_text;
    text->NextText = NULL;

    for (tail = menu->items; tail != NULL; tail = tail->next) {
        top = (WORD)(top + line);
    }
    item->NextItem = NULL;
    item->TopEdge = top;
    item->Height = line;
    item->Flags = ITEMTEXT | ITEMENABLED;
    if (has_key) {
        item->Flags |= COMMSEQ;
        item->Command = (BYTE)key;
    }
    item->MutualExclude = 0;
    item->ItemFill = text;
    item->SelectFill = NULL;
    item->SubItem = NULL;
    item->NextSelect = 0;

    width = cl_menu_item_width(screen, menu, node);
    if ((LONG)screen->BarHBorder + (LONG)menu->menu->LeftEdge + (LONG)width
            + 2L * (LONG)screen->MenuHBorder > (LONG)screen->Width
        || (LONG)top + (LONG)line + 2L * (LONG)screen->MenuVBorder
            > (LONG)screen->Height - ((LONG)screen->BarHeight + 1L)) {
        cl_window_free_menu_item(node);
        return FALSE;
    }

    cl_window_menu_detach(handle);
    if (menu->items == NULL) {
        menu->items = node;
        menu->menu->FirstItem = item;
    } else {
        tail = menu->items;
        while (tail->next != NULL) {
            tail = tail->next;
        }
        tail->next = node;
        tail->item->NextItem = item;
    }
    cl_menu_set_item_widths(menu, width);
    cl_window_menu_link(handle);
    if (!cl_window_menu_set(handle)) {
        if (menu->items == node) {
            menu->items = NULL;
            menu->menu->FirstItem = NULL;
        } else {
            cl_menu_item_node *previous = menu->items;
            while (previous->next != NULL && previous->next != node) {
                previous = previous->next;
            }
            if (previous->next == node) {
                previous->next = NULL;
                previous->item->NextItem = NULL;
            }
        }
        cl_menu_set_item_widths(menu, cl_menu_item_width(screen, menu, NULL));
        cl_window_menu_link(handle);
        (void)cl_window_menu_set(handle);
        cl_window_free_menu_item(node);
        return FALSE;
    }
    return TRUE;
}

BOOL cl_window_add_menu_item(void *window_handle, LONG menu_index, char *label,
                             LONG id)
{
    return cl_window_add_menu_item_internal(window_handle, menu_index, label,
                                            id, 0, FALSE);
}

BOOL cl_window_add_menu_item_key(void *window_handle, LONG menu_index,
                                 char *label, LONG id, UBYTE key)
{
    return cl_window_add_menu_item_internal(window_handle, menu_index, label,
                                            id, (LONG)key, TRUE);
}

/* Activate a string or custom gadget so the keyboard goes to it. */
BOOL cl_window_activate_gadget(void *window_handle, LONG id)
{
    cl_window *handle = (cl_window *)window_handle;
    cl_gadget_node *node;

    if (handle == NULL || handle->window == NULL) {
        return FALSE;
    }
    node = cl_window_find_gadget(handle, id);
    if (node != NULL && node->gadget != NULL) {
        return ActivateGadget(node->gadget, handle->window, NULL);
    }
    if (handle->window != NULL) {
        struct Gadget *gadget;
        for (gadget = handle->window->FirstGadget; gadget != NULL;
             gadget = gadget->NextGadget) {
            if ((LONG)gadget->GadgetID == id) {
                return ActivateGadget(gadget, handle->window, NULL);
            }
        }
    }
    return FALSE;
}

/* --- Intuition requesters, alerts, and the built-in pointer. ------------- */

/* Show a modal Yes/No requester and return TRUE for Yes. The body is copied
 * for the duration of the blocking call. */
BOOL cl_window_ask_yes_no(void *window_handle, char *body)
{
    cl_window *handle = (cl_window *)window_handle;
    struct IntuiText body_text;
    struct IntuiText yes_text;
    struct IntuiText no_text;
    char *body_copy;
    BOOL result;

    if (handle == NULL || handle->window == NULL || body == NULL) {
        return FALSE;
    }
    body_copy =
        cl_window_copy_text(body, CL_WINDOW_BODY_MAX, CL_WINDOW_BODY_MAX + 1);
    if (body_copy == NULL) {
        return FALSE;
    }

    memset(&body_text, 0, sizeof body_text);
    body_text.FrontPen = 1;
    body_text.BackPen = 0;
    body_text.DrawMode = JAM2;
    body_text.IText = (STRPTR)body_copy;

    memset(&yes_text, 0, sizeof yes_text);
    yes_text.FrontPen = 1;
    yes_text.BackPen = 0;
    yes_text.DrawMode = JAM2;
    yes_text.IText = (STRPTR) "Yes";

    memset(&no_text, 0, sizeof no_text);
    no_text.FrontPen = 1;
    no_text.BackPen = 0;
    no_text.DrawMode = JAM2;
    no_text.IText = (STRPTR) "No";

    /* The 1.3 AutoRequest uses these dimensions directly; 0,0 does not
     * auto-size (the V36 note says the parameters are ignored). The IDCMP
     * flags are 0; they are not pen flags. */
    result = AutoRequest(handle->window, &body_text, &yes_text, &no_text,
                         0, 0, 240, 40);
    FreeMem(body_copy, CL_WINDOW_BODY_MAX + 1);
    return result;
}

/* Show a modal recovery alert. The call blocks until the user clicks
 * Continue; a null or over-long body is a no-op.
 *
 * DisplayAlert takes an AlertMessage: a 16-bit x, an 8-bit y, the text, a
 * terminating NUL, and a zero continuation byte (two NULs total). The fixed
 * header places the text at (20,20). */
void cl_show_alert(char *body)
{
    char *message;
    ULONG length = 0;

    if (body == NULL) {
        return;
    }
    while (body[length] != '\0') {
        length++;
        if (length > CL_WINDOW_BODY_MAX) {
            return;
        }
    }
    /* The alert may be the program's first Intuition call, before any screen
     * or window has opened the library. Without it there is no alert. */
    if (cl_lib_open(&IntuitionBase, "intuition.library", 33) == NULL) {
        return;
    }
    message = (char *)AllocMem(CL_ALERT_MESSAGE_MAX, MEMF_CLEAR);
    if (message == NULL) {
        return;
    }
    message[0] = 0;
    message[1] = 20;
    message[2] = 20;
    memcpy(message + 3, body, length);
    /* MEMF_CLEAR leaves the text NUL at 3+length and the continuation NUL at
     * 3+length+1. */
    (void)DisplayAlert(1, (STRPTR)message, 20);
    FreeMem(message, CL_ALERT_MESSAGE_MAX);
}

/* The arrow pointer: 16 rows of two words, plane 0 then plane 1. Color 0 is
 * transparent, color 1 the white interior, and color 2 the black outline. A
 * sprite image also needs two control words before the rows and two zero
 * words after them, so the chip copy is CL_WINDOW_POINTER_BYTES (72) bytes:
 * control, the 64 bytes of rows, terminator. */
static const UWORD cl_window_pointer_template[32] = {
    0x0000, 0x8000, 0x0000, 0xC000, 0x4000, 0xA000, 0x6000, 0x9000,
    0x7000, 0x8800, 0x7800, 0x8400, 0x7C00, 0x8200, 0x7E00, 0x8100,
    0x7F00, 0x8080, 0x7F80, 0x8040, 0x7FC0, 0x8020, 0x7FE0, 0x8010,
    0x7E00, 0x81F0, 0x6C00, 0x9200, 0x4600, 0xA900, 0x0600, 0xC900,
};

/* Install or clear the built-in arrow pointer. The image is allocated in chip
 * memory on first show and kept until the window closes. */
void cl_window_set_pointer(void *window_handle, BOOL show)
{
    cl_window *handle = (cl_window *)window_handle;

    if (handle == NULL || handle->window == NULL) {
        return;
    }
    if (!show) {
        if (handle->pointer_shown) {
            ClearPointer(handle->window);
            handle->pointer_shown = 0;
        }
        return;
    }
    if (handle->pointer == NULL) {
        handle->pointer = (UWORD *)AllocMem(CL_WINDOW_POINTER_BYTES,
                                            MEMF_CHIP | MEMF_CLEAR);
        if (handle->pointer == NULL) {
            return;
        }
        memcpy(handle->pointer + 2, cl_window_pointer_template,
               sizeof cl_window_pointer_template);
    }
    SetPointer(handle->window, handle->pointer, 16, 16, 0, 0);
    handle->pointer_shown = 1;
}

/* `GetRGB32` is a Kickstart 3.0 (V39) call. The 1.3 headers do not declare
 * it, so the prototype is written here with the 3.x NDK signature; the
 * capture calls it only when graphics.library is V39 or later. */
#ifndef GetRGB32
extern VOID __stdargs GetRGB32(CONST struct ColorMap *cm, ULONG firstcolor, ULONG ncolors,
                               ULONG *table);
#endif

/* Native screen-capture format written by cl_screen_save_native:
 *
 *   0  "CSCR"
 *   4  u16 width          (big-endian)
 *   6  u16 height
 *   8  u16 depth
 *  10  u16 bytes_per_row
 *  12  palette: (1 << depth) RGB triples, 8 bits per component
 *  ..  bitplanes: depth * bytes_per_row * height bytes
 *
 * The capture stores the raw screen bitmap, so it is the native Amiga image
 * and does not depend on the host window size or emulator scaling. Keeping the
 * bitplanes instead of expanded pixels makes the file small enough to write to
 * a floppy without stalling the UI.
 *
 * The capture opens graphics itself, because a public-screen capture can be a
 * program's first library call. It waits for the blitter once before reading
 * any plane, so it holds the drawing queued before the call; other tasks can
 * still draw while the planes are written. The colours are read through
 * graphics (GetRGB32 on V39 and later, GetRGB4 before), not from the
 * ColorMap's private table, whose layout changed in Kickstart 2.0. */
BOOL cl_screen_save_native(void *screen_handle, char *path)
{
    struct Screen *screen = (struct Screen *)screen_handle;
    struct BitMap *bitmap;
    struct ColorMap *colormap;
    UBYTE header[12];
    UBYTE rgb[3];
    FILE *file;
    UWORD width;
    UWORD height;
    UWORD depth;
    UWORD bytes_per_row;
    UWORD colors;
    UWORD count;
    UWORD index;
    WORD plane;
    ULONG plane_bytes;
    BOOL ok = TRUE;

    if (screen == NULL || path == NULL) {
        return FALSE;
    }
    bitmap = &screen->BitMap;
    colormap = screen->ViewPort.ColorMap;
    if (colormap == NULL || colormap->ColorTable == NULL) {
        return FALSE;
    }
    if (screen->Width <= 0 || screen->Height <= 0) {
        return FALSE;
    }
    if (bitmap->Depth < 1 || bitmap->Depth > 8
        || bitmap->BytesPerRow == 0) {
        return FALSE;
    }
    width = (UWORD)screen->Width;
    height = (UWORD)screen->Height;
    depth = (UWORD)bitmap->Depth;
    bytes_per_row = (UWORD)bitmap->BytesPerRow;
    colors = (UWORD)(1U << depth);
    count = colormap->Count < colors ? colormap->Count : colors;
    plane_bytes = (ULONG)bytes_per_row * (ULONG)height;

    header[0] = 'C';
    header[1] = 'S';
    header[2] = 'C';
    header[3] = 'R';
    header[4] = (UBYTE)(width >> 8);
    header[5] = (UBYTE)width;
    header[6] = (UBYTE)(height >> 8);
    header[7] = (UBYTE)height;
    header[8] = (UBYTE)(depth >> 8);
    header[9] = (UBYTE)depth;
    header[10] = (UBYTE)(bytes_per_row >> 8);
    header[11] = (UBYTE)bytes_per_row;

    if (cl_lib_open(&GfxBase, "graphics.library", 33) == NULL) {
        return FALSE;
    }
    WaitBlit();
    file = fopen(path, "wb");
    if (file == NULL) {
        return FALSE;
    }
    if (fwrite(header, 1, (ULONG)sizeof header, file) != sizeof header) {
        ok = FALSE;
    }
    for (index = 0; ok && index < colors; index++) {
        if (index < count) {
            if (GfxBase->LibNode.lib_Version >= 39) {
                /* Left-justified 32-bit components; the top byte is the
                 * 8-bit value. */
                ULONG rgb32[3];
                GetRGB32(colormap, (ULONG)index, 1, rgb32);
                rgb[0] = (UBYTE)(rgb32[0] >> 24);
                rgb[1] = (UBYTE)(rgb32[1] >> 24);
                rgb[2] = (UBYTE)(rgb32[2] >> 24);
            } else {
                /* A 12-bit 0x0RGB value; each nibble scales to 8 bits. */
                ULONG color = (ULONG)GetRGB4(colormap, (LONG)index);
                rgb[0] = (UBYTE)(((color >> 8) & 0x0F) * 17);
                rgb[1] = (UBYTE)(((color >> 4) & 0x0F) * 17);
                rgb[2] = (UBYTE)((color & 0x0F) * 17);
            }
        } else {
            rgb[0] = 0;
            rgb[1] = 0;
            rgb[2] = 0;
        }
        if (fwrite(rgb, 1, 3, file) != 3) {
            ok = FALSE;
        }
    }
    for (plane = 0; ok && plane < (WORD)depth; plane++) {
        UBYTE *data = (UBYTE *)bitmap->Planes[plane];
        if (data == NULL) {
            ok = FALSE;
        } else if (fwrite(data, 1, plane_bytes, file) != plane_bytes) {
            ok = FALSE;
        }
    }
    if (fclose(file) != 0) {
        ok = FALSE;
    }
    return ok;
}


/* EVENT_* values shared with std.amiga.intuition. */
#define CL_EVENT_NONE 0
#define CL_EVENT_CLOSE 1
#define CL_EVENT_GADGET 2
#define CL_EVENT_MENU 3
#define CL_EVENT_MOUSE 4
#define CL_EVENT_KEY 5
#define CL_EVENT_ACTIVE 6
#define CL_EVENT_INACTIVE 7
#define CL_EVENT_REFRESH 8
#define CL_EVENT_RESIZE 9

/* Resolve a gadget IAddress to the caller's id. */
static LONG cl_window_gadget_id(cl_window *handle, APTR address)
{
    cl_gadget_node *node;
    struct Gadget *gadget;

    if (handle == NULL) {
        return 0;
    }
    for (node = handle->gadgets; node != NULL; node = node->next) {
        if ((APTR)node->gadget == address) {
            return node->id;
        }
    }
    /* gadtools and BOOPSI gadgets are ordinary public Gadget nodes. Compare
     * the address before reading GadgetID so a removed node is never
     * dereferenced. */
    for (gadget = handle->window == NULL ? NULL : handle->window->FirstGadget;
         gadget != NULL; gadget = gadget->NextGadget) {
        if ((APTR)gadget == address) {
            return (LONG)gadget->GadgetID;
        }
    }
    return 0;
}

/* Resolve a menu number to the caller's item id. */
static LONG cl_window_menu_id(cl_window *handle, ULONG code)
{
    struct MenuItem *item;
    cl_menu_node *menu;

    if (handle == NULL || handle->window == NULL
        || handle->window->MenuStrip == NULL) {
        return 0;
    }
    if ((UWORD)code == MENUNULL) {
        return 0;
    }
    item = ItemAddress(handle->window->MenuStrip, code);
    if (item == NULL) {
        return 0;
    }
    for (menu = handle->menus; menu != NULL; menu = menu->next) {
        cl_menu_item_node *node;
        for (node = menu->items; node != NULL; node = node->next) {
            if (node->item == item) {
                return node->id;
            }
        }
    }
    return 0;
}

/* Copy one IntuiMessage into the wrapper's last_event. Returns false when the
 * class is not part of the published event set (the caller replies and skips
 * it). */
static bool cl_window_fill_event(cl_window *handle, struct IntuiMessage *msg)
{
    memset(&handle->last_event, 0, sizeof handle->last_event);
    handle->last_event.code = (LONG)msg->Code;
    handle->last_event.qualifier = msg->Qualifier;
    handle->last_event.mouse_x = (LONG)handle->window->GZZMouseX;
    handle->last_event.mouse_y = (LONG)handle->window->GZZMouseY;

    switch (msg->Class) {
    case IDCMP_CLOSEWINDOW:
        handle->last_event.kind = CL_EVENT_CLOSE;
        return true;
    case IDCMP_GADGETUP:
        handle->last_event.kind = CL_EVENT_GADGET;
        handle->last_event.gadget =
            cl_window_gadget_id(handle, msg->IAddress);
        return true;
    case IDCMP_MENUPICK:
        handle->last_event.kind = CL_EVENT_MENU;
        handle->last_event.menu =
            cl_window_menu_id(handle, (ULONG)msg->Code);
        return true;
    case IDCMP_MOUSEBUTTONS:
        handle->last_event.kind = CL_EVENT_MOUSE;
        return true;
    case IDCMP_RAWKEY:
    case IDCMP_VANILLAKEY:
        handle->last_event.kind = CL_EVENT_KEY;
        return true;
    case IDCMP_ACTIVEWINDOW:
        handle->last_event.kind = CL_EVENT_ACTIVE;
        return true;
    case IDCMP_INACTIVEWINDOW:
        handle->last_event.kind = CL_EVENT_INACTIVE;
        return true;
    case IDCMP_NEWSIZE:
        handle->last_event.kind = CL_EVENT_RESIZE;
        return true;
    default:
        return false;
    }
}

/* Wait for (or poll) one event. Every message is copied to last_event and
 * replied before returning. A refresh message is always acknowledged here
 * with BeginRefresh and EndRefresh: BeginRefresh locks the screen's layers,
 * so it must never stay in effect while program code runs, which may open a
 * window or requester or wait. A fixed window's refresh is then skipped; a
 * sizable window's is delivered as a request to redraw its contents. */
BOOL cl_window_next_event(void *window_handle, BOOL wait)
{
    cl_window *handle = (cl_window *)window_handle;
    struct IntuiMessage *msg;

    if (handle == NULL || handle->window == NULL
        || handle->window->UserPort == NULL) {
        return false;
    }
    for (;;) {
        if (wait) {
            cl_wait_port_or_break(handle->window->UserPort);
        }
        msg = (struct IntuiMessage *)GetMsg(handle->window->UserPort);
        if (msg == NULL) {
            return false;
        }
        if (msg->Class == IDCMP_REFRESHWINDOW) {
            BeginRefresh(handle->window);
            EndRefresh(handle->window, TRUE);
            if (handle->sizable) {
                (void)cl_window_fill_event(handle, msg);
                handle->last_event.kind = CL_EVENT_REFRESH;
                ReplyMsg((struct Message *)msg);
                return true;
            }
            ReplyMsg((struct Message *)msg);
            continue;
        }
        if (!cl_window_fill_event(handle, msg)) {
            ReplyMsg((struct Message *)msg);
            continue;
        }
        ReplyMsg((struct Message *)msg);
        return true;
    }
}

/* Event field accessors. Null-safe; an invalid window reads as zero. */
LONG cl_window_event_kind(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;
    return handle == NULL ? 0 : handle->last_event.kind;
}

LONG cl_window_event_code(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;
    return handle == NULL ? 0 : handle->last_event.code;
}

UWORD cl_window_event_qualifier(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;
    return handle == NULL ? 0 : handle->last_event.qualifier;
}

LONG cl_window_event_mouse_x(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;
    return handle == NULL ? 0 : handle->last_event.mouse_x;
}

LONG cl_window_event_mouse_y(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;
    return handle == NULL ? 0 : handle->last_event.mouse_y;
}

LONG cl_window_event_gadget(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;
    return handle == NULL ? 0 : handle->last_event.gadget;
}

LONG cl_window_event_menu(void *window_handle)
{
    const cl_window *handle = (const cl_window *)window_handle;
    return handle == NULL ? 0 : handle->last_event.menu;
}

/* One message with a small integer payload the acceptance programs can read.
 * The embedded `struct Message` must stay first so exec's list nodes and the
 * reply path see an ordinary message.
 *
 * While the program holds the message (unsent, or fetched back) `res` records
 * it. Between `putMsg` and the `getMsg` that returns it, a port owns it
 * instead: it is unrecorded and linked into the in-flight list. */
typedef struct cl_message {
    struct Message msg;
    LONG payload;
    cl_res res;
    struct cl_message *flight_prev;
    struct cl_message *flight_next;
} cl_message;

/* The program's own messages currently owned by a port, newest first. */
static cl_message *cl_flight_head;

/* Add an own message to the in-flight list. */
static void cl_flight_add(cl_message *message)
{
    message->flight_prev = NULL;
    message->flight_next = cl_flight_head;
    if (cl_flight_head != NULL) {
        cl_flight_head->flight_prev = message;
    }
    cl_flight_head = message;
}

/* Remove an own message from the in-flight list. */
static void cl_flight_remove(cl_message *message)
{
    if (message->flight_prev != NULL) {
        message->flight_prev->flight_next = message->flight_next;
    } else {
        cl_flight_head = message->flight_next;
    }
    if (message->flight_next != NULL) {
        message->flight_next->flight_prev = message->flight_prev;
    }
    message->flight_prev = NULL;
    message->flight_next = NULL;
}

/* The in-flight own message at `pointer`, or NULL. Only pointers are compared,
 * so a foreign message is never read as a `cl_message`. */
static cl_message *cl_flight_find(const void *pointer)
{
    cl_message *message;

    for (message = cl_flight_head; message != NULL;
         message = message->flight_next) {
        if ((const void *)message == pointer) {
            return message;
        }
    }
    return NULL;
}

void cl_free_message(void *message_handle);
static void cl_release_msg_port(void *handle);

/* True when `node` is queued on `port`. The caller holds Forbid. */
static int cl_port_holds(struct MsgPort *port, struct Node *node)
{
    struct Node *queued;

    for (queued = port->mp_MsgList.lh_Head; queued->ln_Succ != NULL;
         queued = queued->ln_Succ) {
        if (queued == node) {
            return 1;
        }
    }
    return 0;
}

/* True when `node` is queued on a port the program still owns. The caller
 * holds Forbid. */
int cl_own_ports_hold(struct Node *node)
{
    cl_res *record;

    for (record = cl_res_head; record != NULL; record = record->next) {
        if (record->release == cl_release_msg_port &&
            cl_port_holds((struct MsgPort *)record->handle, node)) {
            return 1;
        }
    }
    return 0;
}

/* Keeps a helper a real function in GCC builds. A helper that is only linked
 * into the programs that need it is checked by its symbol in a release image;
 * inlined into its callers, it would leave no symbol behind. */
#if defined(__GNUC__)
#define CL_NOINLINE __attribute__((noinline))
#else
#define CL_NOINLINE
#endif

/* Call `visit` with each live record's handle whose release function is
 * `release`, oldest first. The next record is read before each call, so
 * `visit` may remove the record it is given. Freeing a region and closing a
 * guide use it to find the layers and messages that still borrow from them;
 * a program that frees neither does not link it. */
CL_NOINLINE void cl_res_each(void (*release)(void *handle),
                 void (*visit)(void *handle, void *context), void *context)
{
    cl_res *record;
    cl_res *next;

    for (record = cl_res_head; record != NULL; record = next) {
        next = record->next;
        if (record->release == release) {
            visit(record->handle, context);
        }
    }
}

/* True when `message` is queued on a port the program still owns. The caller
 * holds Forbid. */
static int cl_own_port_holds(cl_message *message)
{
    return cl_own_ports_hold(&message->msg.mn_Node);
}

/* Ports that must outlive the program: a message it sent through another
 * module (an ARexx packet) names one as its reply port while a foreign task
 * still holds that message. A full set keeps every port, which leaks but
 * never frees a port a foreign task may reply to. */
#define CL_KEPT_PORTS_MAX 8
static struct MsgPort *cl_kept_ports[CL_KEPT_PORTS_MAX];
static ULONG cl_kept_count;
static UBYTE cl_kept_overflow;

/* True when the exit must leave `port` allocated. */
static int cl_port_kept(struct MsgPort *port);

/* Keep `port` allocated at exit. The exit release of the message that still
 * needs it calls this, which runs before the port's own release because the
 * message was sent after the port was created. */
void cl_port_keep(struct MsgPort *port)
{
    if (port == NULL || (!cl_kept_overflow && cl_port_kept(port))) {
        return;
    }
    if (cl_kept_count < CL_KEPT_PORTS_MAX) {
        cl_kept_ports[cl_kept_count++] = port;
    } else {
        cl_kept_overflow = 1;
    }
}

/* Set by a module whose foreign messages need a result before the exit
 * replies them (an ARexx command that never ran must report a failure). */
static void (*cl_exit_reply_filter)(struct Message *message);

/* True when the exit must leave `port` allocated. */
static int cl_port_kept(struct MsgPort *port)
{
    ULONG index;

    if (cl_kept_overflow) {
        return 1;
    }
    for (index = 0; index < cl_kept_count; index++) {
        if (cl_kept_ports[index] == port) {
            return 1;
        }
    }
    return 0;
}

/* The exit release of a port. Own messages queued on it are freed first: the
 * program owns both ends, so nobody else can reply them. An own message queued
 * on another port the program still owns, whose reply port is this one, is
 * freed for the same reason. Every foreign message still queued goes back to
 * its sender, which frees it (Workbench also unlocks the icons an AppMessage
 * carried). Any own message that names this port as its reply port and is
 * held by a foreign task may still be replied, so that port stays allocated,
 * as does a port another module kept. A kept port is taken out of the public
 * list and stops signalling, because its task is about to end. */
static void cl_release_msg_port(void *handle)
{
    struct MsgPort *port = (struct MsgPort *)handle;
    struct Node *node;
    struct Node *next;
    struct Message *foreign;
    cl_message *message;
    cl_message *following;
    int keep = 0;

    Forbid();
    for (node = port->mp_MsgList.lh_Head; node->ln_Succ != NULL; node = next) {
        next = node->ln_Succ;
        message = cl_flight_find(node);
        if (message != NULL) {
            Remove(node);
            cl_flight_remove(message);
            FreeMem(message, (ULONG)sizeof *message);
        }
    }
    for (message = cl_flight_head; message != NULL; message = following) {
        following = message->flight_next;
        if (message->msg.mn_ReplyPort != port) {
            continue;
        }
        if (cl_own_port_holds(message)) {
            Remove(&message->msg.mn_Node);
            cl_flight_remove(message);
            FreeMem(message, (ULONG)sizeof *message);
        } else {
            keep = 1;
        }
    }
    while ((foreign = GetMsg(port)) != NULL) {
        if (foreign->mn_Node.ln_Type == NT_MESSAGE &&
            foreign->mn_ReplyPort != NULL && foreign->mn_ReplyPort != port) {
            if (cl_exit_reply_filter != NULL) {
                cl_exit_reply_filter(foreign);
            }
            ReplyMsg(foreign);
        }
    }
    keep = keep || cl_port_kept(port);
    if (keep) {
        if (port->mp_Node.ln_Name != NULL) {
            RemPort(port);
        }
        port->mp_Flags = PA_IGNORE;
        port->mp_SigTask = NULL;
        FreeSignal((LONG)port->mp_SigBit);
    } else {
        /* Still under Forbid, so no sender can find a public port between
         * the drain and its removal. */
        cl_port_delete(port);
    }
    Permit();
}

/* Record a new port, deleting it again when it cannot be recorded. */
static void *cl_msg_port_recorded(struct MsgPort *port)
{
    if (port != NULL && !cl_res_track(cl_release_msg_port, port)) {
        cl_port_delete(port);
        return NULL;
    }
    return (void *)port;
}

/* Create a private message port, or NULL when the system is out of signals or
 * memory. */
void *cl_create_msg_port(void)
{
    /* The 1.3-compatible private-port constructor. Passing a null name keeps
     * the port private, matching CreateMsgPort's semantics. */
    return cl_msg_port_recorded(cl_port_new(NULL, 0));
}

/* Create a public named message port, or NULL for a null/empty name or an
 * allocation failure. The port does not copy the name: the caller keeps the
 * string alive until the port is deleted. */
void *cl_create_public_port(char *name)
{
    if (name == NULL || name[0] == '\0') {
        return NULL;
    }
    return cl_msg_port_recorded(cl_port_new((char *)name, 0));
}

/* Delete a private message port. Null-safe; the caller has already drained it. */
void cl_delete_msg_port(void *port_handle)
{
    struct MsgPort *port = (struct MsgPort *)port_handle;
    if (port != NULL) {
        cl_res_untrack(cl_release_msg_port, port);
        cl_port_delete(port);
    }
}

/* Allocate a message whose reply port is `reply_handle`, with `payload` carried
 * alongside the exec message header. Returns NULL on allocation failure. */
void *cl_create_message(void *reply_handle, LONG payload)
{
    cl_message *message =
        (cl_message *)AllocMem(sizeof *message, MEMF_PUBLIC | MEMF_CLEAR);
    if (message == NULL) {
        return NULL;
    }
    message->msg.mn_Node.ln_Type = NT_MESSAGE;
    message->msg.mn_Length = sizeof *message;
    message->msg.mn_ReplyPort = (struct MsgPort *)reply_handle;
    message->payload = payload;
    if (!cl_res_add(&message->res, cl_free_message, message)) {
        FreeMem(message, sizeof *message);
        return NULL;
    }
    return message;
}

/* Read the payload of a message created by `cl_create_message`. */
LONG cl_message_payload(void *message_handle)
{
    return ((const cl_message *)message_handle)->payload;
}

/* Queue `message_handle` on `port_handle` and wake the port owner. The port
 * owns the message from here until `cl_get_msg` returns it. */
void cl_put_msg(void *port_handle, void *message_handle)
{
    cl_message *message = (cl_message *)message_handle;

    cl_res_remove(&message->res);
    cl_flight_add(message);
    PutMsg((struct MsgPort *)port_handle, &message->msg);
}

/* The signal mask that wakes the owner of `port_handle`. */
ULONG cl_signals(void *port_handle)
{
    const struct MsgPort *port = (const struct MsgPort *)port_handle;
    return 1UL << port->mp_SigBit;
}

/* Wait for any signal in `mask`, returning the bits that arrived. */
ULONG cl_wait_signals(ULONG mask)
{
    /* A caller that asks for the break bit gets it back like any other. */
    if ((mask & SIGBREAKF_CTRL_C) != 0) {
        return Wait(mask);
    }
    return cl_wait_or_break(mask);
}

/* The exit release of a fetched message another task sent: reply it, so the
 * sender gets it back. A message without a reply port is left untouched. */
static void cl_release_foreign_message(void *handle)
{
    struct Message *message = (struct Message *)handle;

    if (message->mn_ReplyPort != NULL) {
        ReplyMsg(message);
    }
}

/* Take the next message from `port_handle`, or NULL when the queue is empty.
 * One of the program's own messages leaves the in-flight list and is recorded
 * through its own node again; any other message gets a side record. A message
 * that cannot be recorded is handed back and NULL is returned. */
void *cl_get_msg(void *port_handle)
{
    struct Message *message = GetMsg((struct MsgPort *)port_handle);
    cl_message *own;

    if (message == NULL) {
        return NULL;
    }
    own = cl_flight_find(message);
    if (own != NULL) {
        cl_flight_remove(own);
        if (!cl_res_add(&own->res, cl_free_message, own)) {
            FreeMem(own, (ULONG)sizeof *own);
            return NULL;
        }
        return own;
    }
    if (!cl_res_track(cl_release_foreign_message, message)) {
        cl_release_foreign_message(message);
        return NULL;
    }
    return message;
}

/* Reply a fetched message to its reply port. A message without a reply port is
 * left untouched; the wrapper's contract requires one. Replying one of the
 * program's own messages hands it back to a port, so it rejoins the in-flight
 * list. Every fetched message is recorded one way or the other, so a message
 * with no side record is one of the program's own. */
void cl_reply_msg(void *message_handle)
{
    struct Message *message = (struct Message *)message_handle;
    cl_message *own;

    if (message == NULL) {
        return;
    }
    if (cl_res_untrack(cl_release_foreign_message, message)) {
        cl_release_foreign_message(message);
        return;
    }
    if (message->mn_ReplyPort == NULL) {
        return;
    }
    own = (cl_message *)message;
    cl_res_remove(&own->res);
    cl_flight_add(own);
    ReplyMsg(message);
}

/* Release a message that has returned through its reply port. Do not call this
 * on a message still owned by another task. */
void cl_free_message(void *message_handle)
{
    cl_message *message = (cl_message *)message_handle;

    if (message != NULL) {
        cl_res_remove(&message->res);
        FreeMem(message, sizeof *message);
    }
}

/* Release a fetched message that has returned through its reply port. The
 * typed wrapper uses this only for a message this program created; a foreign
 * message passed here breaks that contract, and it is only unrecorded so the
 * exit release never replies freed memory. */
void cl_release_message(void *message_handle)
{
    if (message_handle == NULL) {
        return;
    }
    if (cl_res_untrack(cl_release_foreign_message, message_handle)) {
        FreeMem(message_handle, sizeof(cl_message));
        return;
    }
    cl_free_message(message_handle);
}

/* ------------------------------------------------------------------------- */
/* Exec worker tasks.                                                        */
/*                                                                           */
/* A task is a plain Exec task at priority -1, not a DOS process. The worker  */
/* runs the capture-less callback, signals the parent, and parks in Wait(0). */
/* The parent removes it with Forbid/RemTask/Permit (the pre-V36 workaround)  */
/* before freeing the record and the join signal.                            */
/* ------------------------------------------------------------------------- */

#define CL_TASK_MAGIC 0x434C544BUL /* "CLTK" */
#define CL_TASK_STACK_MIN 4096UL
#define CL_TASK_STACK_MAX 65536UL

typedef struct cl_task {
    ULONG magic;
    struct Task *task;
    struct Task *parent;
    cl_handler_fn entry;
    BYTE signal_bit;
    int joined;
    LONG result;
    struct cl_task *next_worker;  /* the worker list, newest first */
    /* A fault the worker recorded instead of exiting. The worker writes these
     * under Forbid, so the parent, which runs at a higher priority and may
     * read them at exit without waiting, sees all of them or none. */
    UBYTE fault_kind;
    UBYTE fault_reported;
    UBYTE removed;
    const char *fault_code;
    const unsigned char *fault_message;
    unsigned long fault_len;
} cl_task;

/* Every worker not yet joined, so the exit can remove them and a faulting
 * worker can find its own record. Changed only under Forbid. */
static cl_task *cl_worker_head;

/* Take a record off the worker list. */
static void cl_worker_unlink(cl_task *record)
{
    cl_task **link;

    Forbid();
    for (link = &cl_worker_head; *link != NULL; link = &(*link)->next_worker) {
        if (*link == record) {
            *link = record->next_worker;
            break;
        }
    }
    Permit();
}

/* A fault on a worker task: record it, wake the parent, and park. The walk
 * runs under Forbid because the higher-priority parent could otherwise join
 * and free a record mid-walk; tc_UserData is never read, so a foreign task
 * that faults here is never mistaken for a worker. A task not on the list
 * returns to the normal fault path. */
static void cl_worker_fault(UBYTE kind, const char *code,
                            const unsigned char *message, unsigned long len)
{
    struct Task *self = FindTask(NULL);
    cl_task *record;

    Forbid();
    for (record = cl_worker_head; record != NULL; record = record->next_worker) {
        if (record->task == self) {
            record->fault_code = code;
            record->fault_message = message;
            record->fault_len = len;
            record->fault_kind = kind;
            break;
        }
    }
    Permit();
    if (record == NULL) {
        return;
    }
    /* The parent frees this record only after the signal below or at exit,
     * where it removes this task first. */
    Signal(record->parent, 1UL << record->signal_bit);
    Wait(0);
}

/* Print a worker's recorded fault exactly as the fault path of the main task
 * would. The text stays valid until the worker is removed. */
static void cl_worker_print_fault(const cl_task *record)
{
    if (record->fault_kind == CL_FAULT_TRAP) {
        cl_write_fault_line(record->fault_code,
                            (const char *)record->fault_message);
    } else {
        fwrite("panic: ", 1, 7, stdout);
        if (record->fault_len > 0) {
            fwrite(record->fault_message, 1, (size_t)record->fault_len, stdout);
        }
        fwrite("\n", 1, 1, stdout);
    }
    fflush(stdout);
}

/* The C entry point Exec calls. The record is in tc_UserData; the worker
 * signals the parent after the Clorraine callback returns, then waits for the
 * parent to remove it. */
static void cl_task_entry(void)
{
    struct Task *self = FindTask(NULL);
    cl_task *record = (cl_task *)self->tc_UserData;

    if (record != NULL && record->magic == CL_TASK_MAGIC &&
        record->entry != NULL) {
        record->entry();
    }
    if (record != NULL && record->magic == CL_TASK_MAGIC) {
        Signal(record->parent, 1UL << record->signal_bit);
    }
    Wait(0);
}

/* Wait for the worker, remove it, and free the signal and record. The
 * Forbid/Permit pair is required on Kickstart 1.3 because removing another
 * task created by CreateTask has a pre-V36 crash risk without it. A worker
 * that recorded a fault instead has its fault line printed here as the
 * program's own, and the program exits with 20; the exit removes the parked
 * worker. */
static LONG cl_task_join_record(cl_task *record)
{
    LONG result;

    if (record == NULL || record->magic != CL_TASK_MAGIC) {
        return 0;
    }
    if (!record->joined) {
        ULONG received = Wait((1UL << record->signal_bit) | cl_break_mask());

        /* A fault the worker recorded wins over a break; otherwise a break
         * leaves, and the exit removes the worker. */
        if ((received & cl_break_mask()) != 0 &&
            record->fault_kind == CL_FAULT_NONE) {
            cl_break_exit();
        }
        record->joined = 1;
        if (record->fault_kind != CL_FAULT_NONE) {
            /* Report the worker's fault as the parent's own. The worker stays
             * parked on the list, so the exit removes it after this line is
             * printed; marking it reported first keeps a nested exit from
             * printing it twice. */
            record->fault_reported = 1;
            cl_worker_print_fault(record);
            exit(20);
        }
        record->removed = 1;
        Forbid();
        RemTask(record->task);
        Permit();
        FreeSignal(record->signal_bit);
    }
    result = record->result;
    cl_worker_unlink(record);
    record->magic = 0;
    FreeMem(record, (ULONG)sizeof *record);
    return result;
}

/* Start a worker task. Returns NULL on a null callback, an out-of-range stack,
 * an allocation failure, or when the exit hook that removes unjoined workers
 * cannot be installed; every partial allocation is released. */
void *cl_create_task(cl_handler_fn entry, ULONG stack_size)
{
    cl_task *record;
    BYTE signal_bit;
    struct Task *parent;
    struct Task *task;

    if (entry == NULL || stack_size < CL_TASK_STACK_MIN ||
        stack_size > CL_TASK_STACK_MAX || !cl_exit_hook_install()) {
        return NULL;
    }
    parent = FindTask(NULL);
    /* The worker starts at priority -1. A creator at a lower priority could
     * run the worker before the record is published, so reject it. */
    if (parent == NULL || parent->tc_Node.ln_Pri < 0) {
        return NULL;
    }
    record = (cl_task *)AllocMem((ULONG)sizeof *record,
                                 MEMF_PUBLIC | MEMF_CLEAR);
    if (record == NULL) {
        return NULL;
    }
    signal_bit = AllocSignal(-1);
    if (signal_bit < 0) {
        FreeMem(record, (ULONG)sizeof *record);
        return NULL;
    }
    record->magic = CL_TASK_MAGIC;
    record->parent = parent;
    record->entry = entry;
    record->signal_bit = signal_bit;
    task = CreateTask((STRPTR)"clorraine.worker", -1,
                      (APTR)cl_task_entry, stack_size);
    if (task == NULL) {
        FreeSignal(signal_bit);
        FreeMem(record, (ULONG)sizeof *record);
        return NULL;
    }
    record->task = task;
    task->tc_UserData = record;
    /* The worker runs at a lower priority, so it cannot fault before it is
     * on the list. */
    Forbid();
    record->next_worker = cl_worker_head;
    cl_worker_head = record;
    Permit();
    cl_worker_fault_fn = cl_worker_fault;
    return record;
}

/* Store the current worker's result. A task not created by this module has a
 * different (or null) tc_UserData, so the magic check makes this a no-op. */
void cl_task_result(LONG value)
{
    struct Task *self = FindTask(NULL);
    cl_task *record = (cl_task *)self->tc_UserData;

    if (record != NULL && record->magic == CL_TASK_MAGIC) {
        record->result = value;
    }
}

/* Join a worker and return its result. The handle is consumed. */
LONG cl_join_task(void *handle)
{
    return cl_task_join_record((cl_task *)handle);
}

/* The generated drop for an unjoined task. */
void cl_task_free(void *handle)
{
    (void)cl_task_join_record((cl_task *)handle);
}

/* ------------------------------------------------------------------------- */
/* Exec libraries and generic devices.                                       */
/*                                                                           */
/* A device handle owns one IOStdReq and one private reply port. The reply   */
/* port is required for DoIO/SendIO/WaitIO; the request must have it before  */
/* OpenDevice. The console helper fills io_Data/io_Length from the caller's  */
/* Intuition window because console.device is bound to a window.             */
/* ------------------------------------------------------------------------- */

/* The exit release of a library the program opened. */
static void cl_release_library(void *handle)
{
    CloseLibrary((struct Library *)handle);
}

/* Open a library at or above `version`; a null name is rejected. The
 * `Library` handle maps to `struct Library *` in the FFI contract table, so
 * these signatures use that type rather than `void *`. */
struct Library *cl_open_library(char *name, UWORD version)
{
    struct Library *library;

    if (name == NULL) {
        return NULL;
    }
    library = OpenLibrary((STRPTR)name, version);
    if (library != NULL && !cl_res_track(cl_release_library, library)) {
        CloseLibrary(library);
        return NULL;
    }
    return library;
}

/* Close a library exactly once; null-safe. */
void cl_close_library(struct Library *library)
{
    if (library != NULL) {
        cl_res_untrack(cl_release_library, library);
        CloseLibrary(library);
    }
}

/* The library's major version, or 0 for a null handle. */
UWORD cl_library_version(struct Library *library)
{
    return library == NULL ? 0 : library->lib_Version;
}

/* The library's minor revision, or 0 for a null handle. */
UWORD cl_library_revision(struct Library *library)
{
    return library == NULL ? 0 : library->lib_Revision;
}

typedef struct cl_device {
    struct IOStdReq request;
    struct MsgPort *port;
    APTR buffer;             /* device-owned asynchronous buffer */
    ULONG buffer_length;
    APTR bounce;             /* chip copy of a synchronous buffer */
    ULONG bounce_length;
    cl_window *window_ref;   /* console window reference, or NULL */
    int pending;
    int raw_dma;             /* trackdisk.device: raw commands DMA into io_Data */
    cl_res res;              /* recorded once the device is open */
} cl_device;

/* Devices that need a request larger than IOStdReq. They keep their typed
 * modules; the generic handle must not open them with a short request. */
static int cl_device_is_extended(const char *name)
{
    static const char *const names[] = {
        "audio.device",
        "timer.device",
        "serial.device",
        "parallel.device",
        "clipboard.device",
        "narrator.device",
    };
    unsigned int index;

    for (index = 0; index < sizeof names / sizeof names[0]; index++) {
        if (strcmp(name, names[index]) == 0) {
            return 1;
        }
    }
    return 0;
}

/* Allocate a cleared device handle and its reply port. Every failure releases
 * the partial allocation. */
static cl_device *cl_device_alloc(void)
{
    cl_device *device =
        (cl_device *)AllocMem((ULONG)sizeof *device,
                              MEMF_PUBLIC | MEMF_CLEAR);

    if (device == NULL) {
        return NULL;
    }
    device->port = cl_port_new(NULL, 0);
    if (device->port == NULL) {
        FreeMem(device, (ULONG)sizeof *device);
        return NULL;
    }
    device->request.io_Message.mn_ReplyPort = device->port;
    return device;
}

/* Release the device-owned asynchronous buffer, if any. */
static void cl_device_free_buffer(cl_device *device)
{
    if (device != NULL && device->buffer != NULL) {
        FreeMem(device->buffer, device->buffer_length);
        device->buffer = NULL;
        device->buffer_length = 0;
    }
}

/* Release a handle whose OpenDevice failed. The device is not open, so this
 * must not call CloseDevice. */
static void cl_device_discard(cl_device *device)
{
    cl_window *window;

    if (device == NULL) {
        return;
    }
    if (device->pending) {
        (void)AbortIO((struct IORequest *)&device->request);
        (void)WaitIO((struct IORequest *)&device->request);
        device->pending = 0;
    }
    window = device->window_ref;
    cl_device_free_buffer(device);
    if (device->port != NULL) {
        cl_port_delete(device->port);
    }
    FreeMem(device, (ULONG)sizeof *device);
    cl_window_release(window);
}

/* Abort a pending request and close the device. A chip bounce buffer that a
 * break left behind is freed once the request has been reaped. */
static void cl_device_close(cl_device *device)
{
    cl_window *window;

    if (device == NULL) {
        return;
    }
    cl_res_remove(&device->res);
    if (device->pending) {
        (void)AbortIO((struct IORequest *)&device->request);
        (void)WaitIO((struct IORequest *)&device->request);
        device->pending = 0;
    }
    if (device->bounce != NULL) {
        FreeMem(device->bounce, device->bounce_length);
        device->bounce = NULL;
        device->bounce_length = 0;
    }
    if (device->request.io_Device != NULL) {
        CloseDevice((struct IORequest *)&device->request);
    }
    window = device->window_ref;
    cl_device_free_buffer(device);
    if (device->port != NULL) {
        cl_port_delete(device->port);
    }
    FreeMem(device, (ULONG)sizeof *device);
    cl_window_release(window);
}

/* The exit release of an open device. */
static void cl_release_device(void *handle)
{
    cl_device_close((cl_device *)handle);
}

/* Record an open device, closing it again when it cannot be recorded. */
static void *cl_device_recorded(cl_device *device)
{
    if (!cl_res_add(&device->res, cl_release_device, device)) {
        cl_device_close(device);
        return NULL;
    }
    return device;
}

/* Open a generic device with one IOStdReq. Extended-request devices are
 * rejected because their typed modules own the larger request. */
void *cl_open_device(char *name, LONG unit, ULONG flags)
{
    cl_device *device;

    if (name == NULL || unit < 0 || unit > 255 ||
        cl_device_is_extended(name)) {
        return NULL;
    }
    device = cl_device_alloc();
    if (device == NULL) {
        return NULL;
    }
    if (OpenDevice((STRPTR)name, (ULONG)unit,
                   (struct IORequest *)&device->request, flags) != 0) {
        cl_device_discard(device);
        return NULL;
    }
    /* trackdisk's raw commands DMA straight into io_Data on every Kickstart,
     * and DMA reaches only chip memory. Command numbers are per device, so
     * the device is recognised by name. */
    device->raw_dma = strcmp(name, "trackdisk.device") == 0;
    return cl_device_recorded(device);
}

/* trackdisk.device's raw-transfer commands, TD_RAWREAD (16) and TD_RAWWRITE
 * (17), and the extended-command bit (TDF_EXTCOM) of their ETD_ forms. They
 * are spelled here rather than through devices/trackdisk.h, whose many names
 * would otherwise join the runtime's reserved C names. */
#define CL_TD_RAWREAD 16
#define CL_TD_RAWWRITE 17
#define CL_TDF_EXTCOM 0x8000

/* True for a trackdisk raw-transfer command, which bypasses the device's own
 * chip-memory copy. */
static int cl_device_command_is_raw(const cl_device *device)
{
    UWORD command = (UWORD)(device->request.io_Command & ~CL_TDF_EXTCOM);
    return device->raw_dma && (command == CL_TD_RAWREAD || command == CL_TD_RAWWRITE);
}

/* Open console.device on an Intuition window. The window is refcounted: closing
 * the Window handle while the console is open defers the actual close until the
 * device closes. */
void *cl_open_console(void *window_handle, UBYTE unit)
{
    cl_window *window = (cl_window *)window_handle;
    cl_device *device;

    if (window == NULL || window->window == NULL) {
        return NULL;
    }
    device = cl_device_alloc();
    if (device == NULL) {
        return NULL;
    }
    device->window_ref = window;
    window->console_refs++;
    device->request.io_Data = (APTR)window->window;
    device->request.io_Length = (ULONG)sizeof(struct Window);
    if (OpenDevice((STRPTR)"console.device", (ULONG)unit,
                   (struct IORequest *)&device->request, 0) != 0) {
        cl_device_discard(device);
        return NULL;
    }
    return cl_device_recorded(device);
}

/* Close a device; null-safe. */
void cl_close_device(void *handle)
{
    cl_device_close((cl_device *)handle);
}

/* Set the request command; idle-only and null-safe. */
BOOL cl_device_command(void *handle, UWORD command)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL || device->pending) {
        return FALSE;
    }
    device->request.io_Command = command;
    return TRUE;
}

/* Reserve a device-owned asynchronous buffer. Length 0 releases it. Before
 * Kickstart 2.0 the standard read and write commands of trackdisk-class
 * devices transfer by DMA, which reaches only chip memory, so the buffer is
 * chip memory there. trackdisk.device's raw commands DMA straight into the
 * buffer on every version, and the command can change after the buffer is
 * reserved, so a trackdisk buffer is chip memory on every version. */
BOOL cl_device_set_buffer(void *handle, ULONG length)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL || device->pending) {
        return FALSE;
    }
    cl_device_free_buffer(device);
    if (length == 0) {
        device->request.io_Data = NULL;
        device->request.io_Length = 0;
        return TRUE;
    }
    device->buffer = AllocMem(length,
                              SysBase->LibNode.lib_Version < 36 || device->raw_dma
                                  ? MEMF_CHIP | MEMF_PUBLIC | MEMF_CLEAR
                                  : MEMF_PUBLIC | MEMF_CLEAR);
    if (device->buffer == NULL) {
        return FALSE;
    }
    device->buffer_length = length;
    device->request.io_Data = device->buffer;
    device->request.io_Length = length;
    return TRUE;
}

/* Copy data into the device-owned asynchronous buffer. */
BOOL cl_device_write_buffer(void *handle, APTR data, ULONG length)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL || device->pending || device->buffer == NULL) {
        return FALSE;
    }
    if (data == NULL && length != 0) {
        return FALSE;
    }
    if (length > device->buffer_length) {
        return FALSE;
    }
    if (length != 0) {
        memcpy(device->buffer, data, length);
    }
    device->request.io_Data = device->buffer;
    device->request.io_Length = device->buffer_length;
    return TRUE;
}

/* Set the request offset; idle-only and null-safe. */
BOOL cl_device_set_offset(void *handle, ULONG offset)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL || device->pending) {
        return FALSE;
    }
    device->request.io_Offset = offset;
    return TRUE;
}

/* Run a synchronous request over the caller's buffer. The buffer stays alive
 * for the call, so no pointer outlives the caller's scope.
 *
 * Before Kickstart 2.0 trackdisk-class reads and writes transfer by DMA, which
 * reaches only chip memory, and trackdisk.device's raw commands do on every
 * version. A buffer outside chip memory for either goes through a chip copy:
 * the caller's bytes are copied in, the request runs over the copy, and the copy
 * comes back after the request, so the caller's buffer holds the result either
 * way (after a write the bytes are unchanged). A failed copy allocation returns
 * -1 without sending the request. */
LONG cl_device_do_io(void *handle, APTR data, ULONG length)
{
    cl_device *device = (cl_device *)handle;
    APTR target = data;
    LONG error;

    if (device == NULL || device->pending) {
        return -1;
    }
    if (data == NULL && length != 0) {
        return -1;
    }
    if (length != 0
        && (SysBase->LibNode.lib_Version < 36 || cl_device_command_is_raw(device))
        && (TypeOfMem(data) & MEMF_CHIP) == 0) {
        device->bounce = AllocMem(length, MEMF_CHIP | MEMF_PUBLIC);
        if (device->bounce == NULL) {
            return -1;
        }
        device->bounce_length = length;
        memcpy(device->bounce, data, (size_t)length);
        target = device->bounce;
    }
    device->request.io_Data = target;
    device->request.io_Length = length;
    device->pending = 1;
    SendIO((struct IORequest *)&device->request);
    cl_wait_io_or_break((struct IORequest *)&device->request, &device->pending);
    error = (LONG)WaitIO((struct IORequest *)&device->request);
    device->pending = 0;
    if (device->bounce != NULL) {
        memcpy(data, device->bounce, (size_t)length);
        FreeMem(device->bounce, device->bounce_length);
        device->bounce = NULL;
        device->bounce_length = 0;
    }
    if (device->buffer != NULL) {
        device->request.io_Data = device->buffer;
        device->request.io_Length = device->buffer_length;
    }
    return error;
}

/* Start an asynchronous request over the device-owned buffer. */
BOOL cl_device_send_io(void *handle)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL || device->pending) {
        return FALSE;
    }
    device->request.io_Data = device->buffer;
    device->request.io_Length = device->buffer_length;
    SendIO((struct IORequest *)&device->request);
    device->pending = 1;
    return TRUE;
}

/* Copy up to `length` bytes of the last result from the device buffer. */
static void cl_device_copy_out(cl_device *device, APTR data, ULONG length)
{
    ULONG actual;

    if (device == NULL || device->buffer == NULL ||
        data == NULL || length == 0) {
        return;
    }
    actual = device->request.io_Actual;
    if (actual > device->buffer_length) {
        actual = device->buffer_length;
    }
    if (actual > length) {
        actual = length;
    }
    if (actual != 0) {
        memcpy(data, device->buffer, actual);
    }
}

/* Wait for a pending request and return io_Error. An idle handle returns the
 * request's last error without copying. */
LONG cl_device_wait_io(void *handle, APTR data, ULONG length)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL) {
        return -1;
    }
    if (device->pending) {
        LONG error;

        cl_wait_io_or_break((struct IORequest *)&device->request,
                            &device->pending);
        error = (LONG)WaitIO((struct IORequest *)&device->request);
        device->pending = 0;
        cl_device_copy_out(device, data, length);
        return error;
    }
    return (LONG)device->request.io_Error;
}

/* Report whether a pending request completed. A completed request is reaped
 * with WaitIO, its result is copied out, and the pending state is cleared. */
BOOL cl_device_check_io(void *handle, APTR data, ULONG length)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL || !device->pending) {
        return FALSE;
    }
    if (CheckIO((struct IORequest *)&device->request) != NULL) {
        (void)WaitIO((struct IORequest *)&device->request);
        device->pending = 0;
        cl_device_copy_out(device, data, length);
        return TRUE;
    }
    return FALSE;
}

/* Request an abort; the caller reaps it with WaitIO or closeDevice. */
void cl_device_abort_io(void *handle)
{
    cl_device *device = (cl_device *)handle;

    if (device == NULL || !device->pending) {
        return;
    }
    (void)AbortIO((struct IORequest *)&device->request);
}

/* The last transfer length. */
ULONG cl_device_actual(void *handle)
{
    const cl_device *device = (const cl_device *)handle;

    return device == NULL ? 0 : device->request.io_Actual;
}

/* The last request error, or -1 for a null handle. */
LONG cl_device_error(void *handle)
{
    const cl_device *device = (const cl_device *)handle;

    return device == NULL ? -1 : (LONG)device->request.io_Error;
}

/* ------------------------------------------------------------------------- */
/* Native video: chip memory, bitmaps, blitter, copper, and custom displays.  */
/*                                                                           */
/* The public handles are opaque pointers to these private records. The      */
/* application never sees a `BitMap`, `ViewPort`, `UCopList`, or `ColorMap`.  */
/* A `Display` borrows two caller-owned bitmaps; it never frees them.         */
/* ------------------------------------------------------------------------- */

/* The custom-chip register block. Copper moves take the address of the       */
/* destination register, exactly like the `CMOVE(c, custom.color[n], value)`  */
/* macro does.                                                                */
#define CL_VIDEO_CUSTOM_BASE 0x00DFF000UL
#define CL_VIDEO_COLOR_BASE 0x00000180UL
#define CL_VIDEO_COPPER_MAX 256

/* One chip-memory allocation and the size needed by FreeMem. */
typedef struct cl_video_chip_buffer {
    void *memory;
    ULONG size;
    cl_res res;
} cl_video_chip_buffer;

/* One displayable bitmap. The `BitMap` is the first member so a handle can   */
/* be used directly where `struct BitMap *` is expected.                     */
typedef struct cl_video_bitmap {
    struct BitMap bitmap;
    LONG width;
    LONG height;
    cl_res res;
} cl_video_bitmap;

/* One copper builder with one instruction stream per display view. */
typedef struct cl_video_copper {
    struct UCopList *lists[2];
    int count;
    int finished;
    cl_res res;   /* until freed or moved into a Display */
} cl_video_copper;

/* One double-buffered custom display. */
typedef struct cl_video_display {
    struct View views[2];
    struct ViewPort view_ports[2];
    struct RasInfo ras_infos[2];
    struct BitMap *bitmaps[2];
    struct ColorMap *color_map;
    struct View *old_view;
    struct UCopList *user_copper[2];
    int width;
    int height;
    int depth;
    int front;
    int built;
    int failed;
    int raster_set; /* raster DMA was off, and this display turned it on */
    cl_res res;
} cl_video_display;

/* Open graphics.library once; the screen helpers share the same base. */
static int cl_video_ensure_graphics(void)
{
    return cl_lib_open(&GfxBase, "graphics.library", 33) != NULL;
}

void cl_video_chip_free(void *handle);
void cl_video_bitmap_free(void *handle);
void cl_video_copper_free(void *handle);
void cl_video_display_free(void *handle);

/* Allocate a chip buffer, or NULL. The record itself lives in fast memory. */
void *cl_video_chip_alloc(ULONG size)
{
    cl_video_chip_buffer *buffer;

    if (size == 0) {
        return NULL;
    }
    buffer = (cl_video_chip_buffer *)AllocMem(
        (ULONG)sizeof *buffer, MEMF_ANY | MEMF_CLEAR);
    if (buffer == NULL) {
        return NULL;
    }
    buffer->memory = AllocMem(size, MEMF_CHIP | MEMF_CLEAR);
    if (buffer->memory == NULL) {
        FreeMem(buffer, (ULONG)sizeof *buffer);
        return NULL;
    }
    buffer->size = size;
    if (!cl_res_add(&buffer->res, cl_video_chip_free, buffer)) {
        cl_video_chip_free(buffer);
        return NULL;
    }
    return buffer;
}

/* Release a chip buffer. Null-safe. */
void cl_video_chip_free(void *handle)
{
    cl_video_chip_buffer *buffer = (cl_video_chip_buffer *)handle;

    if (buffer == NULL) {
        return;
    }
    cl_res_remove(&buffer->res);
    if (buffer->memory != NULL) {
        FreeMem(buffer->memory, buffer->size);
    }
    FreeMem(buffer, (ULONG)sizeof *buffer);
}

/* Return the payload size, or zero for a null handle. */
ULONG cl_video_chip_size(void *handle)
{
    const cl_video_chip_buffer *buffer =
        (const cl_video_chip_buffer *)handle;

    return buffer == NULL ? 0 : buffer->size;
}

/* Bounds-checked byte reads and writes. */
UBYTE cl_video_chip_read8(void *handle, ULONG offset)
{
    const cl_video_chip_buffer *buffer =
        (const cl_video_chip_buffer *)handle;

    if (buffer == NULL || offset >= buffer->size) {
        return 0;
    }
    return ((const UBYTE *)buffer->memory)[offset];
}

void cl_video_chip_write8(void *handle, ULONG offset, UBYTE value)
{
    cl_video_chip_buffer *buffer = (cl_video_chip_buffer *)handle;

    if (buffer == NULL || offset >= buffer->size) {
        return;
    }
    ((UBYTE *)buffer->memory)[offset] = value;
}

/* The 16- and 32-bit helpers require alignment so the 68000 never sees an
 * address trap. `memcpy` keeps the value independent of the compiler's
 * alignment assumptions. */
UWORD cl_video_chip_read16(void *handle, ULONG offset)
{
    const cl_video_chip_buffer *buffer =
        (const cl_video_chip_buffer *)handle;
    UWORD value = 0;

    if (buffer == NULL || (offset & 1UL) != 0 ||
        offset > buffer->size || buffer->size - offset < 2UL) {
        return 0;
    }
    memcpy(&value, (const UBYTE *)buffer->memory + offset, sizeof value);
    return value;
}

void cl_video_chip_write16(void *handle, ULONG offset, UWORD value)
{
    cl_video_chip_buffer *buffer = (cl_video_chip_buffer *)handle;

    if (buffer == NULL || (offset & 1UL) != 0 ||
        offset > buffer->size || buffer->size - offset < 2UL) {
        return;
    }
    memcpy((UBYTE *)buffer->memory + offset, &value, sizeof value);
}

ULONG cl_video_chip_read32(void *handle, ULONG offset)
{
    const cl_video_chip_buffer *buffer =
        (const cl_video_chip_buffer *)handle;
    ULONG value = 0;

    if (buffer == NULL || (offset & 3UL) != 0 ||
        offset > buffer->size || buffer->size - offset < 4UL) {
        return 0;
    }
    memcpy(&value, (const UBYTE *)buffer->memory + offset, sizeof value);
    return value;
}

void cl_video_chip_write32(void *handle, ULONG offset, ULONG value)
{
    cl_video_chip_buffer *buffer = (cl_video_chip_buffer *)handle;

    if (buffer == NULL || (offset & 3UL) != 0 ||
        offset > buffer->size || buffer->size - offset < 4UL) {
        return;
    }
    memcpy((UBYTE *)buffer->memory + offset, &value, sizeof value);
}

/* Create a bitmap with one AllocRaster plane per bit. */
void *cl_video_bitmap_new(LONG width, LONG height, UBYTE depth)
{
    cl_video_bitmap *bitmap;
    int plane;

    if (width < 1 || width > 1024 || height < 1 || height > 1024 ||
        depth < 1 || depth > 8) {
        return NULL;
    }
    if (!cl_video_ensure_graphics()) {
        return NULL;
    }
    bitmap = (cl_video_bitmap *)AllocMem(
        (ULONG)sizeof *bitmap, MEMF_ANY | MEMF_CLEAR);
    if (bitmap == NULL) {
        return NULL;
    }
    InitBitMap(&bitmap->bitmap, (LONG)depth, width, height);
    bitmap->width = width;
    bitmap->height = height;
    for (plane = 0; plane < (int)depth; plane++) {
        bitmap->bitmap.Planes[plane] =
            AllocRaster((ULONG)width, (ULONG)height);
        if (bitmap->bitmap.Planes[plane] == NULL) {
            int free_plane;
            for (free_plane = 0; free_plane < plane; free_plane++) {
                FreeRaster(bitmap->bitmap.Planes[free_plane],
                           (ULONG)width, (ULONG)height);
            }
            FreeMem(bitmap, (ULONG)sizeof *bitmap);
            return NULL;
        }
        memset(bitmap->bitmap.Planes[plane], 0,
               (size_t)bitmap->bitmap.BytesPerRow * (size_t)bitmap->bitmap.Rows);
    }
    if (!cl_res_add(&bitmap->res, cl_video_bitmap_free, bitmap)) {
        cl_video_bitmap_free(bitmap);
        return NULL;
    }
    return bitmap;
}

/* Release every plane and the bitmap record. Null-safe. */
void cl_video_bitmap_free(void *handle)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)handle;
    int plane;

    if (bitmap == NULL) {
        return;
    }
    cl_res_remove(&bitmap->res);
    for (plane = 0; plane < (int)bitmap->bitmap.Depth; plane++) {
        if (bitmap->bitmap.Planes[plane] != NULL) {
            FreeRaster(bitmap->bitmap.Planes[plane],
                       (ULONG)bitmap->width, (ULONG)bitmap->height);
        }
    }
    FreeMem(bitmap, (ULONG)sizeof *bitmap);
}

/* Geometry accessors. Null handles return zero. */
LONG cl_video_bitmap_width(void *handle)
{
    const cl_video_bitmap *bitmap = (const cl_video_bitmap *)handle;

    return bitmap == NULL ? 0 : bitmap->width;
}

LONG cl_video_bitmap_height(void *handle)
{
    const cl_video_bitmap *bitmap = (const cl_video_bitmap *)handle;

    return bitmap == NULL ? 0 : bitmap->height;
}

UBYTE cl_video_bitmap_depth(void *handle)
{
    const cl_video_bitmap *bitmap = (const cl_video_bitmap *)handle;

    return bitmap == NULL ? 0 : bitmap->bitmap.Depth;
}

ULONG cl_video_bitmap_bytes_per_row(void *handle)
{
    const cl_video_bitmap *bitmap = (const cl_video_bitmap *)handle;

    return bitmap == NULL ? 0 : (ULONG)bitmap->bitmap.BytesPerRow;
}

/* True when (`x`,`y`) is inside the bitmap and `plane` exists. */
static int cl_video_bitmap_has_pixel(const cl_video_bitmap *bitmap,
                                     int plane, int x, int y)
{
    if (bitmap == NULL || x < 0 || y < 0) {
        return 0;
    }
    if (plane < 0 || plane >= (int)bitmap->bitmap.Depth) {
        return 0;
    }
    if (x >= (int)bitmap->width) {
        return 0;
    }
    return y < (int)bitmap->height;
}

/* Plot one pixel into one plane. */
static void cl_video_plot_plane(cl_video_bitmap *bitmap, int plane,
                                int x, int y, int on)
{
    UBYTE *row;
    UBYTE mask;

    if (!cl_video_bitmap_has_pixel(bitmap, plane, x, y)) {
        return;
    }
    row = bitmap->bitmap.Planes[plane] +
          (size_t)y * bitmap->bitmap.BytesPerRow;
    mask = (UBYTE)(0x80U >> (unsigned)(x & 7));
    if (on) {
        row[x >> 3] |= mask;
    } else {
        row[x >> 3] &= (UBYTE)~mask;
    }
}

/* Fill a rectangle with one pen through the blitter.
 *
 * Writing the planes from C costs a function call and a bounds check per
 * row per plane, which is slow enough to dominate a game frame on a 7 MHz
 * 68000. RectFill turns the same rectangle into one blitter pass. */
void cl_video_bitmap_fill(void *handle, LONG x1, LONG y1, LONG x2, LONG y2,
                          UBYTE pen)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)handle;
    struct RastPort rast_port;

    if (bitmap == NULL) {
        return;
    }
    if (x1 > x2) {
        LONG swap = x1;
        x1 = x2;
        x2 = swap;
    }
    if (y1 > y2) {
        LONG swap = y1;
        y1 = y2;
        y2 = swap;
    }
    if (x2 < 0 || y2 < 0 || x1 >= (LONG)bitmap->width ||
        y1 >= (LONG)bitmap->height) {
        return;
    }
    if (x1 < 0) {
        x1 = 0;
    }
    if (y1 < 0) {
        y1 = 0;
    }
    if (x2 >= (LONG)bitmap->width) {
        x2 = (LONG)bitmap->width - 1;
    }
    if (y2 >= (LONG)bitmap->height) {
        y2 = (LONG)bitmap->height - 1;
    }
    InitRastPort(&rast_port);
    rast_port.BitMap = &bitmap->bitmap;
    SetAPen(&rast_port, (ULONG)pen);
    RectFill(&rast_port, x1, y1, x2, y2);
    WaitBlit();
}

/* Clear the bitmap to `pen`. */
void cl_video_bitmap_clear(void *handle, UBYTE pen)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)handle;
    int plane;

    if (bitmap == NULL) {
        return;
    }
    for (plane = 0; plane < (int)bitmap->bitmap.Depth; plane++) {
        memset(bitmap->bitmap.Planes[plane],
               (pen & (UBYTE)(1U << (unsigned)plane)) != 0 ? 0xFF : 0x00,
               (size_t)bitmap->bitmap.BytesPerRow * (size_t)bitmap->bitmap.Rows);
    }
}

/* Plot one pixel with the full pen value. */
void cl_video_bitmap_plot(void *handle, LONG x, LONG y, UBYTE pen)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)handle;
    int plane;

    if (bitmap == NULL) {
        return;
    }
    for (plane = 0; plane < (int)bitmap->bitmap.Depth; plane++) {
        cl_video_plot_plane(bitmap, plane, (int)x, (int)y,
                            (pen & (UBYTE)(1U << (unsigned)plane)) != 0);
    }
}

/* Clip a line endpoint pair to the bitmap before the Bresenham loop. */
static int cl_video_clip_line(cl_video_bitmap *bitmap, int *x1, int *y1,
                              int *x2, int *y2)
{
    int width;
    int height;

    if (bitmap == NULL) {
        return 0;
    }
    width = (int)bitmap->width;
    height = (int)bitmap->height;
    if (width <= 0 || height <= 0) {
        return 0;
    }
    if (*x1 < -32768) {
        *x1 = -32768;
    }
    if (*x1 > 32767) {
        *x1 = 32767;
    }
    if (*x2 < -32768) {
        *x2 = -32768;
    }
    if (*x2 > 32767) {
        *x2 = 32767;
    }
    if (*y1 < -32768) {
        *y1 = -32768;
    }
    if (*y1 > 32767) {
        *y1 = 32767;
    }
    if (*y2 < -32768) {
        *y2 = -32768;
    }
    if (*y2 > 32767) {
        *y2 = 32767;
    }
    return 1;
}

/* Draw a line with integer Bresenham stepping. */
void cl_video_bitmap_line(void *handle, LONG x1, LONG y1, LONG x2, LONG y2,
                          UBYTE pen)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)handle;
    int ix1 = (int)x1;
    int iy1 = (int)y1;
    int ix2 = (int)x2;
    int iy2 = (int)y2;
    int dx;
    int dy;
    int sx;
    int sy;
    int error;

    if (!cl_video_clip_line(bitmap, &ix1, &iy1, &ix2, &iy2)) {
        return;
    }
    dx = ix2 > ix1 ? ix2 - ix1 : ix1 - ix2;
    dy = iy2 > iy1 ? iy2 - iy1 : iy1 - iy2;
    sx = ix1 < ix2 ? 1 : -1;
    sy = iy1 < iy2 ? 1 : -1;
    error = dx - dy;
    for (;;) {
        cl_video_bitmap_plot(bitmap, ix1, iy1, pen);
        if (ix1 == ix2 && iy1 == iy2) {
            break;
        }
        if (error * 2 > -dy) {
            error -= dy;
            ix1 += sx;
        }
        if (error * 2 < dx) {
            error += dx;
            iy1 += sy;
        }
    }
}

/* Read one plane bit. */
BOOL cl_video_bitmap_plane_bit(void *handle, UBYTE plane, LONG x, LONG y)
{
    const cl_video_bitmap *bitmap = (const cl_video_bitmap *)handle;
    const UBYTE *row;
    UBYTE mask;

    if (!cl_video_bitmap_has_pixel(bitmap, (int)plane, (int)x, (int)y)) {
        return FALSE;
    }
    row = bitmap->bitmap.Planes[plane] +
          (size_t)y * bitmap->bitmap.BytesPerRow;
    mask = (UBYTE)(0x80U >> (unsigned)(x & 7));
    return (row[x >> 3] & mask) != 0 ? TRUE : FALSE;
}

/* Write one plane bit. */
void cl_video_bitmap_set_plane_bit(void *handle, UBYTE plane, LONG x, LONG y,
                                   BOOL on)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)handle;

    cl_video_plot_plane(bitmap, (int)plane, (int)x, (int)y, on ? 1 : 0);
}

/* A rectangle is valid when it lies completely inside the bitmap. */
static int cl_video_rect_inside(const cl_video_bitmap *bitmap,
                                int x, int y, int width, int height)
{
    int limit_x;
    int limit_y;

    if (bitmap == NULL || width <= 0 || height <= 0 || x < 0 || y < 0) {
        return 0;
    }
    limit_x = (int)bitmap->width;
    limit_y = (int)bitmap->height;
    if (x > limit_x || y > limit_y) {
        return 0;
    }
    return width <= limit_x - x && height <= limit_y - y;
}

/* Plain blitter copy (minterm C0). */
void cl_video_bitmap_blit(void *dest_handle, void *src_handle,
                          LONG sx, LONG sy, LONG dx, LONG dy,
                          LONG width, LONG height)
{
    cl_video_bitmap *dest = (cl_video_bitmap *)dest_handle;
    const cl_video_bitmap *src = (const cl_video_bitmap *)src_handle;

    if (width > 992 || height > 1024) {
        return;
    }
    if (!cl_video_rect_inside(src, (int)sx, (int)sy, (int)width, (int)height) ||
        !cl_video_rect_inside(dest, (int)dx, (int)dy, (int)width, (int)height)) {
        return;
    }
    (void)BltBitMap(&src->bitmap, sx, sy, &dest->bitmap, dx, dy,
                    width, height, 0xC0, 0xFF, NULL);
    WaitBlit();
}

/* Masked blitter copy (minterm E0, single-plane mask). */
void cl_video_bitmap_blit_masked(void *dest_handle, void *src_handle,
                                 void *mask_handle,
                                 LONG sx, LONG sy, LONG dx, LONG dy,
                                 LONG width, LONG height)
{
    cl_video_bitmap *dest = (cl_video_bitmap *)dest_handle;
    const cl_video_bitmap *src = (const cl_video_bitmap *)src_handle;
    const cl_video_bitmap *mask = (const cl_video_bitmap *)mask_handle;
    struct RastPort rast_port;

    if (dest == NULL || src == NULL || mask == NULL ||
        mask->bitmap.Depth != 1 ||
        mask->width != src->width || mask->height != src->height ||
        mask->bitmap.BytesPerRow != src->bitmap.BytesPerRow) {
        return;
    }
    if (width > 992 || height > 1024) {
        return;
    }
    if (!cl_video_rect_inside(src, (int)sx, (int)sy, (int)width, (int)height) ||
        !cl_video_rect_inside(dest, (int)dx, (int)dy, (int)width, (int)height)) {
        return;
    }
    InitRastPort(&rast_port);
    rast_port.BitMap = &dest->bitmap;
    rast_port.Mask = 0xFF;
    BltMaskBitMapRastPort(&src->bitmap, sx, sy, &rast_port, dx, dy,
                          width, height, 0xE0, mask->bitmap.Planes[0]);
    WaitBlit();
}

/* FNV-1a 32-bit over the geometry and every plane byte. */
ULONG cl_video_bitmap_checksum(void *handle)
{
    const cl_video_bitmap *bitmap = (const cl_video_bitmap *)handle;
    uint32_t hash = UINT32_C(2166136261);
    int plane;

    if (bitmap == NULL) {
        return 0;
    }
    hash = (hash ^ (uint32_t)bitmap->bitmap.Depth) * UINT32_C(16777619);
    hash = (hash ^ (uint32_t)bitmap->width) * UINT32_C(16777619);
    hash = (hash ^ (uint32_t)bitmap->height) * UINT32_C(16777619);
    hash = (hash ^ (uint32_t)bitmap->bitmap.BytesPerRow) * UINT32_C(16777619);
    hash = (hash ^ (uint32_t)bitmap->bitmap.Rows) * UINT32_C(16777619);
    for (plane = 0; plane < (int)bitmap->bitmap.Depth; plane++) {
        const uint8_t *bytes = (const uint8_t *)bitmap->bitmap.Planes[plane];
        size_t length =
            (size_t)bitmap->bitmap.BytesPerRow * (size_t)bitmap->bitmap.Rows;
        size_t index;
        for (index = 0; index < length; index++) {
            hash = (hash ^ (uint32_t)bytes[index]) * UINT32_C(16777619);
        }
    }
    return (ULONG)hash;
}

/* Replace every pixel with one chunky palette index. The planes are cleared
 * first, so a short index view cannot leave stale pixels or read past the
 * caller's buffer. */
void cl_video_bitmap_indices(void *handle, APTR indices, ULONG count)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)handle;
    const UBYTE *pixels = (const UBYTE *)indices;
    ULONG total;
    int plane;
    int x;
    int y;

    if (bitmap == NULL) {
        return;
    }
    total = (ULONG)bitmap->width * (ULONG)bitmap->height;
    for (plane = 0; plane < (int)bitmap->bitmap.Depth; plane++) {
        memset(bitmap->bitmap.Planes[plane], 0,
               (size_t)bitmap->bitmap.BytesPerRow *
                   (size_t)bitmap->bitmap.Rows);
    }
    if (pixels == NULL || count < total) {
        return;
    }
    for (y = 0; y < (int)bitmap->height; y++) {
        for (x = 0; x < (int)bitmap->width; x++) {
            UBYTE pen = pixels[(ULONG)y * (ULONG)bitmap->width + (ULONG)x];
            /*
             * The loops are already bounded by the bitmap's own dimensions and
             * the planes were cleared above, so write the bitplane bytes
             * directly. Calling cl_video_plot_plane here would repeat the
             * handle, plane, and pixel bounds checks for every set bit, which
             * dominates a full-screen conversion on a 7 MHz 68000.
             */
            UBYTE mask = (UBYTE)(0x80U >> (unsigned)(x & 7));
            for (plane = 0; plane < (int)bitmap->bitmap.Depth; plane++) {
                if ((pen & (UBYTE)(1U << (unsigned)plane)) != 0) {
                    UBYTE *row = (UBYTE *)bitmap->bitmap.Planes[plane] +
                                 (size_t)y *
                                     (size_t)bitmap->bitmap.BytesPerRow;
                    row[x >> 3] |= mask;
                }
            }
        }
    }
}

/* Free one user copper list through a temporary viewport. */
static void cl_video_free_user_copper(struct UCopList *list)
{
    struct ViewPort view_port;

    if (list == NULL) {
        return;
    }
    InitVPort(&view_port);
    view_port.UCopIns = list;
    FreeVPortCopLists(&view_port);
}

/* Free the two instruction streams of a copper that never reached a display. */
static void cl_video_copper_destroy(cl_video_copper *copper)
{
    int index;

    if (copper == NULL) {
        return;
    }
    cl_res_remove(&copper->res);
    for (index = 0; index < 2; index++) {
        cl_video_free_user_copper(copper->lists[index]);
        copper->lists[index] = NULL;
    }
    FreeMem(copper, (ULONG)sizeof *copper);
}

/* Create a copper builder, or NULL. */
void *cl_video_copper_new(void)
{
    cl_video_copper *copper;
    int index;

    if (!cl_video_ensure_graphics()) {
        return NULL;
    }
    copper = (cl_video_copper *)AllocMem(
        (ULONG)sizeof *copper, MEMF_ANY | MEMF_CLEAR);
    if (copper == NULL) {
        return NULL;
    }
    for (index = 0; index < 2; index++) {
        copper->lists[index] = (struct UCopList *)AllocMem(
            (ULONG)sizeof(struct UCopList), MEMF_PUBLIC | MEMF_CLEAR);
        if (copper->lists[index] == NULL ||
            UCopperListInit(copper->lists[index], CL_VIDEO_COPPER_MAX) == NULL) {
            cl_video_copper_destroy(copper);
            return NULL;
        }
    }
    if (!cl_res_add(&copper->res, cl_video_copper_free, copper)) {
        cl_video_copper_destroy(copper);
        return NULL;
    }
    return copper;
}

/* Release a copper that was not moved into a display. */
void cl_video_copper_free(void *handle)
{
    cl_video_copper_destroy((cl_video_copper *)handle);
}

/* Append the same wait to both streams. */
void cl_video_copper_wait(void *handle, LONG line)
{
    cl_video_copper *copper = (cl_video_copper *)handle;
    int index;

    if (copper == NULL || copper->finished ||
        copper->count >= CL_VIDEO_COPPER_MAX) {
        return;
    }
    for (index = 0; index < 2; index++) {
        (void)CWait(copper->lists[index], line, 0);
        CBump(copper->lists[index]);
    }
    copper->count++;
}

/* Append the same register move to both streams. */
void cl_video_copper_move(void *handle, UWORD reg, UWORD value)
{
    cl_video_copper *copper = (cl_video_copper *)handle;
    APTR destination;
    int index;

    if (copper == NULL || copper->finished ||
        copper->count >= CL_VIDEO_COPPER_MAX) {
        return;
    }
    destination = (APTR)(CL_VIDEO_CUSTOM_BASE + (ULONG)reg);
    for (index = 0; index < 2; index++) {
        (void)CMove(copper->lists[index], destination, (LONG)value);
        CBump(copper->lists[index]);
    }
    copper->count++;
}

/* Append a 12-bit color write to both streams. */
void cl_video_copper_color(void *handle, UBYTE index, UBYTE r, UBYTE g,
                           UBYTE b)
{
    UWORD value;

    if (index > 31) {
        return;
    }
    value = (UWORD)((((UWORD)r >> 4) << 8) |
                    (((UWORD)g >> 4) << 4) |
                    ((UWORD)b >> 4));
    cl_video_copper_move(handle,
                         (UWORD)(CL_VIDEO_COLOR_BASE + (ULONG)index * 2UL),
                         value);
}

/* Append the documented wait-forever instruction. */
void cl_video_copper_end(void *handle)
{
    cl_video_copper *copper = (cl_video_copper *)handle;
    int index;

    if (copper == NULL || copper->finished) {
        return;
    }
    for (index = 0; index < 2; index++) {
        (void)CWait(copper->lists[index], 10000, 255);
        CBump(copper->lists[index]);
    }
    copper->finished = 1;
}

/* Set one palette entry from 8-bit components. */
void cl_video_display_set_color(void *handle, UBYTE index, UBYTE r, UBYTE g,
                                UBYTE b)
{
    cl_video_display *display = (cl_video_display *)handle;

    if (display == NULL || (int)index >= (1 << display->depth)) {
        return;
    }
    SetRGB4CM(display->color_map, (LONG)index,
              (ULONG)(r >> 4), (ULONG)(g >> 4), (ULONG)(b >> 4));
}

/* Default palette: black, white, RGB, CMY, then a gray ramp. */
static void cl_video_display_default_palette(cl_video_display *display)
{
    int count = 1 << display->depth;
    int index;

    for (index = 0; index < count; index++) {
        ULONG r = 0;
        ULONG g = 0;
        ULONG b = 0;
        switch (index) {
        case 0:
            break;
        case 1:
            r = 15;
            g = 15;
            b = 15;
            break;
        case 2:
            r = 15;
            break;
        case 3:
            g = 15;
            break;
        case 4:
            b = 15;
            break;
        case 5:
            r = 15;
            g = 15;
            break;
        case 6:
            g = 15;
            b = 15;
            break;
        case 7:
            r = 15;
            b = 15;
            break;
        default:
            r = (ULONG)((index - 8) * 2);
            if (r > 15) {
                r = 15;
            }
            g = r;
            b = r;
            break;
        }
        SetRGB4CM(display->color_map, (LONG)index, r, g, b);
    }
}

/* Open a display over two caller-owned bitmaps, or NULL. */
void *cl_video_display_open_at(void *front_handle, void *back_handle,
                                LONG dx, LONG dy)
{
    cl_video_bitmap *front = (cl_video_bitmap *)front_handle;
    cl_video_bitmap *back = (cl_video_bitmap *)back_handle;
    cl_video_display *display;
    int index;

    if (front == NULL || back == NULL) {
        return NULL;
    }
    if (front->bitmap.Depth != back->bitmap.Depth ||
        front->width != back->width || front->height != back->height ||
        front->bitmap.BytesPerRow != back->bitmap.BytesPerRow ||
        front->width < 1 || front->width > 320 ||
        front->height < 1 || front->height > 256 ||
        front->bitmap.Depth < 1 || front->bitmap.Depth > 5) {
        return NULL;
    }
    if (!cl_video_ensure_graphics()) {
        return NULL;
    }
    display = (cl_video_display *)AllocMem(
        (ULONG)sizeof *display, MEMF_ANY | MEMF_CLEAR);
    if (display == NULL) {
        return NULL;
    }
    display->bitmaps[0] = &front->bitmap;
    display->bitmaps[1] = &back->bitmap;
    display->width = (int)front->width;
    display->height = (int)front->height;
    display->depth = (int)front->bitmap.Depth;
    display->color_map = GetColorMap(1L << display->depth);
    if (display->color_map == NULL) {
        FreeMem(display, (ULONG)sizeof *display);
        return NULL;
    }
    cl_video_display_default_palette(display);
    /* Initialize both viewports once. Sprite and copper attachments land in
     * their lists after this point; the first flip only compiles them. */
    for (index = 0; index < 2; index++) {
        InitView(&display->views[index]);
        InitVPort(&display->view_ports[index]);
        display->views[index].ViewPort = &display->view_ports[index];
        display->view_ports[index].DWidth = (WORD)display->width;
        display->view_ports[index].DHeight = (WORD)display->height;
        display->view_ports[index].DxOffset = (WORD)dx;
        display->view_ports[index].DyOffset = (WORD)dy;
        display->view_ports[index].Modes = 0;
        display->views[index].Modes = 0;
        display->view_ports[index].RasInfo = &display->ras_infos[index];
        display->view_ports[index].ColorMap = display->color_map;
        display->ras_infos[index].BitMap = display->bitmaps[index];
        display->ras_infos[index].RxOffset = 0;
        display->ras_infos[index].RyOffset = 0;
        display->ras_infos[index].Next = NULL;
    }
    if (!cl_res_add(&display->res, cl_video_display_free, display)) {
        cl_video_display_free(display);
        return NULL;
    }
    return display;
}

/* Open a display at the system's normal position. A ViewPort's offsets add
 * to its View's, so the default offsets are zero, as the showcase demos'
 * `openDisplayAt(front, back, 0, 0)` uses; the classic 0x81, 0x2c counted that
 * position twice and pushed the display right and down. */
void *cl_video_display_open(void *front_handle, void *back_handle)
{
    return cl_video_display_open_at(front_handle, back_handle, 0, 0);
}

/* Queue a copper for both viewports before the first flip. */
BOOL cl_video_display_set_copper(void *handle, void *copper_handle)
{
    cl_video_display *display = (cl_video_display *)handle;
    cl_video_copper *copper = (cl_video_copper *)copper_handle;
    int index;

    if (display == NULL || copper == NULL) {
        cl_video_copper_destroy(copper);
        return FALSE;
    }
    if (display->built) {
        cl_video_copper_destroy(copper);
        return FALSE;
    }
    for (index = 0; index < 2; index++) {
        cl_video_free_user_copper(display->user_copper[index]);
        display->user_copper[index] = copper->lists[index];
        copper->lists[index] = NULL;
    }
    /* The display owns the instruction streams now; the wrapper goes. */
    cl_res_remove(&copper->res);
    FreeMem(copper, (ULONG)sizeof *copper);
    return TRUE;
}

/* Build the views, or switch to the other one. */
void cl_video_display_flip(void *handle)
{
    cl_video_display *display = (cl_video_display *)handle;
    int index;

    if (display == NULL || display->failed) {
        return;
    }
    if (!display->built) {
        display->old_view = GfxBase->ActiView;
        for (index = 0; index < 2; index++) {
            display->view_ports[index].UCopIns = display->user_copper[index];
            display->user_copper[index] = NULL;
            display->view_ports[index].Modes = 0;
            display->views[index].Modes = 0;
            (void)MakeVPort(&display->views[index],
                            &display->view_ports[index]);
            /*
             * Kickstart fills View.LOFCprList in MrgCop. AROS keeps the
             * copper lists inside its display driver and returns MCOP_OK
             * instead, so an empty LOFCprList is normal there. Use the
             * return code on v39 and later, and the classic list on 1.x.
             */
            {
                ULONG merged = (ULONG)MrgCop(&display->views[index]);
                if (display->views[index].LOFCprList == NULL &&
                    (GfxBase->LibNode.lib_Version < 39 ||
                     merged != (ULONG)MCOP_OK)) {
                    display->failed = 1;
                    display->built = 1;
                    return;
                }
            }
        }
        LoadView(&display->views[0]);
        WaitTOF();
        /*
         * A program started from a bare startup-sequence on Kickstart 3.1
         * (observed) runs before Intuition has opened a screen, and bitplane
         * DMA is still off, so the view shows only colour 0. Turn raster DMA
         * on, as Intuition's ON_DISPLAY does, once the new view is active.
         * Where the system already enabled it, the write changes nothing.
         */
        {
            volatile struct Custom *custom = (volatile struct Custom *)CL_VIDEO_CUSTOM_BASE;
            display->raster_set = (custom->dmaconr & DMAF_RASTER) == 0;
            custom->dmacon = (UWORD)(DMAF_SETCLR | DMAF_RASTER);
        }
        display->front = 0;
        display->built = 1;
        return;
    }
    LoadView(&display->views[1 - display->front]);
    WaitTOF();
    display->front = 1 - display->front;
}

/* True when the display could not build its views. */
BOOL cl_video_display_failed(void *handle)
{
    const cl_video_display *display = (const cl_video_display *)handle;

    return display == NULL || display->failed ? TRUE : FALSE;
}

/* Return 0 for the front bitmap, 1 for the back bitmap. */
UBYTE cl_video_display_index(void *handle)
{
    const cl_video_display *display = (const cl_video_display *)handle;

    return display == NULL ? 0 : (UBYTE)display->front;
}

/* Restore the system view and release the display. */
void cl_video_display_free(void *handle)
{
    cl_video_display *display = (cl_video_display *)handle;
    int index;

    if (display == NULL) {
        return;
    }
    cl_res_remove(&display->res);
    if (display->built) {
        LoadView(display->old_view);
        if (display->raster_set) {
            /* Raster DMA was off before this display turned it on, so it is
             * turned off again; no other DMA channel is touched. */
            ((volatile struct Custom *)CL_VIDEO_CUSTOM_BASE)->dmacon = (UWORD)DMAF_RASTER;
        }
        WaitTOF();
        WaitTOF();
        for (index = 0; index < 2; index++) {
            if (display->views[index].LOFCprList != NULL) {
                FreeCprList(display->views[index].LOFCprList);
            }
        }
    }
    for (index = 0; index < 2; index++) {
        cl_video_free_user_copper(display->user_copper[index]);
        display->user_copper[index] = NULL;
        FreeVPortCopLists(&display->view_ports[index]);
    }
    if (display->color_map != NULL) {
        FreeColorMap(display->color_map);
    }
    FreeMem(display, (ULONG)sizeof *display);
}

/* Wait for the next vertical blank. */
void cl_video_wait_vblank(void)
{
    if (cl_video_ensure_graphics()) {
        WaitTOF();
    }
    cl_irq_check_fault();
}

/* ------------------------------------------------------------------------- */
/* OCS hardware sprites: eight DMA channels, pairs, collision, animation.     */
/*                                                                           */
/* The graphics.library simple-sprite machine owns the sprite copper          */
/* instructions. Sprites attach to an Intuition screen's viewport; the image  */
/* is the documented posctl[2] + data[height][2] + reserved[2] block in chip  */
/* memory. The module tracks channels so a closing screen can detach them.    */
/* ------------------------------------------------------------------------- */

#define CL_SPRITE_COUNT 8
#define CL_SPRITE_ATTACHED 0x80
#define CL_SPRITE_CUSTOM ((volatile struct Custom *)0x00DFF000UL)

/* One hardware sprite channel. */
typedef struct cl_sprite {
    struct SimpleSprite simple;
    int channel;
    int height;
    int x;
    int y;
    int visible;
    int attach;
    UWORD *image;
    UWORD *blank;
    struct Screen *screen;
    int owns_sprites_flag; /* this attachment turned on the screen's SPRITES mode */
    cl_res res;
} cl_sprite;

/* One animation over a fixed set of frame images. */
typedef struct cl_sprite_animation {
    cl_sprite *sprite;
    int frame_count;
    int frame;
    UWORD **frames;
    cl_res res;
} cl_sprite_animation;

/* Channel ownership is process-wide because the hardware channels are. */
static cl_sprite *cl_sprite_channels[CL_SPRITE_COUNT];

/* Set once the program enables sprite collisions, so the exit resets CLXCON. */
static UBYTE cl_sprite_collisions_used;

void cl_sprite_free(void *handle);
void cl_sprite_animation_free(void *handle);

/* Release the SPRITES mode a departing attachment turned on. While another of
 * the program's channels is still attached to the same screen, that channel
 * takes over the duty, so it keeps working; the last one clears the mode. */
static void cl_sprite_release_mode(cl_sprite *sprite)
{
    int index;

    if (!sprite->owns_sprites_flag) {
        return;
    }
    sprite->owns_sprites_flag = 0;
    for (index = 0; index < CL_SPRITE_COUNT; index++) {
        cl_sprite *other = cl_sprite_channels[index];
        if (other != NULL && other != sprite && other->screen == sprite->screen) {
            other->owns_sprites_flag = 1;
            return;
        }
    }
    sprite->screen->ViewPort.Modes &= (UWORD)~SPRITES;
}

/* Bytes in one sprite image: posctl[2] + data[height][2] + reserved[2]. */
static ULONG cl_sprite_image_bytes(int height)
{
    return (ULONG)(height * 2 + 4) * (ULONG)sizeof(UWORD);
}

/* Pack a 16-pixel-per-line image after the two-word posctl header. */
static void cl_sprite_pack(UWORD *image, int height, const UBYTE *pixels)
{
    int y;

    image[0] = 0;
    image[1] = 0;
    for (y = 0; y < height; y++) {
        UWORD plane_a = 0;
        UWORD plane_b = 0;
        int x;
        for (x = 0; x < 16; x++) {
            UBYTE value = (UBYTE)(pixels[y * 16 + x] & 0x03U);
            UWORD bit = (UWORD)(0x8000U >> (unsigned)x);
            if ((value & 0x01U) != 0) {
                plane_a |= bit;
            }
            if ((value & 0x02U) != 0) {
                plane_b |= bit;
            }
        }
        image[2 + y * 2] = plane_a;
        image[3 + y * 2] = plane_b;
    }
    image[2 + height * 2] = 0;
    image[3 + height * 2] = 0;
}

/* Change the sprite image and rebuild the screen's display list. */
static void cl_sprite_change_image(cl_sprite *sprite, UWORD *image)
{
    if (sprite == NULL || sprite->screen == NULL) {
        return;
    }
    ChangeSprite(&sprite->screen->ViewPort, &sprite->simple, image);
    if (sprite->attach && sprite->simple.posctldata != NULL) {
        sprite->simple.posctldata[1] |= CL_SPRITE_ATTACHED;
    }
    RethinkDisplay();
}

/* Move the live position; the 1.3 MoveSprite preserves the ATTACH bit. */
static void cl_sprite_move_apply(cl_sprite *sprite)
{
    if (sprite == NULL || sprite->screen == NULL) {
        return;
    }
    MoveSprite(&sprite->screen->ViewPort, &sprite->simple,
               (WORD)sprite->x, (WORD)sprite->y);
    if (sprite->attach && sprite->simple.posctldata != NULL) {
        sprite->simple.posctldata[1] |= CL_SPRITE_ATTACHED;
    }
}

/* Point the channel at its blank image, without waiting. The blank's data
 * words are zero, so nothing shows at the sprite's position. The new image
 * takes effect at the next frame, so a caller that is about to drop the
 * screen link or free the visible image waits one frame first. */
static void cl_sprite_blank(cl_sprite *sprite)
{
    ChangeSprite(&sprite->screen->ViewPort, &sprite->simple, sprite->blank);
}

/* Detach the channel and free the image, blank, and record. The channel is
 * freed first (on Kickstart 3.1, FreeSprite points it back at graphics' own
 * null sprite), the display is rebuilt when a screen is still attached, and
 * one frame passes before the images are freed, so the display no longer
 * names them when they go. */
static void cl_sprite_destroy(cl_sprite *sprite, int free_images)
{
    if (sprite == NULL) {
        return;
    }
    cl_res_remove(&sprite->res);
    if (sprite->screen != NULL) {
        sprite->visible = 0;
        cl_sprite_change_image(sprite, sprite->blank);
        if (cl_video_ensure_graphics()) {
            WaitTOF();
        }
    }
    (void)FreeSprite((WORD)sprite->simple.num);
    if (sprite->screen != NULL) {
        cl_sprite_release_mode(sprite);
        RethinkDisplay();
        sprite->screen = NULL;
    }
    if (free_images) {
        if (cl_video_ensure_graphics()) {
            WaitTOF();
        }
        if (sprite->image != NULL) {
            FreeMem(sprite->image, cl_sprite_image_bytes(sprite->height));
        }
        if (sprite->blank != NULL) {
            FreeMem(sprite->blank, cl_sprite_image_bytes(sprite->height));
        }
    }
    if (sprite->channel >= 0 && sprite->channel < CL_SPRITE_COUNT) {
        cl_sprite_channels[sprite->channel] = NULL;
    }
    FreeMem(sprite, (ULONG)sizeof *sprite);
}

/* Allocate a channel and its image/blank buffers, or NULL. */
void *cl_sprite_new(UBYTE channel, UBYTE height)
{
    cl_sprite *sprite;
    UWORD *image;
    UWORD *blank;

    if (channel >= CL_SPRITE_COUNT || height < 1) {
        return NULL;
    }
    if (!cl_video_ensure_graphics()) {
        return NULL;
    }
    sprite = (cl_sprite *)AllocMem(
        (ULONG)sizeof *sprite, MEMF_ANY | MEMF_CLEAR);
    if (sprite == NULL) {
        return NULL;
    }
    sprite->simple.num = (UWORD)-1;
    if (GetSprite(&sprite->simple, (LONG)channel) < 0) {
        FreeMem(sprite, (ULONG)sizeof *sprite);
        return NULL;
    }
    sprite->simple.height = (UWORD)height;
    image = (UWORD *)AllocMem(
        cl_sprite_image_bytes((int)height), MEMF_CHIP | MEMF_CLEAR);
    blank = (UWORD *)AllocMem(
        cl_sprite_image_bytes((int)height), MEMF_CHIP | MEMF_CLEAR);
    if (image == NULL || blank == NULL) {
        if (image != NULL) {
            FreeMem(image, cl_sprite_image_bytes((int)height));
        }
        if (blank != NULL) {
            FreeMem(blank, cl_sprite_image_bytes((int)height));
        }
        (void)FreeSprite((WORD)sprite->simple.num);
        FreeMem(sprite, (ULONG)sizeof *sprite);
        return NULL;
    }
    sprite->channel = (int)channel;
    sprite->height = (int)height;
    sprite->x = 0;
    sprite->y = 0;
    sprite->visible = 0;
    sprite->attach = 0;
    sprite->image = image;
    sprite->blank = blank;
    sprite->screen = NULL;
    cl_sprite_channels[channel] = sprite;
    if (!cl_res_add(&sprite->res, cl_sprite_free, sprite)) {
        cl_sprite_destroy(sprite, 1);
        return NULL;
    }
    return sprite;
}

/* Hide the channel, wait one frame, and release the images and channel. */
void cl_sprite_free(void *handle)
{
    cl_sprite_destroy((cl_sprite *)handle, 1);
}

/* Attach a sprite to an Intuition screen's viewport. */
BOOL cl_sprite_attach_screen(void *sprite_handle, void *screen_handle)
{
    cl_sprite *sprite = (cl_sprite *)sprite_handle;
    struct Screen *screen = (struct Screen *)screen_handle;

    if (sprite == NULL || screen == NULL || sprite->screen != NULL) {
        return FALSE;
    }
    sprite->screen = screen;
    if ((screen->ViewPort.Modes & SPRITES) == 0) {
        sprite->owns_sprites_flag = 1;
        screen->ViewPort.Modes |= SPRITES;
    }
    ChangeSprite(&screen->ViewPort, &sprite->simple,
                 sprite->visible ? sprite->image : sprite->blank);
    if (sprite->attach && sprite->simple.posctldata != NULL) {
        sprite->simple.posctldata[1] |= CL_SPRITE_ATTACHED;
    }
    MoveSprite(&screen->ViewPort, &sprite->simple,
               (WORD)sprite->x, (WORD)sprite->y);
    RethinkDisplay();
    return TRUE;
}

/* Detach a sprite from its screen before the screen is released. The
 * channel is blanked and a frame passes first, so nothing is left showing;
 * the channel stays reserved for another screen. */
void cl_sprite_detach(void *handle)
{
    cl_sprite *sprite = (cl_sprite *)handle;

    if (sprite != NULL && sprite->screen != NULL) {
        cl_sprite_blank(sprite);
        if (cl_video_ensure_graphics()) {
            WaitTOF();
        }
        cl_sprite_release_mode(sprite);
        sprite->screen = NULL;
    }
}

/* Detach every channel that belongs to the closing screen. Each is blanked
 * first and one frame passes (once, however many there are) before the screen
 * goes, so sprite DMA no longer reads a visible image through its display. */
static void cl_sprite_screen_closing(struct Screen *screen)
{
    int index;
    int blanked = 0;

    for (index = 0; index < CL_SPRITE_COUNT; index++) {
        cl_sprite *sprite = cl_sprite_channels[index];
        if (sprite != NULL && sprite->screen == screen) {
            cl_sprite_blank(sprite);
            blanked = 1;
        }
    }
    if (blanked && cl_video_ensure_graphics()) {
        WaitTOF();
    }
    for (index = 0; index < CL_SPRITE_COUNT; index++) {
        cl_sprite *sprite = cl_sprite_channels[index];
        if (sprite != NULL && sprite->screen == screen) {
            /* The screen goes away, so its mode needs no restoring. */
            sprite->owns_sprites_flag = 0;
            sprite->screen = NULL;
        }
    }
}

/* Pack `16 * height` pixels into the image; a wrong count is ignored. */
void cl_sprite_set_pixels(void *handle, APTR pixels, ULONG count)
{
    cl_sprite *sprite = (cl_sprite *)handle;

    if (sprite == NULL || pixels == NULL ||
        count != (ULONG)(sprite->height * 16)) {
        return;
    }
    cl_sprite_pack(sprite->image, sprite->height, (const UBYTE *)pixels);
    if (sprite->visible) {
        cl_sprite_change_image(sprite, sprite->image);
    }
}

/* Move the channel; the caller keeps the sprite inside the visible screen. */
void cl_sprite_move(void *handle, LONG x, LONG y)
{
    cl_sprite *sprite = (cl_sprite *)handle;

    if (sprite == NULL || x < 0 || x > 511 || y < 0 || y > 255) {
        return;
    }
    sprite->x = (int)x;
    sprite->y = (int)y;
    cl_sprite_move_apply(sprite);
}

/* Show the channel. */
void cl_sprite_show(void *handle)
{
    cl_sprite *sprite = (cl_sprite *)handle;

    if (sprite == NULL) {
        return;
    }
    sprite->visible = 1;
    cl_sprite_change_image(sprite, sprite->image);
}

/* Hide the channel with the zero image. */
void cl_sprite_hide(void *handle)
{
    cl_sprite *sprite = (cl_sprite *)handle;

    if (sprite == NULL) {
        return;
    }
    sprite->visible = 0;
    cl_sprite_change_image(sprite, sprite->blank);
}

/* Attach `odd` to `even`, making the 16-color pair. */
BOOL cl_sprite_attach(void *even_handle, void *odd_handle)
{
    cl_sprite *even = (cl_sprite *)even_handle;
    cl_sprite *odd = (cl_sprite *)odd_handle;

    if (even == NULL || odd == NULL || even->height != odd->height ||
        even->screen != odd->screen ||
        (even->channel & 1) != 0 || odd->channel != even->channel + 1) {
        return FALSE;
    }
    odd->attach = 1;
    if (odd->screen != NULL) {
        cl_sprite_change_image(odd, odd->visible ? odd->image : odd->blank);
    }
    return TRUE;
}

/* Geometry and state accessors. */
UBYTE cl_sprite_channel(void *handle)
{
    const cl_sprite *sprite = (const cl_sprite *)handle;

    return sprite == NULL ? (UBYTE)0xFF : (UBYTE)sprite->channel;
}

UBYTE cl_sprite_height(void *handle)
{
    const cl_sprite *sprite = (const cl_sprite *)handle;

    return sprite == NULL ? 0 : (UBYTE)sprite->height;
}

LONG cl_sprite_x(void *handle)
{
    const cl_sprite *sprite = (const cl_sprite *)handle;

    return sprite == NULL ? 0 : (LONG)sprite->x;
}

LONG cl_sprite_y(void *handle)
{
    const cl_sprite *sprite = (const cl_sprite *)handle;

    return sprite == NULL ? 0 : (LONG)sprite->y;
}

BOOL cl_sprite_visible(void *handle)
{
    const cl_sprite *sprite = (const cl_sprite *)handle;

    return sprite != NULL && sprite->visible ? TRUE : FALSE;
}

/* Enable the four sprite-pair collision groups. */
void cl_sprite_enable_collisions(void)
{
    /* Without the hook nothing could reset CLXCON, so collisions stay off. */
    if (!cl_exit_hook_install()) {
        return;
    }
    cl_sprite_collisions_used = 1;
    CL_SPRITE_CUSTOM->clxcon = 0xF000;
}

/* Read and clear the collision data register. */
ULONG cl_sprite_collisions(void)
{
    return (ULONG)CL_SPRITE_CUSTOM->clxdat;
}

/* Create an animation over a fresh sprite channel and `frames` images. */
void *cl_sprite_animation_new(UBYTE channel, UBYTE height, UBYTE frames)
{
    cl_sprite_animation *animation;
    cl_sprite *sprite;
    int index;

    if (frames < 1 || frames > 8) {
        return NULL;
    }
    sprite = (cl_sprite *)cl_sprite_new(channel, height);
    if (sprite == NULL) {
        return NULL;
    }
    animation = (cl_sprite_animation *)AllocMem(
        (ULONG)sizeof *animation, MEMF_ANY | MEMF_CLEAR);
    if (animation == NULL) {
        cl_sprite_destroy(sprite, 1);
        return NULL;
    }
    animation->frames = (UWORD **)AllocMem(
        (ULONG)frames * (ULONG)sizeof(UWORD *), MEMF_ANY | MEMF_CLEAR);
    if (animation->frames == NULL) {
        FreeMem(animation, (ULONG)sizeof *animation);
        cl_sprite_destroy(sprite, 1);
        return NULL;
    }
    animation->sprite = sprite;
    animation->frame_count = (int)frames;
    animation->frame = 0;
    animation->frames[0] = sprite->image;
    /* The animation owns its sprite from here; only its own record remains. */
    cl_res_remove(&sprite->res);
    for (index = 1; index < (int)frames; index++) {
        animation->frames[index] = (UWORD *)AllocMem(
            cl_sprite_image_bytes((int)height), MEMF_CHIP | MEMF_CLEAR);
        if (animation->frames[index] == NULL) {
            int free_index;
            for (free_index = 0; free_index < index; free_index++) {
                FreeMem(animation->frames[free_index],
                        cl_sprite_image_bytes((int)height));
            }
            FreeMem(animation->frames, (ULONG)frames * (ULONG)sizeof(UWORD *));
            FreeMem(animation, (ULONG)sizeof *animation);
            sprite->image = NULL;
            cl_sprite_destroy(sprite, 1);
            return NULL;
        }
    }
    if (!cl_res_add(&animation->res, cl_sprite_animation_free, animation)) {
        cl_sprite_animation_free(animation);
        return NULL;
    }
    return animation;
}

/* Release every frame, the frame table, the sprite, and the animation. */
void cl_sprite_animation_free(void *handle)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;
    cl_sprite *sprite;
    int height;
    int index;

    if (animation == NULL) {
        return;
    }
    cl_res_remove(&animation->res);
    sprite = animation->sprite;
    if (sprite != NULL) {
        height = sprite->height;
        /* The sprite record owns the channel and the blank image; the
         * animation owns frame 0 and the other frames. */
        sprite->image = NULL;
        cl_sprite_destroy(sprite, 1);
        for (index = 0; index < animation->frame_count; index++) {
            if (animation->frames[index] != NULL) {
                FreeMem(animation->frames[index],
                        cl_sprite_image_bytes(height));
            }
        }
    }
    if (animation->frames != NULL) {
        FreeMem(animation->frames,
                (ULONG)animation->frame_count * (ULONG)sizeof(UWORD *));
    }
    FreeMem(animation, (ULONG)sizeof *animation);
}

/* Pack one animation frame. */
void cl_sprite_animation_set_frame(void *handle, UBYTE frame, APTR pixels,
                                   ULONG count)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation == NULL || pixels == NULL ||
        frame >= (UBYTE)animation->frame_count ||
        count != (ULONG)(animation->sprite->height * 16)) {
        return;
    }
    cl_sprite_pack(animation->frames[frame], animation->sprite->height,
                   (const UBYTE *)pixels);
    if (animation->frame == (int)frame && animation->sprite->visible) {
        cl_sprite_change_image(animation->sprite, animation->frames[frame]);
    }
}

/* Show one animation frame. */
void cl_sprite_animation_show_frame(void *handle, UBYTE frame)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation == NULL || frame >= (UBYTE)animation->frame_count) {
        return;
    }
    animation->frame = (int)frame;
    animation->sprite->image = animation->frames[frame];
    animation->sprite->visible = 1;
    cl_sprite_change_image(animation->sprite, animation->frames[frame]);
}

/* Advance to the next frame and show it. */
void cl_sprite_animation_next(void *handle)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation == NULL) {
        return;
    }
    animation->frame = (animation->frame + 1) % animation->frame_count;
    cl_sprite_animation_show_frame(handle, (UBYTE)animation->frame);
}

/* Move, show, or hide the animation's sprite. */
void cl_sprite_animation_move(void *handle, LONG x, LONG y)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation != NULL) {
        cl_sprite_move(animation->sprite, x, y);
    }
}

void cl_sprite_animation_show(void *handle)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation != NULL) {
        cl_sprite_show(animation->sprite);
    }
}

void cl_sprite_animation_hide(void *handle)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation != NULL) {
        cl_sprite_hide(animation->sprite);
    }
}

/* Attach the animation's sprite to an Intuition screen. */
BOOL cl_sprite_animation_attach_screen(void *handle, void *screen)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation == NULL) {
        return FALSE;
    }
    return cl_sprite_attach_screen(animation->sprite, screen);
}

/* Detach the animation's sprite from its screen. */
void cl_sprite_animation_detach(void *handle)
{
    cl_sprite_animation *animation = (cl_sprite_animation *)handle;

    if (animation != NULL) {
        cl_sprite_detach(animation->sprite);
    }
}

/* Return the current frame index. */
UBYTE cl_sprite_animation_frame(void *handle)
{
    const cl_sprite_animation *animation =
        (const cl_sprite_animation *)handle;

    return animation == NULL ? 0 : (UBYTE)animation->frame;
}

/* ------------------------------------------------------------------------- */
/* Audio, gameport input, and timer.device.                                   */
/*                                                                           */
/* `Audio` owns one IOAudio block per allocated channel plus a control block. */
/* A `Sample` is a chip-memory copy of signed 8-bit samples. The joystick     */
/* path uses the 1.3 JOY0DAT/JOY1DAT registers and the CIAAPRA fire bits.     */
/* ------------------------------------------------------------------------- */

typedef struct cl_sample {
    UBYTE *data;
    ULONG length;
    UWORD period;
    UWORD volume;
    UWORD cycles;
    cl_res res;
} cl_sample;

typedef struct cl_audio {
    struct MsgPort *port;
    struct IOAudio *open_block;
    struct IOAudio *control;
    struct IOAudio *channels[4];
    UBYTE masks[4];
    UBYTE mask;
    WORD alloc_key;
    int write_pending[4];
    cl_res res;
} cl_audio;

typedef struct cl_timer {
    struct MsgPort *port;
    struct TimeRequest *request;
    int pending;   /* a request is with timer.device */
    cl_res res;
} cl_timer;

/* Forward declarations for the partial-open cleanup and exit release. */
void cl_audio_free(void *handle);
void cl_sample_free(void *handle);
void cl_timer_free(void *handle);

/* Create a private reply port for a device request. */
static struct MsgPort *cl_device_port(void)
{
    return cl_port_new(NULL, 0);
}

/* Allocate one IOAudio block for an already-open audio device. */
static struct IOAudio *cl_audio_block(cl_audio *audio, UBYTE unit)
{
    struct IOAudio *block;

    block = (struct IOAudio *)AllocMem(
        (ULONG)sizeof *block, MEMF_PUBLIC | MEMF_CLEAR);
    if (block == NULL) {
        return NULL;
    }
    block->ioa_Request.io_Message.mn_ReplyPort = audio->port;
    block->ioa_Request.io_Message.mn_Node.ln_Pri = 0;
    block->ioa_Request.io_Device = audio->open_block->ioa_Request.io_Device;
    block->ioa_AllocKey = audio->alloc_key;
    block->ioa_Request.io_Unit = (struct Unit *)(ULONG)unit;
    return block;
}

/* Open audio.device and allocate `channels` (1..4). */
void *cl_audio_open(UBYTE channels)
{
    cl_audio *audio;
    struct IOAudio *block;
    UBYTE masks[4];
    int count;
    int index;
    int first = -1;
    BYTE error;

    if (channels < 1 || channels > 4) {
        return NULL;
    }
    audio = (cl_audio *)AllocMem(
        (ULONG)sizeof *audio, MEMF_ANY | MEMF_CLEAR);
    if (audio == NULL) {
        return NULL;
    }
    audio->port = cl_device_port();
    if (audio->port == NULL) {
        FreeMem(audio, (ULONG)sizeof *audio);
        return NULL;
    }
    audio->open_block = (struct IOAudio *)AllocMem(
        (ULONG)sizeof(struct IOAudio), MEMF_PUBLIC | MEMF_CLEAR);
    if (audio->open_block == NULL) {
        cl_port_delete(audio->port);
        FreeMem(audio, (ULONG)sizeof *audio);
        return NULL;
    }
    block = audio->open_block;
    block->ioa_Request.io_Message.mn_ReplyPort = audio->port;
    block->ioa_Request.io_Message.mn_Node.ln_Pri = 0;
    block->ioa_AllocKey = 0;
    /* The mask array is stored in the audio record so the device keeps a
     * valid pointer for the allocation. */
    count = 0;
    if (channels == 1) {
        masks[0] = 0x01;
        masks[1] = 0x02;
        masks[2] = 0x04;
        masks[3] = 0x08;
        count = 4;
    } else if (channels == 2) {
        masks[0] = 0x03;
        masks[1] = 0x0C;
        count = 2;
    } else if (channels == 3) {
        masks[0] = 0x07;
        masks[1] = 0x0E;
        count = 2;
    } else {
        masks[0] = 0x0F;
        count = 1;
    }
    for (index = 0; index < count; index++) {
        audio->masks[index] = masks[index];
    }
    block->ioa_Data = audio->masks;
    block->ioa_Length = (ULONG)count;
    error = OpenDevice((STRPTR) "audio.device", 0,
                       &block->ioa_Request, 0);
    if (error != 0) {
        FreeMem(block, (ULONG)sizeof(struct IOAudio));
        cl_port_delete(audio->port);
        FreeMem(audio, (ULONG)sizeof *audio);
        return NULL;
    }
    audio->alloc_key = block->ioa_AllocKey;
    audio->mask = (UBYTE)((ULONG)block->ioa_Request.io_Unit & 0x0F);
    if (audio->mask == 0) {
        CloseDevice(&block->ioa_Request);
        FreeMem(block, (ULONG)sizeof(struct IOAudio));
        cl_port_delete(audio->port);
        FreeMem(audio, (ULONG)sizeof *audio);
        return NULL;
    }
    for (index = 0; index < 4; index++) {
        UBYTE bit = (UBYTE)(1U << (unsigned)index);
        if ((audio->mask & bit) == 0) {
            continue;
        }
        if (first < 0) {
            block->ioa_Request.io_Unit = (struct Unit *)(ULONG)bit;
            block->ioa_AllocKey = audio->alloc_key;
            audio->channels[index] = block;
            first = index;
        } else {
            audio->channels[index] = cl_audio_block(audio, bit);
            if (audio->channels[index] == NULL) {
                cl_audio_free(audio);
                return NULL;
            }
        }
    }
    audio->control = cl_audio_block(audio, 0);
    if (audio->control == NULL ||
        !cl_res_add(&audio->res, cl_audio_free, audio)) {
        cl_audio_free(audio);
        return NULL;
    }
    return audio;
}

/* Abort a pending write and stop a channel. A `breakable` finish, the one
 * `audioStop` asks for, ends on a break while it waits for the write; the
 * release path waits plainly, so a break can never leave the channels
 * allocated system-wide. */
static void cl_audio_finish_channel(cl_audio *audio, int channel, int breakable)
{
    struct IOAudio *write;
    struct IOAudio *control;

    if (audio == NULL || channel < 0 || channel >= 4) {
        return;
    }
    write = audio->channels[channel];
    control = audio->control;
    if (write == NULL || control == NULL) {
        return;
    }
    control->ioa_Request.io_Unit =
        (struct Unit *)(ULONG)(1U << (unsigned)channel);
    control->ioa_AllocKey = audio->alloc_key;
    control->ioa_Request.io_Command = ADCMD_FINISH;
    control->ioa_Request.io_Flags = 0;
    if (!audio->write_pending[channel]) {
        return;
    }
    (void)DoIO(&control->ioa_Request);
    if (breakable) {
        cl_wait_io_or_break(&write->ioa_Request, &audio->write_pending[channel]);
    }
    (void)WaitIO(&write->ioa_Request);
    audio->write_pending[channel] = 0;
}

/* Stop playing channels, free the allocation, and close the device. */
void cl_audio_free(void *handle)
{
    cl_audio *audio = (cl_audio *)handle;
    int index;

    if (audio == NULL) {
        return;
    }
    cl_res_remove(&audio->res);
    if (audio->open_block != NULL &&
        audio->open_block->ioa_Request.io_Device != NULL) {
        for (index = 0; index < 4; index++) {
            if (audio->channels[index] != NULL) {
                cl_audio_finish_channel(audio, index, 0);
            }
        }
        audio->open_block->ioa_Request.io_Unit =
            (struct Unit *)(ULONG)audio->mask;
        audio->open_block->ioa_AllocKey = audio->alloc_key;
        audio->open_block->ioa_Request.io_Command = ADCMD_FREE;
        audio->open_block->ioa_Request.io_Flags = 0;
        (void)DoIO(&audio->open_block->ioa_Request);
        CloseDevice(&audio->open_block->ioa_Request);
    }
    for (index = 0; index < 4; index++) {
        if (audio->channels[index] != NULL &&
            audio->channels[index] != audio->open_block) {
            FreeMem(audio->channels[index],
                    (ULONG)sizeof(struct IOAudio));
        }
    }
    if (audio->control != NULL) {
        FreeMem(audio->control, (ULONG)sizeof(struct IOAudio));
    }
    if (audio->open_block != NULL) {
        FreeMem(audio->open_block, (ULONG)sizeof(struct IOAudio));
    }
    if (audio->port != NULL) {
        cl_port_delete(audio->port);
    }
    FreeMem(audio, (ULONG)sizeof *audio);
}

/* Return the allocated channel mask. */
UBYTE cl_audio_channels(void *handle)
{
    const cl_audio *audio = (const cl_audio *)handle;

    return audio == NULL ? 0 : audio->mask;
}

/* Start a sample on one allocated channel, or return false when busy. */
BOOL cl_audio_play(void *handle, UBYTE channel, void *sample_handle)
{
    cl_audio *audio = (cl_audio *)handle;
    cl_sample *sample = (cl_sample *)sample_handle;
    struct IOAudio *block;

    if (audio == NULL || sample == NULL || channel >= 4 ||
        (audio->mask & (UBYTE)(1U << (unsigned)channel)) == 0) {
        return FALSE;
    }
    block = audio->channels[channel];
    if (block == NULL) {
        return FALSE;
    }
    if (audio->write_pending[channel]) {
        if (CheckIO(&block->ioa_Request) == NULL) {
            return FALSE;
        }
        (void)WaitIO(&block->ioa_Request);
        audio->write_pending[channel] = 0;
    }
    block->ioa_Request.io_Command = CMD_WRITE;
    block->ioa_Request.io_Flags = ADIOF_PERVOL;
    block->ioa_Data = sample->data;
    block->ioa_Length = sample->length;
    block->ioa_Period = sample->period;
    block->ioa_Volume = sample->volume;
    block->ioa_Cycles = sample->cycles;
    /* ADIOF_PERVOL (1<<4) tells audio.device to take this request's period
     * and volume. SendIO zeroes io_Flags, which dropped it, so the channel
     * kept its previous settings and played no tone; BeginIO passes the flags
     * through. IOF_QUICK (bit 0) is clear, so the device replies to the port
     * exactly as after SendIO. */
    cl_begin_io(&block->ioa_Request);
    audio->write_pending[channel] = 1;
    return TRUE;
}

/* Stop the sound on one channel. */
void cl_audio_stop(void *handle, UBYTE channel)
{
    cl_audio *audio = (cl_audio *)handle;

    if (audio == NULL || channel >= 4 ||
        (audio->mask & (UBYTE)(1U << (unsigned)channel)) == 0) {
        return;
    }
    cl_audio_finish_channel(audio, (int)channel, 1);
}

/* Change the period and volume of a playing channel. */
BOOL cl_audio_control(void *handle, UBYTE channel, UWORD period, UBYTE volume)
{
    cl_audio *audio = (cl_audio *)handle;
    struct IOAudio *control;
    BYTE error;

    if (audio == NULL || channel >= 4 ||
        (audio->mask & (UBYTE)(1U << (unsigned)channel)) == 0 ||
        audio->control == NULL) {
        return FALSE;
    }
    control = audio->control;
    control->ioa_Request.io_Unit =
        (struct Unit *)(ULONG)(1U << (unsigned)channel);
    control->ioa_AllocKey = audio->alloc_key;
    control->ioa_Request.io_Command = ADCMD_PERVOL;
    control->ioa_Request.io_Flags = 0;
    control->ioa_Period = period;
    control->ioa_Volume = (UWORD)volume;
    error = DoIO(&control->ioa_Request);
    return error == 0 ? TRUE : FALSE;
}

/* Copy signed 8-bit samples into chip memory. */
void *cl_sample_new(APTR data, ULONG count, UWORD period, UBYTE volume,
                    UWORD cycles)
{
    cl_sample *sample;
    UBYTE *buffer;
    ULONG length;

    if (data == NULL || count == 0 || count > 131072UL) {
        return NULL;
    }
    length = (count + 1UL) & ~1UL;
    buffer = (UBYTE *)AllocMem(length, MEMF_CHIP | MEMF_CLEAR);
    if (buffer == NULL) {
        return NULL;
    }
    memcpy(buffer, data, (size_t)count);
    sample = (cl_sample *)AllocMem(
        (ULONG)sizeof *sample, MEMF_ANY | MEMF_CLEAR);
    if (sample == NULL) {
        FreeMem(buffer, length);
        return NULL;
    }
    sample->data = buffer;
    sample->length = length;
    sample->period = period;
    sample->volume = (UWORD)volume;
    sample->cycles = cycles;
    if (!cl_res_add(&sample->res, cl_sample_free, sample)) {
        cl_sample_free(sample);
        return NULL;
    }
    return sample;
}

/* Free a sample. The caller must have stopped its channel. */
void cl_sample_free(void *handle)
{
    cl_sample *sample = (cl_sample *)handle;

    if (sample == NULL) {
        return;
    }
    cl_res_remove(&sample->res);
    if (sample->data != NULL) {
        FreeMem(sample->data, sample->length);
    }
    FreeMem(sample, (ULONG)sizeof *sample);
}

ULONG cl_sample_length(void *handle)
{
    const cl_sample *sample = (const cl_sample *)handle;

    return sample == NULL ? 0 : sample->length;
}

UWORD cl_sample_period(void *handle)
{
    const cl_sample *sample = (const cl_sample *)handle;

    return sample == NULL ? 0 : sample->period;
}

UBYTE cl_sample_volume(void *handle)
{
    const cl_sample *sample = (const cl_sample *)handle;

    return sample == NULL ? 0 : (UBYTE)sample->volume;
}

UWORD cl_sample_cycles(void *handle)
{
    const cl_sample *sample = (const cl_sample *)handle;

    return sample == NULL ? 0 : sample->cycles;
}

/* Return the raw joystick word and the fire bit (bit 16), or 0. */
ULONG cl_input_state(UBYTE port)
{
    volatile struct Custom *custom = (volatile struct Custom *)0x00DFF000UL;
    volatile UBYTE *ciaapra = (volatile UBYTE *)0x00BFE001UL;
    ULONG state;

    if (port > 1) {
        return 0;
    }
    state = (ULONG)(port == 0 ? custom->joy0dat : custom->joy1dat);
    if ((*ciaapra & (port == 0 ? 0x40U : 0x80U)) == 0) {
        state |= 0x10000UL;
    }
    return state;
}

/* Open timer.device UNIT_VBLANK. */
void *cl_timer_open(void)
{
    cl_timer *timer;

    timer = (cl_timer *)AllocMem(
        (ULONG)sizeof *timer, MEMF_ANY | MEMF_CLEAR);
    if (timer == NULL) {
        return NULL;
    }
    timer->port = cl_device_port();
    if (timer->port == NULL) {
        FreeMem(timer, (ULONG)sizeof *timer);
        return NULL;
    }
    timer->request = (struct TimeRequest *)AllocMem(
        (ULONG)sizeof(struct TimeRequest), MEMF_PUBLIC | MEMF_CLEAR);
    if (timer->request == NULL) {
        cl_port_delete(timer->port);
        FreeMem(timer, (ULONG)sizeof *timer);
        return NULL;
    }
    timer->request->tr_node.io_Message.mn_ReplyPort = timer->port;
    if (OpenDevice((STRPTR) "timer.device", UNIT_VBLANK,
                   &timer->request->tr_node, 0) != 0) {
        FreeMem(timer->request, (ULONG)sizeof(struct TimeRequest));
        cl_port_delete(timer->port);
        FreeMem(timer, (ULONG)sizeof *timer);
        return NULL;
    }
    if (!cl_res_add(&timer->res, cl_timer_free, timer)) {
        cl_timer_free(timer);
        return NULL;
    }
    return timer;
}

/* Wait `ticks` vertical blanks. */
BOOL cl_timer_wait(void *handle, ULONG ticks)
{
    cl_timer *timer = (cl_timer *)handle;
    BYTE error;

    if (timer == NULL) {
        return FALSE;
    }
    timer->request->tr_node.io_Command = TR_ADDREQUEST;
    timer->request->tr_node.io_Flags = 0;
    /* timer.device takes seconds and microseconds even for UNIT_VBLANK;
     * convert PAL 50 Hz ticks to a relative delay. */
    timer->request->tr_time.tv_secs = ticks / 50UL;
    timer->request->tr_time.tv_micro = (ticks % 50UL) * 20000UL;
    timer->pending = 1;
    SendIO(&timer->request->tr_node);
    cl_wait_io_or_break(&timer->request->tr_node, &timer->pending);
    error = (BYTE)WaitIO(&timer->request->tr_node);
    timer->pending = 0;
    return error == 0 ? TRUE : FALSE;
}

/* Close timer.device. */
void cl_timer_free(void *handle)
{
    cl_timer *timer = (cl_timer *)handle;

    if (timer == NULL) {
        return;
    }
    cl_res_remove(&timer->res);
    if (timer->request != NULL) {
        if (timer->pending) {
            (void)AbortIO(&timer->request->tr_node);
            (void)WaitIO(&timer->request->tr_node);
            timer->pending = 0;
        }
        CloseDevice(&timer->request->tr_node);
        FreeMem(timer->request, (ULONG)sizeof(struct TimeRequest));
    }
    if (timer->port != NULL) {
        cl_port_delete(timer->port);
    }
    FreeMem(timer, (ULONG)sizeof *timer);
}

/* ------------------------------------------------------------------------- */
/* Text/fonts and layers.                                                     */
/*                                                                           */
/* A Font owns a TextFont from OpenFont/OpenDiskFont, or borrows             */
/* GfxBase->DefaultFont. A Layer borrows the screen's LayerInfo and the       */
/* caller's Bitmap; its RastPort provides the layers-library clip.            */
/* ------------------------------------------------------------------------- */

typedef struct cl_font {
    struct TextFont *font;
    int owns;
    ULONG chunk;  /* characters TextLength measures without wrapping a WORD */
    cl_res res;   /* recorded only for a font this handle owns */
} cl_font;

typedef struct cl_layer {
    struct Layer *layer;
    struct Layer_Info *info;
    int bitmap_width;
    int bitmap_height;
    int width;
    int height;
    UBYTE updating; /* 1 after a successful layerBeginUpdate, 2 after a failed one, until layerEndUpdate */
    cl_res res;
} cl_layer;

/* Remove a clip region the program installed. The layers library requires
 * this before DeleteLayer, and a region being disposed must not stay
 * installed. Installing NULL always succeeds. It never ends an update. */
static void cl_layer_unclip(cl_layer *layer)
{
    if (layer->layer->ClipRegion != NULL) {
        (void)InstallClipRegion(layer->layer, NULL);
    }
}

void cl_layer_free(void *handle);

/* Build the TextAttr used by both font openers. */
static void cl_font_attr(struct TextAttr *attr, char *name, UWORD size,
                         UBYTE style)
{
    attr->ta_Name = (STRPTR)name;
    attr->ta_YSize = size;
    attr->ta_Style = style;
    attr->ta_Flags = 0;
}

void cl_font_free(void *handle);

/* Wrap an owned TextFont, or NULL. */
/* The most characters one TextLength call can measure without its WORD
 * result wrapping: 32767 over the widest per-character advance the font can
 * give. A character moves the pen by its kern and its space (the XSize cell
 * without a space table); the bound takes the larger of the space and the
 * cell plus the kern's size, for every glyph and the default glyph after
 * HiChar. A fresh RastPort adds no extra spacing. */
static ULONG cl_font_chunk(const struct TextFont *font)
{
    const WORD *kerns = (const WORD *)font->tf_CharKern;
    const WORD *spaces = (const WORD *)font->tf_CharSpace;
    ULONG glyphs = (ULONG)(font->tf_HiChar - font->tf_LoChar) + 2UL;
    ULONG widest = (ULONG)font->tf_XSize;
    ULONG i;

    for (i = 0; i < glyphs; i++) {
        LONG space = spaces != NULL ? (LONG)spaces[i] : 0;
        LONG kern = kerns != NULL ? (LONG)kerns[i] : 0;
        ULONG step = (ULONG)(space < 0 ? -space : space);
        if (step < (ULONG)font->tf_XSize) {
            step = (ULONG)font->tf_XSize;
        }
        step += (ULONG)(kern < 0 ? -kern : kern);
        if (step > widest) {
            widest = step;
        }
    }
    if (widest == 0) {
        widest = 1;
    }
    return 32767UL / widest > 0 ? 32767UL / widest : 1UL;
}

static void *cl_font_wrap(struct TextFont *font, int owns)
{
    cl_font *handle;

    if (font == NULL) {
        return NULL;
    }
    handle = (cl_font *)AllocMem(
        (ULONG)sizeof *handle, MEMF_ANY | MEMF_CLEAR);
    if (handle == NULL) {
        if (owns) {
            CloseFont(font);
        }
        return NULL;
    }
    handle->font = font;
    handle->owns = owns;
    handle->chunk = cl_font_chunk(font);
    if (owns && !cl_res_add(&handle->res, cl_font_free, handle)) {
        cl_font_free(handle);
        return NULL;
    }
    return handle;
}

/* Open a font through graphics.library. */
void *cl_font_open(char *name, UWORD size, UBYTE style)
{
    struct TextAttr attr;
    struct TextFont *font;

    if (name == NULL || size == 0) {
        return NULL;
    }
    if (!cl_video_ensure_graphics()) {
        return NULL;
    }
    cl_font_attr(&attr, name, size, style);
    font = OpenFont(&attr);
    return cl_font_wrap(font, 1);
}

/* Open a disk font through diskfont.library. */
void *cl_font_open_disk(char *name, UWORD size, UBYTE style)
{
    struct TextAttr attr;
    struct TextFont *font;

    if (name == NULL || size == 0) {
        return NULL;
    }
    if (!cl_video_ensure_graphics()) {
        return NULL;
    }
    if (cl_lib_open(&DiskfontBase, "diskfont.library", 33) == NULL) {
        return NULL;
    }
    cl_font_attr(&attr, name, size, style);
    font = OpenDiskFont(&attr);
    return cl_font_wrap(font, 1);
}

/* Borrow the ROM default font. */
void *cl_font_default(void)
{
    if (!cl_video_ensure_graphics()) {
        return NULL;
    }
    return cl_font_wrap(GfxBase->DefaultFont, 0);
}

/* Close an owned font; the default font is left untouched. */
void cl_font_free(void *handle)
{
    cl_font *font = (cl_font *)handle;

    if (font == NULL) {
        return;
    }
    cl_res_remove(&font->res);
    if (font->owns && font->font != NULL) {
        CloseFont(font->font);
    }
    FreeMem(font, (ULONG)sizeof *font);
}

/* Measure text with the font on a temporary RastPort. TextLength returns a
 * WORD, so the text is measured in chunks that cannot wrap it and the parts
 * are summed; a sum beyond the LONG range saturates at its maximum. */
LONG cl_text_width(void *handle, APTR text, ULONG count)
{
    cl_font *font = (cl_font *)handle;
    struct RastPort rast_port;
    const UBYTE *at = (const UBYTE *)text;
    LONG sum = 0;

    if (font == NULL || font->font == NULL || text == NULL) {
        return 0;
    }
    InitRastPort(&rast_port);
    (void)SetFont(&rast_port, font->font);
    while (count > 0) {
        ULONG n = count < font->chunk ? count : font->chunk;
        LONG part = (LONG)TextLength(&rast_port, (STRPTR)at, n);
        if (part > 0 && sum > 0x7FFFFFFFL - part) {
            return 0x7FFFFFFFL;
        }
        sum += part;
        at += n;
        count -= n;
    }
    return sum;
}

/* Return the font's Y size. */
LONG cl_text_height(void *handle)
{
    const cl_font *font = (const cl_font *)handle;

    return font == NULL || font->font == NULL ? 0 : (LONG)font->font->tf_YSize;
}

/* The columns Text() can touch for one string on a screen, and the run of
 * characters whose columns meet the visible width. A screen's RastPort has no
 * layer, so Text() does not clip: the runtime must know where every glyph
 * can land before it draws. */
typedef struct cl_text_span {
    LONG left;       /* first column any character can touch */
    LONG right;      /* last column any character can touch */
    ULONG first;     /* first character of the visible run */
    ULONG count;     /* characters in the visible run; 0 when none */
    LONG run_pen;    /* pen x before the run's first character */
    LONG run_left;   /* first column the run can touch */
    LONG run_right;  /* last column the run can touch */
} cl_text_span;

/* A pen position beyond this distance from the origin means the string spans
 * more pixels than any screen; the walk stops there before LONG overflows. */
#define CL_TEXT_PEN_LIMIT (1L << 28)

/* Walk the characters from pen x and record, in `span`, a column range that
 * contains every pixel Text() can touch, from the font as SetFont left it.
 * Per character, Text() moves the pen by the kern, draws the glyph as wide
 * as its CharLoc entry, then moves by the space and the RastPort's extra
 * spacing; the JAM2 background spans every point the pen passes. The kern
 * and space tables are signed and already carry a right-to-left font's
 * direction, so the walk adds them as they are. Nothing is narrower than the
 * font's XSize cell. Codes outside LoChar..HiChar use the default glyph after
 * HiChar. Returns FALSE when the pen leaves the walkable range. */
static BOOL cl_text_box(const struct TextFont *font, const struct RastPort *rp,
                        const UBYTE *text, ULONG count, LONG x, LONG width,
                        cl_text_span *span)
{
    const WORD *kerns = (const WORD *)font->tf_CharKern;
    const WORD *spaces = (const WORD *)font->tf_CharSpace;
    const UWORD *locs = (const UWORD *)font->tf_CharLoc;
    LONG pen = x;
    LONG run_left = 0;
    LONG run_right = 0;
    BOOL in_run = FALSE;
    ULONG i;

    span->left = x;
    span->right = x;
    span->first = 0;
    span->count = 0;
    span->run_pen = x;
    span->run_left = x;
    span->run_right = x;
    for (i = 0; i < count; i++) {
        ULONG code = text[i];
        ULONG index;
        LONG kern;
        LONG space;
        LONG glyph;
        LONG advance;
        LONG left;
        LONG right;

        if (code >= font->tf_LoChar && code <= font->tf_HiChar) {
            index = code - font->tf_LoChar;
        } else {
            index = (ULONG)(font->tf_HiChar - font->tf_LoChar) + 1UL;
        }
        kern = kerns != NULL ? (LONG)kerns[index] : 0;
        space = spaces != NULL ? (LONG)spaces[index] : (LONG)font->tf_XSize;
        glyph = locs != NULL ? (LONG)locs[index * 2 + 1] : (LONG)font->tf_XSize;
        advance = kern + space + (LONG)rp->TxSpacing;
        left = pen;
        if (pen + kern < left) {
            left = pen + kern;
        }
        if (pen + kern + space < left) {
            left = pen + kern + space;
        }
        if (pen + advance < left) {
            left = pen + advance;
        }
        right = pen + kern + glyph;
        if (pen + kern + space > right) {
            right = pen + kern + space;
        }
        if (pen + advance > right) {
            right = pen + advance;
        }
        if (pen + (LONG)font->tf_XSize > right) {
            right = pen + (LONG)font->tf_XSize;
        }
        right -= 1;

        if (i == 0 || left < span->left) {
            span->left = left;
        }
        if (i == 0 || right > span->right) {
            span->right = right;
        }
        /* The run spans the first to the last character that meets the
         * visible width, with every character between them. */
        if (in_run) {
            if (left < run_left) {
                run_left = left;
            }
            if (right > run_right) {
                run_right = right;
            }
        }
        if (right >= 0 && left <= width - 1) {
            if (!in_run) {
                in_run = TRUE;
                span->first = i;
                span->run_pen = pen;
                run_left = left;
                run_right = right;
            }
            span->count = i - span->first + 1;
            span->run_left = run_left;
            span->run_right = run_right;
        }
        pen += advance;
        if (pen > CL_TEXT_PEN_LIMIT || pen < -CL_TEXT_PEN_LIMIT) {
            return FALSE;
        }
    }
    return TRUE;
}

/* Draw the visible run of a partly visible string. Text() renders the run
 * into a cleared two-plane chip raster with pens 3 (APen) and 2 (BPen), so
 * plane 1 marks every pixel Text() touched and plane 0 every pixel it drew in
 * the APen. Two template blits of the visible part then reproduce JAM1, JAM2,
 * and INVERSVID on the screen: the touched pixels in the screen's BPen, then
 * the APen pixels over them. COMPLEMENT complements the touched pixels. The
 * screen's pens and mode are restored. Text too wide for the raster rules, or
 * a failed allocation, draws nothing. */
CL_NOINLINE void cl_text_draw_clipped(struct RastPort *screen_rp, LONG top,
                                      LONG width, LONG height,
                                      const UBYTE *text,
                                      const cl_text_span *span)
{
    struct TextFont *font = screen_rp->Font;
    struct BitMap raster;
    struct RastPort temp;
    LONG raster_width = span->run_right - span->run_left + 1;
    LONG raster_height = (LONG)font->tf_YSize;
    ULONG plane_size;
    LONG vx0;
    LONG vy0;
    LONG vx1;
    LONG vy1;
    LONG bytes_per_row;
    UBYTE mode = screen_rp->DrawMode;
    UBYTE apen = (UBYTE)screen_rp->FgPen;
    UBYTE bpen = (UBYTE)screen_rp->BgPen;

    if (raster_width > width + 512 ||
        (GfxBase->LibNode.lib_Version < 36 && raster_width > 1008)) {
        return;
    }
    /* Cleared, so the planes past the depth are NULL for any patched
     * graphics routine that looks at them. */
    memset(&raster, 0, sizeof raster);
    InitBitMap(&raster, 2, raster_width, raster_height);
    plane_size = (ULONG)raster.BytesPerRow * (ULONG)raster_height;
    raster.Planes[0] = (PLANEPTR)AllocMem(plane_size, MEMF_CHIP | MEMF_CLEAR);
    raster.Planes[1] = (PLANEPTR)AllocMem(plane_size, MEMF_CHIP | MEMF_CLEAR);
    if (raster.Planes[0] == NULL || raster.Planes[1] == NULL) {
        if (raster.Planes[0] != NULL) {
            FreeMem(raster.Planes[0], plane_size);
        }
        if (raster.Planes[1] != NULL) {
            FreeMem(raster.Planes[1], plane_size);
        }
        return;
    }
    InitRastPort(&temp);
    temp.BitMap = &raster;
    (void)SetFont(&temp, font);
    SetDrMd(&temp, (ULONG)mode);
    temp.TxSpacing = screen_rp->TxSpacing;
    SetAPen(&temp, 3);
    SetBPen(&temp, 2);
    Move(&temp, span->run_pen - span->run_left, (LONG)font->tf_Baseline);
    (void)Text(&temp, (STRPTR)(text + span->first), span->count);

    /* The visible part, in raster coordinates. */
    vx0 = span->run_left < 0 ? -span->run_left : 0;
    vy0 = top < 0 ? -top : 0;
    vx1 = span->run_right > width - 1 ? width - 1 - span->run_left
                                      : raster_width - 1;
    vy1 = top + raster_height - 1 > height - 1 ? height - 1 - top
                                                : raster_height - 1;
    bytes_per_row = (LONG)raster.BytesPerRow;
    if (vx0 <= vx1 && vy0 <= vy1) {
        LONG offset = vy0 * bytes_per_row + (vx0 >> 4) * 2;
        LONG dest_x = span->run_left + vx0;
        LONG dest_y = top + vy0;
        LONG size_x = vx1 - vx0 + 1;
        LONG size_y = vy1 - vy0 + 1;

        if (mode & COMPLEMENT) {
            SetDrMd(screen_rp, COMPLEMENT);
            BltTemplate(raster.Planes[0] + offset, vx0 & 15, bytes_per_row,
                        screen_rp, dest_x, dest_y, size_x, size_y);
        } else {
            SetDrMd(screen_rp, JAM1);
            SetAPen(screen_rp, (ULONG)bpen);
            BltTemplate(raster.Planes[1] + offset, vx0 & 15, bytes_per_row,
                        screen_rp, dest_x, dest_y, size_x, size_y);
            SetAPen(screen_rp, (ULONG)apen);
            BltTemplate(raster.Planes[0] + offset, vx0 & 15, bytes_per_row,
                        screen_rp, dest_x, dest_y, size_x, size_y);
        }
        SetDrMd(screen_rp, (ULONG)mode);
    }
    /* The blitter may still read the raster. */
    WaitBlit();
    FreeMem(raster.Planes[0], plane_size);
    FreeMem(raster.Planes[1], plane_size);
}

/* Draw text on an Intuition screen. The screen's RastPort has no layer, so
 * nothing clips Text() there: text that fits is drawn directly, as always;
 * text partly outside the screen's bitmap is clipped at its edge; text fully
 * outside, out of range, empty, or a colour font that does not fit draws
 * nothing. */
void cl_text_draw(void *screen_handle, void *font_handle, LONG x, LONG y,
                  UBYTE pen, APTR text, ULONG count)
{
    struct Screen *screen = (struct Screen *)screen_handle;
    cl_font *font = (cl_font *)font_handle;
    struct RastPort *rast_port;
    struct TextFont *old_font;
    struct TextFont *face;
    cl_text_span span;
    LONG width;
    LONG height;
    LONG top;
    LONG bottom;

    if (screen == NULL || font == NULL || font->font == NULL || text == NULL) {
        return;
    }
    rast_port = &screen->RastPort;
    old_font = rast_port->Font;
    (void)SetFont(rast_port, font->font);
    SetAPen(rast_port, (ULONG)pen);
    /* SetFont may adjust the font's spacing tables, so they are read after
     * it; it also clears any soft style, so no bold or italic widening. */
    face = rast_port->Font;
    if (x < -32768 || x > 32767 || y < -32768 || y > 32767 ||
        count == 0 || count > 32767) {
        (void)SetFont(rast_port, old_font);
        return;
    }
    width = (LONG)screen->Width;
    if ((LONG)rast_port->BitMap->BytesPerRow * 8 < width) {
        width = (LONG)rast_port->BitMap->BytesPerRow * 8;
    }
    height = (LONG)screen->Height;
    if ((LONG)rast_port->BitMap->Rows < height) {
        height = (LONG)rast_port->BitMap->Rows;
    }
    top = y - (LONG)face->tf_Baseline;
    bottom = top + (LONG)face->tf_YSize - 1;
    if (cl_text_box(face, rast_port, (const UBYTE *)text, count, x, width,
                    &span)) {
        if (span.left >= 0 && span.right <= width - 1 && top >= 0 &&
            bottom <= height - 1) {
            Move(rast_port, x, y);
            (void)Text(rast_port, (STRPTR)text, count);
        } else if (span.count != 0 && bottom >= 0 && top <= height - 1 &&
                   (face->tf_Style & FSF_COLORFONT) == 0) {
            cl_text_draw_clipped(rast_port, top, width, height,
                                 (const UBYTE *)text, &span);
        }
    }
    (void)SetFont(rast_port, old_font);
}

/* Draw text on an Intuition window's inner RastPort. */
void cl_window_text_draw(void *window_handle, void *font_handle, LONG x,
                         LONG y, UBYTE pen, APTR text, ULONG count)
{
    cl_window *handle = (cl_window *)window_handle;
    cl_font *font = (cl_font *)font_handle;
    struct RastPort *rast_port;
    struct TextFont *old_font;

    if (handle == NULL || handle->window == NULL || font == NULL
        || font->font == NULL || text == NULL) {
        return;
    }
    /* Text takes a WORD count. */
    if (count > 32767) {
        count = 32767;
    }
    rast_port = handle->window->RPort;
    old_font = rast_port->Font;
    (void)SetFont(rast_port, font->font);
    SetAPen(rast_port, (ULONG)pen);
    Move(rast_port, x, y);
    (void)Text(rast_port, (STRPTR)text, count);
    (void)SetFont(rast_port, old_font);
}

/* Create a front layer over a caller-owned bitmap. Creating and deleting a
 * layer blit (on Kickstart 2.0 and later they also backfill), so each call
 * waits for the blitter: the program may read or free the bitmap as soon as
 * this returns. */
void *cl_layer_new(void *bitmap_handle, LONG x0, LONG y0, LONG x1, LONG y1)
{
    cl_video_bitmap *bitmap = (cl_video_bitmap *)bitmap_handle;
    cl_layer *handle;
    struct Layer *layer;
    struct Layer_Info *info;
    int width;
    int height;

    if (bitmap == NULL || x0 < 0 || y0 < 0 || x1 < x0 || y1 < y0) {
        return NULL;
    }
    if (x1 >= bitmap->width || y1 >= bitmap->height) {
        return NULL;
    }
    width = (int)(x1 - x0 + 1);
    height = (int)(y1 - y0 + 1);
    if (cl_lib_open(&LayersBase, "layers.library", 33) == NULL) {
        return NULL;
    }
    info = NewLayerInfo();
    if (info == NULL) {
        return NULL;
    }
    layer = CreateUpfrontLayer(info, &bitmap->bitmap,
                               x0, y0, x1, y1, LAYERSIMPLE, NULL);
    WaitBlit();
    if (layer == NULL) {
        DisposeLayerInfo(info);
        return NULL;
    }
    handle = (cl_layer *)AllocMem(
        (ULONG)sizeof *handle, MEMF_ANY | MEMF_CLEAR);
    if (handle == NULL) {
        (void)DeleteLayer(0, layer);
        WaitBlit();
        DisposeLayerInfo(info);
        return NULL;
    }
    handle->layer = layer;
    handle->info = info;
    handle->bitmap_width = (int)bitmap->width;
    handle->bitmap_height = (int)bitmap->height;
    handle->width = width;
    handle->height = height;
    if (!cl_res_add(&handle->res, cl_layer_free, handle)) {
        cl_layer_free(handle);
        return NULL;
    }
    return handle;
}

/* Delete the layer; the screen and bitmap stay caller-owned. The delete may
 * blit a backfill into the bitmap, so the call waits for the blitter before
 * the caller can free the bitmap. */
void cl_layer_free(void *handle)
{
    cl_layer *layer = (cl_layer *)handle;

    if (layer == NULL) {
        return;
    }
    cl_res_remove(&layer->res);
    if (layer->layer != NULL) {
        LONG deleted;

        /* A layer freed between layerBeginUpdate and layerEndUpdate, by the
         * program or at exit, ends the update first. No handle is left to end
         * it later, and BeginUpdate needs its EndUpdate even when it failed.
         * The redraw is not complete, so the damage is kept. */
        if (layer->updating) {
            EndUpdate(layer->layer, FALSE);
            layer->updating = 0;
        }
        cl_layer_unclip(layer);
        deleted = DeleteLayer(0, layer->layer);
        WaitBlit();
        if (!deleted) {
            /* The layer is still live; leak the Layer_Info rather than dispose
             * it under the library. */
            layer->layer = NULL;
            FreeMem(layer, (ULONG)sizeof *layer);
            return;
        }
        layer->layer = NULL;
    }
    if (layer->info != NULL) {
        DisposeLayerInfo(layer->info);
        layer->info = NULL;
    }
    FreeMem(layer, (ULONG)sizeof *layer);
}

/* Move the layer by a delta. The move blits the layer's contents, so the
 * call waits for the blitter before it returns. */
BOOL cl_layer_move(void *handle, LONG dx, LONG dy)
{
    cl_layer *layer = (cl_layer *)handle;
    LONG min_x;
    LONG min_y;
    LONG max_x;
    LONG max_y;
    LONG moved;

    if (layer == NULL || layer->layer == NULL) {
        return FALSE;
    }
    min_x = (LONG)layer->layer->bounds.MinX + dx;
    min_y = (LONG)layer->layer->bounds.MinY + dy;
    max_x = (LONG)layer->layer->bounds.MaxX + dx;
    max_y = (LONG)layer->layer->bounds.MaxY + dy;
    if (min_x < 0 || min_y < 0 ||
        max_x >= layer->bitmap_width || max_y >= layer->bitmap_height) {
        return FALSE;
    }
    moved = MoveLayer(0, layer->layer, dx, dy);
    WaitBlit();
    return moved ? TRUE : FALSE;
}

/* Resize the layer by a delta. The resize blits, so the call waits for the
 * blitter before it returns. */
BOOL cl_layer_size(void *handle, LONG dw, LONG dh)
{
    cl_layer *layer = (cl_layer *)handle;
    LONG max_x;
    LONG max_y;
    LONG result;

    if (layer == NULL || layer->layer == NULL) {
        return FALSE;
    }
    max_x = (LONG)layer->layer->bounds.MaxX + dw;
    max_y = (LONG)layer->layer->bounds.MaxY + dh;
    if (max_x < (LONG)layer->layer->bounds.MinX ||
        max_y < (LONG)layer->layer->bounds.MinY ||
        max_x >= layer->bitmap_width || max_y >= layer->bitmap_height) {
        return FALSE;
    }
    result = SizeLayer(0, layer->layer, dw, dh);
    WaitBlit();
    if (result) {
        layer->width += (int)dw;
        layer->height += (int)dh;
        return TRUE;
    }
    return FALSE;
}

/* Fill an inclusive rectangle through the layer's clipped RastPort. The
 * fill runs on the blitter, so the call waits for it: the program may read
 * the same bitmap with the CPU as soon as it returns. */
void cl_layer_fill(void *handle, LONG x1, LONG y1, LONG x2, LONG y2, UBYTE pen)
{
    cl_layer *layer = (cl_layer *)handle;

    if (layer == NULL || layer->layer == NULL) {
        return;
    }
    cl_order_rect(&x1, &y1, &x2, &y2);
    SetAPen(layer->layer->rp, (ULONG)pen);
    RectFill(layer->layer->rp, x1, y1, x2, y2);
    WaitBlit();
}

/* Clear the whole layer, waiting for the blitter as the fill does. */
void cl_layer_clear(void *handle, UBYTE pen)
{
    cl_layer *layer = (cl_layer *)handle;

    if (layer == NULL || layer->layer == NULL) {
        return;
    }
    SetRast(layer->layer->rp, (ULONG)pen);
    WaitBlit();
}

/* Draw text through the layer's clipped RastPort, waiting for the blitter
 * before returning as the fill does. */
void cl_layer_text(void *handle, void *font_handle, LONG x, LONG y, UBYTE pen,
                   APTR text, ULONG count)
{
    cl_layer *layer = (cl_layer *)handle;
    cl_font *font = (cl_font *)font_handle;
    struct RastPort *rast_port;
    struct TextFont *old_font;

    if (layer == NULL || layer->layer == NULL || font == NULL ||
        font->font == NULL || text == NULL) {
        return;
    }
    /* Text takes a WORD count. */
    if (count > 32767) {
        count = 32767;
    }
    rast_port = layer->layer->rp;
    old_font = rast_port->Font;
    (void)SetFont(rast_port, font->font);
    SetAPen(rast_port, (ULONG)pen);
    Move(rast_port, x, y);
    (void)Text(rast_port, (STRPTR)text, count);
    WaitBlit();
    (void)SetFont(rast_port, old_font);
}

/* Begin the layer damage protocol; false means the caller must not draw. */
BOOL cl_layer_begin_update(void *handle)
{
    cl_layer *layer = (cl_layer *)handle;
    LONG began;

    if (layer == NULL || layer->layer == NULL) {
        return FALSE;
    }
    /* Recorded whatever BeginUpdate returns: a failed begin still needs its
     * EndUpdate, with FALSE, since no damage list was installed to redraw. */
    began = BeginUpdate(layer->layer);
    layer->updating = began ? 1 : 2;
    return began ? TRUE : FALSE;
}

/* End the layer damage protocol: TRUE after a successful begin, since the
 * redraw is complete; FALSE after a failed one; nothing when no update is
 * open. */
void cl_layer_end_update(void *handle)
{
    cl_layer *layer = (cl_layer *)handle;

    if (layer != NULL && layer->layer != NULL && layer->updating != 0) {
        EndUpdate(layer->layer, layer->updating == 1 ? TRUE : FALSE);
        layer->updating = 0;
    }
}

/* --- The exit hook. -------------------------------------------------------
 *
 * libnix runs `atexit` functions before it closes stdio, frees its memory
 * pool, and closes the libraries it opened itself, so everything the hook
 * releases is still usable here. It prints nothing, except the fault line of a
 * worker whose fault nobody reported, after any line the main task printed.
 *
 * The phases run in a fixed order:
 * 1. interrupt servers, which run asynchronously in the program's code;
 * 2. worker tasks the program never joined, which also run its code;
 * 3. the registry, newest record first, so a dependent goes before what it
 *    depends on;
 * 4. the custom-chip state the shim changed;
 * 5. the library bases the shim opened itself.
 *
 * Each step pops or clears its state before it acts, and loops reread their
 * state instead of keeping a saved neighbour, because a release may remove
 * other records. A nested `exit` from a release re-enters the hook through
 * libnix, which then finishes what is left. */
void cl_exit_hook(void)
{
    cl_res *node;
    cl_task *worker;

    cl_exiting = 1;

    if (cl_vblank_handler != NULL) {
        cl_vblank_handler = NULL;
        cl_vblank_token = 0;
        RemIntServer(INTB_VERTB, &cl_vblank_server);
    }
    if (cl_ports_handler != NULL) {
        cl_ports_handler = NULL;
        cl_ports_token = 0;
        RemIntServer(INTB_PORTS, &cl_ports_server);
    }
    /* A handler's fault the main task never reached a wait to report is
     * printed now that no handler can run, after any line the main task
     * printed; the program keeps its own exit code. */
    (void)cl_irq_print_fault();
    if (cl_irq_signal >= 0) {
        SetSignal(0, 1UL << cl_irq_signal);
        FreeSignal(cl_irq_signal);
        cl_irq_signal = -1;
    }

    /* Workers the program never joined. A fault one recorded and nobody
     * reported is printed first, while its text is still valid; then the
     * worker is removed without waiting, whether it is parked, ready, or
     * still running. */
    while ((worker = cl_worker_head) != NULL) {
        if (worker->fault_kind != CL_FAULT_NONE && !worker->fault_reported) {
            worker->fault_reported = 1;
            cl_worker_print_fault(worker);
        }
        if (!worker->removed) {
            worker->removed = 1;
            Forbid();
            RemTask(worker->task);
            Permit();
            /* A signal the worker sent but nobody waited for must not wake
             * whatever reuses the bit in this process. */
            SetSignal(0, 1UL << worker->signal_bit);
            FreeSignal(worker->signal_bit);
        }
        cl_worker_unlink(worker);
        worker->magic = 0;
        FreeMem(worker, (ULONG)sizeof *worker);
    }

    while ((node = cl_res_tail) != NULL) {
        void (*release)(void *) = node->release;
        void *handle = node->handle;
        UBYTE side = node->side;

        cl_res_unlink(node);
        if (side) {
            FreeMem(node, (ULONG)sizeof *node);
        }
        release(handle);
    }

    if (cl_sprite_collisions_used) {
        cl_sprite_collisions_used = 0;
        CL_SPRITE_CUSTOM->clxcon = 0;
    }

    while (cl_lib_count > 0) {
        void *slot = cl_lib_slots[--cl_lib_count];
        void *base;
        void *none = NULL;

        memcpy(&base, slot, sizeof base);
        memcpy(slot, &none, sizeof none);
        if (base != NULL) {
            CloseLibrary((struct Library *)base);
        }
    }
}
