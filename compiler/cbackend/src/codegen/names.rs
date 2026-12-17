//! C identifier spelling, escaping, and the reserved-name tables.

use std::collections::BTreeMap;

use clc_front::backend::ast::FuncDecl;
use clc_front::backend::profile::Profile;
use clc_front::backend::types::Ty;

/// Escapes text for the inside of a C string literal, without the quotes.
///
/// `#line` directives carry source paths, and a path may hold a backslash
/// (every Windows path), a double quote, or a control character. A backslash
/// and a double quote are escaped with a backslash; every byte below 0x20 and
/// 0x7F becomes a three-digit octal escape, so the next character can never
/// extend it. The C compilers read the emitted C with trigraphs enabled
/// (`-std=c99`), so every `?` that follows a `?` is written `\?` and a path
/// can never form a trigraph. All other bytes, including UTF-8 sequences, are
/// kept, so a plain path is written exactly as given.
///
/// ```ignore
/// assert_eq!(c_string_body("C:\\a\tb"), "C:\\\\a\\011b");
/// assert_eq!(c_string_body("a??=b"), "a?\\?=b");
/// ```
pub(crate) fn c_string_body(text: &str) -> String {
    let mut body = String::with_capacity(text.len());
    let mut after_question = false;
    for ch in text.chars() {
        match ch {
            '\\' => body.push_str("\\\\"),
            '"' => body.push_str("\\\""),
            '\u{0}'..='\u{1f}' | '\u{7f}' => body.push_str(&format!("\\{:03o}", ch as u32)),
            '?' if after_question => body.push_str("\\?"),
            other => body.push(other),
        }
        // Every `?` after a `?` is escaped, so no two `?` ever touch in the
        // output and a run like `???=` cannot leave a trigraph behind.
        after_question = ch == '?';
    }
    body
}

/// Applies a substitution to a type.
pub(super) fn substitute_in(ty: &Ty, subst: &BTreeMap<String, Ty>) -> Ty {
    clc_front::backend::types::substitute(ty, subst)
}

/// The type-parameter names of a declaration.
pub(super) fn type_param_names(decl: &FuncDecl) -> Vec<String> {
    decl.type_params.iter().map(|param| param.name.clone()).collect()
}

/// Turns a name into the bytes of a C identifier.
///
/// Every byte that cannot appear in an identifier, and a leading digit,
/// becomes `_`, so an IR spelling such as `give#0` becomes `give_0`. The
/// result is not checked against C's keywords or the unit's names; a source
/// name takes [`source_c_name`] for that. An empty name, which no source can
/// write, becomes `_0`, so the result is always an identifier.
pub(crate) fn sanitize_identifier(name: &str) -> String {
    let mut result = String::new();
    for (index, ch) in name.chars().enumerate() {
        let valid = ch == '_' || ch.is_ascii_alphanumeric();
        if !valid || (index == 0 && ch.is_ascii_digit()) {
            result.push('_');
        } else {
            result.push(ch);
        }
    }
    if result.is_empty() {
        return "_0".to_owned();
    }
    result
}

/// The first of `base`, `base_1`, `base_2`, … that `taken` does not hold.
///
/// For a source name (`source` true) the counter also steps over a C keyword
/// or a listed unit name, so a de-duplicated source spelling never lands on a
/// header name. `base` itself is never such a name: an escaped spelling is
/// kept apart from the list by the list's own invariant.
pub(super) fn first_free_spelling(base: String, taken: impl Fn(&str) -> bool, source: bool) -> String {
    let mut candidate = base.clone();
    let mut counter = 1;
    while taken(&candidate) || (source && counter_must_skip(&candidate)) {
        candidate = format!("{base}_{counter}");
        counter += 1;
    }
    candidate
}

/// The C spelling of a name the program wrote: a local, a parameter, a struct
/// field, or a captured binding.
///
/// The name is sanitized and then escaped with [`escape_c_name`], so a name C
/// or the unit's headers would read differently gets the stable `_0` suffix
/// and every other name keeps its source spelling.
pub(crate) fn source_c_name(name: &str) -> String {
    escape_c_name(&sanitize_identifier(name))
}

