//! The Kickstart 1.3 boundary of the shared hosted-amiga shim.
//!
//! `hosted-amiga-13` builds the shared shim against the SDK image's
//! `ndk13-include` tree, which carries NDK 3.2 headers rather than 1.3-era
//! ones. Those headers declare every 2.0+ function, flag, tag, and structure,
//! so the 1.3 build cannot reject a 2.0+ name at compile time; and the shim
//! writes its own prototypes for the few 2.0+ calls it makes behind a version
//! check, which a 1.3 header would not catch either.
//!
//! This check takes the compiler's place for the names that matter at run
//! time: a listed 2.0+-only function, flag, tag, or structure used in a
//! function body of the shared shim must sit in a reviewed function whose
//! body carries the guard that keeps the A500 path away from it. Names
//! outside the list, and file-scope initializers, are not checked. A new use fails until it is guarded and reviewed;
//! a reviewed use that disappears fails until the table is trimmed.
//!
//! Spellings that 2.0 only renamed (`IDCMP_REFRESHWINDOW`, `WFLG_ACTIVATE`,
//! `GTYP_BOOLGADGET`, `MEMF_ANY`) keep their 1.3 values and are not listed.

use std::collections::BTreeSet;
use std::path::Path;

/// Exact names with no Kickstart 1.3 meaning: exec, DOS, graphics, Intuition,
/// and Workbench calls added in V36 or later, and the structures and flags
/// those calls take.
const V36_PLUS_NAMES: &[&str] = &[
    // exec V36+
    "AllocVec", "FreeVec", "CreateMsgPort", "DeleteMsgPort", "CreateIORequest",
    "DeleteIORequest", "CreatePool", "DeletePool", "AllocPooled", "FreePooled",
    "CacheClearU", "CacheControl", "MEMF_24BITDMA", "MEMF_TOTAL", "MEMF_REVERSE",
    "MEMF_NO_EXPUNGE", "MEMF_LOCAL", "MEMF_KICK", "ex_EClockFrequency",
    // dos V36+
    "AllocDosObject", "FreeDosObject", "ReadArgs", "FreeArgs", "SystemTagList",
    "NameFromLock", "SameLock", "PutStr", "VPrintf", "VFPrintf", "FPuts",
    "SetIoErr", "GetProgramName", "GetCurrentDirName", "MatchFirst", "MatchNext",
    "MatchEnd", "ParsePattern", "MatchPattern", "LockDosList", "UnLockDosList",
    "ExAll", "Fault", "PrintFault", "SetVBuf", "FGets", "FRead", "FWrite", "FGetC",
    "FPutC", "GetVar", "SetVar", "DeleteVar", "StrToLong", "FilePart", "PathPart",
    "AddPart", "SplitName", "ReadItem", "CheckSignal", "WaitForChar",
    // graphics V36+
    "AllocBitMap", "FreeBitMap", "GetBitMapAttr", "ObtainBestPenA", "ObtainBestPen",
    "ObtainPen", "ReleasePen", "LoadRGB32", "SetRGB32", "GetRGB32", "SetRGB32CM",
    "ViewPortExtra", "GetVPModeID", "ModeNotAvailable", "BMF_CLEAR",
    "BMF_DISPLAYABLE", "BMF_INTERLEAVED", "BMA_WIDTH", "BMA_HEIGHT", "BMA_DEPTH",
    "SetMaxPen", "SetABPenDrMd", "WriteChunkyPixels", "EraseRect", "TextExtent",
    "WritePixelArray8", "ReadPixelArray8", "GetDisplayInfoData", "FindDisplayInfo",
    "NextDisplayInfo", "BestModeIDA", "ObtainSemaphoreShared", "AttemptSemaphoreShared",
    // timer V36+
    "ReadEClock",
    // intuition V36+
    "LockPubScreen", "UnlockPubScreen", "GetScreenDrawInfo", "FreeScreenDrawInfo",
    "DrawInfo", "OpenScreenTagList", "OpenScreenTags", "OpenWindowTagList",
    "OpenWindowTags", "SetWindowPointerA", "SetWindowPointer", "EasyRequestArgs",
    "BuildEasyRequestArgs", "NewObjectA", "DisposeObject", "SetAttrsA", "GetAttr",
    "DoMethodA", "ExtNewScreen", "ExtNewWindow", "NW_EXTENDED", "NS_EXTENDED",
    "WFLG_NEWLOOKMENUS", "WFLG_NW_EXTENDED", "WFLG_HASZOOM", "IDCMP_IDCMPUPDATE",
    "IDCMP_CHANGEWINDOW", "IDCMP_MENUHELP", "IDCMP_GADGETHELP", "ZipWindow",
    "ChangeWindowBox", "ScreenDepth", "ScreenPosition", "ResetMenuStrip",
    "EasyStruct", "IBox", "Hook",
    // utility, gadtools, asl, workbench (V36+ libraries)
    "TagItem", "TAG_DONE", "TAG_END", "TAG_IGNORE", "TAG_MORE", "CreateGadgetA",
    "GetVisualInfoA", "FreeVisualInfo", "CreateMenusA", "LayoutMenusA",
    "AllocAslRequest", "AslRequest", "AddAppWindowA", "AddAppIconA",
];

