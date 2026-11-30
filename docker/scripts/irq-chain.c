/* Test-only interrupt-chain fixture for the A500 and A1200 gates.
 *
 * Usage: irq-chain ><output> "<command>"
 *
 * Installs one server on the vertical-blank chain and one on the ports chain,
 * both at priority -10, runs <command> synchronously with Execute, removes the
 * two servers, and prints:
 *
 *   irqchain: ok vblank V ports P between BV BP
 *   irqchain: between <vertb|ports> <name> <pri>     (one per noted node)
 *
 * The command is a Clorraine program whose VBlank and ports servers sit at
 * priority 0, so every pass down a chain that reaches -10 has passed them
 * first. A server that returns with the Z flag clear claims the interrupt and
 * ends the pass, so a server that forgets to set Z starves this one.
 *
 * - V: vertical-blank calls made while "clorraine.vblank" was on the chain;
 * - P: ports calls made while "clorraine.ports" was on the chain;
 * - BV, BP: the most nodes seen between the Clorraine node and this fixture's
 *   node on each chain. Up to four of them are named, with their priority.
 *
 * Each server decides inside the interrupt whether the Clorraine node is
 * present. Exec changes a server list only with interrupts disabled, and the
 * runtime sets its handler before adding its node and clears it after removing
 * it, so a correct runtime calls its handler exactly once per counted pass and
 * V equals the program's own tick count.
 *
 * It prints "irqchain: err execute" and returns 20 when Execute fails, and
 * "irqchain: err absent" when the Clorraine VBlank node was never seen.
 *
 * The servers return through the same three-word stub the runtime uses, so
 * this fixture never claims an interrupt either.
 *
 * Build: m68k-amigaos-gcc -std=c99 -mcrt=nix13 (or nix20), -O0 or -O2, -Wall
 * -Wextra -Werror. It is not part of the public SDK. */

#include <exec/types.h>
#include <exec/execbase.h>
#include <exec/interrupts.h>
#include <exec/lists.h>
#include <exec/nodes.h>
#include <hardware/intbits.h>
#include <dos/dos.h>
#include <proto/exec.h>
#include <proto/dos.h>
#include <stdio.h>

/* The most nodes between the two servers that are named in the report. */
#define NOTED_MAX 4
#define NAME_MAX 32

/* Calls the dispatch function in A1 (is_Data), then returns D0 = 0 with Z
 * set: jsr (a1); moveq #0,d0; rts. */
static const UWORD server_stub[3] = { 0x4E91, 0x7000, 0x4E75 };

/* What one of the fixture's servers has seen on its chain. */
struct watch {
    struct Interrupt server;
    ULONG vector;
    const char *target;
    volatile ULONG calls;
    volatile ULONG seen;
    volatile ULONG between;
    volatile ULONG noted;
    char names[NOTED_MAX][NAME_MAX];
    BYTE priorities[NOTED_MAX];
};

static struct watch vertb_watch;
static struct watch ports_watch;

/* Compares two node names without a library call, since it runs in an
 * interrupt. */
static int same_name(const char *a, const char *b)
{
    if (a == NULL || b == NULL) {
        return 0;
    }
    while (*a != '\0' && *a == *b) {
        a++;
        b++;
    }
    return *a == *b;
}

/* Records a node between the Clorraine server and this one, once per name. */
static void note_between(struct watch *w, const struct Node *node)
{
    const char *name = node->ln_Name != NULL ? node->ln_Name : "?";
    ULONG i;
    ULONG n;

    for (i = 0; i < w->noted; i++) {
        if (same_name(w->names[i], name)) {
            return;
        }
    }
    if (w->noted >= NOTED_MAX) {
        return;
    }
    for (n = 0; n + 1 < NAME_MAX && name[n] != '\0'; n++) {
        w->names[w->noted][n] = name[n];
    }
    w->names[w->noted][n] = '\0';
    w->priorities[w->noted] = node->ln_Pri;
    w->noted++;
}

/* Runs inside the interrupt: walks the chain down to this fixture's own node
 * and counts the call only when the Clorraine node came before it. */
static void observe(struct watch *w)
{
    struct List *list = (struct List *)SysBase->IntVects[w->vector].iv_Data;
    struct Node *node;
    int found = 0;
    ULONG between = 0;

    for (node = list->lh_Head; node->ln_Succ != NULL; node = node->ln_Succ) {
        if (node == &w->server.is_Node) {
            break;
        }
        if (found) {
            between++;
            note_between(w, node);
        } else if (same_name(node->ln_Name, w->target)) {
            found = 1;
        }
    }
    if (!found) {
        return;
    }
    w->seen = 1;
    w->calls++;
    if (between > w->between) {
        w->between = between;
    }
}

static void vertb_code(void)
{
    observe(&vertb_watch);
}

static void ports_code(void)
{
    observe(&ports_watch);
}

static void install(struct watch *w, ULONG vector, const char *name,
                    const char *target, void (*code)(void))
{
    w->vector = vector;
    w->target = target;
    w->server.is_Node.ln_Type = NT_INTERRUPT;
    w->server.is_Node.ln_Pri = -10;
    w->server.is_Node.ln_Name = (char *)name;
    w->server.is_Data = (APTR)(ULONG)code;
    w->server.is_Code = (VOID (*)())(ULONG)server_stub;
    AddIntServer(vector, &w->server);
}

static void report(const struct watch *w, const char *chain)
{
    ULONG i;

    for (i = 0; i < w->noted; i++) {
        printf("irqchain: between %s %s %d\n", chain, w->names[i], (int)w->priorities[i]);
    }
}

int main(int argc, char **argv)
{
    LONG ran;

    if (argc != 2) {
        printf("irqchain: err usage\n");
        return 20;
    }
    install(&vertb_watch, INTB_VERTB, "irqchain.vertb", "clorraine.vblank", vertb_code);
    install(&ports_watch, INTB_PORTS, "irqchain.ports", "clorraine.ports", ports_code);
    ran = Execute((STRPTR)argv[1], 0, 0);
    RemIntServer(INTB_PORTS, &ports_watch.server);
    RemIntServer(INTB_VERTB, &vertb_watch.server);

    if (!ran) {
        printf("irqchain: err execute\n");
        return 20;
    }
    if (!vertb_watch.seen) {
        printf("irqchain: err absent\n");
        return 20;
    }
    printf("irqchain: ok vblank %lu ports %lu between %lu %lu\n",
           (unsigned long)vertb_watch.calls, (unsigned long)ports_watch.calls,
           (unsigned long)vertb_watch.between, (unsigned long)ports_watch.between);
    report(&vertb_watch, "vertb");
    report(&ports_watch, "ports");
    return 0;
}
