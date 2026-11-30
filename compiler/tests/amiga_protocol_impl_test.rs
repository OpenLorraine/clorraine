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
