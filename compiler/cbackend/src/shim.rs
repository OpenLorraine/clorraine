//! The C runtime shims each profile embeds in its translation unit.
//!
//! The shim sources live in `compiler/runtime/`; the emitter writes each one
//! with a `#line` that names that path.

use clc_front::backend::profile::Profile;

/// The C runtime shim source of the host profile.
const HOST_SHIM: &str = include_str!("../../runtime/shim_host.c");

/// The C runtime shim source of the hosted-amiga profile.
const HOSTED_AMIGA_SHIM: &str = include_str!("../../runtime/shim_hosted_amiga.c");

/// One piece of a runtime suffix: a file under `compiler/runtime/` with its
/// name, or a literal separator between files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuffixPiece {
    /// The runtime file's name, or `None` for a separator.
    pub file: Option<&'static str>,
    /// The piece's text, exactly as it is appended.
    pub text: &'static str,
}

/// The hosted-amiga 2.0+ and optional suffixes, appended after the generated
/// program, in order. Keeping them after the user code prevents the OS
/// headers' macros from rewriting user identifiers. The emitter maps each
/// named file to its own lines; the joined text is [`shim_suffix`].
const HOSTED_AMIGA_SUFFIX_PIECES: &[SuffixPiece] = &[
    SuffixPiece {
        file: Some("shim_hosted_amiga_20.c"),
        text: include_str!("../../runtime/shim_hosted_amiga_20.c"),
    },
    SuffixPiece {
        file: Some("shim_hosted_amiga_optional.c"),
        text: include_str!("../../runtime/shim_hosted_amiga_optional.c"),
    },
    SuffixPiece {
        file: Some("shim_hosted_amiga_optional_ui.c"),
        text: include_str!("../../runtime/shim_hosted_amiga_optional_ui.c"),
    },
    SuffixPiece {
        file: Some("shim_hosted_amiga_optional_services.c"),
        text: include_str!("../../runtime/shim_hosted_amiga_optional_services.c"),
    },
    SuffixPiece {
        file: Some("shim_hosted_amiga_optional_net.c"),
        text: include_str!("../../runtime/shim_hosted_amiga_optional_net.c"),
    },
    SuffixPiece {
        file: None,
        text: "\n/* Picasso96 RTG definitions, embedded before the RTG shim. */\n",
    },
    SuffixPiece {
        file: Some("picasso96.h"),
        text: include_str!("../../runtime/picasso96.h"),
    },
    SuffixPiece {
        file: None,
        text: "\n",
    },
    SuffixPiece {
        file: Some("shim_hosted_amiga_optional_rtg.c"),
        text: include_str!("../../runtime/shim_hosted_amiga_optional_rtg.c"),
    },
];

/// The C runtime shim source of the freestanding profile.
const FREESTANDING_SHIM: &str = include_str!("../../runtime/shim_freestanding.c");

/// The runtime shim embedded at the top of the emitted translation unit.
pub fn shim(profile: Profile) -> &'static str {
    match profile {
        Profile::Host => HOST_SHIM,
        Profile::HostedAmiga | Profile::HostedAmiga13 => HOSTED_AMIGA_SHIM,
        Profile::Freestanding => FREESTANDING_SHIM,
    }
}

/// The 2.0+ shim suffix appended after the generated program.
///
/// Only `hosted-amiga` provides the Workbench/icon/expansion surface; every
/// other profile returns an empty string, so the 1.3 translation unit never
/// sees the 2.0 headers or symbols.
pub fn shim_suffix(profile: Profile) -> &'static str {
    match profile {
        Profile::HostedAmiga => {
            static JOINED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            JOINED.get_or_init(|| HOSTED_AMIGA_SUFFIX_PIECES.iter().map(|piece| piece.text).collect())
        }
        Profile::Host | Profile::HostedAmiga13 | Profile::Freestanding => "",
    }
}

