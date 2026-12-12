//! Implementation tests for the Bundle 9 optional surface.
//!
//! The suite pins wrapper routing, ownership/drop, the optional suffix order,
//! and the first module group's shim behavior.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clc-optional-impl-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn run_clc(args: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(args)
        .output()
        .expect("failed to spawn the compiler binary")
}

fn emit(tag: &str, profile: &str, source: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let source_path = scratch.path().join("main.clo");
    std::fs::write(&source_path, source).expect("write the snippet");
    let output_path = scratch.path().join("out.c");
    let run = run_clc(&[
        "--profile".to_owned(),
        profile.to_owned(),
        "-o".to_owned(),
        output_path.display().to_string(),
        source_path.display().to_string(),
    ]);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{tag}: the front end rejected the program; stderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    std::fs::read_to_string(&output_path).expect("read the emitted C")
}

fn assert_contains(tag: &str, haystack: &str, needle: &str) {
    assert!(
        haystack.contains(needle),
        "{tag}: emitted C does not contain {needle:?}"
    );
}

fn assert_caller_cleanup(tag: &str, c: &str, var: &str, call: &str) {
    let block = format!("    if ({var}) {{ {call}({var}); }}");
    let mut previous = "";
    for line in c.lines() {
        if line == block && previous.trim_start().starts_with("__cl_c") {
            return;
        }
        previous = line;
    }
    panic!("{tag}: missing labeled caller cleanup for {var}");
}

fn shim() -> String {
    format!(
        "{}{}",
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime/shim_hosted_amiga.c")
        )
        .expect("the shared shim is readable"),
        clc::shim::shim_suffix(clc::profile::Profile::HostedAmiga)
    )
}

const EXEC_SOURCE: &str = r#"module tests.opt.execimpl;

import { Semaphore, createSemaphore, freeSemaphore, obtainSemaphore,
         releaseSemaphore } from std.amiga.semaphore;
import { TagList, newTagList, freeTagList, tagSet, tagGet }
    from std.amiga.utility;
import { UtilityPool, UtilityBlock, createUtilityPool, allocUtilityBlock,
         writeUtilityBlock, readUtilityBlock, freeUtilityBlock,
         freeUtilityPool } from std.amiga.pool;
import { slice } from std.mem;

func main(): i32 {
    let sem: Semaphore? = createSemaphore();
    if (sem == null) { return 1; }
    let s: Semaphore = sem;
    obtainSemaphore(s);
    releaseSemaphore(s);
    freeSemaphore(s);

    let tags: TagList? = newTagList(2);
    if (tags == null) { return 2; }
    let t: TagList = tags;
    if (!tagSet(t, 1, 7)) { return 3; }
    let value: u32 = tagGet(t, 1);
    freeTagList(t);

    let pool: UtilityPool? = createUtilityPool(0, 1024, 1024);
    if (pool == null) { return 4; }
    let p: UtilityPool = pool;
    let block: UtilityBlock? = allocUtilityBlock(p, 8);
    if (block == null) { return 5; }
    let b: UtilityBlock = block;
    let bytes: u8[4] = [1, 2, 3, 4];
    if (!writeUtilityBlock(b, slice(bytes, 0, 4))) { return 6; }
    let out: u8[8] = [0; 8];
    let read: i32 = readUtilityBlock(b, slice(out, 0, 8));
    freeUtilityPool(p);
    freeUtilityBlock(b);
    return i32(value) + read;
}
"#;

#[test]
fn the_optional_exec_wrappers_route_to_the_shim() {
    let c = emit("exec-routing", "hosted-amiga", EXEC_SOURCE);
    for call in [
        "cl_create_semaphore",
        "cl_obtain_semaphore",
        "cl_release_semaphore",
        "cl_new_tag_list",
        "cl_tag_set",
        "cl_create_utility_pool",
        "cl_alloc_utility_block",
        "cl_write_utility_block",
        "cl_read_utility_block",
    ] {
        assert_contains("exec-routing", &c, call);
    }
}

