//! C identifier and type-name spellings.
//!
//! Every identifier and type name in a tree is a [`CIdent`] or a
//! [`CTypeName`], whose constructors name the kind of spelling they produce
//! instead of accepting arbitrary text. Source spellings are sanitized and
//! escaped so they cannot meet a C keyword or a name the unit's headers
//! define; names the compiler generates keep their fixed prefixes and only
//! take a counter when a collision is possible.

use super::super::names::{first_free_spelling, member_c_name, sanitize_identifier, source_c_name};
use super::super::types::mangle_module;

/// An identifier as it appears in the emitted C.
///
/// The wrapped text is private: constructors are the only way to make one, so
/// every spelling in the unit states what it is (a source local, a generated
/// temporary, a user symbol, a runtime name, an `ffi` name) and carries that
/// kind's escaping and collision rules.
///
/// # Example
///
/// ```ignore
/// let local = CIdent::source_local("count", |_| false);
/// assert_eq!(local.as_str(), "count");
/// ```
#[derive(Clone, Debug)]
pub struct CIdent(String);

impl CIdent {
    /// The spelled identifier.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::temp(2).as_str(), "__cl_tmp2");
    /// ```
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A spelling that is finished already, from a part of the emitter that
    /// builds no nodes.
    pub(in crate::codegen) fn verbatim(text: &str) -> Self {
        CIdent(text.to_owned())
    }

    /// A local or parameter the program wrote.
    ///
    /// The name is sanitized and escaped for C first, so a keyword or a name
    /// the unit's headers define keeps its stable `_0` suffix. It then takes
    /// the lowest `_<n>` counter that is neither taken nor a C keyword or
    /// listed header name, so a second source spelling can never land on one.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::source_local("int", |_| false).as_str(), "int_0");
    /// let taken = |name: &str| name == "x";
    /// assert_eq!(CIdent::source_local("x", taken).as_str(), "x_1");
    /// ```
    pub fn source_local(name: &str, taken: impl Fn(&str) -> bool) -> Self {
        CIdent(first_free_spelling(source_c_name(name), taken, true))
    }

    /// A local the compiler generates.
    ///
    /// The name is sanitized only: its spelling is fixed by the emitter, so it
    /// is not escaped against C keywords or header names. A collision with a
    /// name the function already uses takes the plain `_<n>` counter.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::generated("__cl_save", |_| false).as_str(), "__cl_save");
    /// let taken = |name: &str| name == "__cl_save";
    /// assert_eq!(CIdent::generated("__cl_save", taken).as_str(), "__cl_save_1");
    /// ```
    pub fn generated(name: &str, taken: impl Fn(&str) -> bool) -> Self {
        CIdent(first_free_spelling(sanitize_identifier(name), taken, false))
    }

    /// A struct field or capture field after `.`, `->` or in `offsetof`.
    ///
    /// Member names take the source escape and never a counter: they are
    /// unique within their struct and the escape is injective, so a struct
    /// definition and every access to it agree without knowing the type.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::member("int").as_str(), "int_0");
    /// ```
    pub fn member(name: &str) -> Self {
        CIdent(member_c_name(name))
    }

    /// The compiler temporary with the given index: `__cl_tmp<index>`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::temp(12).as_str(), "__cl_tmp12");
    /// ```
    pub fn temp(index: usize) -> Self {
        CIdent(format!("__cl_tmp{index}"))
    }

    /// A parameter or local the emitter numbers by its position, such as the
    /// parameters `p0`, `p1` of a hook wrapper.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::numbered("p", 1).as_str(), "p1");
    /// ```
    pub fn numbered(prefix: &'static str, index: usize) -> Self {
        CIdent(format!("{prefix}{index}"))
    }

    /// The constant table with the given number: `__cl_ctmpl_<number>`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::constant_table(3).as_str(), "__cl_ctmpl_3");
    /// ```
    pub fn constant_table(number: usize) -> Self {
        CIdent(format!("__cl_ctmpl_{number}"))
    }

