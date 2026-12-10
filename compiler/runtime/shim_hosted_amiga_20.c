/* Hosted-amiga 2.0+ shim suffix.
 *
 * This source is appended after the generated program, only for the
 * `hosted-amiga` profile. Keeping the 2.0 headers and their many macros after
 * the user code prevents names such as `WBTOOL` or `AM_VERSION` from
 * rewriting user identifiers. The 1.3 build never sees this file.
 */

#include <clib/icon_protos.h>

/* The icon library base used by the clib stubs. */
struct Library *IconBase;

/* Open icon.library 37 once and publish its base. */
static int cl_icon_open(void)
{
    return cl_lib_open(&IconBase, "icon.library", 37) != NULL;
}

/* The exit release of a DiskObject the program holds. */
static void cl_release_disk_object(void *handle)
{
    FreeDiskObject((struct DiskObject *)handle);
}

/* Record a fresh DiskObject, freeing it again when it cannot be recorded. */
static void *cl_disk_object_recorded(struct DiskObject *object)
{
    if (object != NULL && !cl_res_track(cl_release_disk_object, object)) {
        FreeDiskObject(object);
        return NULL;
    }
    return (void *)object;
}

/* Read <name>.info into a fresh DiskObject, or NULL. */
void *cl_get_disk_object(char *name)
{
    if (name == NULL || !cl_icon_open()) {
        return NULL;
    }
    return cl_disk_object_recorded(GetDiskObject((STRPTR)name));
}

/* Write <name>.info from a DiskObject. The caller keeps the icon alive. */
BOOL cl_put_disk_object(char *name, void *icon)
{
    if (name == NULL || icon == NULL || !cl_icon_open()) {
        return FALSE;
    }
    return PutDiskObject((STRPTR)name, (const struct DiskObject *)icon);
}

/* Free a DiskObject exactly once; null-safe. */
void cl_free_disk_object(void *icon)
{
    if (icon != NULL) {
        cl_res_untrack(cl_release_disk_object, icon);
        FreeDiskObject((struct DiskObject *)icon);
    }
}

/* A fresh default icon of the requested Workbench type, or NULL. */
void *cl_get_def_disk_object(LONG kind)
{
    if (kind < WBDISK || kind > WBAPPICON || !cl_icon_open()) {
        return NULL;
    }
    return cl_disk_object_recorded(GetDefDiskObject(kind));
}

/* The icon's Workbench type, or 0 for a null handle. */
LONG cl_disk_object_type(void *icon)
{
    const struct DiskObject *object = (const struct DiskObject *)icon;

    return object == NULL ? 0 : (LONG)object->do_Type;
}

/* Set a valid Workbench type; reject a null handle or an invalid kind. */
BOOL cl_set_disk_object_type(void *icon, LONG kind)
{
    struct DiskObject *object = (struct DiskObject *)icon;

    if (object == NULL || kind < WBDISK || kind > WBAPPICON) {
        return FALSE;
    }
    object->do_Type = (UBYTE)kind;
    return TRUE;
}

#include <clib/wb_protos.h>
#include <utility/tagitem.h>

/* The Workbench library base used by the clib stubs. */
struct Library *WorkbenchBase;

/* Open workbench.library 37 and icon.library 37 once. */
static int cl_workbench_open(void)
{
    return cl_lib_open(&WorkbenchBase, "workbench.library", 37) != NULL &&
           cl_icon_open();
}

/* Copy a title for a Workbench record. The caller frees it with the same
 * length. */
static char *cl_workbench_copy_title(const char *title, ULONG *size)
{
    ULONG length = (ULONG)strlen(title) + 1;
    char *copy = (char *)AllocMem(length, MEMF_PUBLIC);

    if (copy == NULL) {
        return NULL;
    }
    memcpy(copy, title, length);
    *size = length;
    return copy;
}

typedef struct cl_app_icon {
    struct AppIcon *icon;
    struct DiskObject *object;
    char *title;
    ULONG title_size;
    cl_res res;
} cl_app_icon;

typedef struct cl_app_menu_item {
    struct AppMenuItem *item;
    char *title;
    ULONG title_size;
    cl_res res;
} cl_app_menu_item;

void cl_remove_app_icon(void *handle);
void cl_remove_app_menu_item(void *handle);

/* Register an AppIcon with a default image at a pinned position. The record
 * owns the title copy and the DiskObject until removal. */