#[test]
fn the_semaphore_caller_drop_is_generated() {
    let c = emit(
        "exec-drop",
        "hosted-amiga",
        "module tests.opt.semdrtop;\n\nimport { Semaphore, createSemaphore } from std.amiga.semaphore;\n\nfunc main(): i32 {\n    let sem: Semaphore? = createSemaphore();\n    if (sem == null) { return 1; }\n    return 0;\n}\n",
    );
    assert_caller_cleanup("exec-drop", &c, "sem", "cl_free_semaphore");
}

#[test]
fn the_semaphore_shim_owns_its_signal_semaphore() {
    let shim = shim();
    for needle in [
        "struct SignalSemaphore semaphore;",
        "InitSemaphore(&handle->semaphore);",
        "ObtainSemaphore(&semaphore->semaphore);",
        "ReleaseSemaphore(&semaphore->semaphore);",
        "AttemptSemaphore(&semaphore->semaphore)",
        "FreeMem(handle, (ULONG)sizeof(cl_semaphore));",
    ] {
        assert_contains("semaphore-shim", &shim, needle);
    }
}

#[test]
fn the_utility_shim_pins_tags_dates_hooks_and_pool_refcount() {
    let shim = shim();
    for needle in [
        "list->items[list->count].ti_Tag = TAG_DONE;",
        "tag == TAG_DONE",
        "DateStamp(&handle->stamp);",
        "cl_hook_trampoline",
        "cl_hook_current_data",
        "cl_hook_set_result",
        "SysBase->LibNode.lib_Version < 39",
        "pool->released && pool->live_blocks == 0",
        "FreePooled(pool->pool, block->memory, block->size);",
        "DeletePool(pool->pool);",
    ] {
        assert_contains("utility-shim", &shim, needle);
    }
}