/// The C spelling of a member: a struct field or a closure environment's
/// capture field.
///
/// Every place that writes a member name after `.` or `->`, or as the field
/// of `offsetof`, spells it here, so a struct definition and every access to
/// it agree without knowing the struct's type. The spelling is the escaped
/// source name and takes no counter: member names are unique within their
/// struct, and the escape is injective. The members of the runtime's own
/// structs (a view's `ptr` and `len`, a callable's `fn` and `env`) are in no
/// escape class, so they pass through unchanged.
pub(crate) fn member_c_name(name: &str) -> String {
    source_c_name(name)
}

/// A dotted member path (`a.b.c`) with every segment spelled by
/// [`member_c_name`].
pub(crate) fn member_path<'s>(segments: impl IntoIterator<Item = &'s str>) -> String {
    segments
        .into_iter()
        .map(member_c_name)
        .collect::<Vec<_>>()
        .join(".")
}

/// The escaped spelling of a C identifier.
///
/// A name is escaped when it, or the name left after removing one or more
/// trailing `_<digits>` groups, is a C keyword, an identifier C reserves for
/// the implementation, or a name the emitted unit's headers and runtime
/// define or declare (the committed list). An escaped name gains `_0`; every
/// other name is returned unchanged.
///
/// The rule is injective. Appending a fixed suffix is injective, and an
/// escaped result is itself escaped-shaped (its root is the escaped name), so
/// it can never equal a name that is kept. `_0` also stays apart from the
/// uniqueness counter, which starts at `_1`. The empty name, which no source
/// can write, is `_0`.
///
/// So `count` stays `count`, `int` becomes `int_0`, `int_0` becomes
/// `int_0_0`, `EOF_2` becomes `EOF_2_0`, `__LINE__` becomes `__LINE___0`, and
/// the empty name becomes `_0`.
pub fn escape_c_name(name: &str) -> String {
    if name.is_empty() {
        return "_0".to_owned();
    }
    if is_escaped_shape(name) {
        format!("{name}_0")
    } else {
        name.to_owned()
    }
}

/// True when `name`, or `name` with one or more trailing `_<digits>` groups
/// removed, is in one of the three escape classes.
///
/// The stripped roots matter because a counter or an escape suffix appends a
/// `_<digits>` group: `EOF_2` must be escaped as well, or a source `EOF_2`
/// could meet the counter's second spelling of a source `EOF`.
fn is_escaped_shape(name: &str) -> bool {
    let mut root = name;
    loop {
        if in_escape_class(root) {
            return true;
        }
        match strip_digit_group(root) {
            Some(shorter) => root = shorter,
            None => return false,
        }
    }
}

/// `name` without its last `_<digits>` group, when it ends in one and keeps a
/// non-empty root.
fn strip_digit_group(name: &str) -> Option<&str> {
    let digits = name.len() - name.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let root = name[..name.len() - digits].strip_suffix('_')?;
    (!root.is_empty()).then_some(root)
}

/// True for a name in one of the three escape classes: a C keyword, an
/// identifier C reserves for the implementation, or a listed unit name.
fn in_escape_class(name: &str) -> bool {
    is_c_keyword(name) || is_reserved_identifier(name) || is_listed_c_name(name)
}

/// True for a candidate the uniqueness counter must step over: a C keyword or
/// a listed unit name, so a counter spelling never lands on a header name.
///
/// A reserved-shaped candidate is not stepped over. Every spelling built on a
/// reserved name keeps that shape (`__LINE___0`, `__LINE___0_1`), so skipping
/// it would never end; the escape accepts the same shape for the same reason.
fn counter_must_skip(name: &str) -> bool {
    is_c_keyword(name) || is_listed_c_name(name)
}

/// True for a C99 keyword, or `bool`, which every leg's `<stdbool.h>` defines
/// as a macro.
fn is_c_keyword(name: &str) -> bool {
    matches!(
        name,
        "auto" | "break" | "case" | "char" | "const" | "continue" | "default" | "do" | "double"
            | "else" | "enum" | "extern" | "float" | "for" | "goto" | "if" | "inline" | "int"
            | "long" | "register" | "restrict" | "return" | "short" | "signed" | "sizeof"
            | "static" | "struct" | "switch" | "typedef" | "union" | "unsigned" | "void"
            | "volatile" | "while" | "_Bool" | "_Complex" | "_Imaginary" | "bool"
    )
}