void *cl_add_app_icon(void *port_handle, char *title, ULONG id,
                      ULONG user_data)
{
    struct MsgPort *port = (struct MsgPort *)port_handle;
    struct TagItem tags[2];
    struct DiskObject *object;
    cl_app_icon *record;
    char *title_copy;
    ULONG title_size = 0;

    if (port == NULL || title == NULL || !cl_workbench_open()) {
        return NULL;
    }
    title_copy = cl_workbench_copy_title(title, &title_size);
    if (title_copy == NULL) {
        return NULL;
    }
    object = GetDefDiskObject(WBTOOL);
    if (object == NULL) {
        FreeMem(title_copy, title_size);
        return NULL;
    }
    object->do_Type = 0;
    object->do_CurrentX = 400;
    object->do_CurrentY = 140;
    record = (cl_app_icon *)AllocMem((ULONG)sizeof *record,
                                     MEMF_PUBLIC | MEMF_CLEAR);
    if (record == NULL) {
        FreeDiskObject(object);
        FreeMem(title_copy, title_size);
        return NULL;
    }
    /* WBAPPICONA_PropagatePosition is a V44 tag, and before V44 the tag list
     * must be NULL (wb.doc), so an older workbench.library gets none. */
    tags[0].ti_Tag = WBAPPICONA_PropagatePosition;
    tags[0].ti_Data = TRUE;
    tags[1].ti_Tag = TAG_DONE;
    tags[1].ti_Data = 0;
    record->icon = AddAppIconA(id, user_data, (STRPTR)title_copy, port, 0,
                               object,
                               WorkbenchBase->lib_Version >= 44 ? tags : NULL);
    if (record->icon == NULL) {
        FreeDiskObject(object);
        FreeMem(title_copy, title_size);
        FreeMem(record, (ULONG)sizeof *record);
        return NULL;
    }
    record->object = object;
    record->title = title_copy;
    record->title_size = title_size;
    if (!cl_res_add(&record->res, cl_remove_app_icon, record)) {
        cl_remove_app_icon(record);
        return NULL;
    }
    return record;
}

/* Remove an AppIcon and release its DiskObject and title copy. */
void cl_remove_app_icon(void *handle)
{
    cl_app_icon *record = (cl_app_icon *)handle;

    if (record == NULL) {
        return;
    }
    cl_res_remove(&record->res);
    if (record->icon != NULL) {
        /* The Workbench removal call returns pointer residue rather than a
         * usable BOOL; follow the Workbench example and free the owned
         * image/title after the remove call. */
        (void)RemoveAppIcon(record->icon);
    }
    if (record->object != NULL) {
        FreeDiskObject(record->object);
    }
    if (record->title != NULL) {
        FreeMem(record->title, record->title_size);
    }
    FreeMem(record, (ULONG)sizeof *record);
}

/* Register an AppMenuItem with a copied title. */
void *cl_add_app_menu_item(void *port_handle, char *title, ULONG id,
                           ULONG user_data)
{
    struct MsgPort *port = (struct MsgPort *)port_handle;
    cl_app_menu_item *record;
    char *title_copy;
    ULONG title_size = 0;

    if (port == NULL || title == NULL || !cl_workbench_open()) {
        return NULL;
    }
    title_copy = cl_workbench_copy_title(title, &title_size);
    if (title_copy == NULL) {
        return NULL;
    }
    record = (cl_app_menu_item *)AllocMem((ULONG)sizeof *record,
                                          MEMF_PUBLIC | MEMF_CLEAR);
    if (record == NULL) {
        FreeMem(title_copy, title_size);
        return NULL;
    }
    record->item = AddAppMenuItemA(id, user_data, (STRPTR)title_copy, port,
                                   NULL);
    if (record->item == NULL) {
        FreeMem(title_copy, title_size);
        FreeMem(record, (ULONG)sizeof *record);
        return NULL;
    }
    record->title = title_copy;
    record->title_size = title_size;
    if (!cl_res_add(&record->res, cl_remove_app_menu_item, record)) {
        cl_remove_app_menu_item(record);
        return NULL;
    }
    return record;
}

/* Remove an AppMenuItem and release its title copy. */
void cl_remove_app_menu_item(void *handle)
{
    cl_app_menu_item *record = (cl_app_menu_item *)handle;

    if (record == NULL) {
        return;
    }
    cl_res_remove(&record->res);
    if (record->item != NULL) {
        (void)RemoveAppMenuItem(record->item);
    }
    if (record->title != NULL) {
        FreeMem(record->title, record->title_size);
    }
    FreeMem(record, (ULONG)sizeof *record);
}