#[test]
fn user_symbols_that_collide_with_the_runtime_are_renamed() {
    let socket = emit(
        "ns-socket",
        "hosted-amiga",
        "module socket;

func open(): i32 { return 0; }

func main(): i32 { return open(); }
",
    );
    assert_contains("ns-socket", &socket, "static i32 cl_socket_open__user(void)");
    assert_contains("ns-socket", &socket, "return cl_socket_open__user();");

    let zero = emit(
        "ns-zero",
        "hosted-amiga",
        "module zero;

import { slice } from std.mem;

func ClSlice_u8(borrow xs: u8[]): i32 { return i32(xs[0]); }

func main(): i32 {
    let xs: u8[2] = [1, 2];
    return ClSlice_u8(slice(xs, 0, 2));
}
",
    );
    assert_contains(
        "ns-zero",
        &zero,
        "static i32 cl_zero_ClSlice_u8__user(ClSlice_u8 xs)",
    );
    assert_contains(
        "ns-zero",
        &zero,
        "static inline ClSlice_u8 cl_zero_ClSlice_u8(void)",
    );

    let scratch = ScratchDir::new("ns-init");
    let main_path = scratch.path().join("main.clo");
    let foo_path = scratch.path().join("foo.clo");
    std::fs::write(
        &main_path,
        "module init;

func foo(): i32 { return 7; }

func main(): i32 { return foo(); }
",
    )
    .expect("write the entry module");
    std::fs::write(&foo_path, "module foo;\n\nlet ready: i32 = 1;\n")
        .expect("write the colliding module");
    let init_path = scratch.path().join("out.c");
    let run = run_clc(&[
        "--profile".to_owned(),
        "hosted-amiga".to_owned(),
        "-o".to_owned(),
        init_path.display().to_string(),
        main_path.display().to_string(),
        foo_path.display().to_string(),
    ]);
    assert_eq!(
        run.status.code(),
        Some(0),
        "the init collision must compile: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let init = std::fs::read_to_string(&init_path).expect("read the emitted C");
    assert_contains("ns-init", &init, "static i32 cl_init_foo__user(void)");
    assert_contains("ns-init", &init, "return cl_init_foo__user();");
    assert_contains("ns-init", &init, "static void cl_init_foo(void)");
}

#[test]
fn an_ffi_binding_to_a_runtime_symbol_is_rejected() {
    let scratch = ScratchDir::new("ns-ffi");
    let source_path = scratch.path().join("main.clo");
    std::fs::write(
        &source_path,
        "module hostffi;

ffi lib { func cl_create_semaphore(): i32; }

func main(): i32 { return 0; }
",
    )
    .expect("write the snippet");
    let output_path = scratch.path().join("out.c");
    let run = run_clc(&[
        "--profile".to_owned(),
        "hosted-amiga".to_owned(),
        "-o".to_owned(),
        output_path.display().to_string(),
        source_path.display().to_string(),
    ]);
    assert_eq!(
        run.status.code(),
        Some(1),
        "a mismatched runtime FFI binding must be rejected"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("E11101") && stderr.contains("cl_create_semaphore"),
        "the diagnostic must name the symbol: {stderr}"
    );
    assert!(!output_path.exists(), "a rejected program must not emit C");
}

#[test]
fn the_optional_suffix_follows_the_generated_program() {
    let c = emit(
        "suffix-order",
        "hosted-amiga",
        "module tests.opt.order;\n\nfunc main(): i32 { return 0; }\n",
    );
    let main = c.find("int main(void)").expect("the generated main");
    let suffix = c
        .find("Bundle 9 optional shim")
        .expect("the optional suffix");
    assert!(main < suffix, "the optional suffix must follow main");
}

const DOS_SOURCE: &str = r#"module tests.opt.dosimpl;

import { Args, readArgsFrom, freeArgs, argCount, argPresent, argNumber,
         argText, argSwitch } from std.amiga.args;
import { DTObject, openPicture, disposeDTObject, dtWidth, dtHeight,
         dtDepth, dtColors } from std.amiga.datatypes;
import { Region, RegionBounds, newRegion, freeRegion, regionOrRect,
         regionAndRect, regionClearRect, regionBounds, regionIsEmpty }
    from std.amiga.regions;
import { EClock, EClockTicks, openEClock, readEClock, eclockFrequency,
         freeEClock } from std.amiga.eclock;
import { readJoyPort, joyPortType, decodeJoyPort, readJoyPortDecoded }
    from std.amiga.lowlevel;
import { String, stringOf, bytes } from std.text;
import { slice } from std.mem;

func main(): i32 {
    let text: String = stringOf("FILE=x NUM=7 VERBOSE");
    let parsed: Args? = readArgsFrom("FILE/A,NUM/N,VERBOSE/S", 3, bytes(text));
    if (parsed == null) { return 1; }
    let args: Args = parsed;
    let count: i32 = argCount(args);
    let present: bool = argPresent(args, 0);
    let number: i32 = argNumber(args, 1);
    let switchValue: bool = argSwitch(args, 2);
    let buffer: u8[16] = [0; 16];
    let textLength: i32 = argText(args, 0, slice(buffer, 0, 16));
    freeArgs(args);

    let pictureCreated: DTObject? = openPicture("CNEXT:image.ilbm");
    if (pictureCreated == null) { return 2; }
    let picture: DTObject = pictureCreated;
    let width: i32 = dtWidth(picture);
    let height: i32 = dtHeight(picture);
    let depth: i32 = dtDepth(picture);
    let colors: i32 = dtColors(picture);
    disposeDTObject(picture);

    let regionCreated: Region? = newRegion();
    if (regionCreated == null) { return 3; }
    let region: Region = regionCreated;
    if (!regionOrRect(region, 10, 10, 20, 20)) { return 4; }
    regionAndRect(region, 12, 12, 18, 18);
    if (!regionClearRect(region, 13, 13, 14, 14)) { return 5; }
    let bounds: RegionBounds = regionBounds(region);
    let empty: bool = regionIsEmpty(region);
    freeRegion(region);

    let clockCreated: EClock? = openEClock();
    if (clockCreated == null) { return 6; }
    let clock: EClock = clockCreated;
    let ticks: EClockTicks = readEClock(clock);
    let rate: u32 = eclockFrequency(clock);
    freeEClock(clock);

    let rawValue: u32 = readJoyPort(0);
    let kind: u32 = joyPortType(rawValue);
    let bits: u8 = decodeJoyPort(rawValue);
    let direct: u8 = readJoyPortDecoded(1);

    return count + (present ? 1 : 0) + number + (switchValue ? 1 : 0) +
           textLength + width + height + depth + colors + i32(bounds.x1) +
           (empty ? 1 : 0) + i32(rate) + i32(kind) + i32(bits) +
           i32(direct) + i32(ticks.hi) + i32(ticks.lo);
}
"#;

#[test]
fn the_dos_graphics_input_wrappers_route_to_the_shim() {
    let c = emit("dos-routing", "hosted-amiga", DOS_SOURCE);
    for call in [
        "cl_read_args_from",
        "cl_arg_text",
        "cl_dt_open_picture",
        "cl_dt_width",
        "cl_region_new",
        "cl_region_or_rect",
        "cl_eclock_open",
        "cl_eclock_read",
        "cl_lowlevel_read",
        "cl_lowlevel_decode",
    ] {
        assert_contains("dos-routing", &c, call);
    }
}

#[test]
fn the_dos_graphics_input_shim_pins_the_native_calls() {
    let shim = shim();
    for needle in [
        "ReadArgs((STRPTR)template, args->slots, NULL)",
        "FreeArgs(args->rdargs)",
        "FreeDosObject(DOS_RDARGS, args->rdargs)",
        "args->owns_rdargs = 1",
        "FreeMem(args->source, args->source_size)",
        "args->kinds[index] != 1",
        "PDTA_BitMapHeader",
        "ULONG colors = 0;",
        "a[1].ti_Tag = PDTA_NumColors; a[1].ti_Data = (ULONG)&colors;",
        "handle->colors = (LONG)colors;",
        "DisposeDTObject(handle->template_object);",
        "layout.MethodID = DTM_PROCLAYOUT;",
        "DoDTMethodA(object->object, window->window, NULL, (Msg)&layout)",
        "BltBitMapRastPort(bitmap, 0, 0, window->window->RPort",
        "cl_window_retain_ui(window);",
        "cl_screen_closing_fn = cl_dt_screen_closing;",
        "cl_dt_release_picture(object);",
        "AndRectRegion(region->region, &rect)",
        "InstallClipRegion(layer->layer, region->region)",
        "UNIT_ECLOCK",
        "ReadEClock(&clock->last)",
        "JP_TYPE_GAMECTLR",
        "JP_TYPE_JOYSTK",
        "ReadJoyPort(port)",
    ] {
        assert_contains("dos-shim", &shim, needle);
    }
}

const UI_SOURCE: &str = r#"module tests.opt.uiimpl;

import { Screen, Window, openScreen, openWindow, closeWindow }
    from std.amiga.intuition;
import { GadgetList, newGadgetList, addButton, buildGadgets, freeGadgetList }
    from std.amiga.gadtools;
import { FileRequester, newFileRequester, requestFile, freeFileRequester }
    from std.amiga.asl;
import { BoopsiObject, newStringGadget, attachObject, detachObject,
         setStringValue, disposeObject } from std.amiga.boopsi;
import { String, stringOf, toCString } from std.text;

func main(): i32 {
    let title: String = stringOf("Bundle9");
    let screenCreated: Screen? = openScreen(320, 200, 4, toCString(title));
    if (screenCreated == null) { return 1; }
    let screen: Screen = screenCreated;
    let windowCreated: Window? = openWindow(screen, 0, 0, 320, 200, toCString(title));
    if (windowCreated == null) { return 2; }
    let window: Window = windowCreated;
    let listCreated: GadgetList? = newGadgetList(window, toCString(stringOf("topaz.font")), 8);
    if (listCreated == null) { return 3; }
    let list: GadgetList = listCreated;
    if (!addButton(list, 1, toCString(stringOf("OK")), 8, 8, 80, 20)) { return 4; }
    if (!buildGadgets(list)) { return 5; }
    freeGadgetList(list);
    let requesterCreated: FileRequester? =
        newFileRequester(toCString(stringOf("Open")), toCString(stringOf("CNEXT:x")), false);
    if (requesterCreated == null) { return 6; }
    let requester: FileRequester = requesterCreated;
    if (requestFile(requester, window)) { }
    freeFileRequester(requester);
    let objectCreated: BoopsiObject? =
        newStringGadget(window, 10, 8, 8, 100, 20, 7);
    if (objectCreated == null) { return 7; }
    let object: BoopsiObject = objectCreated;
    if (!attachObject(window, object)) { return 8; }
    if (!setStringValue(object, 42)) { return 9; }
    detachObject(object);
    disposeObject(object);
    closeWindow(window);
    return 0;
}
"#;

#[test]
fn the_intuition_advanced_wrappers_route_to_the_shim() {
    let c = emit("ui-routing", "hosted-amiga", UI_SOURCE);
    for call in [
        "cl_gt_new",
        "cl_gt_add_button",
        "cl_gt_build",
        "cl_asl_new",
        "cl_asl_request",
        "cl_boopsi_new_string",
        "cl_boopsi_attach",
    ] {
        assert_contains("ui-routing", &c, call);
    }
}

#[test]
fn the_intuition_advanced_shim_pins_the_native_calls() {
    let shim = shim();
    for needle in [
        "CreateContext(&list->glist)",
        "CreateGadgetA(item->kind, previous, &item->ng,",
        "RefreshGList(list->glist",
        "GT_RefreshWindow(list->window, NULL)",
        "GT_GetIMsg(",
        "GT_ReplyIMsg(",
        "AllocAslRequest(",
        "AslRequest(handle->request, tags)",
        "handle->initial_size",
        "cl_asl_free_text(handle->initial, handle->initial_size)",
        "cl_window_retain_ui(window)",
        "cl_window_release_ui(list->owner)",
        "if (max_chars < 1 || max_chars > 255) {\n        return FALSE;\n    }\n    item = cl_gt_add((cl_gt_list *)handle, STRING_KIND",
        "if (max_chars < 1 || max_chars > 9) {\n        return FALSE;\n    }\n    item = cl_gt_add((cl_gt_list *)handle, INTEGER_KIND",
        "NewObjectA(NULL,",
        "\"strgclass\"",
        "STRINGA_LongVal",
        "SetGadgetAttrsA((struct Gadget *)handle->object",
        "GetAttr(STRINGA_LongVal",
        "DisposeObject(",
    ] {
        assert_contains("ui-shim", &shim, needle);
    }
}

#[test]
fn the_shared_gadget_lookup_uses_the_public_list() {
    let shim = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime/shim_hosted_amiga.c"),
    )
    .expect("the shared shim is readable");
    for needle in [
        "handle->window->FirstGadget",
        "gadget->GadgetID",
        "ActivateGadget(gadget, handle->window, NULL)",
        "handle->ui_refs",
        "cl_window_retain_ui",
        "cl_window_release_ui",
    ] {
        assert_contains("shared-gadget", &shim, needle);
    }
}