/// True for an identifier C99 §7.1.3 reserves for the implementation: one
/// that begins with `__`, or with `_` and an upper-case letter.
///
/// The shape covers `_Pragma`, `__func__`, `__LINE__`, GCC's
/// `__attribute__`, and vbcc's `__chip`, none of which a header lists.
fn is_reserved_identifier(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with("__")
        || (bytes.first() == Some(&b'_') && bytes.get(1).is_some_and(u8::is_ascii_uppercase))
}

/// The helpers the emitter writes into every unit's prelude, whatever the
/// program uses.
pub(super) const FIXED_PRELUDE_HELPERS: [&str; 5] = [
    "cl_str",
    "cl_string_view",
    "cl_zero_ClStr",
    "cl_string_ptr",
    "cl_string_len",
];

/// The prefixes of the generated helper families: Box allocation and drop
/// helpers per element key, struct and fixed-array drop helpers per type key,
/// zero helpers per struct and slice, lifted lambdas and their
/// specializations, and the hook support.
pub(super) const GENERATED_HELPER_FAMILIES: [&str; 7] = [
    "cl_box_alloc__",
    "cl_box_drop__",
    "cl_drop__",
    "cl_drop_arr__",
    "cl_zero_Cl",
    "cl_lambda_",
    "cl_hook_",
];

/// The help of an `ffi` clash with the runtime or an embedded module.
pub(super) const RUNTIME_CLASH_HELP: &str =
    "the runtime or an embedded module already declares this C symbol; import the standard-library module instead";

/// The help of an `ffi` clash with a symbol the compiler generates.
pub(super) const GENERATED_CLASH_HELP: &str = "the compiler generates a C symbol of this name for this program (a generic instance or a generated helper), so a C function of this name cannot be bound";

/// The help of an `ffi` binding whose name the target's headers define as a
/// macro.
pub(super) const HEADER_MACRO_HELP: &str = "the target's C headers define this name as a macro, so it cannot be bound with ffi; call it through a standard-library module or a runtime helper";

/// The help of an `ffi` binding whose name the target's headers declare as
/// a typedef, an object, or an enumerator.
pub(super) const HEADER_DECLARATION_HELP: &str = "the target's C headers declare this name as a type, an object, or a constant, so no C function can have it and it cannot be bound with ffi; bind a differently named C wrapper";

/// The help of an `ffi` binding to a built-in function of the target's C
/// compiler with another type.
pub(super) const BUILTIN_MISMATCH_HELP: &str = "the target's C compiler has a built-in function of this name with another type, so this prototype does not build; declare the binding with the built-in's own parameter and return types, or bind a differently named C wrapper";

/// The help of an `ffi` binding whose name the target's C compiler reserves.
pub(super) const RESERVED_WORD_HELP: &str = "the target's C compiler reserves this name for a keyword or a built-in name, so no C function can have it and it cannot be bound with ffi";