/* The exit release of an AppMessage the program holds: Workbench owns it, so
 * it is replied. */
static void cl_release_app_message(void *handle)
{
    ReplyMsg((struct Message *)handle);
}

/* Wait for the next AppMessage on a port. A message that cannot be recorded
 * is replied and NULL is returned. */
void *cl_wait_app_message(void *port_handle)
{
    struct MsgPort *port = (struct MsgPort *)port_handle;
    struct Message *message;

    if (port == NULL) {
        return NULL;
    }
    cl_wait_port_or_break(port);
    message = GetMsg(port);
    if (message != NULL && !cl_res_track(cl_release_app_message, message)) {
        ReplyMsg(message);
        return NULL;
    }
    return (void *)message;
}

/* AppMessage field accessors; a null message reads as zero. */
LONG cl_app_message_type(void *handle)
{
    const struct AppMessage *message = (const struct AppMessage *)handle;

    return message == NULL ? 0 : (LONG)message->am_Type;
}

ULONG cl_app_message_id(void *handle)
{
    const struct AppMessage *message = (const struct AppMessage *)handle;

    return message == NULL ? 0 : message->am_ID;
}

ULONG cl_app_message_user_data(void *handle)
{
    const struct AppMessage *message = (const struct AppMessage *)handle;

    return message == NULL ? 0 : message->am_UserData;
}

LONG cl_app_message_class(void *handle)
{
    const struct AppMessage *message = (const struct AppMessage *)handle;

    return message == NULL ? 0 : (LONG)message->am_Class;
}

LONG cl_app_message_arg_count(void *handle)
{
    const struct AppMessage *message = (const struct AppMessage *)handle;

    return message == NULL ? 0 : message->am_NumArgs;
}

/* Reply an AppMessage exactly once. */
void cl_reply_app_message(void *handle)
{
    if (handle != NULL) {
        cl_res_untrack(cl_release_app_message, handle);
        ReplyMsg((struct Message *)handle);
    }
}

#include <clib/expansion_protos.h>
#include <clib/keymap_protos.h>
#include <clib/cardres_protos.h>
#include <resources/card.h>
#include <devices/inputevent.h>
#include <devices/keymap.h>

/* The base globals the clib stubs use. */
struct Library *ExpansionBase;
struct Library *KeymapBase;
struct Library *CardResource;

/* The text builders are defined later in the shim; declare them here so the
 * keymap call can build its owned result. */
void *cl_string_new(ULONG cap);
void cl_string_append(void *handle, APTR src, ULONG n);

/* Open expansion.library 37 once. */
static int cl_expansion_open(void)
{
    return cl_lib_open(&ExpansionBase, "expansion.library", 37) != NULL;
}

/* Walk FindConfigDev to the requested index; the nodes are library-owned. */
static struct ConfigDev *cl_expansion_board(LONG index)
{
    struct ConfigDev *board;
    LONG current = 0;

    if (index < 0 || !cl_expansion_open()) {
        return NULL;
    }
    board = FindConfigDev(NULL, -1, -1);
    while (board != NULL && current < index) {
        board = FindConfigDev(board, -1, -1);
        current++;
    }
    return board;
}

LONG cl_expansion_board_count(void)
{
    struct ConfigDev *board;
    LONG count = 0;

    if (!cl_expansion_open()) {
        return 0;
    }
    board = FindConfigDev(NULL, -1, -1);
    while (board != NULL) {
        count++;
        board = FindConfigDev(board, -1, -1);
    }
    return count;
}

UWORD cl_expansion_board_manufacturer(LONG index)
{
    const struct ConfigDev *board = cl_expansion_board(index);

    return board == NULL ? 0 : board->cd_Rom.er_Manufacturer;
}

UBYTE cl_expansion_board_product(LONG index)
{
    const struct ConfigDev *board = cl_expansion_board(index);

    return board == NULL ? 0 : board->cd_Rom.er_Product;
}

ULONG cl_expansion_board_serial(LONG index)
{
    const struct ConfigDev *board = cl_expansion_board(index);

    return board == NULL ? 0 : board->cd_Rom.er_SerialNumber;
}

UBYTE cl_expansion_board_kind(LONG index)
{
    const struct ConfigDev *board = cl_expansion_board(index);

    return board == NULL ? 0 : board->cd_Rom.er_Type;
}