const SERVICES_SOURCE: &str = r#"module tests.opt.servicesimpl;

import { MsgPort, createMsgPort, deleteMsgPort } from std.amiga.exec;
import { Commodity, openCommodity, closeCommodity } from std.amiga.commodities;
import { Locale, openLocale, closeLocale, localeLanguageName,
         localeCountryCode, localeGmtOffset, localeDateTimeFormat }
    from std.amiga.locale;
import { RexxMessage, createRexxMessage, setRexxAction, setRexxArg,
         sendRexxMessage, receiveRexxMessage, replyRexxMessage,
         reclaimRexxMessage, rexxMessageAction, rexxMessageResult1,
         rexxMessageResult2, rexxMessageArg } from std.amiga.arexx;
import { Clipboard, openClipboard, closeClipboard, clipboardWrite,
         clipboardRead, clipboardClear } from std.amiga.clipboard;
import { Serial, Parallel, Printer, openSerial, closeSerial, serialWrite,
         serialRead, openParallel, closeParallel, parallelWrite,
         openPrinter, closePrinter, printerWrite } from std.amiga.devices;
import { NonvolatileData, getNonvolatile, freeNonvolatileData,
         nonvolatileSize, nonvolatileRead, storeNonvolatile,
         deleteNonvolatile } from std.amiga.nonvolatile;