/// Prefixes of 2.0+ tag and attribute families.
const V36_PLUS_PREFIXES: &[&str] = &[
    "WA_", "SA_", "GA_", "GT_", "GTCB_", "GTST_", "GTIN_", "GTLV_", "GTMN_", "GTNM_",
    "GTTX_", "ASLFR_", "ASLFO_", "PDTA_", "DTA_", "ICA_", "PGA_", "STRINGA_",
];

/// The reviewed 2.0+ uses: the name, the shim function that uses it, and the
/// guard text that function's body must contain to keep 1.3 away from it.
const REVIEWED: &[(&str, &str, &str)] = &[
    // Public screens are V37: the open returns null below intuition V37.
    ("LockPubScreen", "cl_open_workbench_window_with", "lib_Version < 37"),
    ("UnlockPubScreen", "cl_open_workbench_window_with", "lib_Version < 37"),
    // Only a window opened on a locked public screen carries one to unlock.
    ("UnlockPubScreen", "cl_window_destroy", "handle->public_screen != NULL"),
    // The capture reads 32-bit palette entries only on graphics V39.
    ("GetRGB32", "cl_screen_save_native", "lib_Version >= 39"),
];

/// The shared shim's source.
fn shared_shim() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime/shim_hosted_amiga.c"),
    )
    .expect("the shared shim is readable")
}

/// Replaces comments and string or character literals with spaces, keeping
/// line breaks, so names in prose or messages are not counted as uses.
fn code_only(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest = &source[i..];
        if rest.starts_with("/*") {
            let end = rest.find("*/").map_or(bytes.len(), |at| i + at + 2);
            out.extend(source[i..end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }));
            i = end;
        } else if rest.starts_with("//") {
            let end = rest.find('\n').map_or(bytes.len(), |at| i + at);
            out.extend(std::iter::repeat(' ').take(end - i));
            i = end;
        } else if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != quote {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            let end = (j + 1).min(bytes.len());
            out.extend(std::iter::repeat(' ').take(end - i));
            i = end;
        } else {
            let c = rest.chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// The top-level function definitions of a C file: name and body text.
///
/// A definition starts at a line in column 0 that has a `(` and is not a
/// preprocessor line; a header that reaches `;` before its `{` is a
/// prototype and is dropped. The body ends at the next line that is exactly
/// `}`. The shim is written in that style throughout.
fn functions(code: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut current: Option<(String, String)> = None;
    let mut in_body = false;
    for line in code.lines() {
        if let Some((_, body)) = current.as_mut() {
            body.push_str(line);
            body.push('\n');
            if !in_body {
                if line.contains('{') {
                    in_body = true;
                } else if line.trim_end().ends_with(';') {
                    current = None;
                    continue;
                }
            }
            if in_body && line == "}" {
                found.push(current.take().unwrap());
                in_body = false;
            }
            continue;
        }
        let starts_definition = line
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && line.contains('(')
            && !line.trim_end().ends_with(';')
            && !line.starts_with("typedef");
        if starts_definition {
            let head = &line[..line.find('(').unwrap()];
            let name = head
                .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()
                .unwrap_or_default()
                .to_owned();
            in_body = line.contains('{');
            current = Some((name, format!("{line}\n")));
        }
    }
    found
}

/// The identifiers of a code fragment.
fn identifiers(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| word.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_'))
}

/// True when `name` is a 2.0+-only name, or a function the shim prototypes
/// itself because the 1.3 headers lack it.
fn is_v36_plus(name: &str, self_declared: &BTreeSet<String>) -> bool {
    V36_PLUS_NAMES.contains(&name)
        || V36_PLUS_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
        || self_declared.contains(name)
}

/// The functions the shim prototypes under `#ifndef <Name>`.
fn self_declared(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|line| line.strip_prefix("#ifndef "))
        .map(str::trim)
        .filter(|name| {
            name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && name.chars().any(|c| c.is_ascii_lowercase())
        })
        .map(str::to_owned)
        .collect()
}