/// The words the pinned C compilers reserve beyond the C99 keywords, in byte
/// order: the C11 and later keywords, GCC's extension keywords, built-in type
/// names, and the names its preprocessor defines without a `#define`
/// (`__LINE__`, `__has_include`). Each one makes `extern int NAME(void);`
/// fail to compile on some compile leg, or a strict build reject it: a type
/// keyword such as `_Alignas` declares nothing, and `__VA_ARGS__` may appear
/// only inside a variadic macro. A newer GCC may add words.
const RESERVED_WORDS: &[&str] = &[
    "_Alignas", "_Alignof", "_Atomic", "_BitInt", "_Countof", "_Decimal128", "_Decimal32",
    "_Decimal64", "_Decimal64x", "_Float128", "_Float128x", "_Float16", "_Float32", "_Float32x", "_Float64",
    "_Float64x", "_Generic", "_Maxof", "_Minof", "_Noreturn", "_Pragma", "_Static_assert",
    "_Thread_local", "__BASE_FILE__", "__COUNTER__", "__DATE__", "__FILE_NAME__", "__FILE__",
    "__FUNCTION__", "__GIMPLE", "__INCLUDE_LEVEL__", "__LINE__", "__PHI", "__PRETTY_FUNCTION__",
    "__RTL", "__TIMESTAMP__", "__TIME__", "__VA_ARGS__", "__VA_OPT__", "__alignof", "__alignof__", "__asm", "__asm__",
    "__attribute", "__attribute__", "__auto_type", "__bf16", "__builtin_assoc_barrier",
    "__builtin_call_with_static_chain", "__builtin_choose_expr", "__builtin_complex",
    "__builtin_convertvector", "__builtin_counted_by_ref", "__builtin_has_attribute",
    "__builtin_ms_va_list", "__builtin_offsetof", "__builtin_shuffle", "__builtin_shufflevector",
    "__builtin_stdc_bit_ceil", "__builtin_stdc_bit_floor", "__builtin_stdc_bit_width",
    "__builtin_stdc_count_ones", "__builtin_stdc_count_zeros", "__builtin_stdc_first_leading_one",
    "__builtin_stdc_first_leading_zero", "__builtin_stdc_first_trailing_one",
    "__builtin_stdc_first_trailing_zero", "__builtin_stdc_has_single_bit",
    "__builtin_stdc_leading_ones", "__builtin_stdc_leading_zeros", "__builtin_stdc_rotate_left",
    "__builtin_stdc_rotate_right", "__builtin_stdc_trailing_ones", "__builtin_stdc_trailing_zeros",
    "__builtin_sysv_va_list", "__builtin_tgmath", "__builtin_types_compatible_p",
    "__builtin_va_arg", "__builtin_va_list", "__complex", "__complex__", "__const", "__const__",
    "__extension__", "__float128", "__float80", "__func__", "__has_attribute", "__has_builtin",
    "__has_c_attribute", "__has_cpp_attribute", "__has_embed", "__has_extension", "__has_feature",
    "__has_include", "__has_include_next", "__imag", "__imag__", "__inline", "__inline__",
    "__int128", "__int128_t", "__label__", "__null", "__real", "__real__", "__restrict",
    "__restrict__", "__signed", "__signed__", "__thread", "__transaction_atomic",
    "__transaction_cancel", "__transaction_relaxed", "__typeof", "__typeof__", "__typeof_unqual",
    "__typeof_unqual__", "__uint128_t", "__volatile", "__volatile__",
];

/// The words the hosted-amiga profile's vbcc compiler reserves beyond
/// [`RESERVED_WORDS`], in byte order: its storage, register, and calling
/// keywords, and the few built-in names its compiler declares itself
/// (`__ctype_b_loc`). Each one makes `extern int NAME(void);` fail on vbcc;
/// GCC's legs accept them as ordinary names.
const VBCC_RESERVED_WORDS: &[&str] = &[
    "__alwaysreturn", "__amigainterrupt", "__attr", "__chip", "__ctype_b_loc", "__entry", "__far",
    "__fp0ret", "__interrupt", "__mask", "__modsint64_020", "__near", "__noinline", "__noreturn",
    "__nosidefx", "__oldvlasp", "__readsmem", "__reg", "__regargs", "__regsused", "__saveds",
    "__section", "__stack", "__stack2", "__stdargs", "__str", "__varsmodified", "__varsused",
    "__vattr", "__vbccargs", "__writesmem",
];

/// True when a compile leg of `profile` reserves `name`, so a C function of
/// that name cannot be declared: a C99 keyword, a word every GCC leg's
/// compiler may reserve, or on `hosted-amiga` a vbcc keyword.
pub(super) fn is_reserved_word(name: &str, profile: Profile) -> bool {
    is_c_keyword(name)
        || RESERVED_WORDS.binary_search(&name).is_ok()
        || (profile == Profile::HostedAmiga && VBCC_RESERVED_WORDS.binary_search(&name).is_ok())
}