import { String, stringOf, toCString, bytes } from std.text;
import { slice } from std.mem;

func main(): i32 {
    let name: String = stringOf("Bundle9");
    let portCreated: MsgPort? = createMsgPort();
    if (portCreated == null) { return 1; }
    let port: MsgPort = portCreated;
    let commodityCreated: Commodity? =
        openCommodity(toCString(name), toCString(name), toCString(name), port, true, 0);
    if (commodityCreated == null) { return 2; }
    let commodity: Commodity = commodityCreated;
    closeCommodity(commodity);

    let empty: String = stringOf("");
    let localeCreated: Locale? = openLocale(toCString(empty));
    if (localeCreated == null) { return 3; }
    let locale: Locale = localeCreated;
    let language: String? = localeLanguageName(locale);
    let country: u32 = localeCountryCode(locale);
    let gmt: i32 = localeGmtOffset(locale);
    let pattern: String? = localeDateTimeFormat(locale);
    closeLocale(locale);

    let replyCreated: MsgPort? = createMsgPort();
    if (replyCreated == null) { return 4; }
    let reply: MsgPort = replyCreated;
    let extension: String = stringOf("");
    let host: String = stringOf("");
    let messageCreated: RexxMessage? =
        createRexxMessage(reply, toCString(extension), toCString(host));
    if (messageCreated == null) { return 5; }
    let message: RexxMessage = messageCreated;
    if (!setRexxAction(message, 1)) { return 6; }
    if (!setRexxArg(message, 0, toCString(name))) { return 7; }
    sendRexxMessage(port, message);
    let receivedCreated: RexxMessage? = receiveRexxMessage(port);
    if (receivedCreated == null) { return 8; }
    let received: RexxMessage = receivedCreated;
    let action: i32 = rexxMessageAction(received);
    let result1: i32 = rexxMessageResult1(received);
    let result2: i32 = rexxMessageResult2(received);
    let argument: u8[32] = [0; 32];
    let argumentLength: i32 = rexxMessageArg(received, 0, slice(argument, 0, 32));
    replyRexxMessage(received);
    let returnedCreated: RexxMessage? = receiveRexxMessage(reply);
    if (returnedCreated == null) { return 9; }
    let returned: RexxMessage = returnedCreated;
    reclaimRexxMessage(returned);

    let clipboardCreated: Clipboard? = openClipboard(0);
    if (clipboardCreated == null) { return 10; }
    let clipboard: Clipboard = clipboardCreated;
    if (!clipboardWrite(clipboard, bytes(name))) { return 11; }
    let clipBuf: u8[16] = [0; 16];
    let clipRead: i32 = clipboardRead(clipboard, slice(clipBuf, 0, 16));
    if (!clipboardClear(clipboard)) { return 12; }
    closeClipboard(clipboard);

    let serialCreated: Serial? = openSerial(0, 9600);
    if (serialCreated == null) { return 13; }
    let serial: Serial = serialCreated;
    let serialWritten: i32 = serialWrite(serial, bytes(name));
    let serialBuf: u8[16] = [0; 16];
    let serialReadCount: i32 = serialRead(serial, slice(serialBuf, 0, 16));
    closeSerial(serial);

    let parallelCreated: Parallel? = openParallel(0, 0);
    if (parallelCreated == null) { return 14; }
    let parallel: Parallel = parallelCreated;
    let parallelWritten: i32 = parallelWrite(parallel, bytes(name));
    closeParallel(parallel);

    let printerCreated: Printer? = openPrinter(0);
    if (printerCreated == null) { return 15; }
    let printer: Printer = printerCreated;
    let printerWritten: i32 = printerWrite(printer, bytes(name));
    closePrinter(printer);

    let app: String = stringOf("Bundle9");
    let item: String = stringOf("item");
    let storedValue: String = stringOf("value");
    if (!storeNonvolatile(toCString(app), toCString(item), bytes(storedValue))) { return 16; }
    let storedCreated: NonvolatileData? = getNonvolatile(toCString(app), toCString(item));
    if (storedCreated == null) { return 17; }
    let stored: NonvolatileData = storedCreated;
    let size: u32 = nonvolatileSize(stored);
    let nvBuf: u8[32] = [0; 32];
    let nvRead: i32 = nonvolatileRead(stored, slice(nvBuf, 0, 32));
    freeNonvolatileData(stored);
    if (!deleteNonvolatile(toCString(app), toCString(item))) { return 18; }

    deleteMsgPort(reply);
    deleteMsgPort(port);
    return action + result1 + result2 + argumentLength + clipRead +
           serialWritten + serialReadCount + parallelWritten + printerWritten +
           i32(size) + nvRead + i32(country) + gmt +
           (language != null ? 1 : 0) + (pattern != null ? 1 : 0);
}
"#;

