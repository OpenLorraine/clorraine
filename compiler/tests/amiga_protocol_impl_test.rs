//! Implementation tests for the AmigaOS protocols the hosted-amiga shims
//! follow.
//!
//! The FS-UAE gates prove the behaviour on real Kickstart. These cases pin the
//! shim internals each gate result depends on, scoped to the function that
//! implements it, and check that the defect each fix removed stays gone.

use std::path::Path;

/// One shim source file, read directly so each contract is pinned where it is
/// implemented.
fn shim(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join(file);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// The text of the function whose definition starts with `signature`, up to
/// its closing brace in column 0.
fn body<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(&format!("\n{signature}\n{{"))
        .unwrap_or_else(|| panic!("the shim has no definition {signature:?}"))
        + 1;
    let rest = &source[start..];
    let end = rest
        .find("\n}\n")
        .unwrap_or_else(|| panic!("{signature:?} has no closing brace"));
    &rest[..end + 2]
}

/// Asserts that each needle appears, in the given order.
fn assert_order(tag: &str, haystack: &str, needles: &[&str]) {
    let mut from = 0;
    for needle in needles {
        let at = haystack[from..]
            .find(needle)
            .unwrap_or_else(|| panic!("{tag}: missing {needle:?} after offset {from} in:\n{haystack}"));
        from += at + needle.len();
    }
}

/// Asserts that `needle` does not appear in `haystack`.
fn assert_absent(tag: &str, haystack: &str, needle: &str) {
    assert!(
        !haystack.contains(needle),
        "{tag}: {needle:?} must not appear in:\n{haystack}"
    );
}

/// Both interrupt servers enter through the three-word stub that calls the
/// dispatch function in `is_Data` and then sets Z, so a Clorraine server
/// never claims an interrupt whatever flags the handler's code leaves.
#[test]
fn the_interrupt_servers_return_through_the_z_setting_stub() {
    let source = shim("shim_hosted_amiga.c");
    assert!(
        source.contains("static const UWORD cl_server_stub[3] = { 0x4E91, 0x7000, 0x4E75 };"),
        "the stub must be jsr (a1); moveq #0,d0; rts"
    );
    for (signature, server, dispatch, chain) in [
        ("ULONG cl_add_handler(cl_handler_fn handler)", "cl_vblank_server", "cl_vblank_code", "INTB_VERTB"),
        ("ULONG cl_add_port_handler(cl_handler_fn handler)", "cl_ports_server", "cl_ports_code", "INTB_PORTS"),
    ] {
        let add = body(&source, signature);
        assert_order(
            signature,
            add,
            &[
                &format!("{server}.is_Data = (APTR)(ULONG){dispatch};"),
                &format!("{server}.is_Code = (VOID (*)())(ULONG)cl_server_stub;"),
                &format!("AddIntServer({chain}, &{server});"),
            ],
        );
        assert_absent(signature, add, "is_Data = NULL");
        assert_absent(signature, add, &format!("(VOID (*)()){dispatch}"));
    }
}

/// `card.resource` has no close call: asking whether it is present, or for
/// its status, leaves it in the system for every other user.
#[test]
fn the_card_entries_never_remove_the_resource() {
    let source = shim("shim_hosted_amiga_20.c");
    let present = body(&source, "BOOL cl_card_present(void)");
    assert_order("present", present, &["OpenResource((STRPTR)\"card.resource\")"]);
    assert_absent("present", present, "RemResource");
    let status = body(&source, "ULONG cl_card_status(void)");
    assert_order(
        "status",
        status,
        &[
            "OpenResource((STRPTR)\"card.resource\")",
            "CardResource = (struct Library *)card;",
            "status = ReadCardStatus();",
            "CardResource = NULL;",
        ],
    );
    assert_absent("status", status, "RemResource");
}