    /// The cleanup ladder label with the given number: `__cl_c<number>`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::cleanup_label(3).as_str(), "__cl_c3");
    /// ```
    pub fn cleanup_label(number: usize) -> Self {
        CIdent(format!("__cl_c{number}"))
    }

    /// A block label: `__cl_b<block>`, or `__cl_b<block>__<copy>` for a
    /// deferred copy that needs its own namespace.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::block_label(4, None).as_str(), "__cl_b4");
    /// assert_eq!(CIdent::block_label(4, Some(2)).as_str(), "__cl_b4__2");
    /// ```
    pub fn block_label(block: usize, copy: Option<u32>) -> Self {
        match copy {
            Some(copy) => CIdent(format!("__cl_b{block}__{copy}")),
            None => CIdent(format!("__cl_b{block}")),
        }
    }

    /// The C symbol of a module-level user function or binding.
    ///
    /// The ordinary spelling is `cl_<module>_<name>`, with the dots of a
    /// dotted module path written as underscores. When `reserved` says the
    /// base spelling collides with a runtime or generated symbol, the symbol
    /// becomes `<base>__user`; a `_` is appended while `taken` reports that
    /// candidate is already in use, so two renamed symbols cannot meet.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(
    ///     CIdent::user_symbol("Demo.Copy", "run", |_| false, |_| false).as_str(),
    ///     "cl_Demo_Copy_run"
    /// );
    /// ```
    pub fn user_symbol(
        module: &str,
        name: &str,
        reserved: impl Fn(&str) -> bool,
        taken: impl Fn(&str) -> bool,
    ) -> Self {
        renamed_symbol(format!("cl_{}_{name}", mangle_module(module)), &reserved, &taken)
    }

    /// The C symbol of a generic function instance: `cl_<function>__<instance>`.
    ///
    /// The suffix rule is the one [`CIdent::user_symbol`] uses: when
    /// `reserved` holds for the base, the symbol becomes `<base>__user`, and a
    /// `_` is appended while `taken` holds for the candidate.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(
    ///     CIdent::instance_symbol("get", "i32", |_| false, |_| false).as_str(),
    ///     "cl_get__i32"
    /// );
    /// ```
    pub fn instance_symbol(
        function: &str,
        instance: &str,
        reserved: impl Fn(&str) -> bool,
        taken: impl Fn(&str) -> bool,
    ) -> Self {
        renamed_symbol(format!("cl_{function}__{instance}"), &reserved, &taken)
    }

    /// A lifted lambda function: `cl_lambda_<site>`, suffixed with
    /// `__<instance>` when the lambda lives in a specialized generic instance.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::lambda(4, None).as_str(), "cl_lambda_4");
    /// assert_eq!(CIdent::lambda(4, Some("i32")).as_str(), "cl_lambda_4__i32");
    /// ```
    pub fn lambda(site: usize, instance: Option<&str>) -> Self {
        match instance {
            Some(instance) => CIdent(format!("cl_lambda_{site}__{instance}")),
            None => CIdent(format!("cl_lambda_{site}")),
        }
    }

    /// The struct tag of a capturing lambda's environment: `ClEnv_<site>`,
    /// suffixed with `__<instance>` for a specialized generic instance.
    ///
    /// The tag is spelled like the `ClEnv_…` type it names; wrap it in
    /// [`CTypeName::tagged`] to spell `struct ClEnv_…`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::environment(4, None).as_str(), "ClEnv_4");
    /// assert_eq!(CIdent::environment(4, Some("i32")).as_str(), "ClEnv_4__i32");
    /// ```
    pub fn environment(site: usize, instance: Option<&str>) -> Self {
        match instance {
            Some(instance) => CIdent(format!("ClEnv_{site}__{instance}")),
            None => CIdent(format!("ClEnv_{site}")),
        }
    }

    /// The trampoline function of a hook callback: `cl_hooktramp_<hook>`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::hook_trampoline(0).as_str(), "cl_hooktramp_0");
    /// ```
    pub fn hook_trampoline(hook: usize) -> Self {
        CIdent(format!("cl_hooktramp_{hook}"))
    }

