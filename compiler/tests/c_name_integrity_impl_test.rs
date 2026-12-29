//! Implementation tests for the C spelling of source names.
//!
//! The emitter renames a source name that would break or change the emitted
//! C: a C keyword, a reserved identifier, or a name the translation unit's
//! headers and runtime define or declare. The last class is data, the sorted
//! list in `compiler/cbackend/src/codegen/c_names.txt`, because emission must not depend
//! on the machine that builds it.
//!
//! The completeness cases re-derive that list. Each compile-matrix leg emits a
//! fixed sample program, preprocesses the whole unit with the leg's own
//! compiler and flags, and collects every ordinary identifier the unit
//! defines or declares at file scope: macros from `-dM`, functions from
//! `-aux-info`, and typedefs, objects, functions, and enumerators from a scan
//! of the preprocessed text. A name the list lacks fails the case, which
//! prints each missing name on its own `missing:` line so the list can be
//! extended from the log. A leg whose compiler is absent skips itself.
//!
//! The rc24 product toolchain needs a newer C library than the SDK image, so
//! its case runs only when `CLORRAINE_RC24_ROOT` names a toolchain root; the
//! case builds its sample through the compiler library, so a binary built in
//! the image can run it on the host.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The committed list of header and runtime names, one per line, sorted.
const C_NAMES: &str = include_str!("../cbackend/src/codegen/c_names.txt");

/// The committed list of header macros of both kinds: one name per line,
/// sorted, each followed by a tab and the profiles whose units define it.
const C_MACROS: &str = include_str!("../cbackend/src/codegen/c_macros.txt");

/// The fixed program every leg emits.
///
/// It imports nothing, so the unit holds exactly the runtime prefix, the
/// emitter's fixed typedefs and helpers, and, on hosted-amiga, the runtime
/// suffix; nothing in it depends on the standard library's contents.
const SAMPLE: &str = "module Sample;\n\nfunc main(): i32 {\n    return 0;\n}\n";

/// Spellings that are the sample program's own symbols, not header names.
///
/// The emitter mangles the program's functions, objects, and initializers
/// with these prefixes; a source name can never take one of them by accident
/// of a header, so they stay out of the list.
const PROGRAM_PREFIXES: [&str; 3] = ["cl_Sample_", "cl_init_", "cl_std_"];

/// The C99 keywords, plus `bool`, which every leg's `<stdbool.h>` defines.
///
/// A keyword is escaped on its own, so a leg that reports one (a `bool`
/// macro) does not need a list entry for it.
const C_KEYWORDS: [&str; 38] = [
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else",
    "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long", "register",
    "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef",
    "union", "unsigned", "void", "volatile", "while", "_Bool", "_Complex", "_Imaginary", "bool",
];

/// The vbcc target headers inside the SDK image.
const VBCC_INCLUDE: &str = "/opt/amiga/m68k-amigaos/vbcc/include";

/// The NDK headers inside the SDK image.
const NDK_INCLUDE: &str = "/opt/amiga/m68k-amigaos/ndk-include";

/// Temporary directory that removes itself when the test finishes.
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// Creates a unique directory for one test process and tag.
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "clc-c-names-impl-{}-{tag}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|err| panic!("cannot create {}: {err}", path.display()));
        Self { path }
    }

    /// Path of the scratch directory.
    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// True when the C compiler `tool` starts and answers `--version`.
///
/// Only compilers are probed this way: `vamos` rejects `--version`, so it is
/// found on `PATH` with [`on_path`] instead.
fn tool_available(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

/// True when `tool` names a file in one of the `PATH` directories.
fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()))
}

/// How one compile-matrix leg reads the emitted unit.
struct Leg {
    /// Short name printed beside each missing name.
    name: &'static str,
    /// The `clc` profile the sample is emitted for.
    profile: &'static str,
    /// The C compiler executable.
    compiler: String,
    /// The leg's fixed flags: the compile matrix's base line, or for vbcc the
    /// preprocessor options that reproduce its known predefines and include
    /// order.
    flags: Vec<String>,
    /// True when the compiler can also report function prototypes with
    /// `-aux-info`; the vbcc leg only borrows GCC's preprocessor.
    aux_info: bool,
    /// A header directory whose every `#define` name also counts, for a
    /// compiler whose own predefines cannot be listed.
    define_dir: Option<&'static str>,
    /// The optimization flags the unit is read with, one extraction each.
    ///
    /// The debug, release, and size lines define different macros
    /// (`__OPTIMIZE__`, `__NO_INLINE__`), and headers select different code
    /// on them, so a GCC leg is read at every level the compile matrix uses.
    levels: &'static [&'static str],
}

/// The optimization levels of the compile matrix's debug, release, and size
/// lines.
const GCC_LEVELS: &[&str] = &["-O0", "-O2", "-Os"];

/// The optimizing levels of [`GCC_LEVELS`]; glibc ignores `_FORTIFY_SOURCE`
/// without optimization.
const FORTIFY_LEVELS: &[&str] = &["-O2", "-Os"];

/// Turns a slice of flag literals into owned arguments.
fn owned(flags: &[&str]) -> Vec<String> {
    flags.iter().map(|flag| (*flag).to_owned()).collect()
}