/// A length that is not a multiple of ten is stored from a zero-filled copy
/// of whole ten-byte units, freed after the store; an exact multiple, and a
/// zero length, keep the direct store.
#[test]
fn the_nonvolatile_store_pads_with_zeros_from_a_copy() {
    let source = shim("shim_hosted_amiga_optional_services.c");
    let store = body(&source, "BOOL cl_nv_store(char *app, char *item, APTR data, ULONG length)");
    assert_order(
        "nv-store",
        store,
        &[
            "units = (length + 9UL) / 10UL;",
            "padded = units * 10UL;",
            "if (padded == length) {",
            "StoreNV((STRPTR)app, (STRPTR)item, data, units, TRUE)",
            "copy = (UBYTE *)AllocMem(padded, MEMF_PUBLIC | MEMF_CLEAR);",
            "if (copy == NULL) {",
            "return FALSE;",
            "memcpy(copy, data, (size_t)length);",
            "StoreNV((STRPTR)app, (STRPTR)item, copy, units, TRUE)",
            "FreeMem(copy, padded);",
        ],
    );
}

/// The objects other tasks read or write live in public memory: the
/// semaphore, the strings commodities and ARexx read, the commodity record,
/// and the ARexx wrapper and its lifetime record.
#[test]
fn cross_task_objects_are_allocated_in_public_memory() {
    let optional = shim("shim_hosted_amiga_optional.c");
    let services = shim("shim_hosted_amiga_optional_services.c");
    let sites: [(&str, &str, usize); 4] = [
        (optional.as_str(), "void *cl_create_semaphore(void)", 1),
        (services.as_str(), "static char *cl_service_strdup(const char *text)", 1),
        (
            services.as_str(),
            "void *cl_commodity_open(char *name, char *title, char *description,\n                        void *port, BOOL unique, LONG priority)",
            1,
        ),
        (services.as_str(), "void *cl_rexx_create(void *reply_port, char *extension, char *host)", 2),
    ];
    for (source, signature, allocations) in sites {
        let function = body(source, signature);
        assert_eq!(
            function.matches("MEMF_PUBLIC | MEMF_CLEAR").count(),
            allocations,
            "{signature}: every allocation must be public memory:\n{function}"
        );
        assert_absent(signature, function, "MEMF_ANY");
    }
}

/// nonvolatile.library 40 returns from `DeleteNV` with D2 changed, so the
/// wrapper names D2 as clobbered right after the call: GCC then keeps no
/// caller value in D2 across it.
#[test]
fn the_nonvolatile_delete_protects_d2_across_the_library_call() {
    let source = shim("shim_hosted_amiga_optional_services.c");
    let delete = body(&source, "BOOL cl_nv_delete(char *app, char *item)");
    assert_order(
        "nv-delete",
        delete,
        &[
            "deleted = DeleteNV((STRPTR)app, (STRPTR)item, TRUE) ? TRUE : FALSE;",
            "#if defined(__GNUC__)",
            "__asm volatile (\"\" : : : \"d2\");",
            "#endif",
            "return deleted;",
        ],
    );
}

/// Asserts that every call of `call` in `haystack` is a statement directly
/// followed by `WaitBlit();`, so no path through the function returns while
/// the blit that call started may still run.
fn assert_each_call_waits(tag: &str, haystack: &str, call: &str) {
    let mut found = 0;
    let mut from = 0;
    while let Some(at) = haystack[from..].find(call) {
        let start = from + at;
        let end = start
            + haystack[start..]
                .find(";\n")
                .unwrap_or_else(|| panic!("{tag}: {call} has no statement end in:\n{haystack}"))
            + 2;
        assert!(
            haystack[end..].trim_start().starts_with("WaitBlit();"),
            "{tag}: the {call} statement is not directly followed by WaitBlit() in:\n{haystack}"
        );
        found += 1;
        from = end;
    }
    assert!(found > 0, "{tag}: no {call} call in:\n{haystack}");
}