#[test]
fn the_workbench_services_wrappers_route_to_the_shim() {
    let c = emit("services-routing", "hosted-amiga", SERVICES_SOURCE);
    for call in [
        "cl_commodity_open",
        "cl_locale_open",
        "cl_rexx_create",
        "cl_clipboard_open",
        "cl_serial_open",
        "cl_parallel_open",
        "cl_printer_open",
        "cl_nv_get",
    ] {
        assert_contains("services-routing", &c, call);
    }
}

#[test]
fn the_workbench_services_shim_pins_the_native_calls() {
    let shim = shim();
    for needle in [
        "broker.nb_Version = NB_VERSION",
        "CxBroker(&broker, &error)",
        "DeleteCxObjAll(commodity->broker)",
        "OpenLocale(",
        "CloseLocale(locale->locale)",
        "CreateRexxMsg((struct MsgPort *)reply_port,",
        "IsRexxMsg(message)",
        "message->rm_Node.mn_Length < sizeof(struct RexxMsg)",
        "cl_rexx_has_lifetime",
        "cl_rexx_release_packet",
        "RXFF_RESULT",
        "message->rm_Result1 == 0 &&\n        (message->rm_Action & RXFF_RESULT) != 0 &&\n        message->rm_Result2 != 0",
        "CreateArgstring((STRPTR)value,",
        "DeleteArgstring((UBYTE *)message->rm_Args[index])",
        "LengthArgstring((STRPTR)text)",
        "cl_rexx_lifetimes",
        "cl_rexx_return(message)",
        "DeleteRexxMsg(message)",
        "clipboard->request->io_ClipID = 0;",
        "CMD_UPDATE",
        "CBERR_OBSOLETEID",
        "IOExtSer",
        "IOSer.io_Command = SDCMD_SETPARAMS",
        "IOExtPar",
        "IOPar.io_Command = PDCMD_SETPARAMS",
        "PRD_RAWWRITE",
        "GetCopyNV(",
        "SizeNVData(data)",
        "(length + 9UL) / 10UL",
        "DeleteNV(",
    ] {
        assert_contains("services-shim", &shim, needle);
    }
}