/// The legs the SDK image provides, in the order they are reported.
fn sdk_legs() -> Vec<Leg> {
    let m68k = "m68k-amigaos-gcc".to_owned();
    vec![
        Leg {
            name: "host",
            profile: "host",
            compiler: "cc".to_owned(),
            flags: owned(&["-std=c99"]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
        // Ubuntu's GCC predefines `_FORTIFY_SOURCE` from `-O1`, and glibc then
        // declares its fortified functions (`realpath`, `ptsname_r`) at file
        // scope. The image's Debian GCC does not, so this leg turns it on.
        Leg {
            name: "host-fortify",
            profile: "host",
            compiler: "cc".to_owned(),
            flags: owned(&["-std=c99", "-U_FORTIFY_SOURCE", "-D_FORTIFY_SOURCE=3"]),
            aux_info: true,
            define_dir: None,
            levels: FORTIFY_LEVELS,
        },
        Leg {
            name: "host-windows",
            profile: "host",
            compiler: "x86_64-w64-mingw32-gcc".to_owned(),
            flags: owned(&["-std=c99"]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
        Leg {
            name: "hosted-amiga",
            profile: "hosted-amiga",
            compiler: m68k.clone(),
            flags: owned(&["-std=c99", "-mcrt=nix20", "-m68000", "-fwrapv"]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
        Leg {
            name: "hosted-amiga-13",
            profile: "hosted-amiga-13",
            compiler: m68k.clone(),
            flags: owned(&["-std=c99", "-mcrt=nix13", "-m68000", "-fwrapv"]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
        Leg {
            name: "freestanding",
            profile: "freestanding",
            compiler: m68k.clone(),
            flags: owned(&[
                "-std=c99",
                "-ffreestanding",
                "-fno-builtin",
                "-nostdlib",
                "-m68000",
                "-fwrapv",
            ]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
        Leg {
            name: "freestanding-host",
            profile: "freestanding",
            compiler: "cc".to_owned(),
            flags: owned(&["-std=c99", "-ffreestanding", "-fno-builtin", "-nostdlib"]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
        // vbcc has no `-dM`, so GCC's preprocessor reads the unit the way the
        // compile matrix's `vc +aos68k` line does: the `aos68k` configuration
        // searches the command line's NDK directory and then vbcc's own target
        // headers, and `vbccm68k -cpu=68000` predefines these macros. Its other
        // predefines are reserved-shaped and escaped by their shape.
        Leg {
            name: "vbcc",
            profile: "hosted-amiga",
            compiler: m68k,
            flags: vec![
                "-std=c99".to_owned(),
                "-nostdinc".to_owned(),
                "-undef".to_owned(),
                "-D__VBCC__".to_owned(),
                "-D__M68K__".to_owned(),
                "-D__M68000=1".to_owned(),
                "-D__INTSIZE=32".to_owned(),
                format!("-I{NDK_INCLUDE}"),
                format!("-I{VBCC_INCLUDE}"),
            ],
            aux_info: false,
            define_dir: Some(VBCC_INCLUDE),
            levels: &[],
        },
    ]
}

/// The two hosted legs of the rc24 toolchain rooted at `root`.
fn rc24_legs(root: &Path) -> Vec<Leg> {
    let compiler = root.join("bin/m68k-amigaos-gcc").display().to_string();
    vec![
        Leg {
            name: "rc24 hosted-amiga",
            profile: "hosted-amiga",
            compiler: compiler.clone(),
            flags: owned(&["-std=c99", "-mcrt=nix20", "-m68000", "-fwrapv"]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
        Leg {
            name: "rc24 hosted-amiga-13",
            profile: "hosted-amiga-13",
            compiler,
            flags: owned(&["-std=c99", "-mcrt=nix13", "-m68000", "-fwrapv"]),
            aux_info: true,
            define_dir: None,
            levels: GCC_LEVELS,
        },
    ]
}

/// Emits the sample for `profile` through the compiler library.
///
/// The library call needs no compiler binary or repository path, so the same
/// test binary works inside the SDK image and on a host.
fn emit_sample(scratch: &ScratchDir, profile: &str) -> PathBuf {
    let source = scratch.path().join("sample.clo");
    std::fs::write(&source, SAMPLE).expect("write the sample program");
    let c_path = scratch.path().join(format!("sample-{profile}.c"));
    let status = clc::driver::run(vec![
        "--profile".to_owned(),
        profile.to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
        source.display().to_string(),
    ]);
    assert_eq!(status, 0, "the sample must compile for {profile}");
    c_path
}

/// Runs a leg's compiler with extra arguments and returns its stdout.
fn run_compiler(leg: &Leg, extra: &[&str], c_path: &Path) -> String {
    let output = Command::new(&leg.compiler)
        .args(&leg.flags)
        .args(extra)
        .arg(c_path)
        .output()
        .unwrap_or_else(|err| panic!("{}: cannot run {}: {err}", leg.name, leg.compiler));
    assert!(
        output.status.success(),
        "{}: {} {:?} failed; stderr:\n{}",
        leg.name,
        leg.compiler,
        extra,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The identifier a `#define` line defines, if the line is one.
///
/// Leading blanks and blanks after `#` are allowed, as in a header; the name
/// ends at the first byte that cannot continue an identifier, so a
/// function-like macro yields its name without the parameter list.
fn defined_name(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("define")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim_start();
    let end = rest
        .find(|ch: char| !(ch == '_' || ch.is_ascii_alphanumeric()))
        .unwrap_or(rest.len());
    let name = &rest[..end];
    (!name.is_empty() && !name.starts_with(|ch: char| ch.is_ascii_digit())).then_some(name)
}

/// Every `#define` name in every file below `dir`.
fn define_names_under(dir: &Path, names: &mut BTreeSet<String>) {
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            define_names_under(&path, names);
        } else if let Ok(bytes) = std::fs::read(&path) {
            for line in String::from_utf8_lossy(&bytes).lines() {
                if let Some(name) = defined_name(line) {
                    names.insert(name.to_owned());
                }
            }
        }
    }
}

/// One token of preprocessed C, as far as the declaration scan needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    /// An identifier or keyword.
    Ident(String),
    /// One punctuation byte.
    Punct(char),
    /// A number, string, or character literal; its text never matters.
    Literal,
}

/// Splits preprocessed C into tokens.
///
/// Line markers and pragmas (lines whose first non-blank byte is `#`) are
/// dropped. String and character literals become one opaque token each, so a
/// brace or semicolon inside one never moves the scan.
fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let bytes = line.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte.is_ascii_whitespace() {
                index += 1;
            } else if byte == b'_' || byte == b'$' || byte.is_ascii_alphabetic() {
                let start = index;
                while index < bytes.len()
                    && (bytes[index] == b'_' || bytes[index] == b'$' || bytes[index].is_ascii_alphanumeric())
                {
                    index += 1;
                }
                tokens.push(Token::Ident(line[start..index].to_owned()));
            } else if byte.is_ascii_digit()
                || (byte == b'.' && bytes.get(index + 1).is_some_and(u8::is_ascii_digit))
            {
                index += 1;
                while index < bytes.len() {
                    let next = bytes[index];
                    let exponent_sign = (next == b'+' || next == b'-')
                        && matches!(bytes[index - 1], b'e' | b'E' | b'p' | b'P');
                    if next == b'_' || next == b'.' || next.is_ascii_alphanumeric() || exponent_sign {
                        index += 1;
                    } else {
                        break;
                    }
                }
                tokens.push(Token::Literal);
            } else if byte == b'"' || byte == b'\'' {
                index += 1;
                while index < bytes.len() && bytes[index] != byte {
                    if bytes[index] == b'\\' {
                        index += 1;
                    }
                    index += 1;
                }
                index += 1;
                tokens.push(Token::Literal);
            } else {
                tokens.push(Token::Punct(byte as char));
                index += 1;
            }
        }
    }
    tokens
}

/// Identifiers that introduce a parenthesized group the scan must skip whole:
/// attributes, inline assembly, and compile-time operators whose operands
/// name types or values but declare nothing.
const SKIP_GROUP: [&str; 9] = [
    "__attribute__",
    "__attribute",
    "__asm__",
    "__asm",
    "asm",
    "__declspec",
    "__typeof__",
    "__typeof",
    "_Static_assert",
];

/// Identifiers that qualify a declaration without being part of its name.
const QUALIFIERS: [&str; 6] = ["__extension__", "__inline__", "__inline", "__volatile__", "__restrict", "__restrict__"];

/// The index just past the group that opens at `open`, a `(`, `[`, or `{`.
fn skip_group(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    let mut index = open;
    while index < tokens.len() {
        match tokens[index] {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    tokens.len()
}

/// The index just past an attribute or assembly group that starts at `index`,
/// or `index` when no such group starts there.
fn skip_extension(tokens: &[Token], mut index: usize) -> usize {
    let Some(Token::Ident(name)) = tokens.get(index) else {
        return index;
    };
    if !SKIP_GROUP.contains(&name.as_str()) {
        return index;
    }
    index += 1;
    // `__asm volatile ( ... )` and `asm goto ( ... )` carry a qualifier
    // before the group.
    while let Some(Token::Ident(word)) = tokens.get(index) {
        if matches!(word.as_str(), "volatile" | "__volatile__" | "goto" | "inline") {
            index += 1;
        } else {
            break;
        }
    }
    if tokens.get(index) == Some(&Token::Punct('(')) {
        skip_group(tokens, index)
    } else {
        index
    }
}

/// Collects every ordinary identifier preprocessed C declares at file scope.
///
/// The scan walks declarations at brace depth zero. A declarator's name is the
/// identifier written just before `;`, `,`, `=`, `[`, `:`, or a parameter
/// list's `(`, at parenthesis depth zero or inside a `(*name)` declarator
/// group; names inside a parameter list are never taken. A tag after
/// `struct`, `union`, or `enum` lives in its own C namespace and is skipped.
/// Aggregate bodies are entered only to collect the enumerators of any enum
/// they hold; function bodies and initializers are skipped whole. The scan
/// may take a name the C compiler would not, which costs only an escape; it
/// must not miss one, which the `-aux-info` recall case checks.
fn scan_declarations(tokens: &[Token], names: &mut BTreeSet<String>) {
    let mut index = 0;
    scan_scope(tokens, &mut index, tokens.len(), names);
}

/// What kind of parenthesis group a declaration has open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    /// A `(*name)` group that holds the declarator name.
    Declarator,
    /// A parameter list or any other group whose names are not declared.
    Other,
}

/// Scans declarations from `*index` up to `end`, the index of the closing
/// brace of an aggregate body or the end of the unit.
///
/// Inside an aggregate body the member names are not collected; only nested
/// enum bodies contribute their enumerators.
fn scan_scope(tokens: &[Token], index: &mut usize, end: usize, names: &mut BTreeSet<String>) {
    let file_scope = end == tokens.len();
    let mut groups: Vec<Group> = Vec::new();
    // The identifier most recently seen at a position that can hold a
    // declarator name, cleared by anything that cannot follow one.
    let mut candidate: Option<String> = None;
    // The previous significant token, to tell a function body from an
    // aggregate body.
    let mut previous: Option<Token> = None;
    // The keyword of a `struct`, `union`, or `enum` whose body may follow.
    let mut aggregate: Option<String> = None;
    let take = |name: Option<String>, names: &mut BTreeSet<String>| {
        if file_scope {
            if let Some(name) = name {
                names.insert(name);
            }
        }
    };
    while *index < end {
        let skipped = skip_extension(tokens, *index);
        if skipped != *index {
            *index = skipped;
            continue;
        }
        let token = tokens[*index].clone();
        let in_name_position = groups.iter().all(|group| *group == Group::Declarator);
        match &token {
            Token::Ident(word) if QUALIFIERS.contains(&word.as_str()) => {
                *index += 1;
                continue;
            }
            Token::Ident(word) if matches!(word.as_str(), "struct" | "union" | "enum") => {
                aggregate = Some(word.clone());
                candidate = None;
                *index += 1;
                // The tag, when present, names the aggregate in the tag
                // namespace, not an ordinary identifier.
                if let Some(Token::Ident(_)) = tokens.get(*index) {
                    *index += 1;
                }
                previous = Some(token);
                continue;
            }
            Token::Ident(word) => {
                candidate = in_name_position.then(|| word.clone());
            }
            Token::Punct('(') => {
                let starred = tokens.get(*index + 1) == Some(&Token::Punct('*'));
                if in_name_position && !starred {
                    // A parameter list: the identifier before it names a
                    // function (or a function type).
                    take(candidate.take(), names);
                }
                groups.push(if in_name_position && starred {
                    Group::Declarator
                } else {
                    Group::Other
                });
                candidate = None;
            }
            Token::Punct(')') => {
                if groups.last() == Some(&Group::Declarator) {
                    take(candidate.take(), names);
                }
                groups.pop();
                candidate = None;
            }
            Token::Punct('[') => {
                if in_name_position {
                    take(candidate.take(), names);
                }
                *index = skip_group(tokens, *index);
                previous = Some(Token::Punct(']'));
                continue;
            }
            Token::Punct('{') => {
                if let Some(kind) = aggregate.take() {
                    let close = skip_group(tokens, *index) - 1;
                    if kind == "enum" {
                        collect_enumerators(tokens, *index + 1, close, names);
                    } else {
                        let mut inner = *index + 1;
                        scan_scope(tokens, &mut inner, close, names);
                    }
                    *index = close + 1;
                    previous = Some(Token::Punct('}'));
                    candidate = None;
                    continue;
                }
                // A function body or a braced initializer declares nothing at
                // file scope; a function body also ends its declaration.
                let body = previous == Some(Token::Punct(')'));
                *index = skip_group(tokens, *index);
                if body && groups.is_empty() {
                    previous = None;
                    candidate = None;
                    aggregate = None;
                } else {
                    previous = Some(Token::Punct('}'));
                }
                continue;
            }
            Token::Punct(';' | ',' | ':') => {
                if in_name_position {
                    take(candidate.take(), names);
                }
                candidate = None;
                if token == Token::Punct(';') {
                    aggregate = None;
                }
            }
            Token::Punct('=') => {
                if in_name_position {
                    take(candidate.take(), names);
                }
                // Skip the initializer to the `,` or `;` that ends it.
                *index += 1;
                while *index < end {
                    match tokens[*index] {
                        Token::Punct('(' | '[' | '{') => *index = skip_group(tokens, *index),
                        Token::Punct(',' | ';') => break,
                        _ => *index += 1,
                    }
                }
                candidate = None;
                previous = Some(Token::Punct('='));
                continue;
            }
            _ => {
                candidate = None;
            }
        }
        previous = Some(token);
        *index += 1;
    }
}

/// Collects the enumerators of one enum body between `start` and `end`.
///
/// An enumerator is the first identifier of each comma-separated entry; its
/// value expression is skipped, so names it mentions are not taken.
fn collect_enumerators(tokens: &[Token], start: usize, end: usize, names: &mut BTreeSet<String>) {
    let mut index = start;
    let mut expecting = true;
    while index < end {
        let skipped = skip_extension(tokens, index);
        if skipped != index {
            index = skipped;
            continue;
        }
        match &tokens[index] {
            Token::Ident(name) if expecting => {
                names.insert(name.clone());
                expecting = false;
                index += 1;
            }
            Token::Punct('(' | '[' | '{') => index = skip_group(tokens, index),
            Token::Punct(',') => {
                expecting = true;
                index += 1;
            }
            _ => index += 1,
        }
    }
}

/// The function names an `-aux-info` report declares or defines.
///
/// Each line is one prototype after a `/* file:line:flags */` comment. The
/// name is the identifier just before the first `(` that opens a parameter
/// list rather than a `(*` declarator group.
fn aux_info_functions(report: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in report.lines() {
        let declaration = match line.find("*/") {
            Some(end) => &line[end + 2..],
            None => line,
        };
        let tokens = tokenize(declaration);
        for (index, token) in tokens.iter().enumerate() {
            if *token != Token::Punct('(') || tokens.get(index + 1) == Some(&Token::Punct('*')) {
                continue;
            }
            if let Some(Token::Ident(name)) = index.checked_sub(1).map(|before| &tokens[before]) {
                if !SKIP_GROUP.contains(&name.as_str()) {
                    names.insert(name.clone());
                    break;
                }
            }
        }
    }
    names
}

/// The names one leg's view of the unit defines or declares, split by source
/// so the recall case can compare the scan with `-aux-info`.
struct Extraction {
    /// Macro names from `-dM` and any header directory.
    macros: BTreeSet<String>,
    /// Function names from `-aux-info`; empty for a leg without it.
    functions: BTreeSet<String>,
    /// Names the declaration scan found in the preprocessed unit.
    scanned: BTreeSet<String>,
}

impl Extraction {
    /// Every name of the three sources together.
    fn all(&self) -> BTreeSet<String> {
        let mut all = self.macros.clone();
        all.extend(self.functions.iter().cloned());
        all.extend(self.scanned.iter().cloned());
        all
    }
}

/// Emits the sample for a leg and extracts every name its unit holds at every
/// optimization level the leg is read with.
fn extract(leg: &Leg) -> Extraction {
    let scratch = ScratchDir::new(&leg.name.replace(' ', "-"));
    let c_path = emit_sample(&scratch, leg.profile);
    let mut all = Extraction {
        macros: BTreeSet::new(),
        functions: BTreeSet::new(),
        scanned: BTreeSet::new(),
    };
    let levels: Vec<Option<&str>> = if leg.levels.is_empty() {
        vec![None]
    } else {
        leg.levels.iter().copied().map(Some).collect()
    };
    for level in levels {
        let one = extract_at(leg, &scratch, &c_path, level);
        all.macros.extend(one.macros);
        all.functions.extend(one.functions);
        all.scanned.extend(one.scanned);
    }
    all
}

/// Extracts every name the emitted unit at `c_path` holds for one leg, read
/// with one optimization flag, or with the leg's flags alone for `None`.
fn extract_at(leg: &Leg, scratch: &ScratchDir, c_path: &Path, level: Option<&str>) -> Extraction {
    let with = |extra: &[&str]| -> Vec<String> {
        level
            .into_iter()
            .chain(extra.iter().copied())
            .map(str::to_owned)
            .collect()
    };
    let run = |extra: &[&str]| {
        let args = with(extra);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        run_compiler(leg, &args, c_path)
    };
    let mut macros = BTreeSet::new();
    for line in run(&["-E", "-dM"]).lines() {
        if let Some(name) = defined_name(line) {
            macros.insert(name.to_owned());
        }
    }
    if let Some(dir) = leg.define_dir {
        define_names_under(Path::new(dir), &mut macros);
    }
    let mut functions = BTreeSet::new();
    if leg.aux_info {
        let report = scratch.path().join("aux-info.txt");
        let report_arg = report.display().to_string();
        run(&["-fsyntax-only", "-aux-info", &report_arg]);
        let text = std::fs::read_to_string(&report)
            .unwrap_or_else(|err| panic!("{}: cannot read the -aux-info report: {err}", leg.name));
        functions = aux_info_functions(&text);
    }
    let mut scanned = BTreeSet::new();
    scan_declarations(&tokenize(&run(&["-E"])), &mut scanned);
    Extraction {
        macros,
        functions,
        scanned,
    }
}

/// True for a name C reserves for the implementation: `__` followed by
/// anything, or `_` followed by an upper-case letter. The emitter escapes
/// those by their shape, so the list never needs them.
fn is_reserved_shape(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with("__") || (bytes.first() == Some(&b'_') && bytes.get(1).is_some_and(u8::is_ascii_uppercase))
}

/// True when the list, a keyword, or the reserved shape already covers a name,
/// or the name is one of the sample program's own symbols.
fn covered(name: &str, list: &BTreeSet<&str>) -> bool {
    list.contains(name)
        || C_KEYWORDS.contains(&name)
        || is_reserved_shape(name)
        || PROGRAM_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// The committed list as a set.
fn committed_list() -> BTreeSet<&'static str> {
    C_NAMES.lines().filter(|line| !line.is_empty()).collect()
}

/// Asserts every name each leg extracts is covered, naming each missing one.
///
/// The failure prints one `missing: <name> (<legs>)` line per name, so the
/// list can be extended by taking the second field of every such line.
fn assert_legs_covered(legs: &[Leg]) {
    let list = committed_list();
    let mut missing: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for leg in legs {
        for name in extract(leg).all() {
            if !covered(&name, &list) {
                missing.entry(name).or_default().push(leg.name);
            }
        }
    }
    if missing.is_empty() {
        return;
    }
    let lines: Vec<String> = missing
        .iter()
        .map(|(name, legs)| format!("missing: {name} ({})", legs.join(", ")))
        .collect();
    panic!(
        "{} header or runtime names are not in compiler/cbackend/src/codegen/c_names.txt:\n{}",
        missing.len(),
        lines.join("\n")
    );
}

/// Every name the SDK image's legs define or declare is in the committed list.
#[test]
fn should_list_every_header_name_when_any_sdk_leg_preprocesses_the_unit() {
    let mut present = Vec::new();
    for leg in sdk_legs() {
        if tool_available(&leg.compiler) && leg.define_dir.is_none_or(|dir| Path::new(dir).is_dir()) {
            present.push(leg);
        } else {
            eprintln!("skip: {} ({} is absent)", leg.name, leg.compiler);
        }
    }
    assert_legs_covered(&present);
}

/// The declaration scan finds every function GCC's own `-aux-info` report
/// lists for the hosted-amiga unit, the largest and most macro-heavy one, at
/// each optimization level; the scan is the only source of typedefs, objects,
/// and enumerators, so its recall on functions measures how much it can be
/// trusted for those.
#[test]
fn should_find_every_aux_info_function_when_the_scan_reads_the_hosted_amiga_unit() {
    let Some(leg) = sdk_legs().into_iter().find(|leg| leg.name == "hosted-amiga") else {
        panic!("the hosted-amiga leg is missing from the leg table");
    };
    if !tool_available(&leg.compiler) {
        eprintln!("skip: {} is absent", leg.compiler);
        return;
    }
    let scratch = ScratchDir::new("recall");
    let c_path = emit_sample(&scratch, leg.profile);
    for level in leg.levels {
        let extraction = extract_at(&leg, &scratch, &c_path, Some(level));
        assert!(
            extraction.functions.len() > 1000,
            "{level}: the -aux-info report lists only {} functions; the report or its parser is broken",
            extraction.functions.len()
        );
        // A reserved-shaped name is escaped by its shape and never listed, and
        // the release line's inline libnix helpers declare one at block scope
        // (`__bcopz`), which declares nothing at file scope; only the names the
        // list can need are compared.
        let missed: Vec<&String> = extraction
            .functions
            .iter()
            .filter(|name| !is_reserved_shape(name) && !extraction.scanned.contains(*name))
            .collect();
        assert!(
            missed.is_empty(),
            "{level}: the declaration scan misses {} functions -aux-info reports: {missed:?}",
            missed.len()
        );
    }
}

// ---------------------------------------------------------------------------
// The list's own shape
// ---------------------------------------------------------------------------

/// The list is one ASCII identifier per line, in byte order, with no
/// duplicate, keyword, or reserved-shaped entry: the emitter probes it by
/// binary search, and the other two classes are escaped without it.
#[test]
fn should_hold_sorted_unique_plain_identifiers_when_the_list_is_read() {
    let lines: Vec<&str> = C_NAMES.lines().collect();
    assert!(lines.len() > 5000, "the list holds only {} names", lines.len());
    for pair in lines.windows(2) {
        assert!(
            pair[0].as_bytes() < pair[1].as_bytes(),
            "the list is not strictly byte-sorted at {:?} then {:?}",
            pair[0],
            pair[1]
        );
    }
    for name in &lines {
        let identifier = !name.is_empty()
            && !name.starts_with(|ch: char| ch.is_ascii_digit())
            && name.bytes().all(|byte| byte == b'_' || byte.is_ascii_alphanumeric());
        assert!(identifier, "the list entry {name:?} is not a C identifier");
        assert!(!C_KEYWORDS.contains(name), "the list repeats the keyword {name:?}");
        assert!(!is_reserved_shape(name), "the list repeats the reserved name {name:?}");
    }
}

/// No keyword or listed name is the escaped spelling of an escaped name, so
/// an escaped source name can never land on a header name.
#[test]
fn should_never_list_an_escaped_spelling_when_its_root_is_escaped() {
    for entry in C_NAMES.lines().chain(C_KEYWORDS.iter().copied()) {
        let Some(root) = entry.strip_suffix("_0") else {
            continue;
        };
        assert_eq!(
            clc::codegen::escape_c_name(root),
            root,
            "`{entry}` is listed, but it is also the escaped spelling of `{root}`"
        );
    }
}

// ---------------------------------------------------------------------------
// The escape function
// ---------------------------------------------------------------------------

/// Names in no class keep their spelling; keywords, reserved identifiers,
/// listed names, and any name whose `_<digits>`-stripped root is one of
/// those gain `_0`; the empty name is `_0`.
#[test]
fn should_append_one_stable_suffix_when_a_name_or_its_root_is_escaped() {
    let cases = [
        ("count", "count"),
        ("bufferSize", "bufferSize"),
        ("height", "height"),
        ("Gps", "Gps"),
        ("DAY", "DAY"),
        ("Point", "Point_0"),
        ("int", "int_0"),
        ("restrict", "restrict_0"),
        ("_Bool", "_Bool_0"),
        ("bool", "bool_0"),
        ("int_0", "int_0_0"),
        ("int_0_0", "int_0_0_0"),
        ("EOF", "EOF_0"),
        ("EOF_2", "EOF_2_0"),
        ("EOF_2_10", "EOF_2_10_0"),
        ("DAY_1", "DAY_1_0"),
        ("memcpy", "memcpy_0"),
        ("textPen", "textPen_0"),
        ("__LINE__", "__LINE___0"),
        ("_Pragma", "_Pragma_0"),
        ("__cl_owned0", "__cl_owned0_0"),
        ("", "_0"),
    ];
    for (name, expected) in cases {
        assert_eq!(clc::codegen::escape_c_name(name), expected, "escape of {name:?}");
    }
}

/// The escape is injective and never produces a keyword or a listed name,
/// over every listed name, keyword, and kept name together with their
/// counter- and escape-shaped variants.
#[test]
fn should_give_distinct_unlisted_spellings_when_many_names_are_escaped() {
    let list = committed_list();
    let mut inputs: BTreeSet<String> = BTreeSet::new();
    let roots = C_NAMES
        .lines()
        .chain(C_KEYWORDS.iter().copied())
        .chain(["count", "x", "Gps", "DAY", "__LINE__", "_Pragma", "__cl_tmp0"]);
    for root in roots {
        for suffix in ["", "_0", "_1", "_2", "_0_0", "_0_1", "_10"] {
            inputs.insert(format!("{root}{suffix}"));
        }
    }
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for input in &inputs {
        let spelled = clc::codegen::escape_c_name(input);
        assert!(
            !C_KEYWORDS.contains(&spelled.as_str()) && !list.contains(spelled.as_str()),
            "`{input}` is spelled `{spelled}`, which is a keyword or a listed name"
        );
        if let Some(previous) = seen.insert(spelled.clone(), input.clone()) {
            panic!("`{previous}` and `{input}` are both spelled `{spelled}`");
        }
    }
}

// ---------------------------------------------------------------------------
// Emitted spellings
// ---------------------------------------------------------------------------

/// Emits `source` for `profile` through the compiler library and returns the
/// unit's text.
fn emit_program(tag: &str, profile: &str, source: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let path = scratch.path().join("main.clo");
    std::fs::write(&path, source).expect("write the program");
    let c_path = scratch.path().join("out.c");
    let status = clc::driver::run(vec![
        "--profile".to_owned(),
        profile.to_owned(),
        "-o".to_owned(),
        c_path.display().to_string(),
        path.display().to_string(),
    ]);
    assert_eq!(status, 0, "{tag}: the program must compile for {profile}");
    std::fs::read_to_string(&c_path).expect("read the emitted C")
}

/// Builds C text with the strict host flags, runs it, and returns stdout.
fn run_host_c(tag: &str, c: &str) -> String {
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("out.c");
    std::fs::write(&c_path, c).expect("write the C");
    let program = scratch.path().join("program");
    let built = Command::new("cc")
        .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&program)
        .arg(&c_path)
        .output()
        .expect("run cc");
    assert!(
        built.status.success(),
        "{tag}: the host C compiler rejected the emitted C:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new("timeout").arg("30").arg(&program).output().expect("run the program");
    assert_eq!(run.status.code(), Some(0), "{tag}: the program failed");
    String::from_utf8_lossy(&run.stdout).into_owned()
}

/// Builds hosted-amiga C with the strict m68k debug line and runs it under
/// `vamos`; returns `None` with a `skip:` note when the tools are absent.
fn run_m68k_c(tag: &str, c: &str, crt: &str) -> Option<String> {
    if !tool_available("m68k-amigaos-gcc") || !on_path("vamos") {
        eprintln!("skip: {tag}: m68k-amigaos-gcc or vamos is absent");
        return None;
    }
    let scratch = ScratchDir::new(tag);
    let c_path = scratch.path().join("out.c");
    std::fs::write(&c_path, c).expect("write the C");
    let program = scratch.path().join("program");
    let built = Command::new("m68k-amigaos-gcc")
        .arg("-std=c99")
        .arg(format!("-mcrt={crt}"))
        .args(["-m68000", "-fwrapv", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&program)
        .arg(&c_path)
        .args(["-lamiga", "-lm"])
        .output()
        .expect("run m68k-amigaos-gcc");
    assert!(
        built.status.success(),
        "{tag}: m68k-amigaos-gcc rejected the emitted C:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new("timeout")
        .arg("120")
        .arg("vamos")
        .arg(&program)
        .current_dir(scratch.path())
        .output()
        .expect("run vamos");
    assert_eq!(run.status.code(), Some(0), "{tag}: the program failed under vamos");
    Some(String::from_utf8_lossy(&run.stdout).replace('\r', ""))
}

/// The identifier tokens of a C text.
fn identifiers(c: &str) -> BTreeSet<&str> {
    c.split(|ch: char| !(ch == '_' || ch.is_ascii_alphanumeric()))
        .filter(|token| token.starts_with(|ch: char| ch == '_' || ch.is_ascii_alphabetic()))
        .collect()
}

/// The emitted definition of the function whose C symbol is `symbol`: from its
/// header line to the closing brace that ends it.
fn function_text<'c>(c: &'c str, symbol: &str) -> &'c str {
    find_function_text(c, symbol).unwrap_or_else(|| panic!("no definition of {symbol} in the emitted C"))
}

/// [`function_text`], or `None` when the unit defines no such function.
fn find_function_text<'c>(c: &'c str, symbol: &str) -> Option<&'c str> {
    let header = c
        .lines()
        .position(|line| line.contains(&format!("{symbol}(")) && !line.trim_end().ends_with(';'))?;
    let start = c.lines().take(header).map(|line| line.len() + 1).sum::<usize>();
    let rest = &c[start..];
    let end = rest.find("\n}\n").map_or(rest.len(), |end| end + 3);
    Some(&rest[..end])
}

/// The definitions of every lifted lambda in the unit, in site order.
fn lifted_texts(c: &str) -> Vec<&str> {
    (0..64)
        .filter_map(|site| find_function_text(c, &format!("cl_lambda_{site}")))
        .collect()
}

/// The compiler's own spellings keep their form: the hoisted result
/// `__cl_ret`, a temporary `__cl_tmp<N>`, a lambda's `__env`, and a generated
/// owner `__cl_owned0`, while a source local spelled `__cl_owned0` is escaped
/// to `__cl_owned0_0` and keeps its own value. The generated owner is read in
/// a function of its own, where nothing else holds its spelling.
#[test]
fn should_keep_generated_spellings_when_a_source_local_shares_one() {
    let source = r#"module Generated;

import { println } from std.io;
import { String, stringOf } from std.text;

func use(borrow s: String): i32 {
    return i32(len(s));
}

func viaOwner(): i32 {
    return use(stringOf("w"));
}

func pick(flag: bool): i32[2] {
    let pair: i32[2] = [1, 2];
    if (flag) {
        return pair;
    }
    return [3, 4];
}

func main(): i32 {
    let __cl_owned0: String = stringOf("qq");
    let n: i32 = viaOwner();
    let base: i32 = 5;
    let r: i32 = ([base] (x: i32) => x + base)(1);
    let p: i32[2] = pick(true);
    println($"{n} {i32(len(__cl_owned0))} {r} {p[1]}");
    return 0;
}
"#;
    let c = emit_program("generated", "host", source);
    let main = function_text(&c, "cl_Generated_main");
    let main_identifiers = identifiers(main);
    assert!(
        main_identifiers.contains("__cl_owned0_0") && !main_identifiers.contains("__cl_owned0"),
        "the source local `__cl_owned0` must be escaped in main:\n{main}"
    );
    let owner = function_text(&c, "cl_Generated_viaOwner");
    assert!(
        identifiers(owner).contains("__cl_owned0"),
        "the generated owner keeps the spelling `__cl_owned0`:\n{owner}"
    );
    assert!(
        main_identifiers.iter().any(|name| name.starts_with("__cl_tmp")),
        "a temporary keeps its `__cl_tmp<N>` spelling:\n{main}"
    );
    assert!(identifiers(&c).contains("__env"), "the lambda keeps its `__env` parameter");
    assert!(
        identifiers(function_text(&c, "cl_Generated_pick")).contains("__cl_ret"),
        "the fixed-array result keeps its `__cl_ret` spelling"
    );
    assert_eq!(run_host_c("generated", &c), "1 2 6 2\n");
}

/// Every local and parameter of a function is given its spelling in the
/// local-name table: each escaped source name is read, written, compounded,
/// addressed, passed, looped on, and returned, and the function's text holds
/// only the escaped spellings, never one a fallback would leave raw. The
/// locals of a capturing and of a capture-less lambda body take the same
/// route through their lifted functions.
#[test]
fn should_spell_every_use_through_the_table_when_names_are_escaped() {
    let source = r#"module Uses;

import { println } from std.io;

func bump(textPen: i32): i32 {
    return textPen + 1;
}

func work(EOF: i32, errno: i32): i32 {
    let SysBase: i32 = EOF + errno;
    SysBase += bump(errno);
    let detailPen: raw i32 = unsafe &SysBase;
    unsafe {
        *detailPen = *detailPen + 1;
    }
    for (let textPen: i32 = 0; textPen < 3; textPen += 1) {
        SysBase = SysBase + textPen;
    }
    while (SysBase > 100) {
        SysBase = SysBase - 100;
    }
    if (SysBase == errno) {
        return 0;
    }
    return SysBase;
}

func main(): i32 {
    let total: i32 = work(1, 2);
    let k: i32 = 3;
    let viaCapture: i32 = ([k] (x: i32) => {
        let EOF: i32 = x + k;
        let errno: i32 = 1;
        return EOF + errno;
    })(2);
    let plain: func(i32): i32 = (x: i32) => {
        let restrict: i32 = x * 2;
        let textPen: i32 = 1;
        return restrict + textPen;
    };
    let viaPlain: i32 = plain(5);
    println($"{total} {viaCapture} {viaPlain}");
    return 0;
}
"#;
    let c = emit_program("uses", "host", source);
    let assert_escaped = |label: &str, text: &str, names: &[&str]| {
        let found = identifiers(text);
        for name in names {
            assert!(
                !found.contains(name),
                "{label} spells the source name `{name}` raw:\n{text}"
            );
            assert!(
                found.contains(format!("{name}_0").as_str()),
                "{label} never spells `{name}` escaped:\n{text}"
            );
        }
    };
    assert_escaped(
        "cl_Uses_work",
        function_text(&c, "cl_Uses_work"),
        &["EOF", "errno", "SysBase", "detailPen", "textPen"],
    );
    assert_escaped("cl_Uses_bump", function_text(&c, "cl_Uses_bump"), &["textPen"]);
    let lifted = lifted_texts(&c);
    assert_eq!(lifted.len(), 2, "the two lambdas are lifted into two functions");
    let capturing = lifted
        .iter()
        .find(|text| text.contains("__env"))
        .expect("the capturing lambda's function takes its environment");
    let capture_less = lifted
        .iter()
        .find(|text| !text.contains("__env"))
        .expect("the capture-less lambda's function has no environment");
    assert_escaped("the capturing lambda", capturing, &["EOF", "errno"]);
    assert_escaped("the capture-less lambda", capture_less, &["restrict", "textPen"]);
    assert_eq!(run_host_c("uses", &c), "10 6 11\n");
    if let Some(output) = run_m68k_c("uses", &emit_program("uses-amiga", "hosted-amiga", source), "nix20") {
        assert_eq!(output, "10 6 11\n");
    }
}

/// A name shadowed twice takes a distinct escaped spelling per binding, none
/// of them a listed name, and the program builds and runs on host and on
/// hosted-amiga, where the listed names are macros.
#[test]
fn should_spell_each_shadow_apart_when_an_escaped_name_is_shadowed_twice() {
    let source = r#"module Shadow;

import { println } from std.io;

func main(): i32 {
    let DAY: i32 = 1;
    let EOF: i32 = 10;
    let total: i32 = DAY + EOF;
    {
        let DAY: i32 = 2;
        let EOF: i32 = 20;
        total += DAY + EOF;
        {
            let DAY: i32 = 3;
            let EOF: i32 = 30;
            total += DAY + EOF;
        }
    }
    println($"{total}");
    return 0;
}
"#;
    let list = committed_list();
    for profile in ["host", "hosted-amiga"] {
        let c = emit_program(&format!("shadow-{profile}"), profile, source);
        let main = function_text(&c, "cl_Shadow_main");
        let spellings: Vec<&str> = identifiers(main)
            .into_iter()
            .filter(|name| name.starts_with("DAY") || name.starts_with("EOF"))
            .collect();
        assert_eq!(
            spellings.len(),
            6,
            "{profile}: three bindings of each name take six spellings: {spellings:?}"
        );
        for name in &spellings {
            assert!(!list.contains(name), "{profile}: `{name}` is a listed name:\n{main}");
        }
    }
    let c = emit_program("shadow-run", "host", source);
    assert_eq!(run_host_c("shadow", &c), "66\n");
    if let Some(output) = run_m68k_c("shadow", &emit_program("shadow-amiga", "hosted-amiga", source), "nix20") {
        assert_eq!(output, "66\n");
    }
}

/// The members of the runtime's own structs keep their spelling: a view's
/// `ptr` and `len` and a callable's `fn` and `env` are written by the runtime
/// and the emitter alike, so the member escape must leave them unchanged.
#[test]
fn should_keep_runtime_member_spellings_when_members_are_escaped() {
    for member in ["ptr", "len", "fn", "env"] {
        assert_eq!(
            clc::codegen::escape_c_name(member),
            member,
            "the runtime member `{member}` must not be escaped"
        );
    }
}

/// Fields named after C keywords (`int`, `register`, `long`) and a header
/// macro (`EOF`), and captures named `EOF`, `register`, and `restrict`, reach
/// C through the program's member forms: value and raw-pointer reads,
/// projection stores, nested and module-level field paths, calls through a
/// func-typed field (of a local, of a module-level struct, and module
/// qualified), the drop of an owned field, fixed-array field stores in a
/// function and in a module initializer, an owned field read out of a fresh
/// call result in a module initializer, conditional stores of struct
/// literals, struct literals with a view-array field or a guarded field
/// passed in a short-circuit operand (stored, and released, field by field),
/// `offsetof`, and a copy, func-typed, and borrow capture. Any
/// member the emitter wrote with its source spelling would be a C syntax
/// error under the strict builds.
#[test]
fn should_spell_every_member_form_when_fields_and_captures_are_escaped() {
    let source = r#"module Members;

import { println } from std.io;
import { String, stringOf } from std.text;

struct Inner {
    int: i32;
    EOF: i32;
}

struct Outer {
    register: i32;
    long: Inner;
}

struct Owner {
    int: String;
    EOF: i32;
}

struct Rows {
    register: i32[3];
    EOF: i32;
}

struct Calls {
    register: func(i32): i32;
}

struct Views {
    int: str[2];
    EOF: i32;
}

func viewsLen(v: Views): i32 {
    return i32(len(v.int[0])) + i32(len(v.int[1])) + v.EOF;
}

func ownerLen(take o: Owner): i32 {
    return i32(len(o.int)) + o.EOF;
}

func triple(x: i32): i32 {
    return x * 3;
}

func rowTotal(r: Rows): i32 {
    return r.register[0] + r.register[1] + r.register[2] + r.EOF;
}

let held: Outer = Outer { register: 1, long: Inner { int: 2, EOF: 3 } };
let table: Rows = Rows { register: [1, 2, 3], EOF: 4 };
let callsHeld: Calls = Calls { register: triple };

func viaRaw(p: raw Inner): i32 {
    return unsafe p.int + unsafe p.EOF;
}

func makeOwner(): Owner {
    return Owner { int: stringOf("xy"), EOF: 30 };
}

let movedName: str = makeOwner().int;

func main(): i32 {
    let o: Outer = Outer { register: 4, long: Inner { int: 5, EOF: 6 } };
    o.long.int = 7;
    o.register += 1;
    let nested: i32 = o.long.int + o.long.EOF;
    let global: i32 = held.long.EOF + held.register;
    let viaPointer: i32 = viaRaw(unsafe &o.long);
    let owner: Owner = Owner { int: stringOf("abc"), EOF: 2 };
    let owned: i32 = i32(len(owner.int)) + owner.EOF;
    let rows: Rows = Rows { register: [1, 2, 3], EOF: 4 };
    let rowSum: i32 = rows.register[0] + rows.register[2] + rows.EOF;
    let offset: usize = offsetof(Inner, EOF);
    let fresh: i32 = makeOwner().EOF;
    let EOF: Outer = o;
    let viaEof: i32 = ([EOF] (x: i32) => x + EOF.long.EOF + EOF.register)(1);
    let register: func(i32): i32 = (x: i32) => x * 2;
    let viaRegister: i32 = ([register] (x: i32) => register(x) + 1)(3);
    let restrict: i32 = 0;
    ([borrow restrict] () => { restrict = 9; })();
    let calls: Calls = Calls { register: triple };
    let viaLocalField: i32 = calls.register(2);
    let viaGlobalField: i32 = callsHeld.register(3);
    let xs: i32[3] = [7, 8, 9];
    let i: i32 = 2;
    let picked: Rows = (i > 0) ? Rows { register: [xs[i], 2, 3], EOF: 5 } : table;
    let pickedSum: i32 = picked.register[0] + picked.EOF;
    let tableSum: i32 = table.register[1] + table.EOF;
    owner = (i > 0) ? Owner { int: stringOf("qq"), EOF: 7 } : makeOwner();
    let reowned: i32 = i32(len(owner.int)) + owner.EOF;
    let viaQualified: i32 = Members.callsHeld.register(4);
    let guarded: bool = (i > 0) && rowTotal(Rows { register: [xs[i], 2, 3], EOF: 5 }) == 19;
    let viewed: bool = (i > 0) && viewsLen(Views { int: ["ab", "c"], EOF: 1 }) == 4;
    let dropped: bool = (i > 0) && ownerLen(Owner { int: stringOf("abc"), EOF: xs[i] }) == 12;
    println($"{nested} {global} {viaPointer} {owned} {rowSum} {i32(offset)} {fresh} {viaEof} {viaRegister} {restrict}");
    println($"{viaLocalField} {viaGlobalField} {pickedSum} {i32(len(movedName))} {tableSum} {reowned} {viaQualified} {guarded} {viewed} {dropped}");
    return 0;
}
"#;
    let expected = "13 4 13 5 8 4 30 12 7 9\n6 9 14 2 6 9 12 true true true\n";
    let c = emit_program("members", "host", source);
    for (definition, members) in [
        ("struct ClInner {", &["int_0", "EOF_0"][..]),
        ("struct ClOuter {", &["register_0", "long_0"][..]),
        ("struct ClOwner {", &["int_0", "EOF_0"][..]),
        ("struct ClRows {", &["register_0", "EOF_0"][..]),
    ] {
        let start = c
            .find(definition)
            .unwrap_or_else(|| panic!("no `{definition}` in the emitted C"));
        let body = &c[start..start + c[start..].find("};").expect("the definition ends")];
        let found = identifiers(body);
        for member in members {
            assert!(found.contains(member), "`{definition}` lacks the member `{member}`:\n{body}");
        }
    }
    assert_eq!(run_host_c("members", &c), expected);
    for (profile, crt) in [("hosted-amiga", "nix20"), ("hosted-amiga-13", "nix13")] {
        let amiga = emit_program(&format!("members-{profile}"), profile, source);
        if let Some(output) = run_m68k_c(&format!("members-{profile}"), &amiga, crt) {
            assert_eq!(output, expected, "{profile}");
        }
    }
}

/// Two modules that declare enums of one name are not told apart by the
/// emitter, so a member that only the other declaration holds has no value
/// to emit. The program is rejected, and no C file is written: such a member must
/// never compile to a plausible wrong value such as `(0)`, even beside a local
/// spelled `Color_Blue`.
#[test]
fn should_reject_an_enum_member_that_the_emitted_enum_would_lack() {
    let main = r#"module Probe.DupMain;

import { println } from std.io;
import { libRed } from Probe.DupLib;

enum Color : u8 { Red = 1, Blue = 2, }

func main(): i32 {
    let Color_Blue: u8 = 99;
    println($"{i32(u8(Color.Blue))} {libRed()} {i32(Color_Blue)}");
    return 0;
}
"#;
    let lib = r#"module Probe.DupLib;

export enum Color : u8 { Red = 10, }

export func libRed(): i32 {
    return i32(u8(Color.Red));
}
"#;
    let (scratch, _, _) = emit_files("enum-dup", "host", &[("main.clo", main), ("lib.clo", lib)]);
    let output = Command::new(env!("CARGO_BIN_EXE_clc"))
        .args(["--profile", "host", "-o", "again.c", "main.clo", "lib.clo"])
        .current_dir(scratch.path())
        .output()
        .expect("run the compiler");
    assert_eq!(output.status.code(), Some(1), "the program is rejected");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error E11101: duplicate declaration of 'Color' in module 'Probe.DupMain'"), "{stderr}");
    assert!(!scratch.path().join("again.c").exists(), "no C file is written");
}

/// A member that its enum does not have is written as a name nothing in the unit
/// declares, so the C build fails and no plausible wrong value such as `(0)`
/// reaches the program, even beside a local of the spelled name. The path of a
/// function whose first name is an enum's still gets there.
#[test]
fn should_write_a_member_that_no_enum_has_as_an_undeclared_name() {
    let main = "module app;\nimport { high } from Mode.low;\nenum Mode: u8 { low = 1 }\nfunc main(): i32 { let Mode_low: i32 = 2; let f: func(): i32 = Mode.low.high; return f() + high() + Mode_low; }\n";
    let low = "module Mode.low;\nexport func high(): i32 { return 5; }\n";
    let (_scratch, c_path, status) = emit_files("enum-member", "host", &[("main.clo", main), ("low.clo", low)]);
    assert_eq!(status, 0, "the front end accepts the path");
    let c = std::fs::read_to_string(&c_path).expect("read the emitted C");
    let main_text = function_text(&c, "cl_app_main");
    assert!(identifiers(main_text).contains("__cl_undeclared_Mode_low"), "{main_text}");
}

// ---------------------------------------------------------------------------
// Generated symbols
// ---------------------------------------------------------------------------

/// Emits a multi-file program for `profile` through the compiler library,
/// entry file first. Returns the scratch directory, the unit's path, and the
/// compiler's exit status; the unit exists only when the status is 0.
fn emit_files(tag: &str, profile: &str, files: &[(&str, &str)]) -> (ScratchDir, PathBuf, i32) {
    let scratch = ScratchDir::new(tag);
    let mut args = vec![
        "--profile".to_owned(),
        profile.to_owned(),
        "-o".to_owned(),
        scratch.path().join("out.c").display().to_string(),
    ];
    for (name, text) in files {
        let path = scratch.path().join(name);
        std::fs::write(&path, text).expect("write a source file");
        args.push(path.display().to_string());
    }
    let status = clc::driver::run(args);
    let c_path = scratch.path().join("out.c");
    (scratch, c_path, status)
}

/// A renamed user symbol whose `__user` candidate is itself an emitted helper
/// moves past it: `module box; func alloc` spells the runtime's
/// `cl_box_alloc`, and its candidate `cl_box_alloc__user` is the Box helper
/// of a boxed struct named `user`, so the function becomes
/// `cl_box_alloc__user_`. The program builds and runs on every leg.
#[test]
fn should_move_a_renamed_symbol_past_an_emitted_helper_when_its_suffix_meets_one() {
    let main = r#"module Renamed;

import { println } from std.io;
import { boxNew, boxWith } from std.mem;
import { alloc } from box;

struct user {
    a: i32;
}

func main(): i32 {
    let b: Box<user> = boxNew<user>(user { a: 4 });
    let n: i32 = 0;
    boxWith(b, [borrow n] (u: user) => { n = u.a; });
    println($"{alloc()} {n}");
    return 0;
}
"#;
    let lib = "module box;\n\nexport func alloc(): i32 {\n    return 6;\n}\n";
    let files = [("main.clo", main), ("box.clo", lib)];
    let (_scratch, c_path, status) = emit_files("past-helper", "host", &files);
    assert_eq!(status, 0, "the program must compile");
    let c = std::fs::read_to_string(&c_path).expect("read the emitted C");
    let found = identifiers(&c);
    assert!(
        found.contains("cl_box_alloc__user") && found.contains("cl_box_alloc__user_"),
        "the helper keeps `cl_box_alloc__user` and the user function moves to `cl_box_alloc__user_`"
    );
    assert_eq!(run_host_c("past-helper", &c), "6 4\n");
    for (profile, crt) in [("hosted-amiga", "nix20"), ("hosted-amiga-13", "nix13")] {
        let (_scratch, c_path, status) = emit_files("past-helper-amiga", profile, &files);
        assert_eq!(status, 0, "{profile}: the program must compile");
        let c = std::fs::read_to_string(&c_path).expect("read the emitted C");
        if let Some(output) = run_m68k_c("past-helper", &c, crt) {
            assert_eq!(output, "6 4\n", "{profile}");
        }
    }
}

/// An `ffi` literal is a fixed C symbol and cannot be renamed, so one that
/// spells a symbol the program emits — a generic instance, a struct's or a
/// slice's zero helper, a fixed prelude helper, a lifted lambda, the hook
/// support, trampoline, and wrapper, or a module initializer — is rejected
/// with `E11101` at the declaration, with help that names the generated
/// symbol; one that spells a runtime function keeps the runtime help; a
/// helper spelling the program does not emit stays legal.
#[test]
fn should_reject_an_ffi_symbol_when_it_spells_an_emitted_instance_or_helper() {
    let program = |ffi: &str, items: &str, body: &str| {
        format!(
            "module FfiMeets;\n\nffi c {{\n    func {ffi}(): i32;\n    func apply(borrow cb: func(i32): i32, value: i32): i32;\n}}\n\n\
             struct Rec {{\n    a: i32;\n}}\n\n{items}\n\
             func main(): i32 {{\n    let k: i32 = {ffi}();\n    {body}\n    return k;\n}}\n"
        )
    };
    let instance = "func get<T>(v: T): T {\n    return v;\n}\n";
    let moved = "let r: Rec = Rec { a: 1 };\n    let s: Rec = r;\n    if (s.a == 0) { }";
    let generic = "let g: i32 = get<i32>(1);\n    if (g == 0) { }";
    let lambda = "let f: func(i32): i32 = (x: i32) => x + 1;\n    if (f(1) == 0) { }";
    let hook = "let n: i32 = 1;\n    if (apply([n] (x: i32) => x + n, 1) == 0) { }";
    let slice = "func count(xs: u8[]): i32 {\n    return i32(len(xs));\n}\n";
    // A slice type in any signature makes the unit emit its zero helper.
    let used_slice = "if (k == 1) { }";
    // `Some(true)`: rejected with the generated-symbol help; `Some(false)`:
    // rejected with the runtime help; `None`: accepted.
    for (ffi, items, body, expected) in [
        ("cl_get__i32", instance, generic, Some(true)),
        ("cl_zero_ClRec", "", moved, Some(true)),
        ("cl_string_view", "", moved, Some(true)),
        ("cl_lambda_0", "", lambda, Some(true)),
        ("cl_hook_env_find", "", hook, Some(true)),
        ("cl_hookwrap_0", "", hook, Some(true)),
        ("cl_hooktramp_0", "", hook, Some(true)),
        ("cl_zero_ClSlice_u8", slice, used_slice, Some(true)),
        ("cl_init_FfiMeets", "", moved, Some(true)),
        ("cl_free", "", moved, Some(false)),
        ("cl_box_alloc__u8", "", moved, None),
    ] {
        let rejected = expected.is_some();
        let source = program(ffi, items, body);
        let scratch = ScratchDir::new("ffi-meets");
        let path = scratch.path().join("main.clo");
        std::fs::write(&path, &source).expect("write the program");
        let output = Command::new(env!("CARGO_BIN_EXE_clc"))
            .args(["--profile", "host", "-o"])
            .arg(scratch.path().join("out.c"))
            .arg(&path)
            .output()
            .expect("run clc");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.contains("E11101"),
            rejected,
            "`ffi {ffi}`: expected E11101 {}; stderr:\n{stderr}\nsource:\n{source}",
            if rejected { "" } else { "to be absent" }
        );
        if let Some(generated) = expected {
            let help = if generated {
                "the compiler generates a C symbol of this name"
            } else {
                "the runtime or an embedded module already declares this C symbol"
            };
            assert!(
                stderr.contains(help),
                "`ffi {ffi}`: the help must say {help:?}; stderr:\n{stderr}"
            );
        } else {
            assert_eq!(output.status.code(), Some(0), "`ffi {ffi}` must compile; stderr:\n{stderr}");
        }
    }
}

/// The hook support the emitter writes for a capturing C hook
/// (`cl_hook_env_push`, `cl_hook_env_pop`, `cl_hook_env_find`,
/// `cl_hook_env_top`, the trampoline, and the wrapper) is kept apart from a
/// module function spelled like one of them: `module hook; func env_find`
/// takes the `__user` suffix, and the program links against the host hook
/// fixture and runs.
#[test]
fn should_keep_hook_support_apart_when_a_module_function_spells_it() {
    let main = r#"module HookMeets;

import { println } from std.io;
import { env_find } from hook;

ffi c {
    func cl_fixture_apply(borrow cb: func(i32): i32, value: i32): i32;
}

func main(): i32 {
    let base: i32 = 10;
    let applied: i32 = cl_fixture_apply([base] (x: i32) => x + base, 5);
    println($"{applied} {env_find()}");
    return 0;
}
"#;
    let lib = "module hook;\n\nexport func env_find(): i32 {\n    return 7;\n}\n";
    let (scratch, c_path, status) =
        emit_files("hook-meets", "host", &[("main.clo", main), ("hook.clo", lib)]);
    assert_eq!(status, 0, "the program must compile");
    let c = std::fs::read_to_string(&c_path).expect("read the emitted C");
    let found = identifiers(&c);
    assert!(
        found.contains("cl_hook_env_find") && found.contains("cl_hook_env_find__user"),
        "the hook support keeps `cl_hook_env_find` and the module function takes `__user`"
    );
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hook_fixture_host.c");
    let program = scratch.path().join("program");
    let built = Command::new("cc")
        .args(["-std=c99", "-O0", "-g", "-Wall", "-Wextra", "-Werror", "-o"])
        .arg(&program)
        .arg(&c_path)
        .arg(&fixture)
        .output()
        .expect("run cc");
    assert!(
        built.status.success(),
        "the host C compiler rejected the emitted C:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new("timeout").arg("30").arg(&program).output().expect("run the program");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "15 7\n");
}

/// The rename loop ends with distinct spellings when several user functions
/// share one `__user` chain: `ClRec` (which spells the zero helper of
/// `struct Rec`), `ClRec__user`, and `ClRec__user_` in `module zero` each take
/// a free spelling, and the program builds and runs.
#[test]
fn should_end_the_rename_loop_when_user_symbols_share_a_suffix_chain() {
    let main = r#"module Chain;

import { println } from std.io;
import { ClRec, ClRec__user, ClRec__user_ } from zero;

struct Rec {
    a: i32;
}

func main(): i32 {
    let r: Rec = Rec { a: 4 };
    let s: Rec = r;
    println($"{ClRec()} {ClRec__user()} {ClRec__user_()} {s.a}");
    return 0;
}
"#;
    let lib = "module zero;\n\nexport func ClRec(): i32 {\n    return 1;\n}\n\n\
               export func ClRec__user(): i32 {\n    return 2;\n}\n\n\
               export func ClRec__user_(): i32 {\n    return 3;\n}\n";
    let (_scratch, c_path, status) =
        emit_files("chain", "host", &[("main.clo", main), ("zero.clo", lib)]);
    assert_eq!(status, 0, "the program must compile");
    let c = std::fs::read_to_string(&c_path).expect("read the emitted C");
    assert_eq!(run_host_c("chain", &c), "1 2 3 4\n");
}

// ---------------------------------------------------------------------------
// Line mapping
// ---------------------------------------------------------------------------

/// The top-level items in the part of a unit the `#line` rule covers that
/// are not immediately preceded by a directive (blank lines and comments
/// skipped), and how many items the scan found.
///
/// The covered part starts after the unit's first `#line` and ends before the
/// first `#line 1 "compiler/runtime/…"` (the appended runtime files map
/// themselves). An item is a line at brace depth zero that starts a function
/// definition (its next significant line is `{`), a struct definition
/// (`struct X {`), or a file-scope object (a declaration ending in `;` that is
/// not a prototype, typedef, or `extern`).
fn uncovered_items(c: &str) -> (Vec<String>, usize) {
    let lines: Vec<&str> = c.lines().collect();
    let Some(first) = lines.iter().position(|line| line.starts_with("#line ")) else {
        return (vec!["the unit has no #line directive".to_owned()], 0);
    };
    let end = lines
        .iter()
        .position(|line| line.starts_with("#line 1 \"compiler/runtime/"))
        .unwrap_or(lines.len());
    let significant = |index: usize| {
        let line = lines[index].trim();
        !line.is_empty() && !line.starts_with("/*") && !line.starts_with('*') && !line.starts_with("//")
    };
    let mut depth: i64 = 0;
    let mut missing = Vec::new();
    let mut items = 0;
    for index in first + 1..end {
        let line = lines[index];
        let trimmed = line.trim();
        if depth == 0 && significant(index) && !trimmed.starts_with('#') && !trimmed.starts_with('{') && !trimmed.starts_with('}') {
            let next = (index + 1..end).find(|&next| significant(next)).map(|next| lines[next].trim());
            let function = next == Some("{") && !trimmed.ends_with(';');
            let structure = trimmed.starts_with("struct ") && trimmed.ends_with('{');
            let object = trimmed.ends_with(';')
                && !trimmed.ends_with(");")
                && !trimmed.starts_with("typedef ")
                && !trimmed.starts_with("extern ");
            if function || structure || object {
                items += 1;
                let previous = (first..index).rev().find(|&before| significant(before));
                let mapped = previous.is_some_and(|before| lines[before].starts_with("#line "));
                if !mapped {
                    missing.push(format!("line {}: {trimmed}", index + 1));
                }
            }
        }
        depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
    }
    (missing, items)
}

/// Every top-level item a unit writes after its first `#line` is preceded by
/// its own directive, on every profile: one corpus program per profile and a
/// program with a capturing C hook, whose environment-stack support,
/// trampoline, and wrapper are items too. The appended runtime files each
/// start with their own `#line 1`.
#[test]
fn should_map_every_top_level_item_when_emitting_each_profile() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/tests/corpus");
    for (profile, program) in [
        ("host", "buffer-container"),
        ("hosted-amiga", "string-parser"),
        ("hosted-amiga-13", "file-copier"),
        ("freestanding", "freestanding"),
    ] {
        let source = std::fs::read_to_string(corpus.join(program).join("program.clo"))
            .unwrap_or_else(|err| panic!("cannot read the {program} corpus program: {err}"));
        let c = emit_program(&format!("lines-{profile}"), profile, &source);
        let (missing, items) = uncovered_items(&c);
        assert!(items >= 3, "{profile} ({program}): the scan found only {items} items");
        assert!(
            missing.is_empty(),
            "{profile} ({program}): {} items have no #line:\n{}",
            missing.len(),
            missing.join("\n")
        );
        let runtime: Vec<&str> = c
            .lines()
            .filter(|line| line.starts_with("#line 1 \"compiler/runtime/"))
            .collect();
        let expected = if profile == "hosted-amiga" { 7 } else { 0 };
        assert_eq!(runtime.len(), expected, "{profile}: runtime file directives {runtime:?}");
    }
    let hook = r#"module HookLines;

ffi c {
    func cl_fixture_apply(borrow cb: func(i32): i32, value: i32): i32;
}

func main(): i32 {
    let base: i32 = 10;
    return cl_fixture_apply([base] (x: i32) => x + base, 5) - 15;
}
"#;
    let c = emit_program("lines-hook", "host", hook);
    assert!(c.contains("struct ClHookEnvNode {"), "the hook support is emitted");
    let (missing, items) = uncovered_items(&c);
    assert!(items >= 7, "the hook scan found only {items} items");
    assert!(missing.is_empty(), "hook items have no #line:\n{}", missing.join("\n"));
}

/// Each lifted lambda's `#line` names its own lambda's line when capturing
/// and capture-less lambdas mix: module-level lambdas declared before `main`
/// (one a function value, one invoked in its initializer), capture-less
/// lambdas on either side of a capturing one, and a lambda in a `defer`
/// block, which is lowered once per exit. The ownership stage numbers the
/// lifted functions, and it numbers a capture-less lambda apart from the
/// capturing ones.
#[test]
fn should_map_each_lifted_lambda_to_its_own_line_when_lambdas_mix() {
    let source = r#"module LambdaLines;

import { println } from std.io;

let global: func(i32): i32 = (y: i32) => y * 2;
let three: i32 = (() => 3)();

func main(): i32 {
    let base: i32 = 10;
    let first: func(i32): i32 = (x: i32) => x + 1;
    let a: i32 = ([base] (w: i32) => w + base)(1);
    let second: func(i32): i32 = (z: i32) => z * 3;
    defer {
        let d: func(i32): i32 = (q: i32) => q + 4;
        println($"{d(1)}");
    }
    println($"{global(1)} {first(1)} {a} {second(1)} {three}");
    return 0;
}
"#;
    for profile in ["host", "hosted-amiga"] {
        let c = emit_program(&format!("lambda-lines-{profile}"), profile, source);
        let lines: Vec<&str> = c.lines().collect();
        for (param, line) in [
            ("i32 y)", 5),
            ("(void)", 6),
            ("i32 x)", 10),
            ("i32 w)", 11),
            ("i32 z)", 12),
            ("i32 q)", 14),
        ] {
            let headers: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter(|(_, text)| text.starts_with("static ") && text.contains("cl_lambda_") && text.ends_with(param))
                .map(|(index, _)| index)
                .collect();
            assert!(!headers.is_empty(), "{profile}: no lifted lambda definition ending in `{param}`");
            for header in headers {
                let previous = (0..header)
                    .rev()
                    .find(|&index| !lines[index].trim().is_empty())
                    .map(|index| lines[index])
                    .unwrap_or_default();
                assert!(
                    previous.starts_with(&format!("#line {line} ")),
                    "{profile}: the lambda ending in `{param}` must follow `#line {line}`, found {previous:?}"
                );
            }
        }
        if profile == "host" {
            assert_eq!(run_host_c("lambda-lines", &c), "2 2 11 3 3\n5\n");
        }
    }
}

/// The working-folder-relative spelling follows each host family's path
/// rules: Windows splits on both separators and ignores ASCII case, Unix
/// splits only on `/` and keeps a `\` as a file-name byte, a folder is a
/// prefix by whole components, and a first component that starts with `-`
/// gains `./` so it never reads as an option.
#[test]
fn should_spell_a_source_inside_the_folder_by_each_host_familys_rules() {
    use clc::clorraine::platform::{relative_source_path, HostOs};
    let cases: [(HostOs, &str, &str, Option<&str>); 25] = [
        (HostOs::Unix, "/p", "/p/a.clo", Some("a.clo")),
        (HostOs::Unix, "/p", "/p/sub/a.clo", Some("sub/a.clo")),
        (HostOs::Unix, "/p/", "/p/a.clo", Some("a.clo")),
        (HostOs::Unix, "/", "/a.clo", Some("a.clo")),
        (HostOs::Unix, "/p", "/p/a\\b.clo", Some("a\\b.clo")),
        (HostOs::Unix, "/p", "/p/-a.clo", Some("./-a.clo")),
        (HostOs::Unix, "/p", "/p/sub/-a.clo", Some("sub/-a.clo")),
        (HostOs::Unix, "/p", "/p/a\"b.clo", Some("a\"b.clo")),
        (HostOs::Unix, "/p", "/pq/a.clo", None),
        (HostOs::Unix, "/p", "/P/a.clo", None),
        (HostOs::Unix, "/p", "/p", None),
        (HostOs::Unix, "/p", "/q/a.clo", None),
        (HostOs::Unix, "/p", "/p/../a.clo", None),
        (HostOs::Unix, "/p", "/p//a.clo", None),
        (HostOs::Windows, r"C:\p", r"C:\p\a.clo", Some("a.clo")),
        (HostOs::Windows, r"C:\P", r"c:\p\sub\a.clo", Some("sub/a.clo")),
        (HostOs::Windows, r"C:\p", "C:/p/sub/a.clo", Some("sub/a.clo")),
        (HostOs::Windows, r"C:\p", r"C:\p\a\b.clo", Some("a/b.clo")),
        (HostOs::Windows, r"C:\", r"C:\a.clo", Some("a.clo")),
        (HostOs::Windows, r"\\srv\share", r"\\srv\share\a.clo", Some("a.clo")),
        (HostOs::Windows, r"C:\p", r"C:\p\-a.clo", Some("./-a.clo")),
        (HostOs::Windows, r"C:\p", r"D:\p\a.clo", None),
        (HostOs::Windows, r"C:\p", r"C:\pq\a.clo", None),
        (HostOs::Windows, r"\\srv\share", r"C:\srv\share\a.clo", None),
        (HostOs::Windows, r"C:\p", r"C:\p\..\a.clo", None),
    ];
    for (os, folder, source, expected) in cases {
        assert_eq!(
            relative_source_path(os, folder, source).as_deref(),
            expected,
            "{os:?}: {source:?} under {folder:?}"
        );
    }
}

/// Runs `clorraine emit -p host -o <out> <sources>` with `folder` as the
/// working folder; returns the exit code, the emitted C, and stderr.
fn driver_emit(folder: &Path, out: &Path, sources: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_clorraine"))
        .args(["emit", "-p", "host", "-o"])
        .arg(out)
        .args(sources)
        .current_dir(folder)
        .output()
        .expect("failed to spawn the clorraine driver");
    let c = std::fs::read_to_string(out).unwrap_or_default();
    (output.status.code(), c, String::from_utf8_lossy(&output.stderr).into_owned())
}

/// The file operand of every `#line` directive, as the C spells it.
fn line_files(c: &str) -> BTreeSet<&str> {
    c.lines()
        .filter_map(|line| line.strip_prefix("#line "))
        .filter_map(|rest| rest.split_once(' ').map(|(_, file)| file))
        .collect()
}

/// A program that prints one line; its file name is free.
const DRIVER_PROGRAM: &str =
    "module Paths;\n\nimport { println } from std.io;\n\nfunc main(): i32 {\n    println(\"ok\");\n    return 0;\n}\n";

/// The `emit` command rewrites only sources it can resolve inside the working
/// folder: a missing file reaches the compiler's read error under the
/// spelling the user wrote, a source outside the folder keeps its absolute
/// spelling, and a `../` spelling that leads back inside becomes relative.
#[test]
fn should_keep_the_given_spelling_when_the_driver_cannot_place_a_source_inside_the_folder() {
    let scratch = ScratchDir::new("driver-paths");
    let root = std::fs::canonicalize(scratch.path()).expect("canonical scratch folder");
    let project = root.join("proj");
    let other = root.join("other");
    std::fs::create_dir_all(&project).expect("project folder");
    std::fs::create_dir_all(&other).expect("outside folder");
    std::fs::write(project.join("main.clo"), DRIVER_PROGRAM).expect("inside source");
    std::fs::write(other.join("x.clo"), DRIVER_PROGRAM).expect("outside source");
    let out = root.join("out.c");

    let missing = project.join("missing.clo");
    let missing = missing.to_str().expect("UTF-8 scratch path");
    let (code, _, stderr) = driver_emit(&project, &out, &[missing]);
    assert_ne!(code, Some(0), "a missing source must fail");
    assert!(
        stderr.contains(missing),
        "the read error must name the spelling the user wrote ({missing}); stderr:\n{stderr}"
    );

    let outside = other.join("x.clo");
    let outside = outside.to_str().expect("UTF-8 scratch path");
    let (code, c, stderr) = driver_emit(&project, &out, &[outside]);
    assert_eq!(code, Some(0), "outside source; stderr:\n{stderr}");
    let quoted = format!("\"{outside}\"");
    assert!(
        line_files(&c).contains(quoted.as_str()),
        "an outside source keeps its absolute spelling; the directives name {:?}",
        line_files(&c)
    );

    let (code, c, stderr) = driver_emit(&project, &out, &["../proj/main.clo"]);
    assert_eq!(code, Some(0), "parent spelling; stderr:\n{stderr}");
    assert!(
        line_files(&c).contains("\"main.clo\""),
        "a spelling that leads back inside is relative; the directives name {:?}",
        line_files(&c)
    );
    assert!(!c.contains(root.to_str().expect("UTF-8 scratch path")), "no absolute path in the C");
}

/// A relative spelling keeps the file name the user wrote: a symbolic link is
/// named as the link, a name that starts with `-` is written `./-…` and still
/// reaches the compiler as a file, and a name holding `"` and `\` is escaped
/// in the `#line` directive, so the unit still builds.
#[cfg(unix)]
#[test]
fn should_name_the_written_file_when_the_driver_spells_a_source_relative_to_the_folder() {
    let scratch = ScratchDir::new("driver-names");
    let root = std::fs::canonicalize(scratch.path()).expect("canonical scratch folder");
    let out = root.join("out.c");
    std::fs::create_dir_all(root.join("real")).expect("target folder");
    std::fs::write(root.join("real/real.clo"), DRIVER_PROGRAM).expect("link target");
    std::os::unix::fs::symlink(root.join("real/real.clo"), root.join("link.clo")).expect("symbolic link");
    std::fs::write(root.join("-dash.clo"), DRIVER_PROGRAM).expect("dash source");
    std::fs::write(root.join("q\"uo\\te.clo"), DRIVER_PROGRAM).expect("quoted source");

    let cases = [
        ("link.clo", "\"link.clo\""),
        ("-dash.clo", "\"./-dash.clo\""),
        ("q\"uo\\te.clo", "\"q\\\"uo\\\\te.clo\""),
    ];
    for (name, directive) in cases {
        let absolute = root.join(name);
        let absolute = absolute.to_str().expect("UTF-8 scratch path");
        let (code, c, stderr) = driver_emit(&root, &out, &[absolute]);
        assert_eq!(code, Some(0), "{name}: stderr:\n{stderr}");
        assert!(
            line_files(&c).contains(directive),
            "{name}: expected a `#line` naming {directive}; the directives name {:?}",
            line_files(&c)
        );
        assert!(!c.contains(root.to_str().expect("UTF-8 scratch path")), "{name}: no absolute path in the C");
        if name.contains('"') && tool_available("cc") {
            let object = root.join("out.o");
            let build = Command::new("cc")
                .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-c", "-o"])
                .arg(&object)
                .arg(&out)
                .output()
                .expect("spawn cc");
            assert!(
                build.status.success(),
                "{name}: the escaped directive must build; stderr:\n{}",
                String::from_utf8_lossy(&build.stderr)
            );
        }
    }
}

/// Every name the rc24 toolchain's hosted legs define or declare is in the
/// committed list, and the macro list's `:rc24` entries are exactly the
/// macros those legs define beyond the SDK entries. The case runs only with
/// `CLORRAINE_RC24_ROOT` set, and a set but unusable root fails rather than
/// skips.
#[test]
fn should_list_every_rc24_header_name_when_the_rc24_root_is_given() {
    let Some(root) = std::env::var_os("CLORRAINE_RC24_ROOT") else {
        eprintln!("skip: CLORRAINE_RC24_ROOT is not set");
        return;
    };
    let legs = rc24_legs(Path::new(&root));
    for leg in &legs {
        assert!(
            tool_available(&leg.compiler),
            "CLORRAINE_RC24_ROOT is set, but {} does not run",
            leg.compiler
        );
    }
    assert_legs_covered(&legs);
    assert_rc24_macros_exact(&legs);
}

// ---------------------------------------------------------------------------
// Header macros.
//
// A macro of either kind the unit's headers define expands an `ffi`
// prototype of the same name, so the checker rejects such a binding for the
// profiles whose units define it. An object-like macro that only renames a
// function the same leg declares is the exception: a binding of its name
// still reaches that function. Those names are data too: the sorted list in
// `compiler/cbackend/src/codegen/c_macros.txt`, re-derived here from each leg's `-dM`
// report of the emitted unit (never from a whole header directory, whose
// macros the unit does not include).
// ---------------------------------------------------------------------------

/// The committed macro list: each name with its profiles, in file order.
///
/// Each profile maps to `true` when the entry is marked `profile:rc24`: only
/// the rc24 toolchain's legs of that profile define the macro, so the rc24
/// case owns that entry and the SDK image's case leaves it alone.
fn committed_macros() -> Vec<(&'static str, BTreeMap<&'static str, bool>)> {
    C_MACROS
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (name, profiles) = line
                .split_once('\t')
                .unwrap_or_else(|| panic!("c_macros.txt: `{line}` has no tab before its profiles"));
            let profiles = profiles
                .split(' ')
                .map(|token| match token.strip_suffix(":rc24") {
                    Some(profile) => (profile, true),
                    None => (token, false),
                })
                .collect();
            (name, profiles)
        })
        .collect()
}

/// The name a `-dM` line defines as a function-like macro: `#define NAME(`
/// with no blank before the parameter list.
fn function_like_name(line: &str) -> Option<&str> {
    let name = defined_name(line)?;
    let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("define")?.trim_start();
    rest[name.len()..].starts_with('(').then_some(name)
}

/// The body of an object-like `-dM` line, trimmed: the text after the name,
/// or `None` for a function-like macro or a line that defines nothing.
fn object_like_body(line: &str) -> Option<&str> {
    let name = defined_name(line)?;
    let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("define")?.trim_start();
    let after = &rest[name.len()..];
    (!after.starts_with('(')).then(|| after.trim())
}

/// True when an object-like macro with `body` only renames a function the
/// leg declares, so an `ffi` binding of the macro's name still reaches that
/// function and stays valid C.
///
/// The body must be one identifier that `functions` declares and that is not
/// itself a macro (`macros`, the leg's `-dM` names), and not a `__*_va`
/// varargs stub, whose prototype a binding cannot match. A leg without a
/// declaration report passes no functions, so none of its macros is an alias.
fn is_function_alias(body: &str, functions: &BTreeSet<String>, macros: &BTreeSet<String>) -> bool {
    let identifier = !body.is_empty()
        && !body.starts_with(|ch: char| ch.is_ascii_digit())
        && body.chars().all(|ch| ch == '_' || ch.is_ascii_alphanumeric());
    identifier
        && functions.contains(body)
        && !macros.contains(body)
        && !(body.starts_with("__") && body.ends_with("_va"))
}

/// Every macro of either kind the leg's view of the emitted unit defines, at
/// every optimization level the leg is read with, except the object-like
/// macros that only rename a function the leg declares at that level.
fn header_macros(leg: &Leg) -> BTreeSet<String> {
    let scratch = ScratchDir::new(&format!("macros-{}", leg.name.replace(' ', "-")));
    let c_path = emit_sample(&scratch, leg.profile);
    let levels: Vec<Option<&str>> = if leg.levels.is_empty() {
        vec![None]
    } else {
        leg.levels.iter().copied().map(Some).collect()
    };
    let report_path = scratch.path().join("aux-info.txt");
    let report_arg = report_path.display().to_string();
    let mut names = BTreeSet::new();
    for level in levels {
        let with = |extra: &[&'static str]| -> Vec<&str> { level.into_iter().chain(extra.iter().copied()).collect() };
        let defines = run_compiler(leg, &with(&["-E", "-dM"]), &c_path);
        let macros: BTreeSet<String> = defines.lines().filter_map(defined_name).map(str::to_owned).collect();
        let mut functions = BTreeSet::new();
        if leg.aux_info {
            let mut extra = with(&["-fsyntax-only", "-aux-info"]);
            extra.push(&report_arg);
            run_compiler(leg, &extra, &c_path);
            let report = std::fs::read_to_string(&report_path)
                .unwrap_or_else(|err| panic!("{}: cannot read the -aux-info report: {err}", leg.name));
            functions = aux_info_functions(&report);
        }
        for line in defines.lines() {
            if let Some(name) = function_like_name(line) {
                names.insert(name.to_owned());
            } else if let (Some(name), Some(body)) = (defined_name(line), object_like_body(line)) {
                if !is_function_alias(body, &functions, &macros) {
                    names.insert(name.to_owned());
                }
            }
        }
    }
    names
}

/// Every header macro each leg derives, keyed by name and the leg's profile,
/// with the legs that derive it.
fn derived_macros<'leg>(legs: &'leg [Leg]) -> BTreeMap<(String, &'static str), Vec<&'leg str>> {
    let mut derived: BTreeMap<(String, &'static str), Vec<&str>> = BTreeMap::new();
    for leg in legs {
        for name in header_macros(leg) {
            derived.entry((name, leg.profile)).or_default().push(leg.name);
        }
    }
    derived
}

/// The `missing:` line of every derived macro the list lacks for its profile.
///
/// A pair the SDK image's legs derive (`rc24` false) must be listed without
/// the rc24 mark; a pair the rc24 legs derive may be listed either way, since
/// a macro both toolchains define is an SDK entry.
fn missing_macro_lines(derived: &BTreeMap<(String, &'static str), Vec<&str>>, rc24: bool) -> Vec<String> {
    let listed: BTreeMap<&str, BTreeMap<&str, bool>> = committed_macros().into_iter().collect();
    derived
        .iter()
        .filter(|((name, profile), _)| {
            !listed
                .get(name.as_str())
                .and_then(|profiles| profiles.get(profile))
                .is_some_and(|&rc24_only| rc24 || !rc24_only)
        })
        .map(|((name, profile), legs)| format!("missing: {name}\t{profile} ({})", legs.join(", ")))
        .collect()
}

/// The `stale:` line of every listed entry with the given rc24 mark that no
/// leg in `derived` defines, skipping the profiles in `unchecked`, whose legs
/// were not all present.
fn stale_macro_lines(
    derived: &BTreeMap<(String, &'static str), Vec<&str>>,
    rc24: bool,
    unchecked: &BTreeSet<&str>,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (name, profiles) in committed_macros() {
        for (profile, rc24_only) in profiles {
            if rc24_only == rc24 && !unchecked.contains(profile) && !derived.contains_key(&(name.to_owned(), profile)) {
                lines.push(format!("stale: {name}\t{profile}{}", if rc24 { ":rc24" } else { "" }));
            }
        }
    }
    lines
}

/// Asserts the rc24-marked entries of the macro list are exactly what the
/// rc24 legs derive beyond the SDK entries: every macro a leg defines is
/// listed for its profile, and every marked entry is defined by a leg.
fn assert_rc24_macros_exact(legs: &[Leg]) {
    let derived = derived_macros(legs);
    let profiles: BTreeSet<&str> = legs.iter().map(|leg| leg.profile).collect();
    let unchecked: BTreeSet<&str> = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"]
        .into_iter()
        .filter(|profile| !profiles.contains(profile))
        .collect();
    let mut lines = missing_macro_lines(&derived, true);
    lines.extend(stale_macro_lines(&derived, true, &unchecked));
    assert!(
        lines.is_empty(),
        "{} rc24 entries of compiler/cbackend/src/codegen/c_macros.txt differ from the rc24 legs' macros:\n{}",
        lines.len(),
        lines.join("\n")
    );
}

/// The macro list names `AvailMem` for both Amiga profiles, does not list a
/// macro only a header directory the unit never includes defines (`abs` on
/// host), and is sorted bytewise with known profiles only.
#[test]
fn should_list_header_macros_by_profile_when_the_macro_list_is_read() {
    let macros = committed_macros();
    let avail = macros
        .iter()
        .find(|(name, _)| *name == "AvailMem")
        .map(|(_, profiles)| profiles.clone())
        .unwrap_or_default();
    assert!(
        avail.get("hosted-amiga") == Some(&false) && avail.get("hosted-amiga-13") == Some(&false),
        "AvailMem must be listed for both Amiga profiles: {avail:?}"
    );
    assert!(
        !macros.iter().any(|(name, profiles)| *name == "abs" && profiles.contains_key("host")),
        "abs is not a host macro"
    );
    let names: Vec<&str> = macros.iter().map(|(name, _)| *name).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(names, sorted, "c_macros.txt must be sorted bytewise with each name once");
}

/// The macro list's unmarked entries are exactly what the SDK image's legs
/// derive: every macro of either kind a leg's unit defines, reserved-shaped
/// names included, is listed for the leg's profile unless it only renames a
/// declared function; and every unmarked entry is derived by some leg of its
/// profile, so a stale entry cannot reject a binding the headers no longer
/// own. Entries marked `:rc24` belong to the rc24 case.
///
/// The failure prints `missing: <name>\t<profile> (<legs>)` and
/// `stale: <name>\t<profile>` lines. A profile with an absent leg is not
/// checked for stale entries, since the absent leg may be the one that
/// defines them. Outside the SDK image (no `m68k-amigaos-gcc`) the host
/// compiler is not the image's pinned GCC, whose predefined macros the list
/// records, so the check is skipped there.
#[test]
fn should_list_every_header_macro_exactly_when_the_sdk_legs_preprocess_the_unit() {
    if !tool_available("m68k-amigaos-gcc") {
        eprintln!("skip: not the SDK image (m68k-amigaos-gcc is absent)");
        return;
    }
    let mut present = Vec::new();
    let mut incomplete = BTreeSet::new();
    for leg in sdk_legs() {
        if tool_available(&leg.compiler) {
            present.push(leg);
        } else {
            eprintln!("skip: {} ({} is absent)", leg.name, leg.compiler);
            incomplete.insert(leg.profile);
        }
    }
    let derived = derived_macros(&present);
    let mut lines = missing_macro_lines(&derived, false);
    lines.extend(stale_macro_lines(&derived, false, &incomplete));
    assert!(
        lines.is_empty(),
        "{} entries of compiler/cbackend/src/codegen/c_macros.txt differ from the SDK legs' macros:\n{}",
        lines.len(),
        lines.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Header declarations and GCC built-ins.
//
// A function prototype named like a typedef, an object, or an enumerator the
// unit's headers declare redeclares it as a different kind of symbol, and a
// prototype of a GCC built-in function with another type fails
// `-Werror=builtin-declaration-mismatch`. Both lists are data:
// `compiler/cbackend/src/codegen/c_decls.txt` and `compiler/cbackend/src/codegen/c_builtins.txt`,
// re-derived here by asking each GCC leg's own compiler about the emitted
// unit. vbcc is not GCC and is not judged.
// ---------------------------------------------------------------------------

/// The committed declaration list.
const C_DECLS: &str = include_str!("../cbackend/src/codegen/c_decls.txt");

/// The committed built-in list.
const C_BUILTINS: &str = include_str!("../cbackend/src/codegen/c_builtins.txt");

/// The C types an `ffi` prototype spells, whose GCC spelling each leg's
/// `@leg` line records.
const FFI_C_TYPES: [&str; 12] =
    ["APTR", "BOOL", "BYTE", "LONG", "UBYTE", "ULONG", "UWORD", "WORD", "char *", "double", "float", "void"];

/// Runs the leg's compiler on the emitted sample unit followed by `probe`,
/// in the C locale so diagnostics quote with ASCII, and returns its standard
/// error.
fn probe_unit(leg: &Leg, tag: &str, probe: &str) -> String {
    let scratch = ScratchDir::new(&format!("{tag}-{}", leg.name.replace(' ', "-")));
    let c_path = emit_sample(&scratch, leg.profile);
    let mut text = std::fs::read_to_string(&c_path).expect("read the emitted unit");
    text.push('\n');
    text.push_str(probe);
    let probe_path = scratch.path().join("probe.c");
    std::fs::write(&probe_path, text).expect("write the probe unit");
    let output = Command::new(&leg.compiler)
        .env("LC_ALL", "C")
        .args(&leg.flags)
        .args(["-fsyntax-only", "-fmax-errors=0"])
        .arg(&probe_path)
        .output()
        .unwrap_or_else(|err| panic!("{}: cannot run {}: {err}", leg.name, leg.compiler));
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The names between `'` quotes that a diagnostic line holds after `prefix`
/// and before `suffix`.
fn quoted_after<'text>(line: &'text str, prefix: &str, suffix: &str) -> Option<&'text str> {
    let start = line.find(prefix)? + prefix.len();
    let rest = &line[start..];
    let end = rest.find(suffix)?;
    Some(&rest[..end])
}

/// GCC's type string with no blank after a comma or an opening parenthesis
/// and none before a closing one, the form the built-in list records.
fn normalize_type(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch == ' ' && (out.ends_with(' ') || out.ends_with(',') || out.ends_with('(')) {
            continue;
        }
        if ch == ')' || ch == ',' {
            while out.ends_with(' ') {
                out.pop();
            }
        }
        out.push(ch);
    }
    out.trim().to_owned()
}

/// The typedefs, objects, and enumerators the leg's unit declares: each name
/// the declaration scan finds that is not a macro, kept when GCC reports a
/// function prototype of it as a different kind of symbol.
fn header_declarations(leg: &Leg) -> BTreeSet<String> {
    let extraction = extract(leg);
    let candidates: Vec<&String> = extraction
        .scanned
        .iter()
        .filter(|name| !extraction.macros.contains(*name) && !C_KEYWORDS.contains(&name.as_str()))
        .filter(|name| !PROGRAM_PREFIXES.iter().any(|prefix| name.starts_with(prefix)))
        .collect();
    let probe: String = candidates.iter().map(|name| format!("int {name}(void);\n")).collect();
    probe_unit(leg, "decls", &probe)
        .lines()
        .filter_map(|line| quoted_after(line, "error: '", "' redeclared as different kind of symbol"))
        .map(str::to_owned)
        .collect()
}

/// The built-in function names the leg's compiler knows: every
/// `__builtin_*` identifier in its `cc1`, and each one's library spelling.
fn builtin_candidates(leg: &Leg) -> BTreeSet<String> {
    let output = Command::new(&leg.compiler)
        .args(&leg.flags)
        .arg("-print-prog-name=cc1")
        .output()
        .unwrap_or_else(|err| panic!("{}: cannot run {}: {err}", leg.name, leg.compiler));
    let cc1 = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let bytes = std::fs::read(&cc1).unwrap_or_else(|err| panic!("{}: cannot read {cc1}: {err}", leg.name));
    let mut names = BTreeSet::new();
    let ident = |byte: u8| byte == b'_' || byte.is_ascii_alphanumeric();
    let mut index = 0;
    while let Some(found) = bytes[index..].windows(10).position(|window| window == b"__builtin_") {
        let start = index + found;
        let mut end = start + 10;
        while end < bytes.len() && ident(bytes[end]) {
            end += 1;
        }
        let preceded = start > 0 && ident(bytes[start - 1]);
        let terminated = end < bytes.len() && bytes[end] == 0;
        if !preceded && terminated && end > start + 10 {
            let name = String::from_utf8_lossy(&bytes[start..end]).into_owned();
            let library = name["__builtin_".len()..].to_owned();
            if library.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_') {
                names.insert(library);
            }
            names.insert(name);
        }
        index = end;
    }
    names
}

/// The GCC built-in functions the leg's unit does not declare, each with
/// GCC's normalized type: a prototype with more parameters than any built-in
/// takes makes GCC print the whole expected type for a built-in, and an
/// ordinary conflict for a function the headers declare.
fn leg_builtins(leg: &Leg) -> BTreeMap<String, String> {
    let macros = leg_macros(leg);
    let candidates: Vec<String> = builtin_candidates(leg)
        .into_iter()
        .filter(|name| !C_KEYWORDS.contains(&name.as_str()) && !macros.contains(name))
        .collect();
    let params = (0..10).map(|index| format!("struct __clb_{index} *")).collect::<Vec<_>>().join(", ");
    let probe: String = candidates.iter().map(|name| format!("void {name}({params});\n")).collect();
    let mut builtins = BTreeMap::new();
    for line in probe_unit(leg, "builtins", &probe).lines() {
        let Some(name) = quoted_after(line, "conflicting types for built-in function '", "'; expected '") else {
            continue;
        };
        let Some(ty) = quoted_after(line, "; expected '", "'") else {
            continue;
        };
        builtins.insert(name.to_owned(), normalize_type(ty));
    }
    builtins
}

/// The leg's GCC spelling of each `ffi` C type, from the type GCC names when
/// a declaration of that type conflicts with a later one.
fn leg_spellings(leg: &Leg) -> Vec<(&'static str, String)> {
    let probe: String = FFI_C_TYPES
        .iter()
        .enumerate()
        .filter(|(_, ty)| **ty != "void")
        .map(|(index, ty)| format!("extern {ty} __clspell_{index}; extern struct __clspell_tag_{index} __clspell_{index};\n"))
        .collect();
    let report = probe_unit(leg, "spellings", &probe);
    FFI_C_TYPES
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            if *ty == "void" {
                return (*ty, "void".to_owned());
            }
            let marker = format!("previous declaration of '__clspell_{index}' with type '");
            let line = report
                .lines()
                .find(|line| line.contains(&marker))
                .unwrap_or_else(|| panic!("{}: no spelling for `{ty}`:\n{report}", leg.name));
            let written = quoted_after(line, &marker, "'").expect("a quoted type");
            let spelled = quoted_after(line, "{aka '", "'").unwrap_or(written);
            (*ty, normalize_type(spelled))
        })
        .collect()
}

/// Every macro name the leg's `-dM` report of the emitted unit defines.
fn leg_macros(leg: &Leg) -> BTreeSet<String> {
    let scratch = ScratchDir::new(&format!("dm-{}", leg.name.replace(' ', "-")));
    let c_path = emit_sample(&scratch, leg.profile);
    run_compiler(leg, &["-E", "-dM"], &c_path)
        .lines()
        .filter_map(defined_name)
        .map(str::to_owned)
        .collect()
}

/// The legs whose lists are derived: the GCC legs. vbcc borrows only GCC's
/// preprocessor, so its unit is not judged.
fn gcc_legs(legs: Vec<Leg>) -> Vec<Leg> {
    legs.into_iter().filter(|leg| leg.aux_info).collect()
}

/// The name a leg carries in the built-in list: its table name with blanks
/// as `-`, so an rc24 leg reads `rc24-hosted-amiga`.
fn list_leg(leg: &Leg) -> String {
    leg.name.replace(' ', "-")
}

/// The committed declaration list: each name with its profile tokens
/// (`profile` or `profile:rc24`).
fn committed_decls() -> BTreeMap<String, BTreeSet<String>> {
    C_DECLS
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (name, profiles) = line
                .split_once('\t')
                .unwrap_or_else(|| panic!("c_decls.txt: `{line}` has no tab before its profiles"));
            (name.to_owned(), profiles.split(' ').map(str::to_owned).collect())
        })
        .collect()
}

/// The committed built-in list: the `@leg` lines (leg to its profile and
/// spellings) and each built-in's type per leg.
#[allow(clippy::type_complexity)]
fn committed_builtins() -> (BTreeMap<String, (String, String)>, BTreeMap<String, BTreeMap<String, String>>) {
    let mut legs = BTreeMap::new();
    let mut builtins: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for line in C_BUILTINS.lines().filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let first = fields.next().expect("a first field");
        if first == "@leg" {
            let leg = fields.next().expect("a leg name").to_owned();
            let profile = fields.next().expect("a leg profile").to_owned();
            let spellings: Vec<&str> = fields.collect();
            legs.insert(leg, (profile, spellings.join("\t")));
            continue;
        }
        let entry = builtins.entry(first.to_owned()).or_default();
        for group in fields {
            let (group_legs, ty) = group
                .split_once('=')
                .unwrap_or_else(|| panic!("c_builtins.txt: `{line}` has a group without `=`"));
            for leg in group_legs.split(',') {
                entry.insert(leg.to_owned(), ty.to_owned());
            }
        }
    }
    (legs, builtins)
}

/// Renders the declaration list in its committed form.
fn render_decls(decls: &BTreeMap<String, BTreeSet<String>>) -> String {
    decls
        .iter()
        .filter(|(_, profiles)| !profiles.is_empty())
        .map(|(name, profiles)| format!("{name}\t{}\n", profiles.iter().cloned().collect::<Vec<_>>().join(" ")))
        .collect()
}

/// Renders the built-in list in its committed form: the `@leg` lines, then
/// each built-in with its legs grouped by type.
fn render_builtins(
    legs: &BTreeMap<String, (String, String)>,
    builtins: &BTreeMap<String, BTreeMap<String, String>>,
) -> String {
    let mut text = String::new();
    for (leg, (profile, spellings)) in legs {
        text.push_str(&format!("@leg\t{leg}\t{profile}\t{spellings}\n"));
    }
    for (name, per_leg) in builtins {
        if per_leg.is_empty() {
            continue;
        }
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (leg, ty) in per_leg {
            groups.entry(ty.as_str()).or_default().push(leg.as_str());
        }
        let mut entries: Vec<String> = groups.iter().map(|(ty, legs)| format!("{}={ty}", legs.join(","))).collect();
        entries.sort();
        text.push_str(&format!("{name}\t{}\n", entries.join("\t")));
    }
    text
}

/// The declaration list with the entries `legs` derive replacing the
/// committed entries of the same toolchain (`rc24` marks the rc24 legs).
fn merged_decls(legs: &[Leg], rc24: bool) -> BTreeMap<String, BTreeSet<String>> {
    let mut merged = committed_decls();
    for profiles in merged.values_mut() {
        profiles.retain(|token| token.ends_with(":rc24") != rc24);
    }
    let mut derived: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for leg in legs {
        for name in header_declarations(leg) {
            derived.entry(name).or_default().insert(leg.profile);
        }
    }
    for (name, profiles) in derived {
        let entry = merged.entry(name).or_default();
        for profile in profiles {
            if !rc24 {
                entry.insert(profile.to_owned());
            } else if !entry.contains(profile) {
                entry.insert(format!("{profile}:rc24"));
            }
        }
    }
    if !rc24 {
        // An rc24 mark is only for a name the SDK legs do not declare.
        for profiles in merged.values_mut() {
            let plain: BTreeSet<String> = profiles.iter().filter(|token| !token.ends_with(":rc24")).cloned().collect();
            profiles.retain(|token| token.strip_suffix(":rc24").is_none_or(|profile| !plain.contains(profile)));
        }
    }
    merged.retain(|_, profiles| !profiles.is_empty());
    merged
}

/// The built-in list with the legs in `legs` re-derived and every other
/// committed leg kept.
#[allow(clippy::type_complexity)]
fn merged_builtins(legs: &[Leg]) -> (BTreeMap<String, (String, String)>, BTreeMap<String, BTreeMap<String, String>>) {
    let (mut leg_lines, mut builtins) = committed_builtins();
    let names: BTreeSet<String> = legs.iter().map(list_leg).collect();
    leg_lines.retain(|leg, _| !names.contains(leg));
    for per_leg in builtins.values_mut() {
        per_leg.retain(|leg, _| !names.contains(leg));
    }
    for leg in legs {
        let spellings: Vec<String> = leg_spellings(leg).into_iter().map(|(ty, gcc)| format!("{ty}={gcc}")).collect();
        leg_lines.insert(list_leg(leg), (leg.profile.to_owned(), spellings.join("\t")));
        for (name, ty) in leg_builtins(leg) {
            builtins.entry(name).or_default().insert(list_leg(leg), ty);
        }
    }
    builtins.retain(|_, per_leg| !per_leg.is_empty());
    (leg_lines, builtins)
}

/// Asserts a committed list equals its re-derived text. On a difference the
/// failure names the differing lines, and with `CLORRAINE_REGEN_DIR` set
/// the re-derived list is written there under `file`.
fn assert_list_exact(file: &str, committed: &str, derived: &str) {
    if committed == derived {
        return;
    }
    if let Some(dir) = std::env::var_os("CLORRAINE_REGEN_DIR") {
        let path = Path::new(&dir).join(file);
        std::fs::write(&path, derived).unwrap_or_else(|err| panic!("cannot write {}: {err}", path.display()));
    }
    let old: BTreeSet<&str> = committed.lines().collect();
    let new: BTreeSet<&str> = derived.lines().collect();
    let mut lines: Vec<String> = new.difference(&old).map(|line| format!("missing: {line}")).collect();
    lines.extend(old.difference(&new).map(|line| format!("stale: {line}")));
    panic!(
        "compiler/cbackend/src/codegen/{file} differs from the derived list in {} lines:\n{}",
        lines.len(),
        lines.into_iter().take(200).collect::<Vec<_>>().join("\n")
    );
}

/// The SDK legs to derive from, or `None` outside the SDK image, whose host
/// compiler is not the pinned GCC the lists record.
fn present_sdk_gcc_legs() -> Option<Vec<Leg>> {
    if !tool_available("m68k-amigaos-gcc") {
        eprintln!("skip: not the SDK image (m68k-amigaos-gcc is absent)");
        return None;
    }
    let legs = gcc_legs(sdk_legs());
    for leg in &legs {
        assert!(tool_available(&leg.compiler), "the SDK image lacks {}", leg.compiler);
    }
    Some(legs)
}

/// The declaration list's SDK entries are exactly the typedefs, objects, and
/// enumerators the SDK image's GCC legs declare in the emitted unit.
#[test]
fn should_list_every_header_declaration_exactly_when_the_sdk_legs_read_the_unit() {
    let Some(legs) = present_sdk_gcc_legs() else {
        return;
    };
    assert_list_exact("c_decls.txt", C_DECLS, &render_decls(&merged_decls(&legs, false)));
}

/// The built-in list's SDK legs are exactly the GCC built-ins each SDK GCC
/// leg's unit does not declare, with GCC's types and the leg's spellings.
#[test]
fn should_list_every_builtin_exactly_when_the_sdk_legs_read_the_unit() {
    let Some(legs) = present_sdk_gcc_legs() else {
        return;
    };
    let (leg_lines, builtins) = merged_builtins(&legs);
    assert_list_exact("c_builtins.txt", C_BUILTINS, &render_builtins(&leg_lines, &builtins));
}

/// The rc24 toolchain's hosted legs: their declarations beyond the SDK
/// entries carry `:rc24`, and their built-ins are listed under their own
/// legs. Runs only with `CLORRAINE_RC24_ROOT` set.
#[test]
fn should_list_rc24_declarations_and_builtins_when_the_rc24_root_is_given() {
    let Some(root) = std::env::var_os("CLORRAINE_RC24_ROOT") else {
        eprintln!("skip: CLORRAINE_RC24_ROOT is not set");
        return;
    };
    let legs = rc24_legs(Path::new(&root));
    for leg in &legs {
        assert!(tool_available(&leg.compiler), "CLORRAINE_RC24_ROOT is set, but {} does not run", leg.compiler);
    }
    assert_list_exact("c_decls.txt", C_DECLS, &render_decls(&merged_decls(&legs, true)));
    let (leg_lines, builtins) = merged_builtins(&legs);
    assert_list_exact("c_builtins.txt", C_BUILTINS, &render_builtins(&leg_lines, &builtins));
}

/// Both lists are sorted bytewise with each name once, name known profiles
/// and legs only, and hold the entries the checker's cases rely on.
#[test]
fn should_hold_sorted_known_entries_when_the_declaration_and_builtin_lists_are_read() {
    let profiles = ["host", "hosted-amiga", "hosted-amiga-13", "freestanding"];
    let names: Vec<&str> = C_DECLS.lines().map(|line| line.split('\t').next().unwrap_or(line)).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(names, sorted, "c_decls.txt must be sorted bytewise with each name once");
    for (name, tokens) in committed_decls() {
        for token in tokens {
            let profile = token.strip_suffix(":rc24").unwrap_or(&token);
            assert!(profiles.contains(&profile), "c_decls.txt: {name} names an unknown profile {token}");
        }
    }
    assert!(committed_decls().get("size_t").is_some_and(|tokens| tokens.contains("host")));
    let lines: Vec<&str> = C_BUILTINS.lines().collect();
    let mut sorted = lines.clone();
    sorted.sort_unstable();
    assert_eq!(lines, sorted, "c_builtins.txt must be sorted bytewise");
    let (legs, builtins) = committed_builtins();
    for (leg, (profile, _)) in &legs {
        assert!(profiles.contains(&profile.as_str()), "c_builtins.txt: leg {leg} names an unknown profile {profile}");
    }
    for (name, per_leg) in &builtins {
        for leg in per_leg.keys() {
            assert!(legs.contains_key(leg), "c_builtins.txt: {name} names an unknown leg {leg}");
        }
    }
    assert_eq!(
        builtins.get("sqrt").and_then(|per_leg| per_leg.get("host")).map(String::as_str),
        Some("double(double)")
    );
}