/// The layer helpers wait for the blitter after each layers.library call that
/// blits, so a CPU read of the same bitmap right after the call sees the
/// finished result, and a bitmap freed right after a layer is freed is not
/// still being written. The drawing helpers wait after their drawing call;
/// the text helper waits before it restores the font, which does not blit.
/// Creating, deleting, moving, and resizing a layer blit too (on Kickstart
/// 2.0 and later creating and deleting also backfill), including the delete
/// on the creation helper's out-of-memory path.
#[test]
fn the_layer_helpers_wait_for_the_blitter_before_returning() {
    let source = shim("shim_hosted_amiga.c");
    let fill = body(
        &source,
        "void cl_layer_fill(void *handle, LONG x1, LONG y1, LONG x2, LONG y2, UBYTE pen)",
    );
    assert_order("fill", fill, &["RectFill(layer->layer->rp, x1, y1, x2, y2);", "WaitBlit();\n}"]);
    let clear = body(&source, "void cl_layer_clear(void *handle, UBYTE pen)");
    assert_order("clear", clear, &["SetRast(layer->layer->rp, (ULONG)pen);", "WaitBlit();\n}"]);
    let text = body(
        &source,
        "void cl_layer_text(void *handle, void *font_handle, LONG x, LONG y, UBYTE pen,\n                   APTR text, ULONG count)",
    );
    assert_order(
        "text",
        text,
        &[
            "(void)Text(rast_port, (STRPTR)text, count);",
            "WaitBlit();",
            "(void)SetFont(rast_port, old_font);\n}",
        ],
    );
    let new = body(
        &source,
        "void *cl_layer_new(void *bitmap_handle, LONG x0, LONG y0, LONG x1, LONG y1)",
    );
    assert_each_call_waits("new", new, "CreateUpfrontLayer(");
    assert_each_call_waits("new", new, "DeleteLayer(");
    let free = body(&source, "void cl_layer_free(void *handle)");
    assert_each_call_waits("free", free, "DeleteLayer(");
    let moved = body(&source, "BOOL cl_layer_move(void *handle, LONG dx, LONG dy)");
    assert_each_call_waits("move", moved, "MoveLayer(");
    let sized = body(&source, "BOOL cl_layer_size(void *handle, LONG dw, LONG dh)");
    assert_each_call_waits("size", sized, "SizeLayer(");
}

/// The capture opens graphics itself before it creates the file, waits for
/// the blitter once before any plane is read, and reads the colours through
/// graphics: `GetRGB32` only on V39 and later, `GetRGB4` before, and never the
/// ColorMap's private table.
#[test]
fn the_capture_opens_graphics_waits_and_reads_colours_through_graphics() {
    let source = shim("shim_hosted_amiga.c");
    assert_order(
        "getrgb32-declaration",
        &source,
        &[
            "#ifndef GetRGB32",
            "extern VOID __stdargs GetRGB32(CONST struct ColorMap *cm, ULONG firstcolor, ULONG ncolors,\n                               ULONG *table);",
            "#endif",
            "BOOL cl_screen_save_native(void *screen_handle, char *path)",
        ],
    );
    let capture = body(&source, "BOOL cl_screen_save_native(void *screen_handle, char *path)");
    assert_order(
        "capture",
        capture,
        &[
            "if (cl_lib_open(&GfxBase, \"graphics.library\", 33) == NULL) {",
            "return FALSE;",
            "WaitBlit();",
            "file = fopen(path, \"wb\");",
            "if (GfxBase->LibNode.lib_Version >= 39) {",
            "GetRGB32(colormap, (ULONG)index, 1, rgb32);",
            "} else {",
            "GetRGB4(colormap, (LONG)index)",
            "fwrite(data, 1, plane_bytes, file)",
        ],
    );
    assert_eq!(capture.matches("GetRGB32(").count(), 1, "one guarded GetRGB32 call:\n{capture}");
    for gone in ["table[index", "colormap->Type", "UBYTE *table"] {
        assert_absent("capture", capture, gone);
    }
}