const NETWORK_SOURCE: &str = r#"module tests.opt.netimpl;

import { Socket, AF_INET, SOCK_STREAM, openSocket, connectSocket,
         sendSocket, recvSocket, closeSocket } from std.amiga.bsdsocket;
import { AmigaGuide, GuideMessage, openAmigaGuide, closeAmigaGuide,
         amigaGuideSignal, waitAmigaGuideMessage, guideMessageType,
         guideMessagePrimary, guideMessageSecondary, replyGuideMessage }
    from std.amiga.amigaguide;
import { String, stringOf, toCString, bytes } from std.text;
import { slice } from std.mem;

func main(): i32 {
    let socketCreated: Socket? = openSocket(AF_INET, SOCK_STREAM);
    if (socketCreated == null) { return 1; }
    let socket: Socket = socketCreated;
    let host: String = stringOf("127.0.0.1");
    if (!connectSocket(socket, toCString(host), 1234)) { return 2; }
    let payload: String = stringOf("ping");
    let sent: i32 = sendSocket(socket, bytes(payload));
    let buffer: u8[16] = [0; 16];
    let received: i32 = recvSocket(socket, slice(buffer, 0, 16));
    closeSocket(socket);
    let guideCreated: AmigaGuide? = openAmigaGuide(toCString(stringOf("x.guide")), toCString(stringOf("Workbench")));
    if (guideCreated == null) { return 3; }
    let guide: AmigaGuide = guideCreated;
    let signal: u32 = amigaGuideSignal(guide);
    let messageCreated: GuideMessage? = waitAmigaGuideMessage(guide);
    if (messageCreated == null) { return 4; }
    let message: GuideMessage = messageCreated;
    let kind: u32 = guideMessageType(message);
    let primary: u32 = guideMessagePrimary(message);
    let secondary: u32 = guideMessageSecondary(message);
    replyGuideMessage(message);
    closeAmigaGuide(guide);
    return sent + received + i32(signal) + i32(kind) + i32(primary) + i32(secondary);
}
"#;

