/* Test-only colorwheel.gadget probe for Kickstart 3.0 and 3.1.
 *
 * The wheel's WHEEL_Hue and WHEEL_Saturation are 32-bit fractions of a full
 * turn and full saturation, not small integers. The probe sets a quarter
 * turn at three-quarter saturation and reads both back through WHEEL_Hue,
 * WHEEL_Saturation, and WHEEL_HSB (GetAttr copies into a ColorWheelHSB the
 * caller supplies), then sets the small integer 42 and reads it back. It
 * prints one line with the values. It is not part of the public SDK.
 */
#include <exec/types.h>
#include <intuition/intuition.h>
#include <intuition/gadgetclass.h>
#include <gadgets/colorwheel.h>
#include <utility/tagitem.h>
#include <proto/exec.h>
#include <proto/intuition.h>
#include <stdio.h>

struct IntuitionBase *IntuitionBase;
struct Library *ColorWheelBase;

/* Close whatever was opened, for the early error returns. */
static int fail(const char *line)
{
    printf("%s\n", line);
    if (ColorWheelBase != NULL) {
        CloseLibrary(ColorWheelBase);
    }
    if (IntuitionBase != NULL) {
        CloseLibrary((struct Library *)IntuitionBase);
    }
    return 1;
}

int main(void)
{
    struct Screen *screen;
    Object *wheel;
    ULONG hue = 0, sat = 0, small = 0;
    struct ColorWheelHSB hsb = { 0, 0, 0 };

    IntuitionBase = (struct IntuitionBase *)OpenLibrary((STRPTR)"intuition.library", 39);
    ColorWheelBase = OpenLibrary((STRPTR)"gadgets/colorwheel.gadget", 39);
    if (IntuitionBase == NULL || ColorWheelBase == NULL) {
        return fail("wheel: err open");
    }
    screen = LockPubScreen(NULL);
    if (screen == NULL) {
        return fail("wheel: err screen");
    }
    wheel = NewObject(NULL, (UBYTE *)"colorwheel.gadget",
                      GA_Left, 10, GA_Top, 10, GA_Width, 60, GA_Height, 60,
                      WHEEL_Screen, (ULONG)screen,
                      WHEEL_Hue, 0x40000000UL,
                      WHEEL_Saturation, 0xC0000000UL,
                      TAG_DONE);
    if (wheel == NULL) {
        UnlockPubScreen(NULL, screen);
        return fail("wheel: err new");
    }
    GetAttr(WHEEL_Hue, wheel, &hue);
    GetAttr(WHEEL_Saturation, wheel, &sat);
    GetAttr(WHEEL_HSB, wheel, (ULONG *)&hsb);
    SetAttrs(wheel, WHEEL_Hue, 42UL, TAG_DONE);
    GetAttr(WHEEL_Hue, wheel, &small);
    DisposeObject(wheel);
    UnlockPubScreen(NULL, screen);
    /* The top byte is what a wheel of any size can resolve. */
    printf("wheel: ok hue %02lx sat %02lx hsb %02lx %02lx small %lx\n",
           hue >> 24, sat >> 24, hsb.cw_Hue >> 24, hsb.cw_Saturation >> 24, small);
    CloseLibrary(ColorWheelBase);
    CloseLibrary((struct Library *)IntuitionBase);
    return 0;
}