/// A screen that closes with sprites still on it blanks every one of them,
/// waits one frame however many there are, and only then drops the link. A
/// detach blanks and waits before it releases the mode. A destroy frees the
/// channel, rebuilds the display, and waits a frame before it frees the
/// images, so sprite DMA never reads freed chip memory.
#[test]
fn sprites_are_blanked_and_waited_out_before_their_screen_or_image_goes() {
    let source = shim("shim_hosted_amiga.c");
    assert_order(
        "blank",
        body(&source, "static void cl_sprite_blank(cl_sprite *sprite)"),
        &["ChangeSprite(&sprite->screen->ViewPort, &sprite->simple, sprite->blank);"],
    );
    let closing = body(&source, "static void cl_sprite_screen_closing(struct Screen *screen)");
    assert_order(
        "closing",
        closing,
        &["cl_sprite_blank(sprite);", "blanked = 1;", "WaitTOF();", "sprite->owns_sprites_flag = 0;", "sprite->screen = NULL;"],
    );
    assert_eq!(closing.matches("WaitTOF()").count(), 1, "one frame wait per close:\n{closing}");
    assert_order(
        "detach",
        body(&source, "void cl_sprite_detach(void *handle)"),
        &["cl_sprite_blank(sprite);", "WaitTOF();", "cl_sprite_release_mode(sprite);", "sprite->screen = NULL;"],
    );
    assert_order(
        "destroy",
        body(&source, "static void cl_sprite_destroy(cl_sprite *sprite, int free_images)"),
        &[
            "(void)FreeSprite((WORD)sprite->simple.num);",
            "RethinkDisplay();",
            "if (free_images) {",
            "WaitTOF();",
            "FreeMem(sprite->image, cl_sprite_image_bytes(sprite->height));",
            "FreeMem(sprite->blank, cl_sprite_image_bytes(sprite->height));",
        ],
    );
}

/// Menus are laid out from the screen font: headers side by side from the
/// bar's origin, counting headers that have no items yet, with a refusal
/// before any allocation when the bar would pass the screen; items stacked
/// one line apart with one shared width that includes the command-key
/// column; and an item refused when the drawn menu box, with the screen's
/// menu borders, would pass the screen's right or bottom edge.
#[test]
fn menus_are_laid_out_from_the_screen_font_and_refused_past_the_screen() {
    let source = shim("shim_hosted_amiga.c");
    assert_absent("shim", &source, "CL_MENU_WIDTH");
    assert_absent("shim", &source, "CL_MENU_HEIGHT");
    let width = body(
        &source,
        "static WORD cl_menu_item_width(struct Screen *screen, const cl_menu_node *menu,\n                               const cl_menu_item_node *extra)",
    );
    assert_order(
        "item-width",
        width,
        &[
            "for (node = menu->items; node != NULL; node = node->next) {",
            "cl_menu_measure_item(screen, extra, &label, &key, &keyed);",
            "width = (WORD)(label + 2 * cl_menu_pad(screen));",
            "if (keyed) {",
            "(screen->ViewPort.Modes & HIRES) != 0 ? COMMWIDTH : LOWCOMMWIDTH",
        ],
    );
    let measure = body(
        &source,
        "static void cl_menu_measure_item(struct Screen *screen, const cl_menu_item_node *node,\n                                 WORD *label, WORD *key, BOOL *keyed)",
    );
    assert_order(
        "measure",
        measure,
        &["cl_menu_text_width(screen, node->label_text,", "(node->item->Flags & COMMSEQ) != 0", "cl_menu_text_width(screen, &command, 1);"],
    );
    assert_order(
        "text-width",
        body(&source, "static WORD cl_menu_text_width(struct Screen *screen, const char *text, ULONG length)"),
        &["TextLength(&screen->RastPort, (STRPTR)text, length)"],
    );
    let add_menu = body(&source, "LONG cl_window_add_menu(void *window_handle, char *title)");
    assert_order(
        "add-menu",
        add_menu,
        &[
            "for (node = handle->menus; node != NULL; node = node->next) {",
            "left = (WORD)(node->menu->LeftEdge + node->menu->Width);",
            "+ 2 * cl_menu_pad(screen));",
            "if ((LONG)left + (LONG)width > (LONG)screen->Width) {",
            "return -1;",
            "title_copy =",
            "menu->LeftEdge = left;",
            "menu->Width = width;",
        ],
    );
    let add_item = body(
        &source,
        "static BOOL cl_window_add_menu_item_internal(void *window_handle,\n                                            LONG menu_index, char *label,\n                                            LONG id, LONG key, BOOL has_key)",
    );
    assert_order(
        "add-item",
        add_item,
        &[
            "text->LeftEdge = cl_menu_pad(screen);",
            "text->TopEdge = 1;",
            "top = (WORD)(top + line);",
            "item->TopEdge = top;",
            "item->Height = line;",
            "width = cl_menu_item_width(screen, menu, node);",
            "(LONG)screen->BarHBorder + (LONG)menu->menu->LeftEdge + (LONG)width",
            "+ 2L * (LONG)screen->MenuHBorder > (LONG)screen->Width",
            "(LONG)top + (LONG)line + 2L * (LONG)screen->MenuVBorder",
            "> (LONG)screen->Height - ((LONG)screen->BarHeight + 1L)",
            "cl_window_free_menu_item(node);",
            "return FALSE;",
            "cl_window_menu_detach(handle);",
            "cl_menu_set_item_widths(menu, width);",
            "cl_window_menu_link(handle);",
            "cl_menu_set_item_widths(menu, cl_menu_item_width(screen, menu, NULL));",
        ],
    );
}