#[test]
fn the_network_guide_wrappers_route_to_the_shim() {
    let c = emit("network-routing", "hosted-amiga", NETWORK_SOURCE);
    for call in ["cl_socket_open", "cl_socket_connect", "cl_net_echo",
                 "cl_guide_open", "cl_guide_wait"] {
        assert_contains("network-routing", &c, call);
    }
}

#[test]
fn the_network_guide_shim_pins_the_native_calls() {
    let shim = shim();
    for needle in [
        "socket(AF_INET, kind, protocol)",
        "cl_socket_connect_raw",
        "cl_socket_send_raw(descriptor, data, (LONG)length)",
        "send(descriptor, data, (LONG)length, 0)",
        "recv(descriptor, out, (LONG)outlen, 0)",
        "CloseSocket(descriptor)",
        "inet_addr((STRPTR)host)",
        "address.sin_family = AF_INET",
        "OpenAmigaGuideAsyncA(&guide->guide, NULL)",
        "HTF_NOACTIVATE",
        "AmigaGuideSignal(guide->context)",
        "cl_wait_or_break(signal_mask)",
        "GetAmigaGuideMsg(guide->context)",
        "ReplyAmigaGuideMsg(message->message)",
        "CloseAmigaGuide(guide->context)",
    ] {
        assert_contains("network-shim", &shim, needle);
    }
    assert!(
        !shim.contains("(APTR)\"ping\\n\""),
        "cl_socket_send must forward the caller's data, not a fixed payload"
    );
}