    /// The wrapper function of a hook callback: `cl_hookwrap_<hook>`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::hook_wrapper(2).as_str(), "cl_hookwrap_2");
    /// ```
    pub fn hook_wrapper(hook: usize) -> Self {
        CIdent(format!("cl_hookwrap_{hook}"))
    }

    /// The C symbol of one of the helpers the emitter generates.
    ///
    /// Every family keeps the prefix the emitted C uses for the helper, so the
    /// helper inventory, its prototypes and its calls agree by construction.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::helper(Helper::ZeroText).as_str(), "cl_zero_ClStr");
    /// ```
    pub fn helper(helper: Helper<'_>) -> Self {
        CIdent(match helper {
            Helper::BoxAlloc(element) => format!("cl_box_alloc__{element}"),
            Helper::BoxDrop(element) => format!("cl_box_drop__{element}"),
            Helper::DropStruct(ty) => format!("cl_drop__{ty}"),
            Helper::DropArray(ty) => format!("cl_drop_arr__{ty}"),
            Helper::ZeroStruct(symbol) => format!("cl_zero_{symbol}"),
            Helper::ZeroSlice(key) => format!("cl_zero_ClSlice_{key}"),
            Helper::ZeroText => "cl_zero_ClStr".to_owned(),
            Helper::Text(key) => format!("cl_text_{key}"),
            Helper::ModuleInit(module) => format!("cl_init_{}", mangle_module(module)),
        })
    }

    /// A name the runtime or C itself defines, kept exactly as given.
    ///
    /// The argument is a literal because these names are fixed by the runtime
    /// shim or the C standard library; they are never sanitized or escaped.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::runtime("memcpy").as_str(), "memcpy");
    /// assert_eq!(CIdent::runtime("NULL").as_str(), "NULL");
    /// ```
    pub fn runtime(name: &'static str) -> Self {
        CIdent(name.to_owned())
    }

    /// The literal C name of an `ffi` declaration, as declared.
    ///
    /// An `ffi` binding names an existing C symbol, so it is kept verbatim;
    /// the collision checks guard that the name can legally be declared.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CIdent::ffi("CreateMsgPort").as_str(), "CreateMsgPort");
    /// ```
    pub fn ffi(name: &str) -> Self {
        CIdent(name.to_owned())
    }

    /// A member the emitted enum `name` does not hold: a reserved name that no
    /// unit declares, so the C build fails at it.
    ///
    /// `path` is what the program wrote after the first name, kept with its
    /// dots.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let member = CIdent::undeclared_member("Color", &["Red".to_owned()]);
    /// assert_eq!(member.as_str(), "__cl_undeclared_Color_Red");
    /// ```
    pub fn undeclared_member(name: &str, path: &[String]) -> Self {
        CIdent(format!("__cl_undeclared_{name}_{}", path.join(".")))
    }

    /// The struct tag that shares a spelling with a struct's type name.
    ///
    /// A struct's tag and the typedef that names it are separate nodes, but
    /// they share one spelling: the type name `ClPoint` has the tag `ClPoint`,
    /// and [`CTypeName::tagged`] wraps that tag as `struct ClPoint`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let name = CTypeName::nominal("Point");
    /// assert_eq!(CIdent::type_tag(&name).as_str(), "ClPoint");
    /// ```
    pub fn type_tag(name: &CTypeName) -> Self {
        CIdent(name.as_str().to_owned())
    }
}