/// The pieces of [`shim_suffix`], in order.
///
/// Joining the pieces' texts gives exactly `shim_suffix(profile)`. The emitter
/// writes them one by one so each runtime file starts with its own
/// `#line`; every profile without a suffix has no pieces.
pub fn shim_suffix_pieces(profile: Profile) -> &'static [SuffixPiece] {
    match profile {
        Profile::HostedAmiga => HOSTED_AMIGA_SUFFIX_PIECES,
        Profile::Host | Profile::HostedAmiga13 | Profile::Freestanding => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_shim_names_the_three_runtime_helpers() {
        let shim = shim(Profile::Host);
        assert!(shim.contains("cl_zero"));
        assert!(shim.contains("cl_isnan"));
        assert!(shim.contains("cl_trap"));
        assert!(shim.contains("cl_panic"));
    }

    #[test]
    fn the_hosted_amiga_shim_names_the_runtime_and_vblank_surface() {
        let shim = shim(Profile::HostedAmiga);
        assert!(shim.contains("cl_zero"));
        assert!(shim.contains("cl_isnan"));
        assert!(shim.contains("cl_trap"));
        assert!(shim.contains("cl_panic"));
        assert!(shim.contains("cl_add_handler"));
        assert!(shim.contains("cl_remove_handler"));
        assert!(shim.contains("INTB_VERTB"));
        assert!(shim.contains("cl_create_msg_port"));
        assert!(shim.contains("cl_put_msg"));
        assert!(shim.contains("cl_signals"));
        assert!(shim.contains("cl_wait_signals"));
        assert!(shim.contains("cl_get_msg"));
        assert!(shim.contains("cl_reply_msg"));
        assert!(shim.contains("cl_free_message"));
        assert!(shim.contains("cl_release_message"));
    }

    #[test]
    fn the_freestanding_shim_names_the_entry_point_and_console_surface() {
        let shim = shim(Profile::Freestanding);
        assert!(shim.contains("void _start(void)"));
        assert!(shim.contains("memcpy"));
        assert!(shim.contains("cl_trap"));
        assert!(shim.contains("cl_write"));
        assert!(shim.contains("cl_write_line"));
        assert!(shim.contains("Open"));
        assert!(shim.contains("Close"));
        assert!(shim.contains("Read"));
        assert!(shim.contains("Write"));
    }

    #[test]
    fn the_freestanding_shim_avoids_libc_symbols_that_break_the_m68k_link() {
        // The m68k link reads libg.a for the soft-float helpers; that archive's
        // exit and allocator objects reach the AmigaOS global `SysBase`. The
        // runtime must reference none of them, so only the float objects are
        // pulled in.
        let shim = shim(Profile::Freestanding);
        assert!(!shim.contains("malloc("));
        assert!(!shim.contains("abort("));
        assert!(shim.contains("LorraineOS will provide"));
    }

    #[test]
    fn the_a500_profile_uses_the_shared_hosted_amiga_shim() {
        assert_eq!(shim(Profile::HostedAmiga13), shim(Profile::HostedAmiga));
        assert!(!shim_suffix(Profile::HostedAmiga).is_empty());
        assert!(shim_suffix(Profile::HostedAmiga).contains("cl_add_app_icon"));
        assert!(shim_suffix(Profile::HostedAmiga).contains("cl_rtg_boards"));
        assert!(shim_suffix(Profile::HostedAmiga13).is_empty());
        assert!(shim_suffix(Profile::Host).is_empty());
        assert!(shim_suffix(Profile::Freestanding).is_empty());
    }

    #[test]
    fn the_suffix_pieces_join_to_the_suffix_in_file_order() {
        let pieces = shim_suffix_pieces(Profile::HostedAmiga);
        let joined: String = pieces.iter().map(|piece| piece.text).collect();
        assert_eq!(joined, shim_suffix(Profile::HostedAmiga));
        let files: Vec<&str> = pieces.iter().filter_map(|piece| piece.file).collect();
        assert_eq!(
            files,
            [
                "shim_hosted_amiga_20.c",
                "shim_hosted_amiga_optional.c",
                "shim_hosted_amiga_optional_ui.c",
                "shim_hosted_amiga_optional_services.c",
                "shim_hosted_amiga_optional_net.c",
                "picasso96.h",
                "shim_hosted_amiga_optional_rtg.c",
            ]
        );
        for profile in [Profile::Host, Profile::HostedAmiga13, Profile::Freestanding] {
            assert!(shim_suffix_pieces(profile).is_empty());
        }
    }
}