/// The macros of both kinds the emitted unit's headers define, one per line
/// in byte order, each followed by a tab and the space-separated profiles
/// whose compile legs define it. A profile written `profile:rc24` is one only
/// the rc24 product toolchain's legs of that profile define, which marks
/// where the list is re-derived, not what it means here. An object-like
/// macro that only renames a function the same leg declares is left out,
/// because a binding of its name still reaches that function.
const C_MACROS: &str = include_str!("c_macros.txt");

/// True when a compile leg of `profile` defines `name` as a macro, which
/// would expand an `ffi` prototype of that name.
///
/// A macro breaks only the units of the profiles whose headers define it, so
/// a name listed for the Amiga profiles alone stays bindable on `host`.
pub(super) fn is_header_macro(name: &str, profile: Profile) -> bool {
    listed_macro_profiles(name).is_some_and(|profiles| {
        profiles
            .split(' ')
            .any(|listed| listed.split_once(':').map_or(listed, |(listed, _)| listed) == profile.name())
    })
}

/// The typedef, object, and enumerator names the emitted unit's headers
/// declare at file scope, one per line in byte order, each followed by a tab
/// and the space-separated profiles whose compile legs declare it (a
/// `profile:rc24` entry is one only the rc24 product toolchain declares). A
/// function of such a name redeclares it as a different kind of symbol.
const C_DECLS: &str = include_str!("c_decls.txt");

/// The GCC built-in functions each compile leg's unit does not declare, with
/// GCC's own type for each. The `@leg` lines come first: each names a leg,
/// its profile, and the leg's spelling of every C type an `ffi` prototype
/// uses. Every other line is a built-in's name followed by one
/// `leg=type` entry per leg that has it. A type is written as GCC prints it,
/// with no space after a comma or a parenthesis.
const C_BUILTINS: &str = include_str!("c_builtins.txt");

/// True when a compile leg of `profile` declares `name` as a typedef, an
/// object, or an enumerator, so a function prototype of that name does not
/// build.
pub(super) fn is_header_declaration(name: &str, profile: Profile) -> bool {
    listed_entry(C_DECLS, name).is_some_and(|profiles| {
        profiles
            .split(' ')
            .any(|listed| listed.split_once(':').map_or(listed, |(listed, _)| listed) == profile.name())
    })
}

/// True when a GCC compile leg of `profile` has a built-in function `name`
/// whose type differs from the prototype `returns(params)`, spelled with the
/// `ffi` ABI typedefs. GCC rejects such a declaration under
/// `-Werror=builtin-declaration-mismatch`; a declaration with GCC's own type
/// builds, so it stays bindable. A part with no spelling on a leg (a struct,
/// a function pointer) counts as different.
pub(super) fn mismatches_builtin(name: &str, returns: &str, params: &[String], profile: Profile) -> bool {
    let Some(entries) = listed_entry(C_BUILTINS, name) else {
        return false;
    };
    for entry in entries.split('\t') {
        let Some((legs, expected)) = entry.split_once('=') else {
            continue;
        };
        for leg in legs.split(',') {
            let Some(spellings) = builtin_leg(leg, profile) else {
                continue;
            };
            if spelled_type(spellings, returns, params).as_deref() != Some(expected) {
                return true;
            }
        }
    }
    false
}

/// The prototype `returns(params)` in a leg's GCC spelling, or `None` when
/// a part has no spelling on that leg.
fn spelled_type(spellings: &str, returns: &str, params: &[String]) -> Option<String> {
    let spell = |c_type: &str| {
        spellings
            .split('\t')
            .find_map(|pair| pair.split_once('=').filter(|(abi, _)| *abi == c_type).map(|(_, gcc)| gcc))
    };
    let returns = spell(returns)?;
    let spelled: Option<Vec<&str>> = params.iter().map(|param| spell(param)).collect();
    let spelled = spelled?;
    let params = if spelled.is_empty() { "void".to_owned() } else { spelled.join(",") };
    Some(format!("{returns}({params})"))
}

/// The type spellings of the GCC leg `leg` when it compiles `profile`'s
/// units, from its `@leg` line.
fn builtin_leg(leg: &str, profile: Profile) -> Option<&'static str> {
    C_BUILTINS.lines().take_while(|line| line.starts_with('@')).find_map(|line| {
        let mut fields = line.splitn(4, '\t');
        let (_, name, leg_profile, spellings) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
        (name == leg && leg_profile == profile.name()).then_some(spellings)
    })
}

