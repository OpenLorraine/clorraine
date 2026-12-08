/* Test-only Workbench repaint and resize fixture.
 *
 * Starts the probe asynchronously with its output in CNEXT:wbresize.txt,
 * finds its "Resize Probe" window on the default public screen, covers its
 * marker bar with a window of its own and closes that again, then reads the
 * screen to check that the probe repainted the bar (a simple-refresh window
 * keeps no copy of covered contents). It then resizes the probe natively
 * with SizeWindow, the same NEWSIZE path a sizing-gadget drag takes, and
 * reads the bar's new right end. It writes one report line to
 * CNEXT:wbdriver.txt itself, because it runs in the background. It is not
 * part of the public SDK.
 */
#include <exec/types.h>
#include <intuition/intuition.h>
#include <intuition/screens.h>
#include <graphics/rastport.h>
#include <proto/exec.h>
#include <proto/dos.h>
#include <proto/intuition.h>
#include <proto/graphics.h>
#include <dos/dostags.h>
#include <stdio.h>
#include <string.h>

struct IntuitionBase *IntuitionBase;
struct GfxBase *GfxBase;

/* The probe's window, found by title, or NULL. */
static struct Window *find_probe(struct Screen *screen)
{
    struct Window *window;
    struct Window *found = NULL;

    Forbid();
    for (window = screen->FirstWindow; window != NULL; window = window->NextWindow) {
        if (window->Title != NULL && strcmp((char *)window->Title, "Resize Probe") == 0) {
            found = window;
            break;
        }
    }
    Permit();
    return found;
}

/* The pen at inner-window pixel (x, y) of `window`, read from the screen. */
static LONG inner_pen(struct Screen *screen, struct Window *window, LONG x, LONG y)
{
    return ReadPixel(&screen->RastPort, window->LeftEdge + window->BorderLeft + x,
                     window->TopEdge + window->BorderTop + y);
}

/* Close whatever was opened, for the early error returns. */
static int fail(const char *line, struct Screen *screen)
{
    printf("%s\n", line);
    if (screen != NULL) {
        UnlockPubScreen(NULL, screen);
    }
    if (GfxBase != NULL) {
        CloseLibrary((struct Library *)GfxBase);
    }
    if (IntuitionBase != NULL) {
        CloseLibrary((struct Library *)IntuitionBase);
    }
    return 1;
}

int main(void)
{
    struct Screen *screen;
    struct Window *probe = NULL;
    struct Window *cover;
    struct NewWindow nw;
    int tries;
    int found, covered = 0, drawn = 0, widened = 0;
    LONG width;

    IntuitionBase = (struct IntuitionBase *)OpenLibrary((STRPTR)"intuition.library", 37);
    GfxBase = (struct GfxBase *)OpenLibrary((STRPTR)"graphics.library", 37);
    if (IntuitionBase == NULL || GfxBase == NULL) {
        return fail("wbdriver: err libraries", NULL);
    }
    screen = LockPubScreen(NULL);
    if (screen == NULL) {
        return fail("wbdriver: err screen", NULL);
    }
    {
        BPTR in = Open((STRPTR)"NIL:", MODE_OLDFILE);
        BPTR out = Open((STRPTR)"CNEXT:wbresize.txt", MODE_NEWFILE);
        /* Once started, the probe owns both handles and closes them when it
         * ends; until then they are this program's to close. */
        if (in == 0 || out == 0 ||
            SystemTags((STRPTR)"CNEXT:wb-resize", SYS_Input, in, SYS_Output, out,
                       SYS_Asynch, TRUE, TAG_DONE) != 0) {
            if (in != 0) {
                Close(in);
            }
            if (out != 0) {
                Close(out);
            }
            return fail("wbdriver: err start", screen);
        }
    }
    for (tries = 0; tries < 300 && probe == NULL; tries++) {
        Delay(10);
        probe = find_probe(screen);
    }
    found = probe != NULL;
    if (found) {
        Delay(50);
        memset(&nw, 0, sizeof nw);
        nw.LeftEdge = probe->LeftEdge + probe->BorderLeft;
        nw.TopEdge = probe->TopEdge + probe->BorderTop;
        nw.Width = 80;
        nw.Height = 30;
        nw.DetailPen = 0;
        nw.BlockPen = 1;
        nw.Flags = WFLG_BORDERLESS | WFLG_NOCAREREFRESH;
        nw.Type = PUBLICSCREEN;
        nw.Screen = screen;
        cover = OpenWindow(&nw);
        if (cover != NULL) {
            SetAPen(cover->RPort, 3);
            RectFill(cover->RPort, 0, 0, 79, 29);
            Delay(25);
            covered = inner_pen(screen, probe, 5, 3) == 3;
            CloseWindow(cover);
            Delay(50);
            drawn = inner_pen(screen, probe, 5, 3) == 1;
        }
        width = probe->GZZWidth;
        SizeWindow(probe, 100, 40);
        Delay(50);
        widened = probe->GZZWidth == width + 100
               && inner_pen(screen, probe, probe->GZZWidth - 3, 3) == 1;
    }
    UnlockPubScreen(NULL, screen);
    {
        FILE *report = fopen("CNEXT:wbdriver.txt", "w");
        if (report != NULL) {
            fprintf(report, "wbdriver: ok found %d covered %d drawn %d widened %d\n",
                    found, covered, drawn, widened);
            fclose(report);
        }
    }
    CloseLibrary((struct Library *)GfxBase);
    CloseLibrary((struct Library *)IntuitionBase);
    return 0;
}