/// Every `(name, function)` use of a 2.0+-only name in function bodies.
fn v36_plus_uses(source: &str) -> BTreeSet<(String, String)> {
    let declared = self_declared(source);
    let mut uses = BTreeSet::new();
    for (function, body) in functions(&code_only(source)) {
        for word in identifiers(&body) {
            if is_v36_plus(word, &declared) {
                uses.insert((word.to_owned(), function.clone()));
            }
        }
    }
    uses
}

#[test]
fn the_shared_shim_uses_2_0_names_only_in_reviewed_version_guarded_functions() {
    let source = shared_shim();
    let uses = v36_plus_uses(&source);
    let reviewed: BTreeSet<(String, String)> = REVIEWED
        .iter()
        .map(|(name, function, _)| ((*name).to_owned(), (*function).to_owned()))
        .collect();
    let unreviewed: Vec<_> = uses.difference(&reviewed).collect();
    assert!(
        unreviewed.is_empty(),
        "2.0+ names in the shared shim outside a reviewed, version-guarded function \
         (guard the call for Kickstart 1.3, then add it to REVIEWED, or move it to a \
         2.0+ suffix): {unreviewed:?}"
    );
    let stale: Vec<_> = reviewed.difference(&uses).collect();
    assert!(stale.is_empty(), "reviewed uses no longer in the shim: {stale:?}");
    let bodies = functions(&code_only(&source));
    for (name, function, guard) in REVIEWED {
        let (_, body) = bodies
            .iter()
            .find(|(found, _)| found == function)
            .unwrap_or_else(|| panic!("{function} is not defined in the shared shim"));
        assert!(
            body.contains(guard),
            "{function} uses {name} but its body lost the guard `{guard}`"
        );
    }
}

#[test]
fn the_scanner_finds_a_seeded_2_0_flag_outside_a_reviewed_function() {
    // A seeded violation: a V39 window flag in a new shim function, plus the
    // same name in a comment and a string that must not count.
    let source = format!(
        "{}\nvoid cl_seeded(struct NewWindow *nw)\n{{\n    /* WFLG_NEWLOOKMENUS */\n    \
         puts(\"WA_Left\");\n    nw->Flags |= WFLG_NEWLOOKMENUS;\n}}\n",
        shared_shim()
    );
    let uses = v36_plus_uses(&source);
    assert!(uses.contains(&("WFLG_NEWLOOKMENUS".to_owned(), "cl_seeded".to_owned())));
    assert!(!uses.contains(&("WA_Left".to_owned(), "cl_seeded".to_owned())));
}

#[test]
fn the_scanner_sees_every_function_body_of_the_shim() {
    // Every column-0 `}` closes a function body in the shim's style; a scanner
    // that skipped definitions would let a 2.0+ use pass unseen.
    let source = shared_shim();
    let closing = code_only(&source).lines().filter(|line| *line == "}").count();
    let bodies = functions(&code_only(&source));
    assert_eq!(bodies.len(), closing, "every function body is scanned");
    for name in ["cl_trap", "cl_device_do_io", "cl_open_screen_mode", "cl_window_next_event"] {
        assert!(bodies.iter().any(|(found, _)| found == name), "{name} is scanned");
    }
}

#[test]
fn the_scanner_finds_the_self_declared_prototypes() {
    let declared = self_declared(&shared_shim());
    for name in ["LockPubScreen", "GetRGB32"] {
        assert!(declared.contains(name), "{name} is prototyped under #ifndef in the shim");
    }
}