/// GadTools draws a text gadget's and a string gadget's content itself, so
/// those two kinds get no gadget label: the same text as a label would be
/// drawn a second time to the gadget's left, where the window border clips all
/// but its last characters. A button keeps its text as its label.
#[test]
fn text_and_string_gadgets_draw_their_content_once() {
    let source = shim("shim_hosted_amiga_optional_ui.c");
    let add = body(
        &source,
        "static cl_gt_item *cl_gt_add(cl_gt_list *list, ULONG kind, LONG id,\n                             char *text, LONG x, LONG y, LONG width,\n                             LONG height)",
    );
    assert_order(
        "label",
        add,
        &[
            "item->ng.ng_GadgetText =",
            "(kind == TEXT_KIND || kind == STRING_KIND) ? NULL : (STRPTR)item->text;",
        ],
    );
    assert_absent("label", add, "item->ng.ng_GadgetText = (STRPTR)item->text;");
    let button = body(
        &source,
        "BOOL cl_gt_add_button(void *handle, LONG id, char *text, LONG x, LONG y,\n                      LONG width, LONG height)",
    );
    assert_order("button", button, &["cl_gt_add((cl_gt_list *)handle, BUTTON_KIND, id, text,"]);
}

/// The arrow pointer is a full sprite image: 72 bytes in chip memory, two
/// control words, the 16 template rows copied from word 2, and two zero
/// terminator words. A closing window clears the pointer and waits a frame
/// before the image is freed.
#[test]
fn the_arrow_pointer_is_a_whole_sprite_image_freed_after_a_frame() {
    let source = shim("shim_hosted_amiga.c");
    assert!(source.contains("#define CL_WINDOW_POINTER_BYTES 72"), "the pointer image is 72 bytes");
    assert_order(
        "set-pointer",
        body(&source, "void cl_window_set_pointer(void *window_handle, BOOL show)"),
        &[
            "AllocMem(CL_WINDOW_POINTER_BYTES,",
            "MEMF_CHIP | MEMF_CLEAR",
            "memcpy(handle->pointer + 2, cl_window_pointer_template,",
            "sizeof cl_window_pointer_template);",
            "SetPointer(handle->window, handle->pointer, 16, 16, 0, 0);",
        ],
    );
    assert_order(
        "destroy",
        body(&source, "static void cl_window_destroy(cl_window *handle)"),
        &["ClearPointer(handle->window);", "CloseWindow(handle->window);", "WaitTOF();", "FreeMem(handle->pointer, CL_WINDOW_POINTER_BYTES);"],
    );
}

