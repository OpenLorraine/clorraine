# Names, numbers, texts, initialization: Wrong values and memory errors

> **Document**: 03-05-names-numbers-texts.md
> **Parent**: [Index](00-index.md)

| Requirement | Design |
|---|---|
| R9 types of one name | One query over structs, enums and handles beside `sema/mod.rs:961`. The report stands at the later module, or at the user's when the other is the library's. First line as registered; help: `module '{other}' declares a type of this name; rename one of them` (AR-14) |
| R10 division | The operation's type is the wider operand. `divisor == 0` is always checked. `dividend == MIN && divisor == -1` is checked only when the dividend is as wide as the operation and its range holds `MIN`. The range follows casts and constants. An operand of another form (`&`, `\|`, `^`, shifts, arithmetic, a choice, two casts) that the check compares is stored in a temporary first: C compilers follow such forms further than their types, and following them in step does not end |
| R11 own calls | The compiler's calls carry the prefix `$cl_runtime__`, which `ident` spells without a search. `$cl_undecided__…` keeps failing the C build |
| R12 texts | `ValueKind::Str(Vec<u8>)`. The four lossy conversions go. A literal with `\0` is written as `((ClStr){ (const u8 *)"…", (usize)(n) })` (AR-23). A `cstring` argument with `\0` is rejected as today. Spec 01: "`\xHH` in a string is that single byte, also above `\x7F`." |
| R13 initialization | A lambda in callee position counts its reads, also through a conditional, `unsafe` or parentheses. Lambdas passed on or made inside it do not (AR-17). A binding that reads itself through such a call is `E11100`, as `let x = x + 1` is. Spec 10 §6: "A lambda that an initializer calls where it writes it counts as reading what its body reads." |

## Error handling

| Case | Handling | AR |
|---|---|---|
| Two types of one name | `E11101` | AR-03, AR-11, AR-14 |
| A cycle through a called lambda | `E11100` | AR-04 |