/// The profiles the macro list names for `name`, when it lists the name.
fn listed_macro_profiles(name: &str) -> Option<&'static str> {
    listed_entry(C_MACROS, name)
}

/// The text after the first tab of the line of `list` whose first field is
/// `name`, when the list has one.
///
/// Each list is sorted by name, so the embedded text is binary-searched in
/// place by line, as [`is_listed_c_name`] searches the name list: a lookup
/// parses and allocates nothing.
fn listed_entry(list: &'static str, name: &str) -> Option<&'static str> {
    let text = list.as_bytes();
    let key = name.as_bytes();
    // Every line that starts before `low` sorts below `name`; every line that
    // starts at or after `high` sorts above it.
    let (mut low, mut high) = (0, text.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let start = text[low..middle]
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(low, |index| low + index + 1);
        let end = text[start..high]
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(high, |index| start + index);
        let line = text[start..end].strip_suffix(b"\r").unwrap_or(&text[start..end]);
        let listed = line.split(|&byte| byte == b'\t').next().unwrap_or(line);
        match listed.cmp(key) {
            std::cmp::Ordering::Equal if !listed.is_empty() => {
                let (_, profiles) = list[start..end].trim_end_matches('\r').split_once('\t')?;
                return Some(profiles);
            }
            std::cmp::Ordering::Equal | std::cmp::Ordering::Less => low = (end + 1).min(high),
            std::cmp::Ordering::Greater => high = start,
        }
    }
    None
}

/// The names the emitted unit's headers and runtime define or declare at file
/// scope on any supported toolchain: macros of both kinds, typedefs,
/// functions, objects, and enumerators, one per line in byte order.
const C_NAMES: &str = include_str!("c_names.txt");

/// True for a name in the committed list of unit names.
///
/// The list is sorted by bytes, so the embedded text is binary-searched in
/// place by line: nothing is parsed or allocated when the compiler starts,
/// which would otherwise cost every compile a split of the whole list.
fn is_listed_c_name(name: &str) -> bool {
    let text = C_NAMES.as_bytes();
    let name = name.as_bytes();
    // Every line that starts before `low` sorts below `name`; every line that
    // starts at or after `high` sorts above it.
    let (mut low, mut high) = (0, text.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let start = text[low..middle]
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(low, |index| low + index + 1);
        let end = text[start..high]
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(high, |index| start + index);
        let line = text[start..end].strip_suffix(b"\r").unwrap_or(&text[start..end]);
        match line.cmp(name) {
            std::cmp::Ordering::Equal => return !line.is_empty(),
            std::cmp::Ordering::Less => low = (end + 1).min(high),
            std::cmp::Ordering::Greater => high = start,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_reserved_word_tables_are_sorted_unique_and_disjoint() {
        for table in [RESERVED_WORDS, VBCC_RESERVED_WORDS] {
            assert!(
                table.windows(2).all(|pair| pair[0].as_bytes() < pair[1].as_bytes()),
                "a reserved-word table is not in strict byte order"
            );
        }
        for word in VBCC_RESERVED_WORDS {
            assert!(RESERVED_WORDS.binary_search(word).is_err(), "{word} is in both tables");
        }
        for word in RESERVED_WORDS.iter().chain(VBCC_RESERVED_WORDS) {
            assert!(!is_c_keyword(word), "{word} is a C99 keyword, which is_c_keyword covers");
        }
    }

    #[test]
    fn a_vbcc_word_is_reserved_on_hosted_amiga_only() {
        assert!(is_reserved_word("__reg", Profile::HostedAmiga));
        for profile in [Profile::Host, Profile::HostedAmiga13, Profile::Freestanding] {
            assert!(!is_reserved_word("__reg", profile), "{profile:?}");
            assert!(is_reserved_word("_Alignof", profile), "{profile:?}");
            assert!(is_reserved_word("inline", profile), "{profile:?}");
        }
        assert!(!is_reserved_word("strlen", Profile::Host));
    }

    #[test]
    fn the_macro_lookup_finds_every_listed_name_and_no_other() {
        for line in C_MACROS.lines() {
            let (name, profiles) = line.split_once('\t').expect("a tab before the profiles");
            assert_eq!(listed_macro_profiles(name), Some(profiles), "{name}");
        }
        for name in ["", "A", "zzzz_not_a_macro", "EOFX", "EO"] {
            assert_eq!(listed_macro_profiles(name), None, "{name}");
        }
        assert!(is_header_macro("EOF", Profile::Host));
        assert!(!is_header_macro("EOF", Profile::Freestanding));
        assert!(is_header_macro("MEMF_ANY", Profile::HostedAmiga));
        assert!(!is_header_macro("MEMF_ANY", Profile::Host));
        // A macro only the rc24 toolchain's headers define is listed for the
        // profile all the same.
        assert!(is_header_macro("FOPEN_MAX", Profile::HostedAmiga13));
        assert!(!is_header_macro("FOPEN_MAX", Profile::Freestanding));
    }

    #[test]
    fn escaped_names_keep_or_suffix_as_documented() {
        assert_eq!(escape_c_name("count"), "count");
        assert_eq!(escape_c_name("int"), "int_0");
        assert_eq!(escape_c_name("int_0"), "int_0_0");
        assert_eq!(escape_c_name("EOF_2"), "EOF_2_0");
        assert_eq!(escape_c_name("__LINE__"), "__LINE___0");
        assert_eq!(escape_c_name(""), "_0");
    }

    #[test]
    fn identifiers_are_sanitized_for_c() {
        assert_eq!(sanitize_identifier("value"), "value");
        assert_eq!(sanitize_identifier("_tmp"), "_tmp");
        assert_eq!(sanitize_identifier("2fast"), "_fast");
        assert_eq!(sanitize_identifier("a-b"), "a_b");
    }

    #[test]
    fn c_keywords_receive_a_stable_suffix() {
        assert_eq!(source_c_name("int"), "int_0");
        assert_eq!(source_c_name("return"), "return_0");
        assert_eq!(source_c_name("while"), "while_0");
        // Sanitizing only replaces bytes; the keyword check belongs to the
        // source-name spelling.
        assert_eq!(sanitize_identifier("int"), "int");
    }

    #[test]
    fn an_empty_name_still_yields_a_valid_identifier() {
        assert_eq!(sanitize_identifier(""), "_0");
        assert_eq!(source_c_name(""), "_0");
    }

    #[test]
    fn the_in_place_search_finds_exactly_the_listed_names() {
        let listed: BTreeSet<&str> = C_NAMES.lines().collect();
        assert!(listed.len() > 1000, "the list is read whole");
        for name in &listed {
            assert!(is_listed_c_name(name), "{name} is listed");
            for neighbour in [format!("{name}_"), format!("_{name}"), name[..name.len() - 1].to_owned()] {
                assert_eq!(
                    is_listed_c_name(&neighbour),
                    listed.contains(neighbour.as_str()),
                    "{neighbour:?} beside {name}"
                );
            }
        }
        assert!(!is_listed_c_name(""));
        assert!(!is_listed_c_name("\u{1}"));
        assert!(!is_listed_c_name("\u{7f}"));
    }

    #[test]
    fn the_source_counter_steps_over_listed_names() {
        // `DAY` is kept, but `DAY_1` through `DAY_7` are header macros, so a
        // second source `DAY` in one function must not be spelled `DAY_1`.
        assert!(is_listed_c_name("DAY_1") && is_listed_c_name("DAY_7"));
        assert!(!is_listed_c_name("DAY") && !is_listed_c_name("DAY_8"));
        let taken = |candidate: &str| candidate == "DAY";
        assert_eq!(first_free_spelling("DAY".to_owned(), taken, true), "DAY_8");
        // A generated name keeps the plain counter.
        assert_eq!(first_free_spelling("DAY".to_owned(), taken, false), "DAY_1");
        // A reserved-shaped base is accepted as is, so the loop ends.
        let reserved = |candidate: &str| candidate == "__LINE___0";
        assert_eq!(
            first_free_spelling("__LINE___0".to_owned(), reserved, true),
            "__LINE___0_1"
        );
    }
}