/// A GadTools chain is the context gadget plus one gadget per item, so it is
/// added, refreshed, and removed with `count + 1`; `AddGList` is not tested
/// for failure; and a build that fails part-way frees the partial chain so it
/// can be retried.
#[test]
fn gadtools_builds_add_and_remove_the_whole_chain() {
    let source = shim("shim_hosted_amiga_optional_ui.c");
    let build = body(&source, "BOOL cl_gt_build(void *handle)");
    assert_order(
        "build",
        build,
        &[
            "previous = CreateGadgetA(",
            "if (previous == NULL) {",
            "FreeGadgets(list->glist);",
            "list->glist = NULL;",
            "list->items[index].gadget = NULL;",
            "return FALSE;",
            "(void)AddGList(list->window, list->glist, -1, (LONG)list->count + 1, NULL);",
            "RefreshGList(list->glist, list->window, NULL, (LONG)list->count + 1);",
            "list->built = 1;",
        ],
    );
    assert_absent("build", build, "NULL) == 0");
    assert_order(
        "free",
        body(&source, "void cl_gt_free(void *handle)"),
        &["RemoveGList(list->window, list->glist, (LONG)list->count + 1);"],
    );
    let attach = body(&source, "BOOL cl_boopsi_attach(void *handle_void, void *window_handle)");
    assert_order("boopsi", attach, &["(void)AddGList(window->window, (struct Gadget *)handle->object, -1, 1, NULL);"]);
    assert_absent("boopsi", attach, "NULL) == 0");
}

/// The runtime owns at most one directory lock: the first change keeps the
/// starting directory (never unlocked by the runtime) and records its restore,
/// undoing the change when the record cannot be made; a later change unlocks
/// only the runtime's previous lock. The restore puts the starting directory
/// back and unlocks the runtime's lock.
#[test]
fn the_starting_directory_is_kept_and_restored_at_exit() {
    let source = shim("shim_hosted_amiga.c");
    let set = body(&source, "BOOL cl_dos_set_current_dir(char *path)");
    assert_order(
        "set-dir",
        set,
        &[
            "lock = Lock(path, SHARED_LOCK);",
            "return FALSE;",
            "old_lock = CurrentDir(lock);",
            "if (cl_dos_dir_changed) {",
            "UnLock(old_lock);",
            "return TRUE;",
            "if (!cl_res_track(cl_dos_restore_dir, &cl_dos_start_dir)) {",
            "(void)CurrentDir(old_lock);",
            "UnLock(lock);",
            "return FALSE;",
            "cl_dos_start_dir = old_lock;",
            "cl_dos_dir_changed = 1;",
        ],
    );
    assert_eq!(set.matches("UnLock(old_lock)").count(), 1, "only the runtime's own lock is unlocked:\n{set}");
    assert_order(
        "restore",
        body(&source, "static void cl_dos_restore_dir(void *unused)"),
        &["if (cl_dos_dir_changed) {", "UnLock(CurrentDir(cl_dos_start_dir));", "cl_dos_dir_changed = 0;"],
    );
}

/// The three DOS helpers that examine a lock allocate their FileInfoBlock
/// (DOS needs it longword-aligned) and free it on every path. The name
/// helpers copy nothing when it cannot be allocated; the volume helper
/// allocates one only for its fallback name.
#[test]
fn file_info_blocks_are_allocated_not_on_the_stack() {
    let source = shim("shim_hosted_amiga.c");
    for signature in [
        "LONG cl_dos_current_dir_name(APTR buffer, ULONG capacity)",
        "LONG cl_dos_parent_dir_name(APTR buffer, ULONG capacity)",
    ] {
        let helper = body(&source, signature);
        assert_absent(signature, helper, "struct FileInfoBlock fib;");
        assert_order(
            signature,
            helper,
            &[
                "fib = (struct FileInfoBlock *)AllocMem(",
                "(ULONG)sizeof *fib, MEMF_PUBLIC | MEMF_CLEAR);",
                "if (fib == NULL) {",
                "return 0;",
                "Examine(",
                "FreeMem(fib, (ULONG)sizeof *fib);",
                "return copied;",
            ],
        );
    }
    let volume = body(&source, "void *cl_dos_volumeinfo_new(char *path)");
    assert_absent("volume", volume, "struct FileInfoBlock fib;");
    assert_order(
        "volume",
        volume,
        &[
            "if (!Info(lock, &info->info)) {",
            "if (info->name_len == 0) {",
            "fib = (struct FileInfoBlock *)AllocMem(",
            "if (fib != NULL) {",
            "if (Examine(lock, fib)) {",
            "FreeMem(fib, (ULONG)sizeof *fib);",
            "UnLock(lock);",
        ],
    );
}