/// An identifier reads as its spelling in the parts of the emitter that build
/// no nodes yet.
impl std::fmt::Display for CIdent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// As [`std::fmt::Display`]: for the parts that still pass spellings on.
impl std::ops::Deref for CIdent {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

/// Builds `base`, taking the `__user` suffix and the growing `_` tail when
/// `reserved` marks the base as colliding.
///
/// `reserved` is asked only about `base`; `taken` is asked about every
/// suffixed candidate, because a candidate can meet another symbol only
/// after the suffix has changed its spelling.
fn renamed_symbol(
    base: String,
    reserved: &impl Fn(&str) -> bool,
    taken: &impl Fn(&str) -> bool,
) -> CIdent {
    if !reserved(&base) {
        return CIdent(base);
    }
    let mut candidate = format!("{base}__user");
    while taken(&candidate) {
        candidate.push('_');
    }
    CIdent(candidate)
}

/// The families of helpers the emitter defines per type or module.
///
/// The payload is the canonical type key for the per-type helpers, the C
/// symbol of the struct for [`Helper::ZeroStruct`], the slice element key for
/// [`Helper::ZeroSlice`], and the dotted module path for
/// [`Helper::ModuleInit`].
#[derive(Clone, Copy, Debug)]
pub enum Helper<'a> {
    /// The allocation helper of a boxed element: `cl_box_alloc__<key>`.
    BoxAlloc(&'a str),
    /// The drop helper of a boxed element: `cl_box_drop__<key>`.
    BoxDrop(&'a str),
    /// The drop helper of a struct value: `cl_drop__<key>`.
    DropStruct(&'a str),
    /// The drop helper of a fixed-array value: `cl_drop_arr__<key>`.
    DropArray(&'a str),
    /// The zero helper of a struct type: `cl_zero_<struct symbol>`.
    ZeroStruct(&'a str),
    /// The zero helper of a slice view: `cl_zero_ClSlice_<key>`.
    ZeroSlice(&'a str),
    /// The zero value of a string view: `cl_zero_ClStr`.
    ZeroText,
    /// The formatting helper of a text form: `cl_text_<key>`.
    Text(&'a str),
    /// The initializer of a module: `cl_init_<module with dots as underscores>`.
    ModuleInit(&'a str),
}

/// A C type name as written in a value position.
///
/// A type name is a single word or fixed phrase such as `i32`, `ClStr`,
/// `BPTR`, `const u8`, `unsigned long` or `struct Library`. Compound types
/// are built as [`super::ty::CType`] nodes around one of these names.
///
/// # Example
///
/// ```ignore
/// assert_eq!(CTypeName::builtin("unsigned long").as_str(), "unsigned long");
/// assert_eq!(CTypeName::nominal("Point").as_str(), "ClPoint");
/// ```
#[derive(Clone, Debug)]
pub struct CTypeName(String);

impl CTypeName {
    /// The spelled type name.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CTypeName::builtin("i32").as_str(), "i32");
    /// ```
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A built-in or fixed type phrase: a scalar typedef, `void`, a view
    /// struct, a contract handle type, a qualified type or a struct tag.
    ///
    /// The phrase is written exactly as given; callers pass the fixed spelling
    /// the ABI or the runtime headers expect.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CTypeName::builtin("const u8").as_str(), "const u8");
    /// assert_eq!(CTypeName::builtin("struct Library").as_str(), "struct Library");
    /// ```
    pub fn builtin(name: &'static str) -> Self {
        CTypeName(name.to_owned())
    }

    /// The nominal type of a user enum, struct or handle: `Cl<component>`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CTypeName::nominal("Point").as_str(), "ClPoint");
    /// ```
    pub fn nominal(component: &str) -> Self {
        CTypeName(format!("Cl{component}"))
    }

    /// The view type of a slice over `element`: `ClSlice_<element>`.
    ///
    /// `element` is the canonical type key of the slice's element type.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CTypeName::slice("i32").as_str(), "ClSlice_i32");
    /// ```
    pub fn slice(element: &str) -> Self {
        CTypeName(format!("ClSlice_{element}"))
    }

    /// The two-word callable type of a lambda site: `ClClosure_<site>`, or
    /// `ClClosure_<site>__<instance>` when specialized for a generic instance.
    ///
    /// # Example
    ///
    /// ```ignore
    /// assert_eq!(CTypeName::closure(3, None).as_str(), "ClClosure_3");
    /// assert_eq!(CTypeName::closure(3, Some("i32")).as_str(), "ClClosure_3__i32");
    /// ```
    pub fn closure(site: usize, instance: Option<&str>) -> Self {
        match instance {
            Some(instance) => CTypeName(format!("ClClosure_{site}__{instance}")),
            None => CTypeName(format!("ClClosure_{site}")),
        }
    }

    /// A tagged struct type: `struct <tag>`.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let tag = CIdent::environment(3, None);
    /// assert_eq!(CTypeName::tagged(&tag).as_str(), "struct ClEnv_3");
    /// ```
    pub fn tagged(tag: &CIdent) -> Self {
        CTypeName(format!("struct {}", tag.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_escape_and_count_source_locals_when_names_collide() {
        assert_eq!(CIdent::source_local("count", |_| false).as_str(), "count");
        assert_eq!(CIdent::source_local("int", |_| false).as_str(), "int_0");
        let taken = |name: &str| name == "count";
        assert_eq!(CIdent::source_local("count", taken).as_str(), "count_1");
        let first_two = |name: &str| name == "count" || name == "count_1";
        assert_eq!(CIdent::source_local("count", first_two).as_str(), "count_2");
        // The source counter also steps over a header name that follows a
        // counter suffix, here `DAY_1` through `DAY_7` from the header list.
        let day_taken = |name: &str| name == "DAY";
        assert_eq!(CIdent::source_local("DAY", day_taken).as_str(), "DAY_8");
    }

    #[test]
    fn should_keep_the_plain_counter_for_a_generated_local_when_names_collide() {
        assert_eq!(CIdent::generated("__cl_save", |_| false).as_str(), "__cl_save");
        let taken = |name: &str| name == "__cl_save";
        assert_eq!(CIdent::generated("__cl_save", taken).as_str(), "__cl_save_1");
        // A generated name is sanitized but not escaped against header names,
        // so the plain counter is allowed to reach `DAY_1` even though the
        // header list defines it.
        let day_taken = |name: &str| name == "DAY";
        assert_eq!(CIdent::generated("DAY", day_taken).as_str(), "DAY_1");
        assert_eq!(CIdent::generated("give#0", |_| false).as_str(), "give_0");
        assert_eq!(CIdent::generated("", |_| false).as_str(), "_0");
    }

    #[test]
    fn should_spell_members_with_the_source_escape_and_no_counter() {
        assert_eq!(CIdent::member("name").as_str(), "name");
        assert_eq!(CIdent::member("int").as_str(), "int_0");
        assert_eq!(CIdent::member("__LINE__").as_str(), "__LINE___0");
        assert_eq!(CIdent::member("").as_str(), "_0");
    }

    #[test]
    fn should_spell_temporaries_and_labels_from_their_numbers() {
        assert_eq!(CIdent::temp(0).as_str(), "__cl_tmp0");
        assert_eq!(CIdent::temp(12).as_str(), "__cl_tmp12");
        assert_eq!(CIdent::cleanup_label(0).as_str(), "__cl_c0");
        assert_eq!(CIdent::cleanup_label(27).as_str(), "__cl_c27");
        assert_eq!(CIdent::constant_table(12).as_str(), "__cl_ctmpl_12");
        assert_eq!(CIdent::numbered("env", 0).as_str(), "env0");
        assert_eq!(CIdent::block_label(3, None).as_str(), "__cl_b3");
        assert_eq!(CIdent::block_label(3, Some(1)).as_str(), "__cl_b3__1");
    }

    #[test]
    fn should_rename_a_reserved_user_symbol_and_grow_past_taken_candidates() {
        assert_eq!(
            CIdent::user_symbol("Demo.Copy", "run", |_| false, |_| false).as_str(),
            "cl_Demo_Copy_run"
        );
        let reserved = |name: &str| name == "cl_Demo_Copy_run";
        assert_eq!(
            CIdent::user_symbol("Demo.Copy", "run", reserved, |_| false).as_str(),
            "cl_Demo_Copy_run__user"
        );
        let one_taken = |name: &str| name == "cl_Demo_Copy_run__user";
        assert_eq!(
            CIdent::user_symbol("Demo.Copy", "run", reserved, one_taken).as_str(),
            "cl_Demo_Copy_run__user_"
        );
        let two_taken = |name: &str| name == "cl_Demo_Copy_run__user" || name == "cl_Demo_Copy_run__user_";
        assert_eq!(
            CIdent::user_symbol("Demo.Copy", "run", reserved, two_taken).as_str(),
            "cl_Demo_Copy_run__user__"
        );
    }

    #[test]
    fn should_apply_the_same_suffix_loop_to_instance_symbols() {
        assert_eq!(
            CIdent::instance_symbol("get", "Pair__i32", |_| false, |_| false).as_str(),
            "cl_get__Pair__i32"
        );
        let reserved = |name: &str| name == "cl_get__Pair__i32";
        assert_eq!(
            CIdent::instance_symbol("get", "Pair__i32", reserved, |_| false).as_str(),
            "cl_get__Pair__i32__user"
        );
        let taken = |name: &str| name == "cl_get__Pair__i32__user";
        assert_eq!(
            CIdent::instance_symbol("get", "Pair__i32", reserved, taken).as_str(),
            "cl_get__Pair__i32__user_"
        );
    }

    #[test]
    fn should_spell_lambda_environments_and_hook_support() {
        assert_eq!(CIdent::lambda(7, None).as_str(), "cl_lambda_7");
        assert_eq!(CIdent::lambda(7, Some("i32")).as_str(), "cl_lambda_7__i32");
        assert_eq!(CIdent::environment(7, None).as_str(), "ClEnv_7");
        assert_eq!(CIdent::environment(7, Some("i32")).as_str(), "ClEnv_7__i32");
        assert_eq!(CIdent::hook_trampoline(2).as_str(), "cl_hooktramp_2");
        assert_eq!(CIdent::hook_wrapper(2).as_str(), "cl_hookwrap_2");
    }

    #[test]
    fn should_spell_every_helper_family() {
        let cases = [
            (Helper::BoxAlloc("i32"), "cl_box_alloc__i32"),
            (Helper::BoxDrop("ClPoint"), "cl_box_drop__ClPoint"),
            (Helper::DropStruct("Pair__i32"), "cl_drop__Pair__i32"),
            (Helper::DropArray("arr2_i32"), "cl_drop_arr__arr2_i32"),
            (Helper::ZeroStruct("ClPoint"), "cl_zero_ClPoint"),
            (Helper::ZeroSlice("i32"), "cl_zero_ClSlice_i32"),
            (Helper::ZeroText, "cl_zero_ClStr"),
            (Helper::Text("i32"), "cl_text_i32"),
            (Helper::ModuleInit("Demo.Copy"), "cl_init_Demo_Copy"),
        ];
        for (helper, spelled) in cases {
            assert_eq!(CIdent::helper(helper).as_str(), spelled);
        }
    }

    #[test]
    fn should_keep_runtime_and_ffi_names_verbatim() {
        assert_eq!(CIdent::runtime("cl_trap").as_str(), "cl_trap");
        assert_eq!(CIdent::runtime("memcpy").as_str(), "memcpy");
        assert_eq!(CIdent::runtime("NULL").as_str(), "NULL");
        assert_eq!(CIdent::ffi("CreateMsgPort").as_str(), "CreateMsgPort");
        assert_eq!(CIdent::ffi("a$b").as_str(), "a$b");
    }

    #[test]
    fn should_spell_every_type_name_family_and_the_shared_struct_tag() {
        assert_eq!(CTypeName::builtin("i32").as_str(), "i32");
        assert_eq!(CTypeName::builtin("unsigned long").as_str(), "unsigned long");
        assert_eq!(CTypeName::builtin("struct Library").as_str(), "struct Library");
        assert_eq!(CTypeName::nominal("Point").as_str(), "ClPoint");
        assert_eq!(CTypeName::slice("i32").as_str(), "ClSlice_i32");
        assert_eq!(CTypeName::closure(5, None).as_str(), "ClClosure_5");
        assert_eq!(CTypeName::closure(5, Some("i32")).as_str(), "ClClosure_5__i32");
        let tag = CIdent::environment(5, Some("i32"));
        assert_eq!(CTypeName::tagged(&tag).as_str(), "struct ClEnv_5__i32");
        let point = CTypeName::nominal("Point");
        assert_eq!(CIdent::type_tag(&point).as_str(), "ClPoint");
    }
}