/* The optional PCMCIA resource. A resource has no close call: it stays in the
 * system for every other user, so asking for it changes nothing. */
BOOL cl_card_present(void)
{
    return OpenResource((STRPTR)"card.resource") != NULL ? TRUE : FALSE;
}

ULONG cl_card_status(void)
{
    APTR card = OpenResource((STRPTR)"card.resource");
    UBYTE status;

    if (card == NULL) {
        return 0;
    }
    CardResource = (struct Library *)card;
    status = ReadCardStatus();
    CardResource = NULL;
    return (ULONG)status;
}

/* Open keymap.library 37 once. */
static int cl_keymap_open(void)
{
    return cl_lib_open(&KeymapBase, "keymap.library", 37) != NULL;
}

/* Map one raw key through the current keymap into an owned String, or NULL. */
void *cl_map_raw_key(UWORD code, UWORD qualifier)
{
    struct InputEvent event;
    struct KeyMap *keymap;
    char buffer[8];
    WORD length;
    void *text;

    if (!cl_keymap_open()) {
        return NULL;
    }
    keymap = AskKeyMapDefault();
    memset(&event, 0, sizeof event);
    event.ie_Class = IECLASS_RAWKEY;
    event.ie_SubClass = 0;
    event.ie_Code = code;
    event.ie_Qualifier = qualifier;
    event.ie_NextEvent = NULL;
    length = MapRawKey(&event, (STRPTR)buffer, (LONG)sizeof buffer, keymap);
    if (length <= 0) {
        return NULL;
    }
    text = cl_string_new((ULONG)length);
    if (text == NULL) {
        return NULL;
    }
    cl_string_append(text, buffer, (ULONG)length);
    return text;
}
/* An AppWindow and the window it is registered on. The window is retained
 * while the AppWindow exists, so a window the program closes first really
 * closes only once the AppWindow is removed. */
typedef struct cl_app_window {
    struct AppWindow *app;
    cl_window *window;
} cl_app_window;

/* The release of an AppWindow, at removal or at exit: remove it, then let its
 * window go. */
static void cl_release_app_window(void *handle)
{
    cl_app_window *record = (cl_app_window *)handle;

    (void)RemoveAppWindow(record->app);
    cl_window_release_ui(record->window);
    FreeMem(record, (ULONG)sizeof *record);
}

/* Register an AppWindow on the caller's window, retaining the window until
 * the AppWindow is removed. */
void *cl_add_app_window(void *window_handle, void *port_handle, ULONG id,
                        ULONG user_data)
{
    cl_window *window = (cl_window *)window_handle;
    struct MsgPort *port = (struct MsgPort *)port_handle;
    cl_app_window *record;

    if (window == NULL || window->window == NULL || port == NULL
        || !cl_workbench_open()) {
        return NULL;
    }
    record = (cl_app_window *)AllocMem((ULONG)sizeof *record,
                                       MEMF_PUBLIC | MEMF_CLEAR);
    if (record == NULL) {
        return NULL;
    }
    record->window = window;
    cl_window_retain_ui(window);
    record->app = AddAppWindowA(id, user_data, window->window, port, NULL);
    if (record->app == NULL) {
        cl_window_release_ui(window);
        FreeMem(record, (ULONG)sizeof *record);
        return NULL;
    }
    if (!cl_res_track(cl_release_app_window, record)) {
        cl_release_app_window(record);
        return NULL;
    }
    return (void *)record;
}

/* Remove an AppWindow; null-safe. */
void cl_remove_app_window(void *handle)
{
    if (handle != NULL) {
        cl_res_untrack(cl_release_app_window, handle);
        cl_release_app_window(handle);
    }
}

/* Capture a public screen by name to a native CSCR file. The capture may be
 * the program's first Intuition call, so the library is opened here when no
 * screen or window has opened it yet; public screens need V36. */
BOOL cl_save_public_screen(char *name, char *path)
{
    struct Screen *screen;
    BOOL ok;

    if (name == NULL || path == NULL) {
        return FALSE;
    }
    if (cl_lib_open(&IntuitionBase, "intuition.library", 33) == NULL ||
        IntuitionBase->LibNode.lib_Version < 36) {
        return FALSE;
    }
    screen = LockPubScreen((STRPTR)name);
    if (screen == NULL) {
        return FALSE;
    }
    ok = cl_screen_save_native((void *)screen, path);
    UnlockPubScreen(NULL, screen);
    return ok;
}