/// Below Kickstart 2.0 device I/O reaches chip memory only: the asynchronous
/// buffer is chip memory there, and a synchronous buffer outside chip memory
/// goes through a chip copy that is copied back and freed after the wait, or
/// freed by the close after a break has reaped the request.
#[test]
fn device_io_bounces_through_chip_memory_below_kickstart_2() {
    let source = shim("shim_hosted_amiga.c");
    assert_order(
        "set-buffer",
        body(&source, "BOOL cl_device_set_buffer(void *handle, ULONG length)"),
        &["SysBase->LibNode.lib_Version < 36", "? MEMF_CHIP | MEMF_PUBLIC | MEMF_CLEAR", ": MEMF_PUBLIC | MEMF_CLEAR);"],
    );
    assert_order(
        "do-io",
        body(&source, "LONG cl_device_do_io(void *handle, APTR data, ULONG length)"),
        &[
            "if (length != 0",
            "&& (SysBase->LibNode.lib_Version < 36 || cl_device_command_is_raw(device))",
            "&& (TypeOfMem(data) & MEMF_CHIP) == 0) {",
            "device->bounce = AllocMem(length, MEMF_CHIP | MEMF_PUBLIC);",
            "if (device->bounce == NULL) {",
            "return -1;",
            "memcpy(device->bounce, data, (size_t)length);",
            "target = device->bounce;",
            "device->request.io_Data = target;",
            "SendIO(",
            "error = (LONG)WaitIO(",
            "memcpy(data, device->bounce, (size_t)length);",
            "FreeMem(device->bounce, device->bounce_length);",
            "device->bounce = NULL;",
        ],
    );
    assert_order(
        "close",
        body(&source, "static void cl_device_close(cl_device *device)"),
        &[
            "(void)AbortIO((struct IORequest *)&device->request);",
            "(void)WaitIO((struct IORequest *)&device->request);",
            "if (device->bounce != NULL) {",
            "FreeMem(device->bounce, device->bounce_length);",
            "CloseDevice((struct IORequest *)&device->request);",
        ],
    );
}

/// The clipboard keeps only IFF clips: a write that is not exactly one IFF
/// FORM (tag, size of at least 4, the whole body plus an odd pad) is refused
/// before the unit is opened, and the clear writes the 12-byte empty FTXT
/// clip instead of a zero-length one.
#[test]
fn the_clipboard_writes_only_iff_forms_and_clears_with_the_empty_text_clip() {
    let source = shim("shim_hosted_amiga_optional_services.c");
    assert_order(
        "is-form",
        body(&source, "static int cl_clipboard_is_form(const UBYTE *data, ULONG length)"),
        &[
            "if (length < 12 || data[0] != 'F' || data[1] != 'O' || data[2] != 'R'",
            "|| data[3] != 'M') {",
            "size = ((ULONG)data[4] << 24) | ((ULONG)data[5] << 16)",
            "if (size < 4 || size > length - 8) {",
            "return length - 8 == size + (size & 1UL);",
        ],
    );
    assert_order(
        "write",
        body(&source, "BOOL cl_clipboard_write(void *handle, APTR data, ULONG length)"),
        &[
            "if (!cl_clipboard_is_form((const UBYTE *)data, length)) {",
            "return FALSE;",
            "if (!cl_clipboard_attach(clipboard)) {",
            "clipboard->request->io_ClipID = 0;",
            "clipboard->request->io_Command = CMD_WRITE;",
        ],
    );
    assert!(
        source.contains("static const UBYTE cl_clipboard_empty[12] = {\n    'F', 'O', 'R', 'M', 0, 0, 0, 4, 'F', 'T', 'X', 'T'\n};"),
        "the empty clip is FORM, size 4, FTXT"
    );
    let clear = body(&source, "BOOL cl_clipboard_clear(void *handle)");
    assert_order(
        "clear",
        clear,
        &["return cl_clipboard_write(handle, (APTR)cl_clipboard_empty,", "(ULONG)sizeof cl_clipboard_empty);"],
    );
    assert_absent("clear", clear, "(APTR)\"\", 0");
}
