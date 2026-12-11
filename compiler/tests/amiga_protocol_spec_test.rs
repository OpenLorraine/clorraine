//! Specification tests for the hosted-amiga protocol probes.
//!
//! The probes under `examples/robustness/protocol/` exercise AmigaOS protocols
//! the runtime must follow: interrupt servers that let later servers run,
//! resources that are opened but never removed, padded nonvolatile stores, and
//! the other cases the FS-UAE gates check on real Kickstart. `vamos` has no
//! interrupts, graphics, or devices, so the behaviour itself is asserted by the
//! gates. This suite proves that every probe compiles with zero diagnostics on
//! its profile and builds with the m68k cross compiler at both the debug line
//! of the compile matrix, with warnings as errors, and the release line.
//!
//! The cases need the m68k cross toolchain; they skip themselves with a note
//! when it is absent, like the other hosted-amiga suites.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Every probe in the protocol directory with the profiles it is built for.
/// `hosted-amiga` links the Kickstart 2.0 runtime and `hosted-amiga-13` the
/// Kickstart 1.3 one.
const PROBES: &[(&str, &[Profile])] = &[
    ("irq-probe.clo", &[Profile::Amiga, Profile::Amiga13]),
    ("card-twice.clo", &[Profile::Amiga]),
    ("nv-pad.clo", &[Profile::Amiga]),
    ("blit-race.clo", &[Profile::Amiga13]),
    ("sprite-close.clo", &[Profile::Amiga13]),
    ("menu-limits.clo", &[Profile::Amiga13]),
    ("cd-twice.clo", &[Profile::Amiga13]),
    ("cd-fault.clo", &[Profile::Amiga13]),
    ("cd-break.clo", &[Profile::Amiga13]),
    ("dma-control.clo", &[Profile::Amiga13]),
    ("chip-io.clo", &[Profile::Amiga13]),
    ("clip-reject.clo", &[Profile::Amiga]),
    ("clip-text.clo", &[Profile::Amiga]),
    ("dt-order.clo", &[Profile::Amiga]),
    ("wb-resize.clo", &[Profile::Amiga]),
];

/// A hosted Amiga profile and the libnix runtime its programs link.
#[derive(Clone, Copy, Debug)]
enum Profile {
    Amiga,
    Amiga13,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Profile::Amiga => "hosted-amiga",
            Profile::Amiga13 => "hosted-amiga-13",
        }
    }

    fn crt(self) -> &'static str {
        match self {
            Profile::Amiga => "nix20",
            Profile::Amiga13 => "nix13",
        }
    }
}

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clorraine-protocol-{}-{tag}-{sequence}",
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

fn probe_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/robustness/protocol")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\r', "")
}

/// True when the m68k compiler is on PATH.
fn toolchain_present() -> bool {
    if Command::new("m68k-amigaos-gcc").arg("--version").output().is_ok() {
        return true;
    }
    eprintln!("skip: the hosted-amiga toolchain is absent");
    false
}

/// Emits `source` for `profile` with zero diagnostics, then cross-builds the C
/// with `flags`. Panics with the compiler output on any failure.
fn build(scratch: &ScratchDir, tag: &str, profile: Profile, source: &Path, flags: &[&str]) {
    let c_path = scratch.path().join(format!("{tag}.c"));
    let emit = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", profile.name(), "-o"])
        .arg(&c_path)
        .arg(source)
        .output()
        .expect("run clc");
    assert!(
        emit.status.success(),
        "{tag}: clc failed; stderr:\n{}",
        text(&emit.stderr)
    );
    assert!(
        emit.stderr.is_empty(),
        "{tag}: the probe must compile with zero diagnostics; stderr:\n{}",
        text(&emit.stderr)
    );
    let gcc = Command::new("m68k-amigaos-gcc")
        .args(["-std=c99", &format!("-mcrt={}", profile.crt()), "-m68000", "-fwrapv"])
        .args(flags)
        .arg("-o")
        .arg(scratch.path().join(tag))
        .arg(&c_path)
        .args(["-lamiga", "-lm"])
        .output()
        .expect("run m68k-amigaos-gcc");
    assert!(
        gcc.status.success(),
        "{tag}: m68k-amigaos-gcc failed; stderr:\n{}",
        text(&gcc.stderr)
    );
}

// Every probe the gates run builds cleanly on each of its profiles: zero
// diagnostics from the compiler, and a successful m68k build both at the
// debug line with warnings as errors and at the release line.
#[test]
fn every_protocol_probe_builds_cleanly_on_its_profiles() {
    if !toolchain_present() {
        return;
    }
    for &(name, profiles) in PROBES {
        let source = probe_dir().join(name);
        for &profile in profiles {
            let tag = format!("{}-{}", name.trim_end_matches(".clo"), profile.name());
            let scratch = ScratchDir::new(&tag);
            build(
                &scratch,
                &format!("{tag}-debug"),
                profile,
                &source,
                &["-O0", "-g", "-Wall", "-Wextra", "-Werror"],
            );
            build(
                &scratch,
                &format!("{tag}-release"),
                profile,
                &source,
                &["-O2", "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections", "-s"],
            );
        }
    }
}

// The probe list names every program in the protocol directory, so a probe
// added for a gate is also proven to build.
#[test]
fn the_probe_list_names_every_protocol_probe() {
    let mut on_disk: Vec<String> = std::fs::read_dir(probe_dir())
        .expect("read the protocol probe directory")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".clo"))
        .collect();
    on_disk.sort();
    let mut listed: Vec<String> = PROBES.iter().map(|(name, _)| name.to_string()).collect();
    listed.sort();
    assert_eq!(listed, on_disk, "every protocol probe must be listed with its profiles");
}
