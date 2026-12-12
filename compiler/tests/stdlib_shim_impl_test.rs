//! Implementation test: each profile's runtime shim defines every `ffi`
//! symbol the standard-library modules it provides bind.
//!
//! The shims belong to the C backend and the standard library to the front
//! end, so the cross-check lives in the crate that joins them.

use std::collections::BTreeSet;

use clc::ast::{Item, Program};
use clc::diag::Diagnostics;
use clc::parse::Parser;
use clc::profile::Profile;
use clc::span::SourceMap;
use clc::stdlib::SOURCES;

/// Parses one embedded module, as the driver does.
fn parse_module(name: &str, source: &str) -> Program {
    let mut sources = SourceMap::new();
    let file = sources.add_file(format!("{name}.clo"), source.to_owned());
    let mut diagnostics = Diagnostics::new(false, None);
    Parser::new(&sources, file, &mut diagnostics).parse_program()
}

/// The `ffi` symbols a parsed module binds.
fn ffi_symbols(program: &Program) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &program.items {
        if let Item::Ffi(block) = item {
            for signature in &block.decls {
                names.insert(signature.name.clone());
            }
        }
    }
    names
}

#[test]
fn each_profile_shim_defines_every_ffi_symbol_its_modules_bind() {
    for profile in [
        Profile::Host,
        Profile::HostedAmiga,
        Profile::HostedAmiga13,
        Profile::Freestanding,
    ] {
        let shim = format!("{}{}", clc::shim::shim(profile), clc::shim::shim_suffix(profile));
        let mut checked = 0usize;
        for module in SOURCES {
            if !profile.supports_module(module.name) {
                continue;
            }
            let program = parse_module(module.name, module.source);
            for symbol in ffi_symbols(&program) {
                assert!(
                    shim.contains(&format!("{symbol}(")),
                    "the {} shim does not define '{symbol}', which '{}' binds",
                    profile.name(),
                    module.name
                );
                checked += 1;
            }
        }
        assert!(
            checked > 0,
            "the {} profile checked no ffi symbols",
            profile.name()
        );
    }
}
